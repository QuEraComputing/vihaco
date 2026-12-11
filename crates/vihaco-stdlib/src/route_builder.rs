// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Builder for the instruction inventory supplied by a composite.
use crate::{ExecutionState, FetchedInstruction};
use std::marker::PhantomData;
use vihaco_abi::{Type, Value};
use vihaco_module::module::{LocalModule, NoInfo};
use vihaco_runtime::{
    HasInstructionSet, HasProgram,
    eyre::Result,
    route::{AsyncRouteBody, CompiledRouteDeclaration, SyncRouteBody},
    route_inventory::{
        Action, Full, Insert, Inventory, Key, Merge, PolicyHandle, Select, SelectSync, SyncAction,
    },
};

/// Start composing handlers for a composite's field-qualified instruction keys.
pub trait BuildRoutes: Inventory + Sized {
    fn routes() -> Start<Self> {
        Start(PhantomData)
    }
}
impl<M: Inventory> BuildRoutes for M {}
pub struct Start<M>(PhantomData<fn() -> M>);
impl<M: Inventory> Start<M> {
    /// Choose the context type now and borrow its value when issuing an instruction.
    pub fn add_context<C: ?Sized>(self) -> Set<M, C, M::Empty> {
        Set(Default::default(), PhantomData)
    }
}
pub struct Set<M, C: ?Sized, S>(S, PhantomData<fn(&mut M, &C)>);
pub struct Complete<M, C: ?Sized, S>(Set<M, C, S>);

pub trait Factory<I, M, C: ?Sized>: Copy {
    type Declaration: CompiledRouteDeclaration<I, M, C>;
    fn declare(self) -> Self::Declaration;
}
impl<I, M, C: ?Sized, D, F> Factory<I, M, C> for F
where
    F: Fn() -> D + Copy,
    D: CompiledRouteDeclaration<I, M, C>,
{
    type Declaration = D;
    fn declare(self) -> D {
        self()
    }
}
#[derive(Clone, Copy)]
pub struct Compiled<F>(F);
#[derive(Clone, Copy)]
pub struct Handler<F>(F);
#[derive(Clone, Copy)]
pub struct Control<F>(F);

/// Public return type for a provider supplying one occurrence to another crate.
pub type Binding<M, C, K, H> = Set<M, C, <<M as Inventory>::Empty as Insert<K, H>>::Out>;

impl<M: Inventory, C: ?Sized, S> Set<M, C, S> {
    /// Attach a compiled route factory to one unoccupied occurrence.
    pub fn at<K: Key<M>, F: Factory<K::Leaf, M, C>>(self, key: K, f: F) -> Set<M, C, S::Out>
    where
        S: Insert<K, Compiled<F>>,
    {
        Set(self.0.insert(key, Compiled(f)), PhantomData)
    }
    /// Attach an ordinary async function using sequential PC retirement.
    pub fn handle<K: Key<M>, F>(self, key: K, f: F) -> Set<M, C, S::Out>
    where
        F: AsyncFn(&mut M, &K::Leaf, &C) -> Result<()> + Copy,
        S: Insert<K, Handler<F>>,
    {
        Set(self.0.insert(key, Handler(f)), PhantomData)
    }
    /// Install the sequential PC before calling a handler with the fetched module.
    pub fn control<K: Key<M>, F, V, Ty, Info>(self, key: K, f: F) -> Set<M, C, S::Out>
    where
        F: Fn(&mut M, &K::Leaf, &LocalModule<M::Runtime, V, Ty, Info>) -> Result<()> + Copy,
        S: Insert<K, Control<F>>,
    {
        Set(self.0.insert(key, Control(f)), PhantomData)
    }
    /// Bind a plain function to the sequential retirement protocol.
    pub fn handle_sync<K: Key<M>, F>(self, key: K, f: F) -> Set<M, C, S::Out>
    where
        F: Fn(&mut M, &K::Leaf, &C) -> Result<()> + Copy,
        S: Insert<K, Synchronous<F>>,
    {
        Set(self.0.insert(key, Synchronous(f)), PhantomData)
    }
    /// Combine two sets for the same machine and context. Each slot must be disjoint.
    pub fn merge<R>(self, rhs: Set<M, C, R>) -> Set<M, C, S::Out>
    where
        S: Merge<R>,
    {
        Set(self.0.merge(rhs.0), PhantomData)
    }
    /// Enable lookup once every instruction occurrence has a handler.
    pub fn finish(self) -> Complete<M, C, S>
    where
        S: Full,
    {
        Complete(self)
    }
}

