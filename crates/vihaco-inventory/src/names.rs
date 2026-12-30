// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Shared identifier spellings for declarations, pattern matching and projections.

use proc_macro2::Span;
use quote::format_ident;
use syn::{Ident, Path, PathArguments, ext::IdentExt};

/// Derive the fixed companion namespace used to query a component or composite inventory.
pub fn module_ident(name: &Ident) -> Ident {
    format_ident!("__vihaco_inventory_{}", name.unraw(), span = name.span())
}

/// Encode the field, dialect, and leaf names into a readable, unambiguous flat variant name.
pub fn variant_ident<'a>(names: impl IntoIterator<Item = &'a Ident>, span: Span) -> Ident {
    let name = names
        .into_iter()
        .map(|name| name.unraw().to_string().replace('_', "_u"))
        .collect::<Vec<_>>()
        .join("__");
    format_ident!("V_{name}", span = span)
}

pub(crate) fn phase_ident(name: &Ident) -> Ident {
    format_ident!("__vihaco_{}InstructionPhase", name.unraw())
}

pub fn runtime_ident(composite: &Ident) -> Ident {
    format_ident!(
        "__vihaco_{}Instruction",
        composite.unraw(),
        span = composite.span()
    )
}

/// Derive the reproducible companion namespace used to look up field markers.
pub fn field_module_ident(composite: &Ident) -> Ident {
    format_ident!(
        "__vihaco_fields_{}",
        composite.unraw(),
        span = composite.span()
    )
}

/// A field companion keeps the enclosing path and replaces the type name.
/// The companion itself has no generic parameters.
pub fn field_companion(target: &Path) -> Path {
    let mut path = target.clone();
    let last = path.segments.last_mut().expect("named device");
    last.ident = field_module_ident(&last.ident);
    last.arguments = PathArguments::None;
    path
}

/// Strip type arguments from the lookup path while preserving the target.
pub fn companion(target: &Path) -> Path {
    let mut path = target.clone();
    for segment in &mut path.segments {
        segment.arguments = PathArguments::None;
    }
    let last = path.segments.last_mut().expect("nonempty declaration path");
    last.ident = module_ident(&last.ident);
    path
}
