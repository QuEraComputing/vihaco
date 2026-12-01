// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Interpret a route in short turns, holding only owned work between turns.

use std::task::{Context, Poll, ready};

use eyre::Result;

use crate::{
    AsyncApply, AsyncBuildMessage, AsyncExecute, AsyncHandleEffect, AsyncReusableMessageRecipe,
    Field,
};

use super::{
    AsyncSlot, WorkHandle,
    builder::{Branch, DeliverFork, ForkJoin, Node, Sequence},
    inline::RunInline,
    operations::{
        ApplyAt, AsyncApplyAt, AsyncBuildAt, AsyncExecuteAt, AsyncHandleBetween, AsyncPrepareAt,
        AttributeTo, AwaitWork, BuildAt, Duplicate, ExecuteAt, HandleBetween, PrepareAt,
    },
    payload::{Entry, JoinedPayload, Payload, Prepared, TerminalPayload},
};

pub struct Turn<'a, 'task, M, I, C: ?Sized> {
    pub(super) machine: &'a mut M,
    pub(super) instruction: &'a I,
    pub(super) context: &'a C,
    pub(super) task: &'a mut Context<'task>,
}

pub(super) type Continuation<M, I, C, T> =
    Box<dyn FnMut(&mut Turn<'_, '_, M, I, C>) -> Poll<Result<T>>>;

pub enum Progress<M, I, C: ?Sized, T> {
    Ready(T),
    Waiting(Continuation<M, I, C, T>),
}

/// A finished path that can issue and resume through a [`super::RouteOwner`].
///
/// Use this bound when returning an opaque route declaration that may suspend.
pub trait ResumablePath<M, I, C: ?Sized> {
    /// Value produced by the terminal operation.
    type Output;

    #[doc(hidden)]
    fn begin(turn: &mut Turn<'_, '_, M, I, C>) -> Result<Progress<M, I, C, Self::Output>>;
}

impl<M, I, C: ?Sized, P: RunPath<M, I, C, Entry>> ResumablePath<M, I, C> for P {
    type Output = P::Output;

    fn begin(turn: &mut Turn<'_, '_, M, I, C>) -> Result<Progress<M, I, C, Self::Output>> {
        P::issue(turn, Entry)
    }
}

type Issued<M, I, C, T> = Result<Progress<M, I, C, T>>;

impl<M: 'static, I: 'static, C: ?Sized + 'static, T: 'static> Progress<M, I, C, T> {
    fn then<U: 'static>(
        self,
        turn: &mut Turn<'_, '_, M, I, C>,
        next: impl FnOnce(&mut Turn<'_, '_, M, I, C>, T) -> Issued<M, I, C, U> + 'static,
    ) -> Issued<M, I, C, U> {
        match self {
            Self::Ready(value) => next(turn, value),
            Self::Waiting(pending) => {
                let mut pending = Some(pending);
                let mut next = Some(next);
                let mut downstream: Option<Continuation<M, I, C, U>> = None;
                Ok(Progress::Waiting(Box::new(move |turn| {
                    if let Some(downstream) = downstream.as_mut() {
                        return downstream(turn);
                    }
                    let value = ready!(pending.as_mut().expect("pending predecessor")(turn))?;
                    pending = None;
                    match next.take().expect("successor issues once")(turn, value)? {
                        Progress::Ready(value) => Poll::Ready(Ok(value)),
                        Progress::Waiting(pending) => {
                            downstream = Some(pending);
                            Poll::Pending
                        }
                    }
                })))
            }
        }
    }
}

fn wait<M, I, C: ?Sized, T, E: Into<eyre::Report>>(
    turn: &mut Turn<'_, '_, M, I, C>,
    future: impl Future<Output = Result<T, E>> + 'static,
) -> Issued<M, I, C, T> {
    let mut future = Box::pin(future);
    match future.as_mut().poll(turn.task) {
        Poll::Ready(result) => result.map(Progress::Ready).map_err(Into::into),
        Poll::Pending => Ok(Progress::Waiting(Box::new(move |turn| {
            future.as_mut().poll(turn.task).map_err(Into::into)
        }))),
    }
}

trait RunPath<M, I, C: ?Sized, Input>: Payload<M, I, C, Input> {
    fn issue(turn: &mut Turn<'_, '_, M, I, C>, input: Input) -> Issued<M, I, C, Self::Output>;
}

