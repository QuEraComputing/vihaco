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
    route::{
        AsyncCompiledRouteDeclaration, AsyncRouteBody, SyncCompiledRouteDeclaration, SyncRouteBody,
    },
    route_inventory::{
        AsyncAction, AsyncSelect, Full, Insert, Inventory, Key, Merge, PolicyHandle, SyncAction,
        SyncSelect,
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
    type Declaration: AsyncCompiledRouteDeclaration<I, M, C>;
    fn declare(self) -> Self::Declaration;
}

impl<I, M, C: ?Sized, D, F> Factory<I, M, C> for F
where
    F: Fn() -> D + Copy,
    D: AsyncCompiledRouteDeclaration<I, M, C>,
{
    type Declaration = D;
    fn declare(self) -> D {
        self()
    }
}

#[derive(Clone, Copy)]
pub struct Compiled<F>(F);

#[derive(Clone, Copy)]
pub struct AsyncHandler<F>(F);

#[derive(Clone, Copy)]
pub struct SyncControl<F>(F);

/// Public return type for a provider supplying one occurrence to another crate.
pub type Binding<M, C, K, H> = Set<M, C, <<M as Inventory>::Empty as Insert<K, H>>::Out>;

impl<M: Inventory, C: ?Sized, S> Set<M, C, S> {
    /// Attach a compiled route factory to one unoccupied occurrence.
    pub fn at<K: Key<M>, F: Factory<K::Leaf, M, C>>(self, key: K, handler: F) -> Set<M, C, S::Out>
    where
        S: Insert<K, Compiled<F>>,
    {
        Set(self.0.insert(key, Compiled(handler)), PhantomData)
    }

    /// Attach an ordinary async function using sequential PC retirement.
    pub fn handle_async<K: Key<M>, F>(self, key: K, handler: F) -> Set<M, C, S::Out>
    where
        F: AsyncFn(&mut M, &K::Leaf, &C) -> Result<()> + Copy,
        S: Insert<K, AsyncHandler<F>>,
    {
        Set(self.0.insert(key, AsyncHandler(handler)), PhantomData)
    }

    /// Install the sequential PC before calling a handler with the fetched module.
    pub fn control_sync<K: Key<M>, F, V, Ty, Info>(self, key: K, handler: F) -> Set<M, C, S::Out>
    where
        F: Fn(&mut M, &K::Leaf, &LocalModule<M::Runtime, V, Ty, Info>) -> Result<()> + Copy,
        S: Insert<K, SyncControl<F>>,
    {
        Set(self.0.insert(key, SyncControl(handler)), PhantomData)
    }

    /// Bind a plain function to the sequential retirement protocol.
    pub fn handle_sync<K: Key<M>, F>(self, key: K, handler: F) -> Set<M, C, S::Out>
    where
        F: Fn(&mut M, &K::Leaf, &C) -> Result<()> + Copy,
        S: Insert<K, SyncHandler<F>>,
    {
        Set(self.0.insert(key, SyncHandler(handler)), PhantomData)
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
        ticket: FetchedInstruction<'p, M::Runtime, V, Ty, Info>,
        policy: P,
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
        ticket: FetchedInstruction<'p, M::Runtime, V, Ty, Info>,
        policy: P,
    ) -> impl FnOnce(&mut M, &C) -> Result<()> + use<'p, Self, M, C, P, V, Ty, Info>;
}

impl<'p, M: Inventory, C: ?Sized, S, P: PolicyHandle<'p>, V: 'p, Ty: 'p, Info: 'p>
    AsyncRoutes<'p, M, C, P, V, Ty, Info> for Complete<M, C, S>
where
    M::Runtime: 'p,
    S: AsyncSelect<'p, M, C, FetchedInstruction<'p, M::Runtime, V, Ty, Info>, P>,
{
    fn lookup_async(
        &self,
        ticket: FetchedInstruction<'p, M::Runtime, V, Ty, Info>,
        policy: P,
    ) -> impl AsyncFnOnce(&mut M, &C) -> Result<()> + use<'p, M, C, S, P, V, Ty, Info> {
        self.0.0.select_async(ticket, policy)
    }
}

impl<'p, M: Inventory, C: ?Sized, S, P: PolicyHandle<'p>, V: 'p, Ty: 'p, Info: 'p>
    SyncRoutes<'p, M, C, P, V, Ty, Info> for Complete<M, C, S>
where
    M::Runtime: 'p,
    S: SyncSelect<'p, M, C, FetchedInstruction<'p, M::Runtime, V, Ty, Info>, P>,
{
    fn lookup_sync(
        &self,
        ticket: FetchedInstruction<'p, M::Runtime, V, Ty, Info>,
        policy: P,
    ) -> impl FnOnce(&mut M, &C) -> Result<()> + use<'p, M, C, S, P, V, Ty, Info> {
        self.0.0.select_sync(ticket, policy)
    }
}

#[derive(Clone, Copy)]
pub struct SyncHandler<F>(F);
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
    AsyncAction<'p, M, C, Ticket<'p, M, V, Ty, Info>, I, P> for Compiled<F>
