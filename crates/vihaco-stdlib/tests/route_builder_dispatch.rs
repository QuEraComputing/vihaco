// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use std::{
    future::Future,
    pin::pin,
    task::{Context, Poll, Waker},
};
use vihaco_module::module::{FunctionInfo, LocalModule, Signature};
use vihaco_runtime::{
    Execute, HasInstructionSet, NoMessage, component, composite, dialect, field, route::*,
};
use vihaco_stdlib::route_builder::{AsyncRoutes, BuildRoutes};
use vihaco_stdlib::{
    ExecutionState, InstructionAdmission, InstructionStream, Retirement,
    clock::GlobalTick,
    fetch_instruction,
    simulation::{SimClock, Simulator},
};

#[dialect]
mod counters {
    #[instruction]
    pub struct Add(pub u64);
}

#[component]
#[instructions { counters }]
struct Counter(u64);

impl Execute<counters::Add> for Counter {
    type Message = NoMessage;
    type Effect = ();
    type Error = std::convert::Infallible;
    fn execute(&mut self, instruction: &counters::Add, _: NoMessage) -> Result<(), Self::Error> {
        self.0 += instruction.0;
        Ok(())
    }
}

#[composite]
struct Pair {
    #[device(0)]
    left: Counter,
    #[device(1)]
    right: Counter,
    execution: ExecutionState,
}

impl vihaco_runtime::HasProgram for Pair {
    type Program = ExecutionState;
    fn program(&self) -> &ExecutionState {
        &self.execution
    }
    fn program_mut(&mut self) -> &mut ExecutionState {
        &mut self.execution
    }
}

type Left = field!(Pair::left);
type Right = field!(Pair::right);

impl InstructionAdmission<SimClock> for Pair {
    fn admission<'c>(
        &self,
        instruction: &Self::Runtime,
        clock: &'c SimClock,
    ) -> impl Future<Output = eyre::Result<()>> + use<'c> {
        let delayed = matches!(
            instruction,
            vihaco_runtime::instruction_pat!(Pair::right::counters::Add(_))
        );
        async move {
            if delayed {
                clock.sleep_until(GlobalTick(3)).await;
            }
            Ok(())
        }
    }
}

impl vihaco_runtime::AsyncHandleEffect<Right, Right, (), SimClock> for Pair {
    type Effect = ();
    async fn handle_effect(&mut self, _: (), clock: &SimClock) -> eyre::Result<()> {
        clock.sleep_until(GlobalTick(7)).await;
        Ok(())
    }
}

#[route(compile)]
fn left() -> impl RouteDeclaration<counters::Add, Pair, SimClock> {
    step_graph::<counters::Add>()
        .begin(prepare_message_at::<Left, NoMessage>())
        .then(execute_instruction_at::<Left>())
}

#[route(compile)]
fn right() -> impl RouteDeclaration<counters::Add, Pair, SimClock> {
    step_graph::<counters::Add>()
        .begin(prepare_message_at::<Right, NoMessage>())
        .then(execute_instruction_at::<Right>())
        .then(async_handle_effect_at::<Right>())
}

fn pair_routes() -> impl for<'p> AsyncRoutes<'p, Pair, SimClock, (), u32, bool, String> {
    Pair::routes()
        .add_context::<SimClock>()
        .at(pair_routes::left::counters::Add, left)
        .at(pair_routes::right::counters::Add, right)
        .finish()
}

fn counter_module() -> LocalModule<<Pair as HasInstructionSet>::Runtime, u32, bool, String> {
    LocalModule {
        code: vec![
            Pair::instruction_at::<Right>().build(counters::Add(7)),
            Pair::instruction_at::<Left>().build(counters::Add(3)),
        ],
        main_function: Some(0),
        functions: vec![FunctionInfo {
            name: 0,
            signature: Signature {
                params: vec![],
                ret: vec![],
            },
            local_count: 0,
            start_address: 0,
            end_address: 2,
            file: 0,
        }],
        extra: String::from("counter pair"),
        ..Default::default()
    }
}

fn machine() -> Pair {
    Pair {
        left: Counter(0),
        right: Counter(0),
        execution: ExecutionState::new(),
    }
}