impl<M, I, C: ?Sized, Input, N, A, Execution> RunPath<M, I, C, Input> for Node<N, A, Execution>
where
    N: RunPath<M, I, C, Input>,
{
    fn issue(turn: &mut Turn<'_, '_, M, I, C>, input: Input) -> Issued<M, I, C, Self::Output> {
        N::issue(turn, input)
    }
}

impl<M: 'static, I: 'static, C: ?Sized + 'static, Input, L, E, R> RunPath<M, I, C, Input>
    for Sequence<L, E, R>
where
    L: RunPath<M, I, C, Input, Output: 'static>,
    R: RunPath<M, I, C, L::Output, Output: 'static> + 'static,
{
    fn issue(turn: &mut Turn<'_, '_, M, I, C>, input: Input) -> Issued<M, I, C, Self::Output> {
        L::issue(turn, input)?.then(turn, R::issue)
    }
}

impl<M, I, C: ?Sized, Input, E, B> RunPath<M, I, C, Input> for Branch<E, B>
where
    B: RunPath<M, I, C, Input>,
{
    fn issue(turn: &mut Turn<'_, '_, M, I, C>, input: Input) -> Issued<M, I, C, Self::Output> {
        B::issue(turn, input)
    }
}

impl<M: 'static, I: 'static, C: ?Sized + 'static, Input, S, B> RunPath<M, I, C, Input>
    for ForkJoin<S, B>
where
    S: RunPath<M, I, C, Input, Output: 'static>,
    B: RunBranches<M, I, C, S::Output, Output: 'static> + 'static,
{
    fn issue(turn: &mut Turn<'_, '_, M, I, C>, input: Input) -> Issued<M, I, C, Self::Output> {
        S::issue(turn, input)?.then(turn, B::issue_branches)
    }
}

impl<M: 'static, I: 'static, C: ?Sized + 'static, Input, S, B> RunPath<M, I, C, Input>
    for DeliverFork<S, B>
where
    S: RunPath<M, I, C, Input, Output: 'static>,
    B: RunBranches<M, I, C, S::Output, Output: 'static>
        + TerminalPayload<M, I, C, S::Output>
        + 'static,
{
    fn issue(turn: &mut Turn<'_, '_, M, I, C>, input: Input) -> Issued<M, I, C, ()> {
        S::issue(turn, input)?
            .then(turn, B::issue_branches)?
            .then(turn, |_, _| Ok(Progress::Ready(())))
    }
}

trait RunBranches<M, I, C: ?Sized, Input>: JoinedPayload<M, I, C, Input> {
    fn issue_branches(
        turn: &mut Turn<'_, '_, M, I, C>,
        input: Input,
    ) -> Issued<M, I, C, Self::Output>;
}

struct BranchState<M, I, C: ?Sized, T>(Option<Progress<M, I, C, T>>);

impl<M, I, C: ?Sized, T> BranchState<M, I, C, T> {
    fn is_ready(&self) -> bool {
        matches!(self.0, Some(Progress::Ready(_)))
    }

    fn poll(&mut self, turn: &mut Turn<'_, '_, M, I, C>) -> Result<bool> {
        if let Some(Progress::Waiting(pending)) = &mut self.0
            && let Poll::Ready(result) = pending(turn)
        {
            self.0 = Some(Progress::Ready(result?));
        }
        Ok(self.is_ready())
    }

    fn take_result(&mut self) -> T {
        let Some(Progress::Ready(value)) = self.0.take() else {
            unreachable!("the join checks branch readiness before taking results");
        };
        value
    }
}

