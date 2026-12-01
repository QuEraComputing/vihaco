// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

#![cfg(feature = "derive")]

#[path = "support/routes.rs"]
mod support;

use std::{
    cell::{Cell, RefCell},
    future::{Future, poll_fn},
    rc::Rc,
    task::{Context, Poll, Waker},
};

use support::{Cpu, CpuField, Issue, Machine, Relay, RelayField, Sink, SinkField};
use vihaco_runtime::{
    AsyncHandleEffect, HandleEffect, NoMessage,
    eyre::{Result, eyre},
    route::{
        ResumablePath, RouteDeclaration, RouteOwner, RoutePoll, RouteTicket, apply_effect_at,
        async_apply_effect_at, async_build_message_at, async_handle_effect_at, attribute_to,
        duplicate, execute_instruction_at, fork_join, handle_effect_at, prepare_message_at,
        split_with, step_graph,
    },
};

fn machine() -> Machine {
    Machine {
        cpu: Cpu,
        relay: Relay,
        sink: Sink,
    }
}

#[derive(Default)]
struct Gate {
    result: RefCell<Option<Result<i64>>>,
    polls: Cell<usize>,
    cancelled: Cell<bool>,
}

struct PendingGate {
    gate: Rc<Gate>,
    completed: bool,
}

impl Drop for PendingGate {
    fn drop(&mut self) {
        if !self.completed {
            self.gate.cancelled.set(true);
        }
    }
}

impl Gate {
    fn start(self: &Rc<Self>) -> impl Future<Output = Result<i64>> + 'static {
        let mut pending = PendingGate {
            gate: Rc::clone(self),
            completed: false,
        };
        poll_fn(move |_| {
            pending.gate.polls.set(pending.gate.polls.get() + 1);
            let result = pending.gate.result.borrow_mut().take();
            match result {
                Some(result) => {
                    pending.completed = true;
                    Poll::Ready(result)
                }
                None => Poll::Pending,
            }
        })
    }
}

#[derive(Default)]
struct ForkContext {
    left: Rc<Gate>,
    right: Rc<Gate>,
    effects: RefCell<Vec<&'static str>>,
}

impl HandleEffect<CpuField, RelayField, u32, ForkContext> for Machine {
    type Effect = u32;

    fn handle_effect(&mut self, value: u32, context: &ForkContext) -> Result<u32> {
        context.effects.borrow_mut().push("left issued");
        Ok(value)
    }
}

impl AsyncHandleEffect<RelayField, RelayField, u32, ForkContext> for Machine {
    type Effect = i64;

    fn handle_effect(
        &mut self,
        _: u32,
        context: &ForkContext,
    ) -> impl Future<Output = Result<i64>> + 'static {
        context.left.start()
    }
}

impl AsyncHandleEffect<CpuField, SinkField, u32, ForkContext> for Machine {
    type Effect = i64;

    fn handle_effect(
        &mut self,
        _: u32,
        context: &ForkContext,
    ) -> impl Future<Output = Result<i64>> + 'static {
        context.right.start()
    }
}

impl HandleEffect<RelayField, SinkField, i64, ForkContext> for Machine {
    type Effect = i64;

    fn handle_effect(&mut self, value: i64, context: &ForkContext) -> Result<i64> {
        context.effects.borrow_mut().push("left delivered");
        Ok(value)
    }
}

impl HandleEffect<SinkField, SinkField, i64, ForkContext> for Machine {
    type Effect = i64;

    fn handle_effect(&mut self, value: i64, context: &ForkContext) -> Result<i64> {
        context.effects.borrow_mut().push("right delivered");
        Ok(value)
    }
}

fn fork_route() -> impl RouteDeclaration<
    Issue,
    Machine,
    ForkContext,
    Path: ResumablePath<Machine, Issue, ForkContext, Output = (i64, i64)>,
> {
    step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>())
        .then(execute_instruction_at::<CpuField>())
        .then(fork_join(
            duplicate()
                .then(
                    handle_effect_at::<RelayField>()
                        .then(async_handle_effect_at::<RelayField>())
                        .then(handle_effect_at::<SinkField>()),
                )
                .then(async_handle_effect_at::<SinkField>().then(handle_effect_at::<SinkField>())),
        ))
}