/// A complete set that can drive all instruction occurrences with policy P.
pub trait AsyncRoutes<
    'p,
    M: Inventory,
    C: ?Sized,
    P: PolicyHandle<'p>,
    V = Value,
    Ty = Type,
    Info = NoInfo,
>
{
    fn lookup_async(
        &self,
        t: FetchedInstruction<'p, M::Runtime, V, Ty, Info>,
        p: P,
    ) -> impl AsyncFnOnce(&mut M, &C) -> Result<()> + use<'p, Self, M, C, P, V, Ty, Info>;
}

/// The synchronous lookup is available only if every occurrence has a
/// synchronous implementation under the selected hook policy.
pub trait SyncRoutes<
    'p,
    M: Inventory,
    C: ?Sized,
    P: PolicyHandle<'p>,
    V = Value,
    Ty = Type,
    Info = NoInfo,
>
{
    fn lookup_sync(
        &self,
        t: FetchedInstruction<'p, M::Runtime, V, Ty, Info>,
        p: P,
    ) -> impl FnOnce(&mut M, &C) -> Result<()> + use<'p, Self, M, C, P, V, Ty, Info>;
}

impl<'p, M: Inventory, C: ?Sized, S, P: PolicyHandle<'p>, V: 'p, Ty: 'p, Info: 'p>
    AsyncRoutes<'p, M, C, P, V, Ty, Info> for Complete<M, C, S>
where
    M::Runtime: 'p,
    S: Select<'p, M, C, FetchedInstruction<'p, M::Runtime, V, Ty, Info>, P>,
{
    fn lookup_async(
        &self,
        t: FetchedInstruction<'p, M::Runtime, V, Ty, Info>,
        p: P,
    ) -> impl AsyncFnOnce(&mut M, &C) -> Result<()> + use<'p, M, C, S, P, V, Ty, Info> {
        self.0.0.select(t, p)
    }
}

impl<'p, M: Inventory, C: ?Sized, S, P: PolicyHandle<'p>, V: 'p, Ty: 'p, Info: 'p>
    SyncRoutes<'p, M, C, P, V, Ty, Info> for Complete<M, C, S>
where
    M::Runtime: 'p,
    S: SelectSync<'p, M, C, FetchedInstruction<'p, M::Runtime, V, Ty, Info>, P>,
{
    fn lookup_sync(
        &self,
        t: FetchedInstruction<'p, M::Runtime, V, Ty, Info>,
        p: P,
    ) -> impl FnOnce(&mut M, &C) -> Result<()> + use<'p, M, C, S, P, V, Ty, Info> {
        self.0.0.select_sync(t, p)
    }
}

#[derive(Clone, Copy)]
pub struct Synchronous<F>(F);
type Ticket<'p, M, V, Ty, Info> =
    FetchedInstruction<'p, <M as HasInstructionSet>::Runtime, V, Ty, Info>;

impl<'p, I, V, Ty, Info> vihaco_runtime::route_inventory::Ticket<'p, I>
    for FetchedInstruction<'p, I, V, Ty, Info>
{
    fn instruction(&self) -> &'p I {
        self.instruction()
    }
}

impl<'p, I, M, C: ?Sized, P: ?Sized, S, F, V, Ty, Info>
    Action<'p, M, C, Ticket<'p, M, V, Ty, Info>, I, P> for Compiled<F>
where
    M: HasInstructionSet + HasProgram<Program = ExecutionState<S>>,
    F: Factory<I, M, C>,
    <F::Declaration as CompiledRouteDeclaration<I, M, C>>::Body: AsyncRouteBody<'p, I, M, C, P>,
{
    fn issue<'s>(
        self,
        t: Ticket<'p, M, V, Ty, Info>,
        leaf: &'s I,
        m: &'s mut M,
        c: &'s C,
        p: &'p P,
    ) -> impl Future<Output = Result<()>> {
        t.run_route(m, self.0.declare().bind_async(leaf, c, p))
    }
}

impl<'p, I, M, C: ?Sized, P: ?Sized, S, F, V, Ty, Info>
    SyncAction<'p, M, C, Ticket<'p, M, V, Ty, Info>, I, P> for Compiled<F>
