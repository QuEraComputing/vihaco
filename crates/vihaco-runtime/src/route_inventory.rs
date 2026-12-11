// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Structural contracts emitted by the existing composite inventory.
use crate::{HasInstructionSet, eyre::Result};
pub trait Inventory: HasInstructionSet {
    type Empty: Default;
}
pub trait Key<M> {
    type Leaf;
}
pub trait Insert<K, V> {
    type Out;
    fn insert(self, k: K, v: V) -> Self::Out;
}
pub trait Merge<R> {
    type Out;
    fn merge(self, r: R) -> Self::Out;
}
pub trait Full {}
#[derive(Default)]
pub struct Empty;
#[derive(Clone, Copy)]
pub struct Filled<T>(pub T);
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

// The caller supplies a ticket and a typed leaf action. The runtime knows
// the enum and its occurrences. The stdlib owns checked fetch and retirement.
pub trait Action<'p, M, C: ?Sized, T, I, P: ?Sized>: Copy {
    fn issue<'s>(
        self,
        ticket: T,
        leaf: &'s I,
        machine: &'s mut M,
        context: &'s C,
        policy: &'p P,
    ) -> impl Future<Output = Result<()>>;
}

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
/// What a checked invocation retains between lookup and issue. Unit carries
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

pub trait Select<'p, M: HasInstructionSet, C: ?Sized, T, P: PolicyHandle<'p>> {
    fn select(
        &self,
        ticket: T,
        policy: P,
    ) -> impl AsyncFnOnce(&mut M, &C) -> Result<()> + use<'p, Self, M, C, T, P>;
}
pub trait SelectSync<'p, M: HasInstructionSet, C: ?Sized, T, P: PolicyHandle<'p>> {
    fn select_sync(
        &self,
        ticket: T,
        policy: P,
    ) -> impl FnOnce(&mut M, &C) -> Result<()> + use<'p, Self, M, C, T, P>;
}
