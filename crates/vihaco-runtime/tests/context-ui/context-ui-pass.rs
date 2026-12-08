// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use vihaco_runtime::{
    BuildMessage, Dispatch, Execute, Field, HasInstructionSet, NoMessage, ReusableMessageRecipe,
    Step, component, composite, dialect, field,
};

#[dialect]
mod ops {
    #[instruction]
    pub struct Run;
}

#[component]
#[instructions { ops }]
struct Device(bool);

impl Execute<ops::Run> for Device {
    type Message = NoMessage;
    type Effect = ();
    type Error = eyre::Report;

    fn execute(&mut self, _: &ops::Run, _: NoMessage) -> eyre::Result<()> {
        self.0 = true;
        Ok(())
    }
}

#[composite]
struct Machine<B> {
    #[device(0)]
    device: Device,
    backend: B,
}

type Route = field!(Machine::device);

impl<B: PartialEq> BuildMessage<Route, ops::Run, B> for Machine<B> {
    fn build_message(&mut self, instruction: &ops::Run, context: &B) -> eyre::Result<NoMessage> {
        assert!(&self.backend == context);
        <NoMessage as ReusableMessageRecipe<Self, Route, ops::Run, B>>::prepare(
            self, instruction, context,
        )
    }
}

impl<B, I> Step<Route, I, B> for Machine<B>
where
    Self: BuildMessage<Route, I, B>,
    <Self as Field<Route>>::Child: Execute<I, Effect = (), Error = eyre::Report>,
{
    fn step(&mut self, instruction: &I, context: &B) -> eyre::Result<()> {
        let message = <Self as BuildMessage<Route, I, B>>::build_message(self, instruction, context)?;
        <Self as Field<Route>>::get_mut(self).execute(instruction, message)
    }
}

struct Offset(u32);

impl Step<Route, ops::Run, Offset, u32> for Machine<u32> {
    fn step(&mut self, _: &ops::Run, context: &Offset) -> eyre::Result<u32> {
        Ok(self.backend + context.0)
    }
}

#[composite]
struct Parent {
    #[device(0)]
    child: Machine<u32>,
}

fn main() {
    let mut machine = Machine { device: Device(false), backend: 42_u32 };
    let instruction = Machine::<u32>::instruction_at::<Route>().build(ops::Run);
    machine.dispatch(&instruction, &42).unwrap();
    assert!(machine.device.0);

    type ParentInstruction = <Parent as HasInstructionSet>::Runtime;
    let mut parent = Parent { child: machine };
    let run = ParentInstruction::V_child__device__ops__Run(ops::Run);
    assert_eq!(parent.dispatch(&run, &Offset(7)).unwrap(), 49);
}
