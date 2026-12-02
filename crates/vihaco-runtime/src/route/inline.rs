// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Direct execution of a declared path with borrowed invocation inputs.

use eyre::Result;

use crate::{Apply, BuildMessage, Execute, Field, HandleEffect, ReusableMessageRecipe};

use super::{
    builder::{Branch, DeliverFork, ForkJoin, Node, Route, Sequence},
    operations::{ApplyAt, AttributeTo, BuildAt, Duplicate, ExecuteAt, HandleBetween, PrepareAt},
    payload::{Entry, JoinedPayload, Payload, Prepared, TerminalPayload},
};

/// A resolved route path that can execute synchronously.
///
/// Use this bound when returning an opaque [`super::RouteDeclaration`] whose
/// finished route will be run with [`Route::run_inline`]. Routes with typed
/// stage keys or control dependencies are prepared for a backend instead.
pub trait InlinePath<M, I, C: ?Sized> {
    /// Result of the last operation, or unit for a terminal fork.
    type Output;

    #[doc(hidden)]
    fn run(machine: &mut M, instruction: &I, context: &C) -> Result<Self::Output>;
}

impl<M, I, C: ?Sized, P: RunInline<M, I, C, Entry>> InlinePath<M, I, C> for P {
    type Output = P::Output;

    #[inline]
    fn run(machine: &mut M, instruction: &I, context: &C) -> Result<Self::Output> {
        P::run_inline(machine, instruction, context, Entry)
    }
}

impl<I, P, M, C: ?Sized> Route<I, P, M, C>
where
    P: InlinePath<M, I, C>,
{
    /// Selects the inline interpreter and runs a synchronous route.
    ///
    /// The interpreter uses the current machine borrow from preparation
    /// through effect delivery. Preparation and execution receive the
    /// original instruction. The call returns when the route completes or
    /// faults.
    ///
    /// This interpreter executes sibling branches in declaration order.
    /// Joined results are returned in declaration order.
    ///
    /// # Inlining the step
    ///
    /// Put `#[inline]` on the [`Step::step`](crate::Step::step) method that calls
    /// `run_inline` when it runs in a hot dispatch loop. In the `static_graph_routes`
    /// example's ARM64 release build, this hint let the compiler inline the
    /// waveform step into the checked dispatch loop and eliminated the extra
    /// call per instruction found in the comparison with a handwritten step.
    /// Inlining decisions can vary with the route, compiler, and target.
    ///
    /// # Errors
    ///
    /// Returns the first error from a route operation. Effects already
    /// applied are retained.
    #[inline]
    pub fn run_inline(&self, machine: &mut M, instruction: &I, context: &C) -> Result<P::Output> {
        P::run(machine, instruction, context)
    }
}

pub(super) trait RunInline<M, I, C: ?Sized, Input>: Payload<M, I, C, Input> {
    fn run_inline(
        machine: &mut M,
        instruction: &I,
        context: &C,
        input: Input,
    ) -> Result<Self::Output>;
}

impl<M, I, C: ?Sized, Input, N, A, Execution> RunInline<M, I, C, Input> for Node<N, A, Execution>
where
    N: RunInline<M, I, C, Input>,
{
    #[inline]
    fn run_inline(
        machine: &mut M,
        instruction: &I,
        context: &C,
        input: Input,
    ) -> Result<Self::Output> {
        N::run_inline(machine, instruction, context, input)
    }
}

impl<M, I, C: ?Sized, Input, L, E, R> RunInline<M, I, C, Input> for Sequence<L, E, R>
where
    L: RunInline<M, I, C, Input>,
    R: RunInline<M, I, C, L::Output>,
{
    #[inline]
    fn run_inline(
        machine: &mut M,
        instruction: &I,
        context: &C,
        input: Input,
    ) -> Result<Self::Output> {
        let value = L::run_inline(machine, instruction, context, input)?;
        R::run_inline(machine, instruction, context, value)
    }
}

impl<M, I, C: ?Sized, Input, E, P> RunInline<M, I, C, Input> for Branch<E, P>
where
    P: RunInline<M, I, C, Input>,
{
    #[inline]
    fn run_inline(
        machine: &mut M,
        instruction: &I,
        context: &C,
        input: Input,
    ) -> Result<Self::Output> {
        P::run_inline(machine, instruction, context, input)
    }
}

