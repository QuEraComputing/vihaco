// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use crate::{Composite, StepIssue};

/// Send an aggregate instruction to its authored [`crate::Step`] in a synchronous turn.
///
/// The synchronous program runner calls [Self::dispatch] after fetching an
/// instruction. The generated implementation unpacks the aggregate instruction
/// to select the destination field and leaf instruction, then calls the Step
/// with the shared context supplied by the runner. A successful call completes
/// the instruction's work in that turn.
pub trait Dispatch<Context: ?Sized = ()>: Composite {
    /// The aggregate instruction type accepted by this composite.
    type Instruction;

    /// Select and run the step, borrowing the instruction without consuming it.
    ///
    /// # Errors
    ///
    /// Returns the selected step's error unchanged. State changes and effects
    /// already applied by the step are not rolled back; recovery or termination
    /// is the caller's responsibility.
    fn dispatch(&mut self, instruction: &Self::Instruction, context: &Context) -> eyre::Result<()>;
}

/// Send an aggregate instruction to an authored [`crate::Step`] that can
/// hand work to a backend.
///
/// The backend-driven program runner calls `dispatch_routed` once per
/// fetched instruction, including instructions whose Steps complete inline.
/// The generated implementation selects the destination field and leaf
/// instruction and calls the Step with a fresh [`crate::StepContext`].
/// After the Step succeeds, dispatch turns any route request into a live
/// [`crate::route::Invocation`] for the runner to hand to the stage driver.
pub trait RoutedDispatch<C: ?Sized>: Composite {
    /// The aggregate instruction type accepted by this composite.
    type Instruction;

    /// Call the authored step and take its staged route request, if any.
    ///
    /// # Errors
    ///
    /// Propagates the authored step's error.
    #[doc(hidden)]
    fn dispatch_routed<'run>(
        &'run mut self,
        instruction: &'run Self::Instruction,
        context: &'run C,
    ) -> eyre::Result<StepIssue<'run>>;
}
