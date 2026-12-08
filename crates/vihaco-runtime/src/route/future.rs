// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Execution contracts for generated futures and synchronous routes.

use std::{future::poll_fn, pin::pin, task::Poll};

use eyre::Result;

use super::{Annotation, CompiledTopology, Route, StaticPath};

/// Backend waits at the typed annotations on a compiled route.
///
/// Each call is a fresh wait. The generated future retains it across polls.
/// The compiler emits calls in annotation order at a stage or handoff.
#[allow(async_fn_in_trait)]
pub trait RoutePolicy {
    /// Wait before starting an eligible annotated stage.
    async fn admit<A: Annotation>(&self) {}

    /// Wait before handing an annotated payload to its consumer.
    async fn deliver<A: Annotation>(&self) {}
}

impl RoutePolicy for () {}

/// A compiled route with a typed future for one invocation.
#[allow(async_fn_in_trait)]
pub trait FuturePath<M, I, C: ?Sized>: StaticPath {
    type Output;

    #[doc(hidden)]
    async fn drive<Q: RoutePolicy>(
        machine: &mut M,
        instruction: &I,
        context: &C,
        policy: &Q,
    ) -> Result<Self::Output>;
}

/// A compiled route whose operations execute synchronously.
pub trait SynchronousPath<M, I, C: ?Sized>: StaticPath {
    type Output;

    #[doc(hidden)]
    fn execute(machine: &mut M, instruction: &I, context: &C) -> Result<Self::Output>;
}

impl<I, P: StaticPath, M, C: ?Sized> Route<I, P, M, C> {
    /// Read the compile-time dependency descriptor.
    pub fn compiled_topology(&self) -> &'static CompiledTopology {
        P::COMPILED
    }
}

impl<I, P: FuturePath<M, I, C>, M, C: ?Sized> Route<I, P, M, C> {
    /// Start a fresh invocation under the backend's policy.
    pub async fn run_future<Q: RoutePolicy>(
        &self,
        machine: &mut M,
        instruction: &I,
        context: &C,
        policy: &Q,
    ) -> Result<P::Output> {
        P::drive(machine, instruction, context, policy).await
    }
}

impl<I, P: SynchronousPath<M, I, C>, M, C: ?Sized> Route<I, P, M, C> {
    /// Execute the generated synchronous body with the current invocation inputs.
    #[inline]
    pub fn run_sync(&self, machine: &mut M, instruction: &I, context: &C) -> Result<P::Output> {
        P::execute(machine, instruction, context)
    }
}

pub async fn join_branches<L, R>(
    left: impl Future<Output = Result<L>>,
    right: impl Future<Output = Result<R>>,
) -> Result<(L, R)> {
    let mut left = pin!(left);
    let mut right = pin!(right);
    let mut left_result = None;
    let mut right_result = None;
    poll_fn(|cx| {
        if left_result.is_none()
            && let Poll::Ready(value) = left.as_mut().poll(cx)
        {
            left_result = Some(value?);
        }
        if right_result.is_none()
            && let Poll::Ready(value) = right.as_mut().poll(cx)
        {
            right_result = Some(value?);
        }
        match (left_result.take(), right_result.take()) {
            (Some(left), Some(right)) => Poll::Ready(Ok((left, right))),
            (left, right) => {
                left_result = left;
                right_result = right;
                Poll::Pending
            }
        }
    })
    .await
}
