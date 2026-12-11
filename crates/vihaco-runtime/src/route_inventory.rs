// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Structural contracts emitted by the existing composite inventory.
use crate::{HasInstructionSet, eyre::Result};

/// Each composite starts with one empty slot per field-qualified instruction occurrence.
pub trait Inventory: HasInstructionSet {
    type Empty: Default;
}

/// Connect a field-qualified key to the instruction type received by its handler.
pub trait Key<M> {
    type Leaf;
}

/// Generated once per key. Insertion changes only that key's slot from empty to filled.
pub trait Insert<K, V> {
    type Out;
    fn insert(self, k: K, v: V) -> Self::Out;
}

/// Combine two provider tuples when each pair of corresponding slots is disjoint.
pub trait Merge<R> {
    type Out;
    fn merge(self, r: R) -> Self::Out;
}

/// Generated only for the tuple in which every occurrence has a handler.
pub trait Full {}

#[derive(Default)]
pub struct Empty;

#[derive(Clone, Copy)]
pub struct Filled<T>(pub T);

/// Two slots can combine when at least one is empty. Overlap fails trait resolution.
pub trait Disjoint<B> {
    type Out;
    fn combine(self, b: B) -> Self::Out;
}

impl<B> Disjoint<B> for Empty {
    type Out = B;
    fn combine(self, b: B) -> B {
        b
    }
}

impl<T> Disjoint<Empty> for Filled<T> {
    type Out = Self;
    fn combine(self, _: Empty) -> Self {
        self
    }
}

/// The caller supplies a ticket and a typed leaf action. The runtime knows
/// the enum and its occurrences. The stdlib owns checked fetch and retirement.
pub trait AsyncAction<'p, M, C: ?Sized, T, I, P: ?Sized>: Copy {
    fn issue_async<'s>(
        self,
        ticket: T,
        leaf: &'s I,
        machine: &'s mut M,
        context: &'s C,
        policy: &'p P,
    ) -> impl Future<Output = Result<()>>;
}

/// Execute a typed leaf and retire its checked ticket before returning.
pub trait SyncAction<'p, M, C: ?Sized, T, I, P: ?Sized>: Copy {
    fn issue_sync(
        self,
        ticket: T,
        leaf: &I,
        machine: &mut M,
        context: &C,
        policy: &'p P,
    ) -> Result<()>;
}

pub trait Ticket<'p, I> {
    fn instruction(&self) -> &'p I;
}

/// What a checked invocation retains between lookup and execution. Unit carries
/// no data. A backend with state lends its policy for the invocation lifetime.
pub trait PolicyHandle<'p>: Copy {
    type Policy: ?Sized + 'p;
    fn policy(self) -> &'p Self::Policy;
}

impl<'p> PolicyHandle<'p> for () {
    type Policy = ();
    fn policy(self) -> &'p () {
        &()
    }
}

impl<'p, P: ?Sized> PolicyHandle<'p> for &'p P {
    type Policy = P;
    fn policy(self) -> &'p P {
        self
    }
}

/// Bind the fetched ticket to a generated exhaustive match over async-capable handlers.
pub trait AsyncSelect<'p, M: HasInstructionSet, C: ?Sized, T, P: PolicyHandle<'p>> {
    fn select_async(
        &self,
        ticket: T,
        policy: P,
    ) -> impl AsyncFnOnce(&mut M, &C) -> Result<()> + use<'p, Self, M, C, T, P>;
}

/// Available when every registered handler supports direct execution under the policy.
pub trait SyncSelect<'p, M: HasInstructionSet, C: ?Sized, T, P: PolicyHandle<'p>> {
    fn select_sync(
        &self,
        ticket: T,
        policy: P,
    ) -> impl FnOnce(&mut M, &C) -> Result<()> + use<'p, Self, M, C, T, P>;
}
