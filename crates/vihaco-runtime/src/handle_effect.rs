// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use crate::Field;

/// Handle an effect using policy for a specific source and destination.
///
/// Both markers select fields of the same composite and may select the same
/// field. An implementation can delegate to the receiver's [`crate::Apply`].
/// Use `()` to consume the effect and end the chain.
pub trait HandleEffect<Source, Destination, E, Context: ?Sized = ()>:
    Field<Source> + Field<Destination>
{
    /// The effect emitted after successful handling.
    type Effect;

    /// Handle the effect in the composite's shared context.
    ///
    /// # Errors
    ///
    /// Returns validation or application errors. Mutations made before an
    /// error are retained.
    fn handle_effect(&mut self, effect: E, context: &Context) -> eyre::Result<Self::Effect>;
}
