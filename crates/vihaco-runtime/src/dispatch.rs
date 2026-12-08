// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use crate::Composite;

/// Dispatch a composite instruction to its destination's [`crate::Step`].
///
/// Implementations
/// select a field route and leaf instruction type from the aggregate instruction
/// and forward the shared context to its authored Step. The context and
/// dispatch output default to `()`.
pub trait Dispatch<Context: ?Sized = (), Output = ()>: Composite {
    /// The aggregate instruction type accepted by this composite.
    type Instruction;

    /// Select and run the step, borrowing the instruction without consuming it.
    ///
    /// # Errors
    ///
    /// Returns the selected step's error unchanged. State changes and effects
    /// already applied by the step are not rolled back; recovery or termination
    /// is the caller's responsibility.
    fn dispatch(
        &mut self,
        instruction: &Self::Instruction,
        context: &Context,
    ) -> eyre::Result<Output>;
}