#[test]
fn identical_leaves_bind_to_their_own_field_in_a_custom_module() {
    let module = counter_module();
    let mut machine = machine();
    let simulator = Simulator::default();
    machine.execution.start(&module, &[]).unwrap();
    for _ in 0..2 {
        let fetched = fetch_instruction(&module, &machine, None).unwrap();
        let invoke = pair_routes().lookup_async(fetched, ());
        simulator
            .run(invoke(&mut machine, &simulator.clock()))
            .unwrap()
            .unwrap();
    }
    assert_eq!((machine.left.0, machine.right.0), (3, 7));
    assert_eq!(machine.execution.pc(), 2);

    let routes = Pair::routes()
        .add_context::<SimClock>()
        .at(pair_routes::left::counters::Add, left)
        .handle_async(
            pair_routes::right::counters::Add,
            async |machine, instruction, _| {
                let mut parked = false;
                std::future::poll_fn(|cx| {
                    if std::mem::replace(&mut parked, true) {
                        Poll::Ready(())
                    } else {
                        cx.waker().wake_by_ref();
                        Poll::Pending
                    }
                })
                .await;
                machine.right.0 += instruction.0;
                Ok(())
            },
        )
        .finish();
    machine.execution.resume_at(0);
    let fetched = fetch_instruction(&module, &machine, None).unwrap();
    let clock = simulator.clock();
    let run = routes.lookup_async(fetched, ());
    {
        let mut invocation = pin!(run(&mut machine, &clock));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(invocation.as_mut().poll(&mut cx).is_pending());
        assert!(matches!(
            invocation.as_mut().poll(&mut cx),
            Poll::Ready(Ok(()))
        ));
    }
    assert_eq!(machine.right.0, 14);
    assert_eq!(machine.execution.pc(), 1);
}

#[test]
fn cancelling_admission_releases_its_wait_and_suspended_issue_retires_once() -> eyre::Result<()> {
    let module = counter_module();
    let mut machine = machine();
    machine.execution.start(&module, &[])?;
    let simulator = Simulator::default();
    let clock = simulator.clock();
    {
        let mut stream = InstructionStream::new(&mut machine, &module);
        let mut step = pin!(stream.step_async(
            &clock,
            |fetch| pair_routes().lookup_async(fetch, ()),
            |_| {}
        ));
        assert!(
            step.as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        assert_eq!(clock.next_deadline(), Some(GlobalTick(3)));
    }
    assert_eq!(clock.next_deadline(), None);
    assert_eq!((machine.right.0, machine.execution.pc()), (0, 0));

    let mut stream = InstructionStream::new(&mut machine, &module);
    assert_eq!(
        simulator.run(stream.step_async(
            &clock,
            |fetch| pair_routes().lookup_async(fetch, ()),
            |_| {}
        ))??,
        Retirement {
            pc: 0,
            halted: false
        }
    );
    assert_eq!(clock.now(), GlobalTick(7));
    assert_eq!(
        (machine.right.0, machine.left.0, machine.execution.pc()),
        (7, 0, 1)
    );
    Ok(())
}

#[test]
fn composed_stream_admission_precedes_issue_and_the_route_wait() -> eyre::Result<()> {
    use vihaco_stdlib::{
        IssueEvent,
        route_builder::{AsyncRoutes, BuildRoutes},
    };
    let module = counter_module();
    let mut machine = machine();
    machine.execution.start(&module, &[])?;
    let simulator = Simulator::default();
    let clock = simulator.clock();
    let routes = Pair::routes()
        .add_context::<SimClock>()
        .at(pair_routes::left::counters::Add, left)
        .at(pair_routes::right::counters::Add, right)
        .finish();
    let mut events = Vec::new();
    let mut stream = InstructionStream::new(&mut machine, &module);
    let retired = simulator.run(stream.step_async(
        &clock,
        |fetch| routes.lookup_async(fetch, ()),
        |event| events.push((clock.now().0, event)),
    ))??;
    assert_eq!(
        events,
        [(3, IssueEvent::Issued(0)), (3, IssueEvent::Deferred(0))]
    );
    assert_eq!(retired.pc, 0);
    assert_eq!(clock.now(), GlobalTick(7));
    assert_eq!((machine.right.0, machine.execution.pc()), (7, 1));
    Ok(())
}
