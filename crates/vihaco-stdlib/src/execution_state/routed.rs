// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Run a loaded program with a backend that can schedule staged routes.
//!
//! [RoutedProgram::execute] hands the program to its [RoutedBackend].
//! The backend calls [RoutedSession::issue] for each instruction.
//! The session checks the fetch and uses [RoutedDispatch] to call the authored
//! Step. If the Step requests a staged route, the session asks its [DriveRoute]
//! to complete that invocation before another instruction can be issued.

use std::pin::Pin;

use eyre::{Result, ensure};
use vihaco_abi::{Type, Value, word::Word};
use vihaco_module::module::{LocalModule, NoInfo};
use vihaco_runtime::{Composite, HasProgram, RoutedDispatch, StepIssue, route::RouteInvocation};

use super::{ExecutionState, RunState, runner::checked_fetch};
use crate::{Image, Loadable};

/// The backend's policy for scheduling stages within one instruction.
///
/// The session calls [Self::drive] when the authored Step requests a staged
/// route. Use the [RouteInvocation] to discover eligible stages and deliverable
/// payloads. The driver owns the queue, task wakers and timing policy.
pub trait DriveRoute {
    /// Drive the invocation to completion or return an error.
    fn drive(
        &mut self,
        invocation: Pin<&mut impl RouteInvocation<Output = ()>>,
    ) -> impl Future<Output = Result<()>>;
}

/// The policy that decides when to enter a loaded program and issue instructions.
///
/// [Self::execute] receives a borrowed [RoutedSession] for the checked
/// instruction stream. The backend can supply its own [DriveRoute] or use a
/// separate driver for the work within each instruction.
pub trait RoutedBackend<M: Composite, I, V = Value, Ty = Type, Info = NoInfo> {
    /// Execute using the backend's own issue and scheduling policy.
    fn execute(
        &mut self,
        session: RoutedSession<'_, M, I, V, Ty, Info>,
        arguments: &[Word],
    ) -> impl Future<Output = Result<()>>;
}

/// Owns a loaded machine and the backend used to execute its program.
///
/// [Self::execute] lends the backend a [RoutedSession] over the machine and
/// its image. The backend decides when to issue each instruction. The
/// machine's authored Steps decide which routes those instructions request,
/// so the same machine definition can be used with different backends.
pub struct RoutedProgram<M: Composite, I, B, V = Value, Ty = Type, Info = NoInfo> {
    loaded: Loadable<Image<I, V, Ty, Info>, M>,
    backend: B,
    faulted: bool,
}

impl<M: Composite, I, B, V, Ty, Info> RoutedProgram<M, I, B, V, Ty, Info> {
    /// Pair a loaded machine and image with the backend that will execute them.
    pub fn new(loaded: Loadable<Image<I, V, Ty, Info>, M>, backend: B) -> Self {
        Self {
            loaded,
            backend,
            faulted: false,
        }
    }

    /// Inspect the machine after the backend returns.
    pub fn machine(&self) -> &M {
        self.loaded.machine()
    }

    /// Inspect the backend's timing or other policy state.
    pub fn backend(&self) -> &B {
        &self.backend
    }
}

impl<M, I, B, V, Ty, Info, S> RoutedProgram<M, I, B, V, Ty, Info>
where
    M: Composite + HasProgram<Program = ExecutionState<S>>,
{
    /// Abandon the run, retaining device effects and the loaded image.
    pub fn reset(&mut self) {
        self.loaded.reset();
        self.faulted = false;
    }

    /// Install an image after the current invocation has halted or been reset.
    ///
    /// # Errors
    ///
    /// Propagates rejection of image replacement while an invocation is active.
    pub fn replace_image(&mut self, image: Image<I, V, Ty, Info>) -> Result<()> {
        self.loaded.replace_image(image)?;
        self.faulted = false;
        Ok(())
    }
}

impl<M: Composite, I, B: RoutedBackend<M, I, V, Ty, Info>, V, Ty, Info>
    RoutedProgram<M, I, B, V, Ty, Info>
{
    /// Hand the loaded program to its configured backend.
    ///
    /// # Errors
    ///
    /// Propagates the backend's execution result.
    pub async fn execute(&mut self, arguments: &[Word]) -> Result<()> {
        self.backend
            .execute(
                RoutedSession {
                    loaded: &mut self.loaded,
                    faulted: &mut self.faulted,
                },
                arguments,
            )
            .await
    }
}

