// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! The kinds a generator can request when parsing a declaration.

mod sealed {
    pub trait Sealed {}
}

/// A constraint on the declaration accepted by an [`Inventory`](crate::Inventory).
///
/// This trait is sealed. Use [`Component`] or [`Composite`] to require one
/// declaration kind, or [`Any`] to accept both and retain the distinction.
pub trait Kind: sealed::Sealed + Copy {}

/// A component's ordered dialects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Component;

/// A composite's flattened device routes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Composite;

/// The declaration kind retained by an unconstrained inventory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Any {
    /// A declaration made with `#[component]`.
    Component,
    /// A declaration made with `#[composite]`.
    Composite,
}

impl sealed::Sealed for Component {}
impl sealed::Sealed for Composite {}
impl sealed::Sealed for Any {}

impl Kind for Component {}
impl Kind for Composite {}
impl Kind for Any {}
