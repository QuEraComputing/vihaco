// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use std::{cell::RefCell, ops::Deref};

use eyre::{Result, ensure};

use crate::route::{BoundRoute, Invocation, RouteDeclaration, StagedPath, bind_route};

type StartRoute<'run, M, I, C> =
    Box<dyn FnOnce(&'run mut M, &'run I, &'run C) -> Invocation<'run, ()> + 'run>;

/// Gives an authored [`crate::Step`] access to its hook inputs and a way to
/// request a staged route for the current instruction.
///
/// Dispatch creates this context for one leaf instruction `I` on machine
/// `M`. It borrows the ordinary context `C`, typically the loaded module.
/// For an inline route, pass [Self::context] to
/// [`Route::run_inline`](crate::route::Route::run_inline). For a staged route,
/// call [Self::start_bound] to request a route bound during setup and return
/// `Ok(())`. [Self::start] also accepts a declaration and binds it during
/// the instruction turn.
///
/// After the Step returns successfully, dispatch creates the
/// [Invocation] with the original borrows of the machine, instruction and
/// context. A successful Step that requested a route has handed off the
/// instruction's work. The instruction finishes when the backend completes
/// the invocation. If the Step returns an error, dispatch drops the request.
pub struct StepContext<'run, M, I, C: ?Sized> {
    context: &'run C,
    route: RefCell<Option<StartRoute<'run, M, I, C>>>,
}

impl<'run, M: 'run, I: 'run, C: ?Sized + 'run> StepContext<'run, M, I, C> {
    /// The context supplied to the route's operation hooks.
    pub fn context(&self) -> &'run C {
        self.context
    }

    /// Bind a declaration and record it as the route for this instruction.
    ///
    /// This builds and validates the topology on every call. Bind a reused
    /// route during setup and call [Self::start_bound] to skip that work
    /// during instruction execution.
    ///
    /// Dispatch starts the handoff after the Step succeeds. The backend
    /// decides when to run the first stage.
    ///
    /// # Errors
    ///
    /// Rejects invalid control dependencies or a second route request.
    pub fn start<D>(&self, declaration: D) -> Result<()>
    where
        D: RouteDeclaration<I, M, C>,
        D::Path: StagedPath<'run, M, I, C, Output = ()> + 'run,
    {
        self.start_bound(&bind_route(declaration)?)
    }

    /// Record a previously bound route for this instruction.
    ///
    /// The request shares the binding's validated graph and allocates a
    /// boxed callback. Dispatch uses the callback to create a fresh
    /// [Invocation] for this instruction.
    ///
    /// # Errors
    ///
    /// Rejects a second route request for the same instruction.
    pub fn start_bound<P>(&self, route: &BoundRoute<I, P, M, C>) -> Result<()>
    where
        P: StagedPath<'run, M, I, C, Output = ()> + 'run,
    {
        let mut pending = self.route.borrow_mut();
        ensure!(pending.is_none(), "step already requested a route");
        let route = route.clone();
        *pending = Some(Box::new(move |machine, instruction, context| {
            route.begin(machine, instruction, context)
        }));
        Ok(())
    }

    // The Step holds short borrows. Its request captures only the binding,
    // so the caller can give the invocation the original, longer borrows.
    #[doc(hidden)]
    pub fn dispatch(
        machine: &'run mut M,
        instruction: &'run I,
        context: &'run C,
        step: impl FnOnce(&mut M, &I, &Self) -> Result<()>,
    ) -> Result<StepIssue<'run>> {
        let context = Self {
            context,
            route: RefCell::new(None),
        };
        step(machine, instruction, &context)?;
        let inputs = context.context;
        Ok(match context.route.into_inner() {
            Some(start) => StepIssue::Staged(start(machine, instruction, inputs)),
            None => StepIssue::Complete,
        })
    }
}

impl<M, I, C: ?Sized> Deref for StepContext<'_, M, I, C> {
    type Target = C;

    fn deref(&self) -> &C {
        self.context
    }
}

/// Outcome of the generated bridge from a Step to a backend.
#[doc(hidden)]
pub enum StepIssue<'run> {
    /// The authored Step completed inline.
    Complete,
    /// The Step requested a route, which the backend can now drive.
    Staged(Invocation<'run, ()>),
}
