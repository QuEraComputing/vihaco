// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

#![cfg(feature = "derive")]

#[path = "support/routes.rs"]
mod support;

use std::{
    cell::Cell,
    future::poll_fn,
    task::{Context, Poll, Waker},
};

use support::{Cpu, CpuField, Issue, Machine, Relay, RelayField, Sink, SinkField};
use vihaco_runtime::{
    Apply, AsyncHandleEffect, HasInstructionSet, NoMessage, RoutedDispatch, Step, StepContext,
    StepIssue, composite, eyre::Result, route::*,
};

fn machine() -> Machine {
    Machine {
        cpu: Cpu,
        relay: Relay,
        sink: Sink,
    }
}

fn ready<T>(invocation: &mut Invocation<'_, T>) -> Vec<StageTicket> {
    let mut stages = Vec::new();
    invocation.take_ready(|ticket| stages.push(ticket));
    stages
}

fn start_only<T>(
    invocation: &mut Invocation<'_, T>,
    task: &mut Context<'_>,
) -> Result<StageTurn<T>> {
    let stages = ready(invocation);
    assert_eq!(stages.len(), 1);
    invocation.start_stage(stages[0], task)
}

struct Validated;

#[test]
fn held_payload_and_control_completion_release_the_consumer_independently() -> Result<()> {
    let route = bind_route::<Issue, Machine, str, _>(
        step_graph::<Issue>()
            .begin(prepare_message_at::<CpuField, NoMessage>())
            .then(execute_instruction_at::<CpuField>())
            .then(fork_join(
                duplicate()
                    .then_via(
                        edge().named("retained"),
                        apply_effect_at::<SinkField>()
                            .after::<Validated>()
                            .named("deliver"),
                    )
                    .then(handle_effect_at::<RelayField>().stage::<Validated>()),
            )),
    )?;
    let mut machine = machine();
    let mut invocation = route.begin(&mut machine, &Issue, "");
    let retained = invocation.topology().named_edge("retained")?;
    let dependent = invocation.topology().named_node("deliver")?;
    invocation.hold_payload(retained)?;
    let mut task = Context::from_waker(Waker::noop());

    for _ in 0..3 {
        assert_eq!(start_only(&mut invocation, &mut task)?, StageTurn::Advanced);
    }
    let mut handoffs = Vec::new();
    invocation.take_handoffs(|ticket| handoffs.push(ticket));
    assert_eq!(handoffs.len(), 1);
    assert_eq!(handoffs[0].edge, retained);
    let prerequisite = ready(&mut invocation);
    assert_eq!(prerequisite.len(), 1);
    assert_ne!(prerequisite[0].node, dependent);
    assert!(invocation.deliver_payload(handoffs[0]));
    assert!(!invocation.deliver_payload(handoffs[0]));
    assert!(ready(&mut invocation).is_empty());
    assert_eq!(
        invocation.start_stage(prerequisite[0], &mut task)?,
        StageTurn::Advanced
    );
    let publish = ready(&mut invocation);
    assert_eq!(publish.len(), 1);
    assert_eq!(publish[0].node, dependent);
    assert_eq!(
        invocation.start_stage(publish[0], &mut task)?,
        StageTurn::Advanced
    );
    assert_eq!(
        start_only(&mut invocation, &mut task)?,
        StageTurn::Complete(((), 0))
    );
    Ok(())
}

struct Gate {
    ready: Cell<bool>,
    fail: bool,
}

impl AsyncHandleEffect<CpuField, RelayField, u32, Gate> for Machine {
    type Effect = u32;

