// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Type checking for the values flowing through a declared path.

use super::builder::{Branch, DeliverFork, ForkJoin, Node, PreserveOrigin, Sequence};

/// Input available to message preparation at the start of a route.
pub struct Entry;

/// Prepared message associated with the route's instruction.
pub struct Prepared<Message>(std::marker::PhantomData<fn() -> Message>);

/// Computes a node's or path's output for a given input type.
pub trait Payload<M, I, C: ?Sized, Input> {
    type Output;
}

impl<M, I, C: ?Sized, Input, N, A, Execution, S> Payload<M, I, C, Input>
    for Node<N, A, Execution, PreserveOrigin, S>
where
    N: Payload<M, I, C, Input>,
{
    type Output = N::Output;
}

impl<M, I, C: ?Sized, Input, L, E, R> Payload<M, I, C, Input> for Sequence<L, E, R>
where
    L: Payload<M, I, C, Input>,
    R: Payload<M, I, C, L::Output>,
{
    type Output = R::Output;
}

impl<M, I, C: ?Sized, Input, E, P> Payload<M, I, C, Input> for Branch<E, P>
where
    P: Payload<M, I, C, Input>,
{
    type Output = P::Output;
}

impl<M, I, C: ?Sized, Input, S, B> Payload<M, I, C, Input> for ForkJoin<S, B>
where
    S: Payload<M, I, C, Input>,
    B: JoinedPayload<M, I, C, S::Output>,
{
    type Output = B::Output;
}

impl<M, I, C: ?Sized, Input, S, B> Payload<M, I, C, Input> for DeliverFork<S, B>
where
    S: Payload<M, I, C, Input>,
    B: TerminalPayload<M, I, C, S::Output>,
{
    type Output = ();
}

pub trait JoinedPayload<M, I, C: ?Sized, Input> {
    type Output;
}

pub trait TerminalPayload<M, I, C: ?Sized, Input> {}

macro_rules! branch_payloads {
    ($(($branch:ident, $input:ident, $value:ident, $index:tt)),+) => {
        impl<M, I, Context: ?Sized, $($input, $branch),+>
            JoinedPayload<M, I, Context, ($($input,)+)> for ($($branch,)+)
        where
            $($branch: Payload<M, I, Context, $input>,)+
        {
            type Output = ($($branch::Output,)+);
        }

        impl<M, I, Context: ?Sized, $($input, $branch),+>
            TerminalPayload<M, I, Context, ($($input,)+)> for ($($branch,)+)
        where
            $($branch: Payload<M, I, Context, $input, Output = ()>,)+
        {}
    };
}
for_each_branch_tuple!(branch_payloads);
