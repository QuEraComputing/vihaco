// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Inspect the waveform route and execute a program that fires it twice.
//!
//! cargo run -p vihaco-stdlib --example static_graph_routes

use std::{any::type_name, convert::Infallible};

use vihaco_abi::{Type, Value};
use vihaco_module::module::{FunctionInfo, LocalModule, Signature};
use vihaco_runtime::{
    Apply, Execute, HasInstructionSet, NoMessage, ReusableMessageRecipe, Step, component,
    composite, dialect,
    eyre::{Result, ensure},
    field,
    route::{
        Annotation, FuturePath, RouteDeclaration, apply_effect_at, duplicate, edge,
        execute_instruction_at, fork_join, prepare_message_at, static_route, step_graph,
    },
};
use vihaco_stdlib::{
    ExecutionState, Image, Loadable, execution_state::control_route, program::program,
};

#[path = "support/immediate.rs"]
mod immediate;

use immediate::complete_immediately;

#[dialect]
#[vihaco(crate = ::vihaco_runtime)]
mod ops {
    #[instruction]
    pub struct Fire(pub i32);
}

type Samples = [i32; 3];

#[component]
#[vihaco(crate = ::vihaco_runtime)]
#[instructions { ops }]
#[derive(Default)]
struct Source;

impl Execute<ops::Fire> for Source {
    type Message = NoMessage;
    type Effect = Samples;
    type Error = Infallible;

    fn execute(&mut self, instruction: &ops::Fire, _: NoMessage) -> Result<Samples, Infallible> {
        Ok([instruction.0.saturating_neg(), 0, instruction.0])
    }
}

#[derive(Default)]
struct Clamp;

impl Apply<Samples> for Clamp {
    type Effect = Samples;
    type Error = Infallible;

    fn apply(&mut self, samples: Samples) -> Result<Samples, Infallible> {
        Ok(samples.map(|sample| sample.clamp(-4, 4)))
    }
}

#[derive(Default)]
struct Sink {
    received: Option<Samples>,
    reject: bool,
}

impl Apply<Samples> for Sink {
    type Effect = Samples;
    type Error = vihaco_runtime::eyre::Report;

    fn apply(&mut self, samples: Samples) -> Result<Samples> {
        ensure!(!self.reject, "sink rejected waveform");
        self.received = Some(samples);
        Ok(samples)
    }
}

#[derive(Default)]
struct DeliveryLog(Vec<(Samples, Samples)>);

impl Apply<(Samples, Samples)> for DeliveryLog {
    type Effect = ();
    type Error = Infallible;

