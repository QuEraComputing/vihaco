// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

#![cfg(feature = "derive")]

#[path = "support/routes.rs"]
mod support;

use std::{
    cell::RefCell,
    future::{Future, poll_fn},
    rc::Rc,
    task::{Context, Poll, Waker},
};

use support::{Cpu, CpuField, Machine, Relay, RelayField, Sink, SinkField};
use vihaco_runtime::{
    Apply, Execute, HandleEffect, NoMessage,
    eyre::{Result, bail},
    route::*,
};

type Log = Rc<RefCell<Vec<&'static str>>>;

struct Submit {
    log: Log,
    fail: bool,
}

struct Pending(Log);

struct Sample(Log);

impl Drop for Pending {
    fn drop(&mut self) {
        self.0.borrow_mut().push("drop handle");
    }
}

impl Drop for Sample {
    fn drop(&mut self) {
        self.0.borrow_mut().push("drop sample");
    }
}

impl Execute<Submit> for Cpu {
    type Message = NoMessage;
    type Effect = Pending;
    type Error = vihaco_runtime::eyre::Report;

    fn execute(&mut self, i: &Submit, _: NoMessage) -> Result<Pending> {
        i.log.borrow_mut().push("issue");
        if i.fail {
            bail!("issue failed");
        }
        Ok(Pending(i.log.clone()))
    }
}

impl WorkHandle for Pending {
    type Output = Sample;
    async fn wait(self) -> Result<Sample> {
        let mut first = true;
        poll_fn(|cx| {
            if std::mem::take(&mut first) {
                self.0.borrow_mut().push("suspend");
                cx.waker().wake_by_ref();
                Poll::Pending
            } else {
                self.0.borrow_mut().push("resume");
                Poll::Ready(Ok(Sample(self.0.clone())))
            }
        })
        .await
    }
}

impl Apply<Sample> for Sink {
    type Effect = ();
    type Error = std::convert::Infallible;
    fn apply(&mut self, sample: Sample) -> Result<(), Self::Error> {
        sample.0.borrow_mut().push("consume");
        Ok(())
    }
}

#[route(compile)]
fn submit() -> impl RouteDeclaration<Submit, Machine, ()> {
    step_graph::<Submit>()
        .begin(prepare_message_at::<CpuField, NoMessage>())
        .then(execute_instruction_at::<CpuField>().named("issue"))
        .then(await_work().named("complete"))
        .then(apply_effect_at::<SinkField>())
}

fn machine() -> Machine {
    Machine {
        cpu: Cpu,
        relay: Relay,
        sink: Sink,
    }
}

#[test]
fn fused_wait_resumes_or_drops_the_owned_handle_on_cancellation() {
    for cancel in [false, true] {
        let mut machine = machine();
        let instruction = Submit {
            log: Log::default(),
            fail: false,
        };
        let descriptor = submit().compiled_topology();
        assert_eq!(descriptor.nodes.len(), 4);
        assert_eq!(descriptor.nodes[1].site.name, Some("issue"));
        assert_eq!(descriptor.nodes[2].site.name, Some("complete"));
        assert_eq!(
            (descriptor.edges[1].from, descriptor.edges[1].to),
            (NodeId(1), NodeId(2))
        );
        // Binding on a temporary also checks that the callable can outlive
        // the declaration and use a shorter machine borrow.
        let bound = submit().bind_async(&instruction, &(), &());
        {
            let mut invocation = std::pin::pin!(bound(&mut machine));
            let mut cx = Context::from_waker(Waker::noop());
            assert!(invocation.as_mut().poll(&mut cx).is_pending());
            if !cancel {
                assert!(matches!(
                    invocation.as_mut().poll(&mut cx),
                    Poll::Ready(Ok(()))
                ));
            }
        }
        if cancel {
            assert_eq!(
                *instruction.log.borrow(),
                ["issue", "suspend", "drop handle"]
            );
        } else {
            assert_eq!(
                *instruction.log.borrow(),
                [
                    "issue",
                    "suspend",
                    "resume",
                    "drop handle",
                    "consume",
                    "drop sample"
                ]
            );
        }
    }
}

#[test]
fn failed_producer_skips_the_fused_wait() {
    let mut machine = machine();
    let instruction = Submit {
        log: Log::default(),
        fail: true,
    };
    let bound = submit().bind_async(&instruction, &(), &());
    let mut invocation = std::pin::pin!(bound(&mut machine));
    assert!(
        matches!(invocation.as_mut().poll(&mut Context::from_waker(Waker::noop())), Poll::Ready(Err(e)) if e.to_string() == "issue failed")
    );
    assert_eq!(*instruction.log.borrow(), ["issue"]);
}

struct Pair(Log);

