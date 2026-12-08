// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Compose the playback port with the standard execution state and dispatch routes.

use crate::immediate::complete_immediately;
use vihaco_abi::{Type, Value};
use vihaco_module::module::LocalModule;
use vihaco_runtime::{
    Execute, HasInstructionSet, ReusableMessageRecipe, Step, composite,
    eyre::{Result, eyre},
    field,
    route::RouteDeclaration,
};
use vihaco_stdlib::{ExecutionState, execution_state::control_route};

use super::port::{self, Stream};

#[composite]
#[vihaco(crate = ::vihaco_runtime)]
pub(crate) struct Machine {
    #[device(0)]
    #[program]
    execution: vihaco_stdlib::ExecutionState,
    #[device(1)]
    pub(crate) port: port::Port,
}

pub(crate) type PortField = field!(Machine::port);
type ExecutionField = field!(Machine::execution);
pub(crate) type Instruction = <Machine as HasInstructionSet>::Runtime;
pub(crate) type Syntax = <Machine as HasInstructionSet>::Syntax;
pub(crate) type Program = LocalModule<Instruction, Value, Type>;

impl Machine {
    pub(crate) fn new(stream: Stream) -> Self {
        Self {
            execution: ExecutionState::default(),
            port: port::Port::new(stream),
        }
    }
}

// The generated synchronous Dispatch is used for program-control instructions.
// Port instructions reach their compiled routes through get_route_for.
impl<I> Step<PortField, I, Program> for Machine
where
    port::Port: Execute<I>,
{
    fn step(&mut self, _: &I, _: &Program) -> Result<()> {
        Err(eyre!("port instructions require the compiled route driver"))
    }
}

impl<I> Step<ExecutionField, I, Program> for Machine
where
    ExecutionState: Execute<I, Effect = (), Error = vihaco_runtime::eyre::Report>,
    <ExecutionState as Execute<I>>::Message:
        ReusableMessageRecipe<Self, ExecutionField, I, Program>,
{
    fn step(&mut self, instruction: &I, program: &Program) -> Result<()> {
        complete_immediately(
            control_route::<Self, ExecutionField, I, Program, _>()
                .finish()
                .run_future(self, instruction, program, &()),
        )
    }
}