/// Gives a backend checked access to one loaded instruction stream.
///
/// The session borrows the machine and image from [RoutedProgram]. Call
/// [Self::start] to enter the program, then use [Self::is_runnable] and
/// [Self::issue] to advance it one instruction at a time. The session owns
/// the fetch and program-counter bookkeeping for each turn. The backend
/// chooses when to issue it and supplies the driver for any staged work.
pub struct RoutedSession<'a, M: Composite, I, V = Value, Ty = Type, Info = NoInfo> {
    loaded: &'a mut Loadable<Image<I, V, Ty, Info>, M>,
    faulted: &'a mut bool,
}

impl<M, I, V, Ty, Info, S> RoutedSession<'_, M, I, V, Ty, Info>
where
    M: Composite + HasProgram<Program = ExecutionState<S>>,
{
    /// Start the program at its checked entry point.
    ///
    /// # Errors
    ///
    /// Rejects an active or faulted run and propagates entry validation errors.
    pub fn start(&mut self, arguments: &[Word]) -> Result<()> {
        ensure!(!*self.faulted, "route execution faulted; reset required");
        self.loaded.start(arguments)
    }

    /// Whether the program can fetch another instruction.
    pub fn is_runnable(&self) -> bool {
        !*self.faulted
            && matches!(
                self.loaded.machine().program().run_state(),
                RunState::Runnable
            )
    }

    /// The current program counter between instruction turns.
    pub fn pc(&self) -> u32 {
        self.loaded.machine().program().pc()
    }
}

impl<M, I, V, Ty, Info, S> RoutedSession<'_, M, I, V, Ty, Info>
where
    M: Composite
        + HasProgram<Program = ExecutionState<S>>
        + RoutedDispatch<LocalModule<I, V, Ty, Info>, Instruction = I>,
{
    /// Fetch, dispatch and finish one instruction.
    ///
    /// The session installs the sequential continuation before calling the
    /// authored Step once through [RoutedDispatch]. An inline Step completes
    /// the turn directly. A Step that requests a route completes the turn
    /// after [DriveRoute::drive] returns and the invocation reports success.
    ///
    /// The machine and image stay borrowed while the driver is pending.
    /// Dropping a pending turn cancels the invocation, restores the fetched
    /// PC and faults the run until [RoutedProgram::reset]. Read [Self::pc]
    /// before issuing if the driver needs the originating PC.
    ///
    /// # Errors
    ///
    /// Rejects reentrancy and invalid fetches. Propagates instruction faults
    /// and rejects a driver returning before route completion.
    pub async fn issue(&mut self, driver: &mut impl DriveRoute) -> Result<()> {
        ensure!(!*self.faulted, "route execution faulted; reset required");
        let (image, machine) = self.loaded.parts_mut();
        let module = &image.module;
        ensure!(
            !machine.program().executing,
            "program execution is already in progress"
        );
        let (origin, continuation, instruction) = checked_fetch(module, machine.program())?;

        let mut turn = CheckedTurn {
            machine,
            origin,
            faulted: self.faulted,
            retired: false,
        };
        let program = turn.machine.program_mut();
        program.executing = true;
        program.pc = continuation;
        if let StepIssue::Staged(mut invocation) =
            turn.machine.dispatch_routed(instruction, module)?
        {
            driver.drive(Pin::new(&mut invocation)).await?;
            ensure!(
                invocation.is_complete(),
                "driver returned before route completion"
            );
        }
        turn.retired = true;
        Ok(())
    }
}

struct CheckedTurn<'a, M: HasProgram<Program = ExecutionState<S>>, S> {
    machine: &'a mut M,
    origin: u32,
    faulted: &'a mut bool,
    retired: bool,
}

impl<M, S> Drop for CheckedTurn<'_, M, S>
where
    M: HasProgram<Program = ExecutionState<S>>,
{
    fn drop(&mut self) {
        let program = self.machine.program_mut();
        program.executing = false;
        if !self.retired || !matches!(program.run_state, RunState::Runnable) {
            program.pc = self.origin;
        }
        *self.faulted = !self.retired;
    }
}