impl Execute<Pair> for Cpu {
    type Message = NoMessage;
    type Effect = (Pending, Pending);
    type Error = std::convert::Infallible;
    fn execute(&mut self, i: &Pair, _: NoMessage) -> Result<Self::Effect, Self::Error> {
        Ok((Pending(i.0.clone()), Pending(i.0.clone())))
    }
}

#[route]
mod pair_routes {
    use super::*;
    #[fragment]
    fn receive() {
        await_work()
            .stage::<Received>()
            .then(apply_effect_at::<SinkField>().after::<Received>())
    }
    #[route(compile)]
    pub(super) fn pair() -> impl RouteDeclaration<Pair, Machine, ()> {
        step_graph::<Pair>()
            .begin(prepare_message_at::<CpuField, NoMessage>())
            .then(execute_instruction_at::<CpuField>())
            .then(fork_join(
                split_with(attribute_to::<CpuField>())
                    .then(receive())
                    .then(receive()),
            ))
            .then(apply_effect_at::<SinkField>())
    }
}

#[test]
fn repeated_waiting_fragments_move_distinct_handles_across_suspension() {
    let mut machine = machine();
    let i = Pair(Log::default());
    let bound = pair_routes::pair().bind_async(&i, &(), &());
    let mut invocation = std::pin::pin!(bound(&mut machine));
    let mut cx = Context::from_waker(Waker::noop());
    assert!(invocation.as_mut().poll(&mut cx).is_pending());
    assert!(invocation.as_mut().poll(&mut cx).is_pending());
    assert!(matches!(
        invocation.as_mut().poll(&mut cx),
        Poll::Ready(Ok(()))
    ));
    let arm_events = ["suspend", "resume", "drop handle", "consume", "drop sample"];
    assert_eq!(*i.0.borrow(), arm_events.repeat(2));
}

struct Broadcast(Log);

struct Ticket(Log);

impl Clone for Ticket {
    fn clone(&self) -> Self {
        self.0.borrow_mut().push("clone");
        Self(self.0.clone())
    }
}

impl Execute<Broadcast> for Cpu {
    type Message = NoMessage;
    type Effect = Ticket;
    type Error = std::convert::Infallible;
    fn execute(&mut self, i: &Broadcast, _: NoMessage) -> Result<Ticket, Self::Error> {
        Ok(Ticket(i.0.clone()))
    }
}

impl HandleEffect<CpuField, RelayField, Ticket, bool> for Machine {
    type Effect = u16;
    fn handle_effect(&mut self, value: Ticket, _: &bool) -> Result<u16> {
        value.0.borrow_mut().push("publish");
        Ok(11)
    }
}

impl HandleEffect<CpuField, SinkField, Ticket, bool> for Machine {
    type Effect = u8;
    fn handle_effect(&mut self, value: Ticket, reject: &bool) -> Result<u8> {
        value.0.borrow_mut().push("validate");
        if *reject {
            bail!("invalid ticket");
        }
        Ok(7)
    }
}

impl Apply<(u16, u8)> for Sink {
    type Effect = ();
    type Error = std::convert::Infallible;
    fn apply(&mut self, receipts: (u16, u8)) -> Result<(), Self::Error> {
        assert_eq!(receipts, (11, 7));
        Ok(())
    }
}

#[route(compile)]
fn broadcast() -> impl RouteDeclaration<Broadcast, Machine, bool> {
    step_graph::<Broadcast>()
        .begin(prepare_message_at::<CpuField, NoMessage>())
        .then(execute_instruction_at::<CpuField>())
        .then(fork_join(
            duplicate()
                .then_via(
                    edge().annotate::<Transfer>(),
                    handle_effect_at::<RelayField>().after::<Valid>(),
                )
                .then(
                    handle_effect_at::<SinkField>()
                        .stage::<Valid>()
                        .annotate::<Validation>(),
                ),
        ))
        .then(apply_effect_at::<SinkField>())
}

struct Transfer;

struct Validation;

impl Annotation for Transfer {
    type Value = ();
    const VALUE: &'static () = &();
}

impl Annotation for Validation {
    type Value = ();
    const VALUE: &'static () = &();
}

#[derive(Default)]
struct Gate {
    open: std::cell::Cell<bool>,
    waker: RefCell<Option<Waker>>,
}

impl Gate {
    async fn wait(&self) {
        poll_fn(|cx| {
            if self.open.get() {
                Poll::Ready(())
            } else {
                self.waker.replace(Some(cx.waker().clone()));
                Poll::Pending
            }
        })
        .await;
    }
    fn release(&self) {
        self.open.set(true);
        self.waker.take().expect("wait already started").wake();
    }
}

#[derive(Default)]
struct Delayed {
    stage: Gate,
    edge: Gate,
    calls: RefCell<Vec<&'static str>>,
}