impl<M, I, C: ?Sized, Input, S, B> RunInline<M, I, C, Input> for ForkJoin<S, B>
where
    S: RunInline<M, I, C, Input>,
    B: RunBranches<M, I, C, S::Output>,
{
    #[inline]
    fn run_inline(
        machine: &mut M,
        instruction: &I,
        context: &C,
        input: Input,
    ) -> Result<Self::Output> {
        let values = S::run_inline(machine, instruction, context, input)?;
        B::run_branches(machine, instruction, context, values)
    }
}

impl<M, I, C: ?Sized, Input, S, B> RunInline<M, I, C, Input> for DeliverFork<S, B>
where
    S: RunInline<M, I, C, Input>,
    B: RunBranches<M, I, C, S::Output> + TerminalPayload<M, I, C, S::Output>,
{
    #[inline]
    fn run_inline(machine: &mut M, instruction: &I, context: &C, input: Input) -> Result<()> {
        let values = S::run_inline(machine, instruction, context, input)?;
        B::run_branches(machine, instruction, context, values)?;
        Ok(())
    }
}

trait RunBranches<M, I, C: ?Sized, Input>: JoinedPayload<M, I, C, Input> {
    fn run_branches(
        machine: &mut M,
        instruction: &I,
        context: &C,
        inputs: Input,
    ) -> Result<Self::Output>;
}

macro_rules! run_branches {
    ($(($branch:ident, $input:ident, $value:ident, $index:tt)),+) => {
        impl<M, I, Context: ?Sized, $($input, $branch),+>
            RunBranches<M, I, Context, ($($input,)+)> for ($($branch,)+)
        where
            $($branch: RunInline<M, I, Context, $input>,)+
        {
            #[inline]
            fn run_branches(
                machine: &mut M,
                instruction: &I,
                context: &Context,
                ($($value,)+): ($($input,)+),
            ) -> Result<Self::Output> {
                $(let $value = $branch::run_inline(machine, instruction, context, $value)?;)+
                Ok(($($value,)+))
            }
        }
    };
}
for_each_branch_tuple!(run_branches);

impl<M, I, C: ?Sized, F, Message> RunInline<M, I, C, Entry> for PrepareAt<F, Message>
where
    M: Field<F>,
    Message: ReusableMessageRecipe<M, F, I, C>,
{
    #[inline]
    fn run_inline(machine: &mut M, instruction: &I, context: &C, _: Entry) -> Result<Self::Output> {
        Message::prepare(machine, instruction, context).map(Prepared)
    }
}

impl<M, I, C: ?Sized, F, Message> RunInline<M, I, C, Entry> for BuildAt<F, Message>
where
    M: BuildMessage<F, I, C, Message>,
{
    #[inline]
    fn run_inline(machine: &mut M, instruction: &I, context: &C, _: Entry) -> Result<Self::Output> {
        machine.build_message(instruction, context).map(Prepared)
    }
}

impl<M, I, C: ?Sized, F, Message> RunInline<M, I, C, Prepared<Message>> for ExecuteAt<F>
where
    M: Field<F>,
    M::Child: Execute<I, Message = Message, Error: Into<eyre::Report>>,
{
    #[inline]
    fn run_inline(
        machine: &mut M,
        instruction: &I,
        _: &C,
        Prepared(message): Prepared<Message>,
    ) -> Result<Self::Output> {
        machine
            .get_mut()
            .execute(instruction, message)
            .map_err(Into::into)
    }
}

impl<M, I, C: ?Sized, F, E> RunInline<M, I, C, E> for ApplyAt<F>
where
    M: Field<F>,
    M::Child: Apply<E, Error: Into<eyre::Report>>,
{
    #[inline]
    fn run_inline(machine: &mut M, _: &I, _: &C, effect: E) -> Result<Self::Output> {
        machine.get_mut().apply(effect).map_err(Into::into)
    }
}

impl<M, I, C: ?Sized, S, D, E> RunInline<M, I, C, E> for HandleBetween<S, D>
where
    M: HandleEffect<S, D, E, C>,
{
    #[inline]
    fn run_inline(machine: &mut M, _: &I, context: &C, effect: E) -> Result<Self::Output> {
        machine.handle_effect(effect, context)
    }
}

impl<M: Field<F>, I, C: ?Sized, F, E> RunInline<M, I, C, E> for AttributeTo<F> {
    #[inline]
    fn run_inline(_: &mut M, _: &I, _: &C, input: E) -> Result<E> {
        Ok(input)
    }
}

impl<M, I, C: ?Sized, E: Clone> RunInline<M, I, C, E> for Duplicate {
    #[inline]
    fn run_inline(_: &mut M, _: &I, _: &C, input: E) -> Result<Self::Output> {
        Ok((input.clone(), input))
    }
}
