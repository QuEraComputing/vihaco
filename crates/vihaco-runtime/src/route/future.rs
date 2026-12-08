// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Poll a typed route with backend-controlled stage admissions and edge releases.

use std::{
    cell::{Cell, RefCell},
    future::poll_fn,
    pin::pin,
    task::{Context, Poll},
};

use eyre::Result;

use crate::{Apply, Execute, Field, ReusableMessageRecipe};

use super::{
    builder::{Branch, ForkJoin, Node, PreserveOrigin, Route, Sequence},
    compiled::{CompiledTopology, Cursor, StaticPath},
    generated,
    inspection::{EdgeId, NodeId},
    operations::{ApplyAt, AwaitWork, Duplicate, ExecuteAt, PrepareAt, WorkHandle},
    payload::{Entry, Payload},
};

/// A backend can admit an eligible stage or release a produced payload.
/// Pending decisions register the supplied waker, just like an ordinary future.
pub trait RoutePolicy {
    /// Every unannotated stage and handoff is immediately ready and has no policy effects.
    const ANNOTATED_SITES_ONLY: bool = false;

    fn poll_stage(&self, _: NodeId, _: &mut Context<'_>) -> Poll<()> {
        Poll::Ready(())
    }

    fn poll_delivery(&self, _: EdgeId, _: &mut Context<'_>) -> Poll<()> {
        Poll::Ready(())
    }
}

impl RoutePolicy for () {
    const ANNOTATED_SITES_ONLY: bool = true;
}

/// A statically projected path that can be driven as a route future.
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

impl<I, P: StaticPath, M, C: ?Sized> Route<I, P, M, C> {
    /// Read the already-resolved, compile-time dependency table.
    pub fn compiled_topology(&self) -> &'static CompiledTopology {
        P::COMPILED
    }
}

impl<I, P: FuturePath<M, I, C>, M, C: ?Sized> Route<I, P, M, C> {
    /// Start a fresh invocation of the route under the selected policy.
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

// Limit the reference executor to the builder's path forms. Generated paths
// implement FuturePath separately and keep their own async state.
trait ReferencePath {}
impl<N, A, E, S> ReferencePath for Node<N, A, E, PreserveOrigin, S> {}
impl<L, E, R> ReferencePath for Sequence<L, E, R> {}
impl<S, B> ReferencePath for ForkJoin<S, B> {}

impl<M, I, C: ?Sized, P, Output> FuturePath<M, I, C> for P
where
    P: ReferencePath + RunPath<M, I, C, Entry, Output = Output>,
{
    type Output = Output;

    async fn drive<Q: RoutePolicy>(
        machine: &mut M,
        instruction: &I,
        context: &C,
        policy: &Q,
    ) -> Result<Self::Output> {
        let state = Invocation {
            machine: RefCell::new(machine),
            instruction,
            context,
            policy,
            topology: P::COMPILED,
            succeeded: Cell::new(0),
            waiting: Cell::new(0),
        };
        P::run(
            &state,
            Cursor {
                node: NodeId(0),
                edge: EdgeId(0),
            },
            Entry,
        )
        .await
    }
}

struct Invocation<'a, M, I, C: ?Sized, Q> {
    machine: RefCell<&'a mut M>,
    instruction: &'a I,
    context: &'a C,
    policy: &'a Q,
    topology: &'static CompiledTopology,
    succeeded: Cell<u32>,
    waiting: Cell<u32>,
}

impl<M, I, C: ?Sized, Q: RoutePolicy> Invocation<'_, M, I, C, Q> {
    async fn admit(&self, node: NodeId) {
        poll_fn(|cx| {
            let bit = 1 << node.0;
            let depends = self.topology.control_mask(node);
            if depends & !self.succeeded.get() != 0 {
                self.waiting.set(self.waiting.get() | bit);
                Poll::Pending
            } else {
                self.waiting.set(self.waiting.get() & !bit);
                self.policy.poll_stage(node, cx)
            }
        })
        .await;
    }

    async fn deliver(&self, edge: EdgeId) {
        poll_fn(|cx| self.policy.poll_delivery(edge, cx)).await;
    }

    async fn succeeded(&self, node: NodeId) {
        poll_fn(|cx| {
            self.succeeded.set(self.succeeded.get() | (1 << node.0));
            if self.waiting.get() != 0 {
                cx.waker().wake_by_ref();
            }
            Poll::Ready(())
        })
        .await;
    }
}

trait RunPath<M, I, C: ?Sized, Input>: StaticPath {
    type Output;
    async fn run<Q: RoutePolicy>(
        state: &Invocation<'_, M, I, C, Q>,
        cursor: Cursor,
        input: Input,
    ) -> Result<Self::Output>;
}

impl<M, I, C: ?Sized, N, A, E, S, Input> RunPath<M, I, C, Input>
    for Node<N, A, E, PreserveOrigin, S>
