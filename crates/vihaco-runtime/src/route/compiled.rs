// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Borrowed invocation inputs and immutable compiler output. Binding selects
//! a body statically; inspecting the descriptor is optional at execution time.

use std::{
    any::{Any, TypeId, type_name},
    marker::PhantomData,
};

use super::{
    Annotation, ControlEdge, NodeId, Route, RouteDeclaration, StaticRouteDeclaration, Topology,
};
use crate::eyre::Result;

/// One annotation at a logical occurrence. Function pointers defer type
/// reflection until inspection and keep the descriptor constant-initializable.
pub struct CompiledTag {
    pub name: fn() -> &'static str,
    id: fn() -> TypeId,
    value: &'static (dyn Any + Sync),
}

impl CompiledTag {
    #[doc(hidden)]
    pub const fn of<A: Annotation>() -> Self {
        Self {
            name: type_name::<A>,
            id: TypeId::of::<A>,
            value: A::VALUE,
        }
    }

    pub fn get<A: Annotation>(&self) -> Option<&'static A::Value> {
        ((self.id)() == TypeId::of::<A>())
            .then(|| (self.value as &dyn Any).downcast_ref())
            .flatten()
    }
}

pub struct CompiledSite {
    pub name: Option<&'static str>,
    pub annotations: &'static [CompiledTag],
}

pub struct CompiledNode {
    /// Authored operation constructor, or `join` for the synthetic tuple.
    pub operation: &'static str,
    pub field: Option<fn() -> &'static str>,
    pub source_field: Option<fn() -> &'static str>,
    pub site: CompiledSite,
    pub stage_key: Option<usize>,
}

pub struct CompiledEdge {
    pub from: NodeId,
    pub to: NodeId,
    pub tuple_field: Option<usize>,
    pub site: CompiledSite,
}

/// Logical occurrence IDs are indices in these slices. A fused handle/wait
/// still has two nodes and an edge here.
pub struct CompiledTopology {
    pub nodes: &'static [CompiledNode],
    pub edges: &'static [CompiledEdge],
    pub controls: &'static [ControlEdge],
}

/// Implemented by the generated body marker. Binding captures the invocation
/// inputs; the returned callable borrows the machine only when invoked.
#[doc(hidden)]
pub trait AsyncRouteBody<I, M, C: ?Sized> {
    const TOPOLOGY: &'static CompiledTopology;
    fn bind_async<'a>(
        instruction: &'a I,
        context: &'a C,
        policy: &'a (),
    ) -> impl AsyncFnOnce(&mut M) -> Result<()> + use<'a, Self, I, M, C>;
}

/// A generated body whose operations can finish during the call.
#[doc(hidden)]
pub trait SyncRouteBody<I, M, C: ?Sized>: AsyncRouteBody<I, M, C> {
    fn bind_sync<'a>(
        instruction: &'a I,
        context: &'a C,
        policy: &'a (),
    ) -> impl FnOnce(&mut M) -> Result<()> + use<'a, Self, I, M, C>;
}

pub trait AsyncCompiledRouteDeclaration<I, M, C: ?Sized>: StaticRouteDeclaration<I, M, C> {
    #[doc(hidden)]
    type Body: AsyncRouteBody<I, M, C>;

    fn compiled_topology(&self) -> &'static CompiledTopology {
        Self::Body::TOPOLOGY
    }

    /// Bind inputs independently of the declaration borrow. The caller may
    /// drop the descriptor before lending the machine to this callable.
    #[inline]
    fn bind_async<'a>(
        &self,
        instruction: &'a I,
        context: &'a C,
        policy: &'a (),
    ) -> impl AsyncFnOnce(&mut M) -> Result<()> + use<'a, Self, I, M, C> {
        Self::Body::bind_async(instruction, context, policy)
    }

    /// Bind a statically synchronous route. Invoking the returned function
    /// executes the body directly and returns its first error or success.
    #[inline]
    fn bind_sync<'a>(
        &self,
        instruction: &'a I,
        context: &'a C,
        policy: &'a (),
    ) -> impl FnOnce(&mut M) -> Result<()> + use<'a, Self, I, M, C>
    where
        Self::Body: SyncRouteBody<I, M, C>,
    {
        Self::Body::bind_sync(instruction, context, policy)
    }
}

#[doc(hidden)]
pub struct Compiled<D, B>(D, PhantomData<fn() -> B>);

/// Public return bound for a compiled route that supports both binding modes.
/// The associated body constraint carries the proof across crate boundaries
/// even when the author's function returns an opaque declaration.
pub trait SyncCompiledRouteDeclaration<I, M, C: ?Sized>:
    AsyncCompiledRouteDeclaration<I, M, C, Body: SyncRouteBody<I, M, C>>
{
}

impl<I, M, C: ?Sized, D> SyncCompiledRouteDeclaration<I, M, C> for D where
    D: AsyncCompiledRouteDeclaration<I, M, C, Body: SyncRouteBody<I, M, C>>
{
}

impl<D, B> Compiled<D, B> {
    pub fn new(declaration: D, _: B) -> Self {
        Self(declaration, PhantomData)
    }
}

impl<I, M, C: ?Sized, D: RouteDeclaration<I, M, C>, B> RouteDeclaration<I, M, C>
    for Compiled<D, B>
{
    type Path = D::Path;
    fn registered_topology(&self) -> Topology {
        self.0.registered_topology()
    }
    fn finish(self) -> Route<I, Self::Path, M, C> {
        self.0.finish()
    }
}

impl<I, M, C: ?Sized, D, B: AsyncRouteBody<I, M, C>> AsyncCompiledRouteDeclaration<I, M, C>
    for Compiled<D, B>
where
    Self: StaticRouteDeclaration<I, M, C>,
{
    type Body = B;
}