fn pending<T>(poll: RoutePoll<T>) -> RouteTicket {
    let RoutePoll::Pending(ticket) = poll else {
        panic!("expected a pending route")
    };
    ticket
}

#[test]
fn branches_complete_out_of_order_and_join_in_declaration_order() -> Result<()> {
    let mut machine = machine();
    let mut owner = RouteOwner::new();
    let context = ForkContext::default();
    let mut task = Context::from_waker(Waker::noop());
    let route = fork_route().finish();
    let ticket = pending(owner.start(
        &route,
        &mut machine,
        &Issue,
        &context,
        |instruction| Some(instruction),
        &mut task,
    )?);

    *context.right.result.borrow_mut() = Some(Ok(20));
    assert_eq!(
        owner.resume(ticket, &mut machine, &Issue, &context, &mut task)?,
        RoutePoll::Pending(ticket)
    );
    assert_eq!(
        *context.effects.borrow(),
        ["left issued", "right delivered"]
    );
    let right_polls = context.right.polls.get();

    *context.left.result.borrow_mut() = Some(Ok(10));
    assert_eq!(
        owner.resume(ticket, &mut machine, &Issue, &context, &mut task)?,
        RoutePoll::Complete((10, 20))
    );
    assert_eq!(
        *context.effects.borrow(),
        ["left issued", "right delivered", "left delivered"]
    );
    assert_eq!(context.right.polls.get(), right_polls);
    Ok(())
}

#[test]
fn fork_fault_preserves_prior_effects_and_cancels_the_late_sibling() -> Result<()> {
    let mut machine = machine();
    let mut owner = RouteOwner::new();
    let context = ForkContext::default();
    let mut task = Context::from_waker(Waker::noop());
    let route = fork_route().finish();
    let ticket = pending(owner.start(
        &route,
        &mut machine,
        &Issue,
        &context,
        |instruction| Some(instruction),
        &mut task,
    )?);

    *context.right.result.borrow_mut() = Some(Err(eyre!("right failed")));
    let error = owner
        .resume(ticket, &mut machine, &Issue, &context, &mut task)
        .unwrap_err();
    assert_eq!(error.to_string(), "right failed");
    assert!(context.left.cancelled.get());
    assert_eq!(*context.effects.borrow(), ["left issued"]);
    let left_polls = context.left.polls.get();

    *context.left.result.borrow_mut() = Some(Ok(10));
    assert_eq!(
        owner.resume(ticket, &mut machine, &Issue, &context, &mut task)?,
        RoutePoll::Stale
    );
    assert_eq!(*context.effects.borrow(), ["left issued"]);
    assert_eq!(context.left.polls.get(), left_polls);
    Ok(())
}

#[test]
fn immediate_async_build_and_apply_use_their_declared_payloads() -> Result<()> {
    let route = step_graph::<Issue>()
        .begin(async_build_message_at::<CpuField>())
        .then(execute_instruction_at::<CpuField>())
        .then(fork_join(
            split_with(apply_effect_at::<RelayField>())
                .then(async_apply_effect_at::<RelayField>())
                .then(attribute_to::<RelayField>()),
        ))
        .finish::<Machine, str>();
    let mut owner = RouteOwner::new();
    let mut task = Context::from_waker(Waker::noop());
    assert_eq!(
        owner.start(
            &route,
            &mut machine(),
            &Issue,
            "",
            |instruction| Some(instruction),
            &mut task
        )?,
        RoutePoll::Complete((0_u64, 0_u8))
    );
    Ok(())
}

#[test]
fn the_inline_and_resumable_interpreters_agree_on_synchronous_routes() -> Result<()> {
    let route = step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>())
        .then(execute_instruction_at::<CpuField>())
        .then(fork_join(
            split_with(apply_effect_at::<RelayField>())
                .then(attribute_to::<RelayField>())
                .then(apply_effect_at::<SinkField>()),
        ))
        .finish::<Machine, str>();
    let inline = route.start(&mut machine(), &Issue, "")?;
    let mut owner = RouteOwner::new();
    let mut task = Context::from_waker(Waker::noop());
    assert_eq!(
        owner.start(
            &route,
            &mut machine(),
            &Issue,
            "",
            |instruction| Some(instruction),
            &mut task
        )?,
        RoutePoll::Complete(inline)
    );
    Ok(())
}
