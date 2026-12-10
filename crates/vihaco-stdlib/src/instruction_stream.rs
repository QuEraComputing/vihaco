// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use crate::{ExecutionState, GetRouteFor, fetch_instruction};
use eyre::Result;
use std::{future::poll_fn, pin::pin};
use vihaco_abi::{Type, Value};
use vihaco_module::module::{LocalModule, NoInfo};
use vihaco_runtime::{HasInstructionSet, HasProgram};

/// Select an instruction's admission requirement while its fetch is borrowed.
/// An empty implementation admits every instruction immediately. A machine
/// needing a device resource can inspect the leaf and return a future borrowing
/// the context. The wait releases its borrow of the machine and instruction
/// before the stream parks, and consumes no input on cancellation.
pub trait InstructionAdmission<C: ?Sized>: HasInstructionSet {
    fn admission<'c>(
        &self,
        _instruction: &Self::Runtime,
        _context: &'c C,
    ) -> impl Future<Output = Result<()>> + use<'c, Self, C> {
        std::future::ready(Ok(()))
    }
}

/// The originating PC and machine status after one successful instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Retirement {
    pub pc: u32,
    pub halted: bool,
}

/// Observation points for a backend tracing a stream step.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IssueEvent {
    /// Admission completed and the invocation is about to receive its first poll.
    Issued(u32),
    /// The first poll returned pending. Later polls resume the same invocation.
    Deferred(u32),
}

/// Drive a started machine against the program that supplied its active frame.
/// The caller owns scheduling and chooses when to issue the next instruction.
pub struct InstructionStream<'m, 'p, M: HasInstructionSet, V = Value, Ty = Type, Info = NoInfo> {
    machine: &'m mut M,
    program: &'p LocalModule<M::Runtime, V, Ty, Info>,
}

struct Prepared<Admission, Run> {
    pc: u32,
    admission: Admission,
    run: Run,
}

impl<'m, 'p, M: HasInstructionSet, V, Ty, Info> InstructionStream<'m, 'p, M, V, Ty, Info> {
    pub fn new(machine: &'m mut M, program: &'p LocalModule<M::Runtime, V, Ty, Info>) -> Self {
        Self { machine, program }
    }

    /// Issue one checked invocation and wait for retirement. An error
    /// propagates to the caller at the originating PC. Dropping a pending
    /// invocation cancels the step; already accepted device work may continue.
    pub fn step<'s, C: ?Sized, S>(
        &'s mut self,
        context: &'s C,
    ) -> impl Future<Output = Result<Retirement>>
    where
        M: GetRouteFor<C, V, Ty, Info>
            + InstructionAdmission<C>
            + HasProgram<Program = ExecutionState<S>>,
    {
        self.step_with(context, |_| {})
    }

    /// Drive the same step with synchronous notifications at issue and first
    /// suspension. Admission waits precede both notifications. The caller can
    /// record retirement from the return value and schedule its next turn.
    pub async fn step_with<C: ?Sized, S>(
        &mut self,
        context: &C,
        mut observe: impl FnMut(IssueEvent),
    ) -> Result<Retirement>
    where
        M: GetRouteFor<C, V, Ty, Info>
            + InstructionAdmission<C>
            + HasProgram<Program = ExecutionState<S>>,
    {
        let Prepared { pc, admission, run } = self.prepare::<C, S>(context)?;
        admission.await?;
        observe(IssueEvent::Issued(pc));
        {
            // The step owns the pinned invocation across polls. Keeping the
            // first poll here also lets an immediately ready route retire in
            // the very turn that admitted it.
            let mut invocation = pin!(run(self.machine, context));
            let mut first_poll = true;
            poll_fn(|cx| {
                let result = invocation.as_mut().poll(cx);
                if std::mem::take(&mut first_poll) && result.is_pending() {
                    observe(IssueEvent::Deferred(pc));
                }
                result
            })
            .await?;
        }
        Ok(Retirement {
            pc,
            halted: self.machine.program().is_halted(),
        })
    }

    // Classify and bind while the fetch is a stack temporary. Admission can
    // retain a backend resource while the bound callable waits to be issued.
    #[expect(
        clippy::type_complexity,
        reason = "admission borrows the context and the callable borrows the module; keep each concrete type and lifetime"
    )]
    fn prepare<'c, C: ?Sized, S>(
        &self,
        context: &'c C,
    ) -> Result<
        Prepared<
            impl Future<Output = Result<()>> + use<'c, M, C, V, Ty, Info, S>,
            impl AsyncFnOnce(&mut M, &C) -> Result<()> + use<'p, M, C, V, Ty, Info, S>,
        >,
    >
    where
        M: GetRouteFor<C, V, Ty, Info>
            + InstructionAdmission<C>
            + HasProgram<Program = ExecutionState<S>>,
    {
        let fetched = fetch_instruction(self.program, self.machine, None)?;
        let admission = self.machine.admission(fetched.instruction(), context);
        Ok(Prepared {
            pc: fetched.pc(),
            admission,
            run: M::get_route_for(fetched),
        })
    }
}
