// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use std::convert::Infallible;
use vihaco_runtime::eyre::Result;
use vihaco_runtime::{
    Execute, HasInstructionSet, HasProgram, NoMessage, component, composite, dialect, field,
};
use vihaco_stdlib::ExecutionState;

#[dialect]
#[vihaco(crate = ::vihaco_runtime)]
pub mod ops {
    #[instruction]
    pub struct Play(pub u32);
}
pub mod dispatch_fixture;

#[component]
#[vihaco(crate = ::vihaco_runtime)]
#[instructions {ops}]
#[derive(Default)]
pub struct Port(pub u32);

impl Execute<ops::Play> for Port {
    type Message = NoMessage;
    type Effect = ();
    type Error = Infallible;
    fn execute(&mut self, leaf: &ops::Play, _: NoMessage) -> Result<(), Infallible> {
        self.0 += leaf.0;
        Ok(())
    }
}

#[composite]
#[vihaco(crate = ::vihaco_runtime)]
#[derive(Default)]
pub struct Machine {
    #[device(0)]
    pub left: Port,
    #[device(1)]
    pub right: Port,
    pub state: ExecutionState,
}

// Keep program state outside the instruction inventory so the example has
// exactly two leaves. Both still go through the stdlib's checked PC runner.
impl HasProgram for Machine {
    type Program = ExecutionState;
    fn program(&self) -> &ExecutionState {
        &self.state
    }
    fn program_mut(&mut self) -> &mut ExecutionState {
        &mut self.state
    }
}

pub type Instruction = <Machine as HasInstructionSet>::Runtime;
pub type LeftPort = field!(Machine::left);
pub type RightPort = field!(Machine::right);

pub struct Backend {
    pub gain: u32,
}
