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

/// A backend supplies one policy to each invocation. Each annotated site
/// starts a fresh wait parameterized by its annotation type. The invocation
/// owns that wait across polls while the backend can reuse the policy.
#[allow(async_fn_in_trait)]
pub trait RoutePolicy {
    /// Select a callable at binding time, before creating the future. The
    /// default uses all hooks. The unit implementation returns the plain
    /// body so even unoptimized coroutine layout excludes annotation waits.
    #[doc(hidden)]
    #[inline]
    fn select<M>(
        _: impl AsyncFnOnce(&mut M) -> Result<()>,
        hooks: impl AsyncFnOnce(&mut M) -> Result<()>,
    ) -> impl AsyncFnOnce(&mut M) -> Result<()> {
        hooks
    }

    /// Complete when the annotated operation may start.
    async fn admit<A: Annotation>(&self) {}

    /// Complete when the payload may cross the annotated edge.
    async fn deliver<A: Annotation>(&self) {}
}

/// With the immediate policy every hook completes in its first poll.
impl RoutePolicy for () {
    #[inline]
    fn select<M>(
        plain: impl AsyncFnOnce(&mut M) -> Result<()>,
        _: impl AsyncFnOnce(&mut M) -> Result<()>,
    ) -> impl AsyncFnOnce(&mut M) -> Result<()> {
        plain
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

/// Implemented by the generated body marker. Binding captures the invocation
/// inputs; the returned callable borrows the machine only when invoked.
#[doc(hidden)]
pub trait RouteBody<I, M, C: ?Sized> {
    const TOPOLOGY: &'static CompiledTopology;
    fn bind<'a, P: RoutePolicy>(
        instruction: &'a I,
        context: &'a C,
        policy: &'a P,
    ) -> impl AsyncFnOnce(&mut M) -> Result<()> + use<'a, Self, I, M, C, P>;
}

pub trait CompiledRouteDeclaration<I, M, C: ?Sized>: StaticRouteDeclaration<I, M, C> {
    #[doc(hidden)]
    type Body: RouteBody<I, M, C>;

    fn compiled_topology(&self) -> &'static CompiledTopology {
        Self::Body::TOPOLOGY
    }

    /// Bind inputs independently of the declaration borrow. The caller may
    /// drop the descriptor before lending the machine to this callable.
    #[inline]
    fn bind<'a, P: RoutePolicy>(
        &self,
        instruction: &'a I,
        context: &'a C,
        policy: &'a P,
    ) -> impl AsyncFnOnce(&mut M) -> Result<()> + use<'a, Self, I, M, C, P> {
        Self::Body::bind(instruction, context, policy)
    }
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

impl<I, M, C: ?Sized, D, B: RouteBody<I, M, C>> CompiledRouteDeclaration<I, M, C> for Compiled<D, B>
where
    Self: StaticRouteDeclaration<I, M, C>,
{
    type Body = B;
}
