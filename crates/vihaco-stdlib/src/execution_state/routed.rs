// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Single-turn bridge between checked fetch and the runtime's route owner.

use std::task::Context;

use eyre::{Result, ensure};
use vihaco_abi::{Type, Value, word::Word};
use vihaco_module::module::LocalModule;
use vihaco_runtime::{
    Composite, HasProgram,
    route::{ResumablePath, Route, RouteOwner, RoutePoll, RouteTicket},
};

use super::{
    ExecutionState, instruction_out_of_bounds,
    runner::{execute_instruction_with_context, with_execution_guard},
};
use crate::{Image, Loadable};

type Program<I> = LocalModule<I, Value, Type>;
type ProgramRoutes<M, I> = RouteOwner<M, I, Program<I>>;

struct Parked {
    origin: u32,
    continuation: u32,
}

/// Gives a checked dispatch access to the borrowed instruction and its image.
pub struct RouteIssue<'a, 'task, M, I> {
    routes: &'a mut ProgramRoutes<M, I>,
    instruction: &'a I,
    module: &'a Program<I>,
    task: &'a mut Context<'task>,
}

impl<M: 'static, I: 'static> RouteIssue<'_, '_, M, I> {
    /// The checked instruction at the originating program counter.
    pub fn instruction(&self) -> &I {
        self.instruction
    }

    /// The active program image's module.
    pub fn module(&self) -> &Program<I> {
        self.module
    }

    /// Begins the route for the projected instruction leaf.
    ///
    /// # Errors
    ///
    /// Propagates failures from issuing the selected route.
    pub fn start<L: 'static, P: ResumablePath<M, L, Program<I>, Output = ()>>(
        self,
        machine: &mut M,
        route: &Route<L, P, M, Program<I>>,
        select: for<'a> fn(&'a I) -> Option<&'a L>,
    ) -> Result<()> {
        self.routes.start(
            route,
            machine,
            self.instruction,
            self.module,
            select,
            self.task,
        )?;
        Ok(())
    }
}

/// Owns a loaded program and the runtime owner for its resumable instruction.
///
/// Use [`Self::issue`] for a checked fetch and [`Self::resume`] for a parked
/// instruction. The host supplies a task waker and can retain the returned
/// ticket with its readiness notification. The program counter shows the
/// originating instruction while parked or faulted.
pub struct RoutedProgram<M: Composite, I> {
    loaded: Loadable<Image<I>, M>,
    routes: ProgramRoutes<M, I>,
    parked: Option<Parked>,
    faulted: bool,
}

impl<M, I> RoutedProgram<M, I>
where
    M: Composite + HasProgram<Program = ExecutionState> + 'static,
    I: 'static,
{
    /// Pairs an image and a machine with a fresh route owner.
    pub fn new(image: Image<I>, machine: M) -> Self {
        Self {
            loaded: Loadable::new(image, machine),
            routes: RouteOwner::new(),
            parked: None,
            faulted: false,
        }
    }

    /// Borrows the machine for inspection.
    pub fn machine(&self) -> &M {
        self.loaded.machine()
    }

    /// Enters the program's main function.
    ///
    /// # Errors
    ///
    /// Returns entry validation errors or rejects an active or faulted invocation.
    pub fn start(&mut self, arguments: &[Word]) -> Result<()> {
        ensure!(!self.faulted, "program route faulted; reset required");
        ensure!(self.parked.is_none(), "a function is already active");
        self.loaded.start(arguments)?;
        self.routes.reset();
        Ok(())
    }

    /// Abandons the invocation and cancels its pending route before resetting.
    pub fn reset(&mut self) {
        self.routes.reset();
        self.parked = None;
        self.faulted = false;
        self.loaded.reset();
    }

    /// Abandons the invocation and installs a new image.
    ///
    /// # Errors
    ///
    /// Propagates image installation errors from [`Loadable::replace_image`].
    pub fn replace_image(&mut self, image: Image<I>) -> Result<()> {
        self.reset();
        self.loaded.replace_image(image)
    }

    /// Fetches and dispatches one instruction, or returns the existing ticket
    /// if the preceding instruction is still parked.
    ///
    /// # Errors
    ///
    /// Returns checked fetch or dispatch errors. A failed invocation must be
    /// reset before issuing again.
    pub fn issue(
        &mut self,
        task: &mut Context<'_>,
        dispatch: impl FnOnce(&mut M, RouteIssue<'_, '_, M, I>) -> Result<()>,
    ) -> Result<RoutePoll> {
        ensure!(!self.faulted, "program route faulted; reset required");
        if let Some(ticket) = self.routes.pending_ticket() {
            return Ok(RoutePoll::Pending(ticket));
        }

        let (image, machine) = self.loaded.parts_mut();
        ensure!(!machine.program().is_halted(), "program is not running");
        let origin = machine.program().pc();
        let routes = &mut self.routes;
        let result = with_execution_guard(machine, |machine| {
            execute_instruction_with_context(
                &image.module,
                machine,
                None,
                |machine, instruction, module| {
                    dispatch(
                        machine,
                        RouteIssue {
                            routes,
                            instruction,
                            module,
                            task,
                        },
                    )
                },
            )
        });
        if let Err(error) = result {
            self.routes.reset();
            self.faulted = true;
            return Err(error);
        }
        if let Some(ticket) = self.routes.pending_ticket() {
            let continuation = machine.program().pc();
            machine.program_mut().pc = origin;
            self.parked = Some(Parked {
                origin,
                continuation,
            });
            return Ok(RoutePoll::Pending(ticket));
        }
        Ok(RoutePoll::Complete(()))
    }

    /// Polls a parked route with the current image and a fresh machine borrow.
    ///
    /// # Errors
    ///
    /// Returns a route fault after cancelling pending siblings.
    pub fn resume(&mut self, ticket: RouteTicket, task: &mut Context<'_>) -> Result<RoutePoll> {
        if self.routes.pending_ticket() != Some(ticket) {
            return Ok(RoutePoll::Stale);
        }
        let parked = self
            .parked
            .as_ref()
            .expect("pending route has a checked origin");
        let (image, machine) = self.loaded.parts_mut();
        machine.program_mut().pc = parked.continuation;
        let result = with_execution_guard(machine, |machine| {
            let instruction = image
                .module
                .code
                .get(parked.origin as usize)
                .ok_or_else(|| instruction_out_of_bounds(parked.origin, image.module.code.len()))?;
            self.routes
                .resume(ticket, machine, instruction, &image.module, task)
        });
        if !matches!(result, Ok(RoutePoll::Complete(()))) || machine.program().is_halted() {
            machine.program_mut().pc = parked.origin;
        }
        if !matches!(result, Ok(RoutePoll::Pending(_))) {
            self.parked = None;
        }
        if result.is_err() {
            self.routes.reset();
            self.faulted = true;
        }
        result
    }
}