    async fn handle_effect(&mut self, effect: u32, gate: &Gate) -> Result<u32> {
        poll_fn(|_| {
            if gate.ready.get() {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
        let (effect, _) = self.relay.apply(effect)?;
        vihaco_runtime::eyre::ensure!(!gate.fail, "validation fault");
        Ok(u32::from(effect))
    }
}

#[test]
fn parked_borrow_blocks_another_machine_turn_and_fault_closes_the_invocation() -> Result<()> {
    let route = bind_route::<Issue, Machine, Gate, _>(
        step_graph::<Issue>()
            .begin(prepare_message_at::<CpuField, NoMessage>())
            .then(execute_instruction_at::<CpuField>())
            .then(fork_join(
                duplicate()
                    .then(async_handle_effect_at::<RelayField>())
                    .then(apply_effect_at::<SinkField>()),
            )),
    )?;
    let mut machine = machine();
    let gate = Gate {
        ready: Cell::new(false),
        fail: true,
    };
    let mut task = Context::from_waker(Waker::noop());
    let pending = {
        let mut invocation = route.begin(&mut machine, &Issue, &gate);
        for _ in 0..3 {
            assert_eq!(start_only(&mut invocation, &mut task)?, StageTurn::Advanced);
        }
        let stages = ready(&mut invocation);
        assert_eq!(stages.len(), 2);
        assert_eq!(
            invocation.start_stage(stages[0], &mut task)?,
            StageTurn::Pending
        );
        assert_eq!(
            invocation.start_stage(stages[1], &mut task)?,
            StageTurn::Blocked
        );
        assert!(ready(&mut invocation).is_empty());
        gate.ready.set(true);
        let fault = invocation.poll_stage(stages[0], &mut task).unwrap_err();
        assert_eq!(fault.to_string(), "validation fault");
        assert!(ready(&mut invocation).is_empty());
        assert_eq!(
            invocation.start_stage(stages[1], &mut task)?,
            StageTurn::Stale
        );
        stages[0]
    };

    let gate = Gate {
        ready: Cell::new(true),
        fail: false,
    };
    let mut invocation = route.begin(&mut machine, &Issue, &gate);
    assert_eq!(invocation.poll_stage(pending, &mut task)?, StageTurn::Stale);
    for _ in 0..3 {
        assert_eq!(start_only(&mut invocation, &mut task)?, StageTurn::Advanced);
    }
    let stages = ready(&mut invocation);
    assert_eq!(stages.len(), 2);
    for stage in stages.into_iter().rev() {
        assert_eq!(
            invocation.start_stage(stage, &mut task)?,
            StageTurn::Advanced
        );
    }
    assert_eq!(
        start_only(&mut invocation, &mut task)?,
        StageTurn::Complete((0, ()))
    );
    Ok(())
}

#[composite]
struct Outer {
    #[device(0)]
    inner: support::Machine,
}

impl Step<CpuField, Issue, StepContext<'_, Self, Issue, str>> for Machine {
    fn step(&mut self, _: &Issue, context: &StepContext<'_, Self, Issue, str>) -> Result<()> {
        context.start(
            step_graph::<Issue>()
                .begin(prepare_message_at::<CpuField, NoMessage>().named("authored preparation"))
                .then(execute_instruction_at::<CpuField>())
                .then(apply_effect_at::<SinkField>()),
        )
    }
}

#[test]
fn generated_issue_forwards_a_nested_leaf_to_its_authored_step() -> Result<()> {
    type Instruction = <Outer as HasInstructionSet>::Runtime;
    let mut outer = Outer { inner: machine() };
    let instruction = Instruction::V_inner__cpu__control__Issue(Issue);
    let StepIssue::Staged(mut invocation) = outer.dispatch_routed(&instruction, "")? else {
        panic!("the authored child Step should select its route");
    };
    assert!(
        invocation
            .topology()
            .named_node("authored preparation")
            .is_ok()
    );
    let mut task = Context::from_waker(Waker::noop());
    assert_eq!(start_only(&mut invocation, &mut task)?, StageTurn::Advanced);
    assert_eq!(start_only(&mut invocation, &mut task)?, StageTurn::Advanced);
    assert_eq!(
        start_only(&mut invocation, &mut task)?,
        StageTurn::Complete(())
    );
    Ok(())
}

#[test]
fn step_context_rejects_a_second_route_request() -> Result<()> {
    let binding = bind_route::<Issue, Machine, str, _>(
        step_graph::<Issue>()
            .begin(prepare_message_at::<CpuField, NoMessage>())
            .then(execute_instruction_at::<CpuField>())
            .then(apply_effect_at::<SinkField>()),
    )?;
    let mut machine = machine();
    let result = StepContext::dispatch(&mut machine, &Issue, "", |_, _, context| {
        context.start_bound(&binding)?;
        context.start_bound(&binding)
    });
    let Err(error) = result else {
        panic!("the second request must be rejected");
    };
    assert_eq!(error.to_string(), "step already requested a route");
    Ok(())
}
