// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Compose the playback port with the standard execution state and dispatch routes.

use crate::synchronous::complete;
use std::{future::poll_fn, task::Poll};
use vihaco_abi::{Type, Value};
use vihaco_module::module::LocalModule;
use vihaco_runtime::{
    Execute, HasInstructionSet, ReusableMessageRecipe, composite, eyre::Result, field,
    route::CompiledRouteDeclaration,
};
use vihaco_stdlib::{ExecutionState, execution_state::control_route};

use super::{
    backend::Backend,
    port::{self, Stream},
};
use vihaco_runtime::instruction_pat;
use vihaco_stdlib::InstructionAdmission;

impl InstructionAdmission<Backend> for Machine {
    fn admission<'c>(
        &self,
        instruction: &Instruction,
        backend: &'c Backend,
    ) -> impl Future<Output = Result<()>> + use<'c> {
        let needs_reply = self.port.stream == Stream::Requester
            && matches!(
                instruction,
                instruction_pat!(port::playback::Recv(_) in Instruction)
            );
        poll_fn(move |cx| {
            if needs_reply {
                backend.poll_reply_ready(cx.waker()).map(Ok)
            } else {
                Poll::Ready(Ok(()))
            }
        })
    }
}

#[composite]
#[vihaco(crate = ::vihaco_runtime)]
pub(crate) struct Machine {
    #[device(0)]
    #[program]
    pub(crate) execution: vihaco_stdlib::ExecutionState,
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

pub(crate) fn execute_control<I>(
    machine: &mut Machine,
    instruction: &I,
    program: &Program,
) -> Result<()>
where
    ExecutionState: Execute<I, Effect = (), Error = vihaco_runtime::eyre::Report>,
    <ExecutionState as Execute<I>>::Message:
        ReusableMessageRecipe<Machine, ExecutionField, I, Program>,
{
    complete(control_route::<Machine, ExecutionField, I, Program, _>()
        .bind(instruction, program, &())(machine))
}
