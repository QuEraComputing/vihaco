// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use crate::{ExecutionState, GetRouteFor, fetch_instruction};
use eyre::Result;
use vihaco_abi::{Type, Value};
use vihaco_module::module::{LocalModule, NoInfo};
use vihaco_runtime::{HasInstructionSet, HasProgram};

/// The originating PC and machine status after one successful instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Retirement {
    pub pc: u32,
    pub halted: bool,
}

/// Drive a started machine against the program that supplied its active frame.
/// The caller owns scheduling and chooses when to issue the next instruction.
pub struct InstructionStream<'m, 'p, M: HasInstructionSet, V = Value, Ty = Type, Info = NoInfo> {
    machine: &'m mut M,
    program: &'p LocalModule<M::Runtime, V, Ty, Info>,
}

impl<'m, 'p, M: HasInstructionSet, V, Ty, Info> InstructionStream<'m, 'p, M, V, Ty, Info> {
    pub fn new(machine: &'m mut M, program: &'p LocalModule<M::Runtime, V, Ty, Info>) -> Self {
        Self { machine, program }
    }

    /// Issue one checked invocation and wait for retirement. An error
    /// propagates to the caller at the originating PC. Dropping a pending
    /// invocation cancels the step; already accepted device work may continue.
    pub async fn step<C: ?Sized, S>(&mut self, context: &C) -> Result<Retirement>
    where
        M: GetRouteFor<C, V, Ty, Info> + HasProgram<Program = ExecutionState<S>>,
    {
        let (pc, run) = self.prepare::<C, S>()?;
        run(self.machine, context).await?;
        Ok(Retirement {
            pc,
            halted: self.machine.program().is_halted(),
        })
    }

    // Bind while the fetch is a stack temporary. Only the callable and the
    // originating PC need to survive until the backend polls the invocation.
    fn prepare<C: ?Sized, S>(
        &self,
    ) -> Result<(
        u32,
        impl AsyncFnOnce(&mut M, &C) -> Result<()> + use<'p, M, C, V, Ty, Info, S>,
    )>
    where
        M: GetRouteFor<C, V, Ty, Info> + HasProgram<Program = ExecutionState<S>>,
    {
        let fetched = fetch_instruction(self.program, self.machine, None)?;
        Ok((fetched.pc(), M::get_route_for(fetched)))
    }
}