macro_rules! run_branches {
    ($(($branch:ident, $input:ident, $value:ident, $index:tt)),+) => {
        impl<M: 'static, I: 'static, Data: ?Sized + 'static, $($input, $branch),+>
            RunBranches<M, I, Data, ($($input,)+)> for ($($branch,)+)
        where
            $($branch: RunPath<M, I, Data, $input, Output: 'static>,)+
        {
            fn issue_branches(
                turn: &mut Turn<'_, '_, M, I, Data>,
                ($($value,)+): ($($input,)+),
            ) -> Issued<M, I, Data, Self::Output> {
                $(let mut $value = BranchState(Some($branch::issue(turn, $value)?));)+
                if true $(&& $value.is_ready())+ {
                    return Ok(Progress::Ready(($($value.take_result(),)+)));
                }

                Ok(Progress::Waiting(Box::new(move |turn| {
                    // Poll every live branch, stopping on the first error.
                    let ready = [$($value.poll(turn)?,)+];
                    if ready.into_iter().all(|ready| ready) {
                        Poll::Ready(Ok(($($value.take_result(),)+)))
                    } else {
                        Poll::Pending
                    }
                })))
            }
        }
    };
}
for_each_branch_tuple!(run_branches);

// Synchronous nodes use their inline implementation in both interpreters.
macro_rules! synchronous_node {
    ($node:ty $(, $parameter:ident)*) => {
        impl<M, I, C: ?Sized, Input, $($parameter,)*> RunPath<M, I, C, Input> for $node
        where
            Self: RunInline<M, I, C, Input>,
        {
            fn issue(
                turn: &mut Turn<'_, '_, M, I, C>,
                input: Input,
            ) -> Issued<M, I, C, Self::Output> {
                Self::run_inline(turn.machine, turn.instruction, turn.context, input)
                    .map(Progress::Ready)
            }
        }
    };
}
synchronous_node!(PrepareAt<F, Message>, F, Message);
synchronous_node!(BuildAt<F, Message>, F, Message);
synchronous_node!(ExecuteAt<F>, F);
synchronous_node!(ApplyAt<F>, F);
synchronous_node!(HandleBetween<S, D>, S, D);
synchronous_node!(AttributeTo<F>, F);
synchronous_node!(Duplicate);

impl<M, I, C: ?Sized, F, Message> RunPath<M, I, C, Entry> for AsyncPrepareAt<F, Message>
where
    M: Field<F>,
    Message: AsyncReusableMessageRecipe<M, F, I, C, Error: Into<eyre::Report> + 'static> + 'static,
{
    fn issue(turn: &mut Turn<'_, '_, M, I, C>, _: Entry) -> Issued<M, I, C, Self::Output> {
        let future = Message::prepare(turn.machine, turn.instruction, turn.context);
        wait(turn, async move { future.await.map(Prepared) })
    }
}

impl<M, I, C: ?Sized, F> RunPath<M, I, C, Entry> for AsyncBuildAt<F>
where
    M: AsyncBuildMessage<F, I, C, Error: Into<eyre::Report> + 'static>,
{
    fn issue(turn: &mut Turn<'_, '_, M, I, C>, _: Entry) -> Issued<M, I, C, Self::Output> {
        let future = turn.machine.build_message(turn.instruction, turn.context);
        wait(turn, async move { future.await.map(Prepared) })
    }
}

impl<M, I, C: ?Sized, F, D, Message> RunPath<M, I, C, Prepared<Message>> for AsyncExecuteAt<F>
where
    M: Field<F, Child = AsyncSlot<D>>,
    D: AsyncExecute<I, Message = Message, Error: Into<eyre::Report>> + 'static,
    I: Clone + 'static,
    Message: 'static,
{
    fn issue(
        turn: &mut Turn<'_, '_, M, I, C>,
        Prepared(message): Prepared<Message>,
    ) -> Issued<M, I, C, Self::Output> {
        let mut lease = turn.machine.get().lease()?;
        let instruction = turn.instruction.clone();
        wait(turn, async move {
            let result = lease.device_mut().execute(&instruction, message).await;
            drop(lease);
            result.map_err(Into::<eyre::Report>::into)
        })
    }
}

impl<M, I, C: ?Sized, F, E> RunPath<M, I, C, E> for AsyncApplyAt<F>
where
    M: Field<F>,
    M::Child: AsyncApply<E, Error: Into<eyre::Report>>,
{
    fn issue(turn: &mut Turn<'_, '_, M, I, C>, input: E) -> Issued<M, I, C, Self::Output> {
        let future = turn.machine.get_mut().apply(input);
        wait(turn, future)
    }
}

impl<M, I, C: ?Sized, S, D, E> RunPath<M, I, C, E> for AsyncHandleBetween<S, D>
where
    M: AsyncHandleEffect<S, D, E, C>,
{
    fn issue(turn: &mut Turn<'_, '_, M, I, C>, input: E) -> Issued<M, I, C, Self::Output> {
        let future = turn.machine.handle_effect(input, turn.context);
        wait(turn, future)
    }
}

impl<M, I, C: ?Sized, H: WorkHandle> RunPath<M, I, C, H> for AwaitWork {
    fn issue(turn: &mut Turn<'_, '_, M, I, C>, input: H) -> Issued<M, I, C, Self::Output> {
        wait(turn, input.wait())
    }
}
