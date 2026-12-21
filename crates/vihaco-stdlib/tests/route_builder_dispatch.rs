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
use vihaco_stdlib::{ExecutionState, fetch_instruction};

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

#[route(compile)]
fn left() -> impl RouteDeclaration<counters::Add, Pair, ()> {
    step_graph::<counters::Add>()
        .begin(prepare_message_at::<Left, NoMessage>())
        .then(execute_instruction_at::<Left>())
}

#[route(compile)]
fn right() -> impl RouteDeclaration<counters::Add, Pair, ()> {
    step_graph::<counters::Add>()
        .begin(prepare_message_at::<Right, NoMessage>())
        .then(execute_instruction_at::<Right>())
}

fn pair_routes() -> impl for<'p> AsyncRoutes<'p, Pair, (), (), u32, bool, String> {
    Pair::routes()
        .add_context::<()>()
        .at(pair_routes::left::counters::Add, left)
        .at(pair_routes::right::counters::Add, right)
        .finish()
}

#[test]
fn identical_leaves_bind_to_their_own_field_in_a_custom_module() {
    let module = LocalModule {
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
    };
    let mut machine = Pair {
        left: Counter(0),
        right: Counter(0),
        execution: ExecutionState::new(),
    };
    machine.execution.start(&module, &[]).unwrap();
    for _ in 0..2 {
        let fetched = fetch_instruction(&module, &machine, None).unwrap();
        let invoke = pair_routes().lookup_async(fetched, ());
        assert!(matches!(
            pin!(invoke(&mut machine, &()))
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop())),
            Poll::Ready(Ok(()))
        ));
    }
    assert_eq!((machine.left.0, machine.right.0), (3, 7));
    assert_eq!(machine.execution.pc(), 2);

    let routes = Pair::routes()
        .add_context::<()>()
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
    let run = routes.lookup_async(fetched, ());
    {
        let mut invocation = pin!(run(&mut machine, &()));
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