where
    Self: StaticPath,
    N: Operation<M, I, C, Input>,
{
    type Output = N::Output;

    async fn run<Q: RoutePolicy>(
        state: &Invocation<'_, M, I, C, Q>,
        cursor: Cursor,
        input: Input,
    ) -> Result<Self::Output> {
        state.admit(cursor.node).await;
        let output = N::execute(state, input).await?;
        state.succeeded(cursor.node).await;
        Ok(output)
    }
}

impl<M, I, C: ?Sized, L, E, R, Input> RunPath<M, I, C, Input> for Sequence<L, E, R>
where
    Self: StaticPath,
    L: RunPath<M, I, C, Input>,
    R: RunPath<M, I, C, L::Output>,
{
    type Output = R::Output;

    async fn run<Q: RoutePolicy>(
        state: &Invocation<'_, M, I, C, Q>,
        cursor: Cursor,
        input: Input,
    ) -> Result<Self::Output> {
        let value = L::run(state, cursor, input).await?;
        let handoff = cursor.after::<L>();
        state.deliver(handoff.edge).await;
        R::run(state, handoff.through_edge(), value).await
    }
}

impl<M, I, C: ?Sized, S, LE, L, RE, R, Input, X, Y> RunPath<M, I, C, Input>
    for ForkJoin<S, (Branch<LE, L>, Branch<RE, R>)>
where
    Self: StaticPath,
    S: RunPath<M, I, C, Input, Output = (X, Y)>,
    L: RunPath<M, I, C, X>,
    R: RunPath<M, I, C, Y>,
{
    type Output = (L::Output, R::Output);

    async fn run<Q: RoutePolicy>(
        state: &Invocation<'_, M, I, C, Q>,
        cursor: Cursor,
        input: Input,
    ) -> Result<Self::Output> {
        let (left, right) = S::run(state, cursor, input).await?;
        let left_edge = cursor.after::<S>();
        let left_start = left_edge.through_edge();
        let right_edge = left_start.after::<L>();
        let right_start = right_edge.through_edge();
        let join = right_start.after::<R>();

        let left = async {
            state.deliver(left_edge.edge).await;
            let result = L::run(state, left_start, left).await?;
            state.deliver(join.edge).await;
            Ok(result)
        };
        let right = async {
            state.deliver(right_edge.edge).await;
            let result = R::run(state, right_start, right).await?;
            state.deliver(join.through_edge().edge).await;
            Ok(result)
        };
        let output = join_branches(left, right).await?;
        state.admit(join.node).await;
        state.succeeded(join.node).await;
        Ok(output)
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
        if left_result.is_none() || right_result.is_none() {
            return Poll::Pending;
        }
        Poll::Ready(Ok((
            left_result.take().unwrap(),
            right_result.take().unwrap(),
        )))
    })
    .await
}

trait Operation<M, I, C: ?Sized, Input> {
    type Output;
    async fn execute<Q>(state: &Invocation<'_, M, I, C, Q>, input: Input) -> Result<Self::Output>;
}

impl<M: Field<F>, I, C: ?Sized, F, Message> Operation<M, I, C, Entry> for PrepareAt<F, Message>
where
    Message: ReusableMessageRecipe<M, F, I, C>,
    Self: Payload<M, I, C, Entry>,
{
    type Output = Message;

    async fn execute<Q>(state: &Invocation<'_, M, I, C, Q>, _: Entry) -> Result<Message> {
        generated::prepare::<_, F, _, _, Message>(
            *state.machine.borrow_mut(),
            state.instruction,
            state.context,
        )
    }
}

impl<M: Field<F>, I, C: ?Sized, F, Message> Operation<M, I, C, Message> for ExecuteAt<F>
where
    M::Child: Execute<I, Message = Message, Error: Into<eyre::Report>>,
{
    type Output = <M::Child as Execute<I>>::Effect;

    async fn execute<Q>(
        state: &Invocation<'_, M, I, C, Q>,
        message: Message,
    ) -> Result<Self::Output> {
        generated::execute::<_, F, _, _>(*state.machine.borrow_mut(), state.instruction, message)
    }
}

impl<M: Field<F>, I, C: ?Sized, F, E> Operation<M, I, C, E> for ApplyAt<F>
where
    M::Child: Apply<E, Error: Into<eyre::Report>>,
{
    type Output = <M::Child as Apply<E>>::Effect;

    async fn execute<Q>(state: &Invocation<'_, M, I, C, Q>, input: E) -> Result<Self::Output> {
        generated::apply::<_, F, _>(*state.machine.borrow_mut(), input)
    }
}

impl<M, I, C: ?Sized, H: WorkHandle> Operation<M, I, C, H> for AwaitWork {
    type Output = H::Output;

    async fn execute<Q>(_: &Invocation<'_, M, I, C, Q>, input: H) -> Result<Self::Output> {
        input.wait().await
    }
}

impl<M, I, C: ?Sized, T: Clone> Operation<M, I, C, T> for Duplicate {
    type Output = (T, T);

    async fn execute<Q>(_: &Invocation<'_, M, I, C, Q>, input: T) -> Result<Self::Output> {
        Ok(generated::duplicate(input))
    }
}