impl RoutePolicy for Delayed {}

impl Admit<Validation> for Delayed {
    type Wait<'a> = std::pin::Pin<Box<dyn Future<Output = ()> + 'a>>;
    fn admit(&self) -> Self::Wait<'_> {
        self.calls.borrow_mut().push("admit");
        Box::pin(self.stage.wait())
    }
}

impl Deliver<Transfer> for Delayed {
    type Wait<'a> = std::pin::Pin<Box<dyn Future<Output = ()> + 'a>>;
    fn deliver(&self) -> Self::Wait<'_> {
        self.calls.borrow_mut().push("deliver");
        Box::pin(self.edge.wait())
    }
}

#[test]
fn independent_policy_waits_hold_the_payload_until_both_conditions_succeed() {
    for release_edge_first in [false, true] {
        let instruction = Broadcast(Log::default());
        let policy = Delayed::default();
        let mut machine = machine();
        let bound = broadcast().bind_async(&instruction, &false, &policy);
        let mut invocation = std::pin::pin!(bound(&mut machine));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(invocation.as_mut().poll(&mut cx).is_pending());
        assert_eq!(*instruction.0.borrow(), ["clone"]);
        let (first, second) = if release_edge_first {
            (&policy.edge, &policy.stage)
        } else {
            (&policy.stage, &policy.edge)
        };
        first.release();
        assert!(invocation.as_mut().poll(&mut cx).is_pending());
        if release_edge_first {
            assert_eq!(*instruction.0.borrow(), ["clone"]);
        } else {
            assert_eq!(*instruction.0.borrow(), ["clone", "validate"]);
        }
        second.release();
        assert!(matches!(
            invocation.as_mut().poll(&mut cx),
            Poll::Ready(Ok(()))
        ));
        assert_eq!(*instruction.0.borrow(), ["clone", "validate", "publish"]);
        assert_eq!(*policy.calls.borrow(), ["deliver", "admit"]);
    }
}

#[test]
fn explicit_duplication_and_failed_success_prerequisite() {
    let mut machine = machine();
    for reject in [false, true] {
        let instruction = Broadcast(Log::default());
        let bound = broadcast().bind_async(&instruction, &reject, &());
        let mut invocation = std::pin::pin!(bound(&mut machine));
        let Poll::Ready(result) = invocation
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        else {
            panic!("immediate route suspended")
        };
        if reject {
            assert_eq!(result.unwrap_err().to_string(), "invalid ticket");
            assert_eq!(*instruction.0.borrow(), ["clone", "validate"]);
        } else {
            result.unwrap();
            assert_eq!(*instruction.0.borrow(), ["clone", "validate", "publish"]);
        }
    }
}

#[test]
fn direct_binding_delays_machine_access_and_preserves_prerequisites() {
    for reject in [false, true] {
        let instruction = Broadcast(Log::default());
        let bound = broadcast().bind_sync(&instruction, &reject, &());
        assert!(instruction.0.borrow().is_empty());
        let result = bound(&mut machine());
        if reject {
            assert_eq!(result.unwrap_err().to_string(), "invalid ticket");
            assert_eq!(*instruction.0.borrow(), ["clone", "validate"]);
        } else {
            result.unwrap();
            assert_eq!(*instruction.0.borrow(), ["clone", "validate", "publish"]);
        }
    }
}

#[path = "support/policy_route.rs"]
mod policy_route;

#[test]
fn synchronous_policy_runs_each_occurrence_in_both_binding_modes() {
    use policy_route::{Bus, publish};
    use std::future::{Ready, ready};
    #[derive(Default)]
    struct Trace(RefCell<Vec<&'static str>>);
    impl RoutePolicy for Trace {}
    impl Admit<Bus> for Trace {
        type Wait<'a> = Ready<()>;
        fn admit(&self) -> Ready<()> {
            self.0.borrow_mut().push("admit");
            ready(())
        }
    }
    impl Deliver<Bus> for Trace {
        type Wait<'a> = Ready<()>;
        fn deliver(&self) -> Ready<()> {
            self.0.borrow_mut().push("deliver");
            ready(())
        }
    }
    let trace = Trace::default();
    let instruction = support::Issue;
    let run = publish().bind_sync(&instruction, "", &trace);
    assert!(trace.0.borrow().is_empty());
    run(&mut machine()).unwrap();
    assert_eq!(trace.0.take(), ["admit", "admit", "deliver"]);
    let mut machine = machine();
    let run = publish().bind_async(&instruction, "", &trace);
    assert!(matches!(
        std::pin::pin!(run(&mut machine)).poll(&mut Context::from_waker(Waker::noop())),
        Poll::Ready(Ok(()))
    ));
    assert_eq!(trace.0.take(), ["admit", "admit", "deliver"]);
}