    fn apply(&mut self, receipts: (Samples, Samples)) -> Result<(), Infallible> {
        self.0.push(receipts);
        Ok(())
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Bus {
    name: &'static str,
    lanes: u8,
}

struct DacBus;

impl Annotation for DacBus {
    type Value = Bus;
    const VALUE: &'static Bus = &Bus {
        name: "pulse",
        lanes: 4,
    };
}

struct Critical;

impl Annotation for Critical {
    type Value = bool;
    const VALUE: &'static bool = &true;
}

#[composite]
#[vihaco(crate = ::vihaco_runtime)]
#[derive(Default)]
struct Machine {
    #[device(0)]
    #[program]
    execution: vihaco_stdlib::ExecutionState,
    #[device(1)]
    source: Source,
    clamp: Clamp,
    dac: Sink,
    monitor: Sink,
    deliveries: DeliveryLog,
}

type Instruction = <Machine as HasInstructionSet>::Runtime;
type Program = LocalModule<Instruction, Value, Type>;
type ExecutionField = field!(Machine::execution);
type SourceField = field!(Machine::source);
type ClampField = field!(Machine::clamp);
type DacField = field!(Machine::dac);
type MonitorField = field!(Machine::monitor);
type DeliveryField = field!(Machine::deliveries);

#[static_route(compile)]
#[vihaco(crate = ::vihaco_runtime)]
fn waveform_route() -> impl RouteDeclaration<
    ops::Fire,
    Machine,
    Program,
    Path: FuturePath<Machine, ops::Fire, Program, Output = ()>,
> {
    step_graph::<ops::Fire>()
        .begin(prepare_message_at::<SourceField, NoMessage>())
        .then(execute_instruction_at::<SourceField>().named("fire"))
        .then(fork_join(
            duplicate()
                .then(
                    apply_effect_at::<ClampField>().then_via(
                        edge()
                            .named("dac_feed")
                            .annotate::<DacBus>()
                            .annotate::<Critical>(),
                        apply_effect_at::<DacField>(),
                    ),
                )
                .then(apply_effect_at::<MonitorField>()),
        ))
        .then(apply_effect_at::<DeliveryField>())
}

impl Step<SourceField, ops::Fire, Program> for Machine {
    // Inline the waveform route into the checked dispatch loop.
    #[inline]
    fn step(&mut self, instruction: &ops::Fire, program: &Program) -> Result<()> {
        complete_immediately(
            waveform_route()
                .finish()
                .run_future(self, instruction, program, &()),
        )
    }
}

impl<I> Step<ExecutionField, I, Program> for Machine
where
    ExecutionState: Execute<I, Effect = (), Error = eyre::Report>,
    <ExecutionState as Execute<I>>::Message:
        ReusableMessageRecipe<Machine, ExecutionField, I, Program>,
{
    fn step(&mut self, instruction: &I, program: &Program) -> Result<()> {
        complete_immediately(
            control_route::<Self, ExecutionField, I, Program, _>()
                .finish()
                .run_future(self, instruction, program, &()),
        )
    }
}

fn load() -> Loadable<Image<Instruction>, Machine> {
    let module = Program {
        code: vec![
            Instruction::V_source__ops__Fire(ops::Fire(10)),
            Instruction::V_source__ops__Fire(ops::Fire(3)),
            Instruction::V_execution__program__Return(program::Return(0)),
        ],
        functions: vec![FunctionInfo {
            name: 0,
            signature: Signature {
                params: vec![],
                ret: vec![],
            },
            local_count: 0,
            start_address: 0,
            end_address: 3,
            file: 0,
        }],
        strings: vec!["main".into()],
        main_function: Some(0),
        ..Default::default()
    };
    Loadable::new(Image::new(module), Machine::default())
}

fn main() -> Result<()> {
    let graph = waveform_route().registered_topology();
    let dac = &graph.edges[graph.named_edge("dac_feed")?.0];
    let bus = dac.metadata.get::<DacBus>().expect("DAC bus annotation");
    assert_eq!(graph.nodes[dac.from].field, Some(type_name::<ClampField>()));
    assert_eq!(graph.nodes[dac.to].field, Some(type_name::<DacField>()));
    assert_eq!(dac.metadata.get::<Critical>(), Some(&true));

    let mut loaded = load();
    loaded.execute(&[])?;
    println!("DAC bus {bus:?}");
    for (dac, monitor) in &loaded.machine().deliveries.0 {
        println!("DAC {dac:?}, monitor {monitor:?}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joined_fork_can_suspend_at_an_annotated_handoff() -> Result<()> {
        use std::{
            cell::Cell,
            future::poll_fn,
            pin::pin,
            task::{Context, Poll, Waker},
        };
        use vihaco_runtime::route::RoutePolicy;

        #[derive(Default)]
        struct PauseFirstDelivery(Cell<u8>);

        impl RoutePolicy for PauseFirstDelivery {
            async fn deliver<A: Annotation>(&self) {
                let deliveries = self.0.get();
                self.0.set(deliveries + 1);
                if deliveries == 0 {
                    let mut yielded = false;
                    poll_fn(|cx| {
                        if yielded {
                            Poll::Ready(())
                        } else {
                            yielded = true;
                            cx.waker().wake_by_ref();
                            Poll::Pending
                        }
                    })
                    .await;
                }
            }
        }

        let mut machine = Machine::default();
        let route = waveform_route().finish();
        let program = Program::default();
        let policy = PauseFirstDelivery::default();
        let mut cx = Context::from_waker(Waker::noop());
        {
            let mut invocation =
                pin!(route.run_future(&mut machine, &ops::Fire(10), &program, &policy));
            assert!(invocation.as_mut().poll(&mut cx).is_pending());
            assert_eq!(policy.0.get(), 1);
            let Poll::Ready(result) = invocation.as_mut().poll(&mut cx) else {
                panic!("the delivery should resume on the second poll");
            };
            result?;
        }
        assert_eq!(policy.0.get(), 2);
        assert_eq!(machine.deliveries.0, [([-4, 0, 4], [-10, 0, 10])]);
        Ok(())
    }

    #[test]
    fn program_delivers_joined_receipts_in_instruction_and_branch_order() -> Result<()> {
        assert_eq!(std::mem::size_of_val(&waveform_route().finish()), 0);
        let mut loaded = load();
        loaded.execute(&[])?;

        let machine = loaded.machine();
        assert_eq!(
            machine.deliveries.0,
            [([-4, 0, 4], [-10, 0, 10]), ([-3, 0, 3], [-3, 0, 3])]
        );
        assert!(machine.execution.is_halted());
        assert_eq!(machine.execution.pc(), 2);
        Ok(())
    }

    #[test]
    fn retains_dac_delivery_when_the_monitor_fails() {
        let mut loaded = load();
        loaded.machine_mut().monitor.reject = true;
        let error = loaded.execute(&[]).unwrap_err();

        let machine = loaded.machine();
        assert_eq!(error.to_string(), "sink rejected waveform");
        assert_eq!(machine.dac.received, Some([-4, 0, 4]));
        assert_eq!(machine.monitor.received, None);
        assert!(machine.deliveries.0.is_empty());
        assert_eq!(machine.execution.pc(), 0);
    }
}
