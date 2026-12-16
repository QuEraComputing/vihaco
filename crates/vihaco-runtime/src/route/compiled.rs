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

/// Bind-time selection for policies that interpret route annotations.
/// Custom backends use the default implementation to run their typed hooks.
/// Unit selects the hook-free body before a future is constructed, preserving
/// the layout of routes with intrinsic waits even in unoptimized builds.
pub trait RoutePolicy {
    #[doc(hidden)]
    #[inline]
    fn select_async<M>(
        _: impl AsyncFnOnce(&mut M) -> Result<()>,
        hooked: impl AsyncFnOnce(&mut M) -> Result<()>,
    ) -> impl AsyncFnOnce(&mut M) -> Result<()> {
        hooked
    }
}

impl RoutePolicy for () {
    #[inline]
    fn select_async<M>(
        plain: impl AsyncFnOnce(&mut M) -> Result<()>,
        _: impl AsyncFnOnce(&mut M) -> Result<()>,
    ) -> impl AsyncFnOnce(&mut M) -> Result<()> {
        plain
    }
}

/// Policy hook that gates the annotated operation before it runs.
pub trait Admit<A: Annotation>: RoutePolicy {
    type Wait<'a>: Future<Output = ()>
    where
        Self: 'a;
    fn admit(&self) -> Self::Wait<'_>;
}

/// Policy hook that gates consumption of a payload on an annotated edge.
pub trait Deliver<A: Annotation>: RoutePolicy {
    type Wait<'a>: Future<Output = ()>
    where
        Self: 'a;
    fn deliver(&self) -> Self::Wait<'_>;
}

impl<A: Annotation> Admit<A> for () {
    type Wait<'a> = std::future::Ready<()>;
    fn admit(&self) -> Self::Wait<'_> {
        std::future::ready(())
    }
}

impl<A: Annotation> Deliver<A> for () {
    type Wait<'a> = std::future::Ready<()>;
    fn deliver(&self) -> Self::Wait<'_> {
        std::future::ready(())
    }
}

/// Poll a payload transfer and its sibling prerequisite in the same task.
/// Either may wake the invocation. Keep a completed arm's result while the
/// other is pending, and drop both futures on the first error or cancellation.
#[doc(hidden)]
pub async fn join_delivery<L, R>(
    transfer: impl Future<Output = Result<L>>,
    prerequisite: impl Future<Output = Result<R>>,
) -> Result<(L, R)> {
    use std::{future::poll_fn, pin::pin, task::Poll};
    let mut left = pin!(transfer);
    let mut right = pin!(prerequisite);
    let (mut payload, mut success) = (None, None);
    poll_fn(|cx| {
        if payload.is_none()
            && let Poll::Ready(result) = left.as_mut().poll(cx)
        {
            payload = Some(result?);
        }
        if success.is_none()
            && let Poll::Ready(result) = right.as_mut().poll(cx)
        {
            success = Some(result?);
        }
        if payload.is_some() && success.is_some() {
            Poll::Ready(Ok((payload.take().unwrap(), success.take().unwrap())))
        } else {
            Poll::Pending
        }
    })
    .await
}

/// Topology shared by the generated synchronous and asynchronous implementations.
#[doc(hidden)]
pub trait RouteBodyMetadata<I, M, C: ?Sized> {
    const TOPOLOGY: &'static CompiledTopology;
}

/// Emitted only when the policy implements every hook used by this body.
#[doc(hidden)]
pub trait AsyncRouteBody<'a, I, M, C: ?Sized, P: ?Sized> {
    fn bind_async<'inputs>(
        instruction: &'inputs I,
        context: &'inputs C,
        policy: &'a P,
    ) -> impl AsyncFnOnce(&mut M) -> Result<()> + use<'a, 'inputs, Self, I, M, C, P>;
}

/// Emitted when operations and each required policy hook complete synchronously.
#[doc(hidden)]
pub trait SyncRouteBody<'a, I, M, C: ?Sized, P: ?Sized> {
    fn bind_sync<'inputs>(
        instruction: &'inputs I,
        context: &'inputs C,
        policy: &'a P,
    ) -> impl FnOnce(&mut M) -> Result<()> + use<'a, 'inputs, Self, I, M, C, P>;
}

/// A compiled route with a policy-dependent async binding and a static topology.
pub trait AsyncCompiledRouteDeclaration<I, M, C: ?Sized>: StaticRouteDeclaration<I, M, C> {
    #[doc(hidden)]
    type Body: RouteBodyMetadata<I, M, C>;

    fn compiled_topology(&self) -> &'static CompiledTopology {
        Self::Body::TOPOLOGY
    }

    /// Bind inputs independently of the declaration borrow. The caller may
    /// drop the descriptor before lending the machine to this callable.
    #[inline]
    fn bind_async<'a, 'inputs, P: ?Sized>(
        &self,
        instruction: &'inputs I,
        context: &'inputs C,
        policy: &'a P,
    ) -> impl AsyncFnOnce(&mut M) -> Result<()> + use<'a, 'inputs, Self, I, M, C, P>
    where
        Self::Body: AsyncRouteBody<'a, I, M, C, P>,
    {
        Self::Body::bind_async(instruction, context, policy)
    }
}

/// A declaration that can run to completion under this specific policy.
pub trait SyncCompiledRouteDeclaration<'a, I, M, C: ?Sized, P: ?Sized>:
    AsyncCompiledRouteDeclaration<I, M, C>
where
    Self::Body: SyncRouteBody<'a, I, M, C, P>,
{
    /// Execute directly when this policy returns Ready for every annotated
    /// stage and edge and the body has no intrinsic suspension point.
    #[inline]
    fn bind_sync<'inputs>(
        &self,
        instruction: &'inputs I,
        context: &'inputs C,
        policy: &'a P,
    ) -> impl FnOnce(&mut M) -> Result<()> + use<'a, 'inputs, Self, I, M, C, P> {
        Self::Body::bind_sync(instruction, context, policy)
    }
}

impl<'a, I, M, C: ?Sized, P: ?Sized, D> SyncCompiledRouteDeclaration<'a, I, M, C, P> for D
where
    D: AsyncCompiledRouteDeclaration<I, M, C>,
    D::Body: SyncRouteBody<'a, I, M, C, P>,
{
}

#[doc(hidden)]
pub struct Compiled<D, B>(D, PhantomData<fn() -> B>);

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

impl<I, M, C: ?Sized, D, B: RouteBodyMetadata<I, M, C>> AsyncCompiledRouteDeclaration<I, M, C>
    for Compiled<D, B>
where
    Self: StaticRouteDeclaration<I, M, C>,
{
    type Body = B;
}
