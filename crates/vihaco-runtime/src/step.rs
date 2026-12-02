// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use crate::{Composite, Field};

/// Execution behavior for one composite field route and instruction type.
///
/// Use [`crate::field!`] to select a direct field or a nested route. The step
/// chooses how to execute the instruction and supplies the composite's behavior,
/// including runtime input and effect handling.
/// [`crate::BuildMessage`] is an optional helper for preparing that input; it
/// does not provide a step automatically. `Context` is shared execution input,
/// defaults to `()`, and is forwarded by dispatch; the Step decides how to use it.
/// A composite with a `#[program]` execution-state device
/// supplies operand storage. Steps remain authored; program execution handles
/// running checks and PC progression outside this trait.
///
/// When `Context` is [`crate::StepContext`], the same `step` method can
/// complete the instruction inline or use the context to request a staged
/// route. Returning `Ok(())` after a route request hands the remaining work
/// to the backend.
pub trait Step<F, I, Context: ?Sized = ()>
where
    Self: Composite + Field<F>,
{
    /// Perform a step for the selected destination, borrowing its instruction.
    ///
    /// # Errors
    ///
    /// Returns failures from preparing runtime input, executing the instruction,
    /// or handling its effects. Implementations can use `?` to convert compatible
    /// execution errors into [`eyre::Report`], including `Infallible`, or to
    /// propagate existing reports unchanged. Returning an error does not roll
    /// back state changes or effects already applied.
    fn step(&mut self, instruction: &I, context: &Context) -> eyre::Result<()>;
}