where
    M: HasInstructionSet + HasProgram<Program = ExecutionState<S>>,
    F: Factory<I, M, C>,
    <F::Declaration as CompiledRouteDeclaration<I, M, C>>::Body: SyncRouteBody<'p, I, M, C, P>,
{
    fn issue_sync(
        self,
        t: Ticket<'p, M, V, Ty, Info>,
        leaf: &I,
        m: &mut M,
        c: &C,
        p: &'p P,
    ) -> Result<()> {
        t.run_sync_route(m, self.0.declare().bind_sync(leaf, c, p))
    }
}

impl<'p, I, M, C: ?Sized, P: ?Sized, S, F, V, Ty, Info>
    Action<'p, M, C, Ticket<'p, M, V, Ty, Info>, I, P> for Handler<F>
where
    M: HasInstructionSet + HasProgram<Program = ExecutionState<S>>,
    F: AsyncFn(&mut M, &I, &C) -> Result<()> + Copy,
{
    fn issue<'s>(
        self,
        t: Ticket<'p, M, V, Ty, Info>,
        leaf: &'s I,
        m: &'s mut M,
        c: &'s C,
        _p: &'p P,
    ) -> impl Future<Output = Result<()>> {
        t.run_route(m, async move |machine: &mut M| {
            (self.0)(machine, leaf, c).await
        })
    }
}

impl<'p, I, M, C: ?Sized, P: ?Sized, S, F, V, Ty, Info>
    Action<'p, M, C, Ticket<'p, M, V, Ty, Info>, I, P> for Synchronous<F>
where
    M: HasInstructionSet + HasProgram<Program = ExecutionState<S>>,
    F: Fn(&mut M, &I, &C) -> Result<()> + Copy,
{
    fn issue<'s>(
        self,
        t: Ticket<'p, M, V, Ty, Info>,
        leaf: &'s I,
        m: &'s mut M,
        c: &'s C,
        _p: &'p P,
    ) -> impl Future<Output = Result<()>> {
        std::future::ready(self.issue_sync(t, leaf, m, c, _p))
    }
}

impl<'p, I, M, C: ?Sized, P: ?Sized, S, F, V, Ty, Info>
    SyncAction<'p, M, C, Ticket<'p, M, V, Ty, Info>, I, P> for Synchronous<F>
where
    M: HasInstructionSet + HasProgram<Program = ExecutionState<S>>,
    F: Fn(&mut M, &I, &C) -> Result<()> + Copy,
{
    fn issue_sync(
        self,
        t: Ticket<'p, M, V, Ty, Info>,
        leaf: &I,
        m: &mut M,
        c: &C,
        _p: &'p P,
    ) -> Result<()> {
        t.run_sync_route(m, |machine| (self.0)(machine, leaf, c))
    }
}

impl<'p, I, M, C: ?Sized, P: ?Sized, S, F, V, Ty, Info>
    Action<'p, M, C, Ticket<'p, M, V, Ty, Info>, I, P> for Control<F>
where
    M: HasInstructionSet + HasProgram<Program = ExecutionState<S>>,
    F: Fn(&mut M, &I, &LocalModule<M::Runtime, V, Ty, Info>) -> Result<()> + Copy,
{
    fn issue<'s>(
        self,
        t: Ticket<'p, M, V, Ty, Info>,
        leaf: &'s I,
        m: &'s mut M,
        _c: &'s C,
        _p: &'p P,
    ) -> impl Future<Output = Result<()>> {
        std::future::ready(self.issue_sync(t, leaf, m, _c, _p))
    }
}

impl<'p, I, M, C: ?Sized, P: ?Sized, S, F, V, Ty, Info>
    SyncAction<'p, M, C, Ticket<'p, M, V, Ty, Info>, I, P> for Control<F>
where
    M: HasInstructionSet + HasProgram<Program = ExecutionState<S>>,
    F: Fn(&mut M, &I, &LocalModule<M::Runtime, V, Ty, Info>) -> Result<()> + Copy,
{
    fn issue_sync(
        self,
        t: Ticket<'p, M, V, Ty, Info>,
        leaf: &I,
        m: &mut M,
        _c: &C,
        _p: &'p P,
    ) -> Result<()> {
        t.run_control(m, |machine, module| (self.0)(machine, leaf, module))
    }
}