where
    M: HasInstructionSet + HasProgram<Program = ExecutionState<S>>,
    F: Factory<I, M, C>,
    <F::Declaration as AsyncCompiledRouteDeclaration<I, M, C>>::Body:
        AsyncRouteBody<'p, I, M, C, P>,
{
    fn issue_async<'s>(
        self,
        ticket: Ticket<'p, M, V, Ty, Info>,
        leaf: &'s I,
        machine: &'s mut M,
        context: &'s C,
        policy: &'p P,
    ) -> impl Future<Output = Result<()>> {
        ticket.run_async_route(machine, self.0.declare().bind_async(leaf, context, policy))
    }
}

impl<'p, I, M, C: ?Sized, P: ?Sized, S, F, V, Ty, Info>
    SyncAction<'p, M, C, Ticket<'p, M, V, Ty, Info>, I, P> for Compiled<F>
where
    M: HasInstructionSet + HasProgram<Program = ExecutionState<S>>,
    F: Factory<I, M, C>,
    <F::Declaration as AsyncCompiledRouteDeclaration<I, M, C>>::Body: SyncRouteBody<'p, I, M, C, P>,
{
    fn issue_sync(
        self,
        ticket: Ticket<'p, M, V, Ty, Info>,
        leaf: &I,
        machine: &mut M,
        context: &C,
        policy: &'p P,
    ) -> Result<()> {
        ticket.run_sync_route(machine, self.0.declare().bind_sync(leaf, context, policy))
    }
}

impl<'p, I, M, C: ?Sized, P: ?Sized, S, F, V, Ty, Info>
    AsyncAction<'p, M, C, Ticket<'p, M, V, Ty, Info>, I, P> for AsyncHandler<F>
where
    M: HasInstructionSet + HasProgram<Program = ExecutionState<S>>,
    F: AsyncFn(&mut M, &I, &C) -> Result<()> + Copy,
{
    fn issue_async<'s>(
        self,
        ticket: Ticket<'p, M, V, Ty, Info>,
        leaf: &'s I,
        machine: &'s mut M,
        context: &'s C,
        _policy: &'p P,
    ) -> impl Future<Output = Result<()>> {
        ticket.run_async_route(machine, async move |machine: &mut M| {
            (self.0)(machine, leaf, context).await
        })
    }
}

impl<'p, I, M, C: ?Sized, P: ?Sized, S, F, V, Ty, Info>
    AsyncAction<'p, M, C, Ticket<'p, M, V, Ty, Info>, I, P> for SyncHandler<F>
where
    M: HasInstructionSet + HasProgram<Program = ExecutionState<S>>,
    F: Fn(&mut M, &I, &C) -> Result<()> + Copy,
{
    fn issue_async<'s>(
        self,
        ticket: Ticket<'p, M, V, Ty, Info>,
        leaf: &'s I,
        machine: &'s mut M,
        context: &'s C,
        _policy: &'p P,
    ) -> impl Future<Output = Result<()>> {
        std::future::ready(self.issue_sync(ticket, leaf, machine, context, _policy))
    }
}

impl<'p, I, M, C: ?Sized, P: ?Sized, S, F, V, Ty, Info>
    SyncAction<'p, M, C, Ticket<'p, M, V, Ty, Info>, I, P> for SyncHandler<F>
where
    M: HasInstructionSet + HasProgram<Program = ExecutionState<S>>,
    F: Fn(&mut M, &I, &C) -> Result<()> + Copy,
{
    fn issue_sync(
        self,
        ticket: Ticket<'p, M, V, Ty, Info>,
        leaf: &I,
        machine: &mut M,
        context: &C,
        _policy: &'p P,
    ) -> Result<()> {
        ticket.run_sync_route(machine, |machine| (self.0)(machine, leaf, context))
    }
}

impl<'p, I, M, C: ?Sized, P: ?Sized, S, F, V, Ty, Info>
    AsyncAction<'p, M, C, Ticket<'p, M, V, Ty, Info>, I, P> for SyncControl<F>
where
    M: HasInstructionSet + HasProgram<Program = ExecutionState<S>>,
    F: Fn(&mut M, &I, &LocalModule<M::Runtime, V, Ty, Info>) -> Result<()> + Copy,
{
    fn issue_async<'s>(
        self,
        ticket: Ticket<'p, M, V, Ty, Info>,
        leaf: &'s I,
        machine: &'s mut M,
        _c: &'s C,
        _policy: &'p P,
    ) -> impl Future<Output = Result<()>> {
        std::future::ready(self.issue_sync(ticket, leaf, machine, _c, _policy))
    }
}

impl<'p, I, M, C: ?Sized, P: ?Sized, S, F, V, Ty, Info>
    SyncAction<'p, M, C, Ticket<'p, M, V, Ty, Info>, I, P> for SyncControl<F>
where
    M: HasInstructionSet + HasProgram<Program = ExecutionState<S>>,
    F: Fn(&mut M, &I, &LocalModule<M::Runtime, V, Ty, Info>) -> Result<()> + Copy,
{
    fn issue_sync(
        self,
        ticket: Ticket<'p, M, V, Ty, Info>,
        leaf: &I,
        machine: &mut M,
        _c: &C,
        _policy: &'p P,
    ) -> Result<()> {
        ticket.run_sync_control(machine, |machine, module| (self.0)(machine, leaf, module))
    }
}
