// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use eyre::Result;

use crate::{
    AsyncApply, AsyncBuildMessage, AsyncExecute, AsyncHandleEffect, AsyncReusableMessageRecipe,
    Field,
    route::{
        WorkHandle,
        inline::RunInline,
        operations::{
            ApplyAt, AsyncApplyAt, AsyncBuildAt, AsyncExecuteAt, AsyncHandleBetween,
            AsyncPrepareAt, AttributeTo, AwaitWork, BuildAt, Duplicate, ExecuteAt, HandleBetween,
            PrepareAt,
        },
        payload::{Entry, Payload, Prepared},
    },
};

use super::{Inlet, Machine};

pub(super) trait Operation<'run, M: 'run, I: 'run, C: ?Sized + 'run, T: 'run>:
    Payload<M, I, C, T, Output: 'run>
{
    const MACHINE_ACCESS: bool = true;

    fn run(
        machine: Machine<'run, M>,
        instruction: &'run I,
        context: &'run C,
        input: Inlet<'run, T>,
    ) -> impl Future<Output = Result<Self::Output>> + 'run;
}

// Reuse each synchronous operation's inline hook. The scheduler controls when
// this stage runs, and the hook still runs to completion within that turn.
macro_rules! synchronous {
    ($operation:ty $(, $parameter:ident)*) => {
        impl<'run, M: 'run, I: 'run, C: ?Sized + 'run, T: 'run, $($parameter: 'run,)*>
            Operation<'run, M, I, C, T> for $operation
        where
            Self: RunInline<M, I, C, T, Output: 'run>,
        {
            async fn run(
                machine: Machine<'run, M>,
                instruction: &'run I,
                context: &'run C,
                input: Inlet<'run, T>,
            ) -> Result<Self::Output> {
                let input = input();
                Self::run_inline(&mut machine.borrow_mut(), instruction, context, input)
            }
        }
    };
}
synchronous!(PrepareAt<F, Message>, F, Message);
synchronous!(BuildAt<F, Message>, F, Message);
synchronous!(ExecuteAt<F>, F);
synchronous!(ApplyAt<F>, F);
synchronous!(HandleBetween<S, D>, S, D);

impl<'run, M: 'run, I: 'run, C: ?Sized + 'run, F: 'run, T: 'run> Operation<'run, M, I, C, T>
    for AttributeTo<F>
where
    M: Field<F>,
{
    const MACHINE_ACCESS: bool = false;

    async fn run(_: Machine<'run, M>, _: &'run I, _: &'run C, input: Inlet<'run, T>) -> Result<T> {
        Ok(input())
    }
}

impl<'run, M: 'run, I: 'run, C: ?Sized + 'run, T: Clone + 'run> Operation<'run, M, I, C, T>
    for Duplicate
{
    const MACHINE_ACCESS: bool = false;

    async fn run(
        _: Machine<'run, M>,
        _: &'run I,
        _: &'run C,
        input: Inlet<'run, T>,
    ) -> Result<(T, T)> {
        let input = input();
        Ok((input.clone(), input))
    }
}

impl<'run, M: 'run, I: 'run, C: ?Sized + 'run, H: WorkHandle + 'run> Operation<'run, M, I, C, H>
    for AwaitWork
where
    H::Output: 'run,
{
    const MACHINE_ACCESS: bool = false;

    async fn run(
        _: Machine<'run, M>,
        _: &'run I,
        _: &'run C,
        input: Inlet<'run, H>,
    ) -> Result<Self::Output> {
        input().wait().await
    }
}

// The local invocation grants machine access to at most one stage until
// its future finishes or drops, including while the borrow spans a wait.
impl<'run, M: Field<F> + 'run, I: 'run, C: ?Sized + 'run, F: 'run, Message>
    Operation<'run, M, I, C, Entry> for AsyncPrepareAt<F, Message>
where
    Message: AsyncReusableMessageRecipe<M, F, I, C, Error: Into<eyre::Report>> + 'run,
{
    #[allow(clippy::await_holding_refcell_ref)]
    async fn run(
        machine: Machine<'run, M>,
        instruction: &'run I,
        context: &'run C,
        input: Inlet<'run, Entry>,
    ) -> Result<Self::Output> {
        input();
        Message::prepare(&mut machine.borrow_mut(), instruction, context)
            .await
            .map(Prepared)
            .map_err(Into::into)
    }
}

impl<'run, M: 'run, I: 'run, C: ?Sized + 'run, F: 'run> Operation<'run, M, I, C, Entry>
    for AsyncBuildAt<F>
where
    M: AsyncBuildMessage<F, I, C, Message: 'run, Error: Into<eyre::Report>>,
{
    #[allow(clippy::await_holding_refcell_ref)]
    async fn run(
        machine: Machine<'run, M>,
        instruction: &'run I,
        context: &'run C,
        input: Inlet<'run, Entry>,
    ) -> Result<Self::Output> {
        input();
        machine
            .borrow_mut()
            .build_message(instruction, context)
            .await
            .map(Prepared)
            .map_err(Into::into)
    }
}

impl<'run, M: 'run, I: 'run, C: ?Sized + 'run, F: 'run, Message: 'run>
    Operation<'run, M, I, C, Prepared<Message>> for AsyncExecuteAt<F>
where
    M: Field<F>,
    M::Child: AsyncExecute<I, Message = Message, Effect: 'run, Error: Into<eyre::Report>>,
{
    #[allow(clippy::await_holding_refcell_ref)]
    async fn run(
        machine: Machine<'run, M>,
        instruction: &'run I,
        _: &'run C,
        input: Inlet<'run, Prepared<Message>>,
    ) -> Result<Self::Output> {
        let Prepared(message) = input();
        machine
            .borrow_mut()
            .get_mut()
            .execute(instruction, message)
            .await
            .map_err(Into::into)
    }
}

impl<'run, M: Field<F> + 'run, I: 'run, C: ?Sized + 'run, F: 'run, T: 'run>
    Operation<'run, M, I, C, T> for AsyncApplyAt<F>
where
    M::Child: AsyncApply<T, Effect: 'run, Error: Into<eyre::Report>>,
{
    #[allow(clippy::await_holding_refcell_ref)]
    async fn run(
        machine: Machine<'run, M>,
        _: &'run I,
        _: &'run C,
        input: Inlet<'run, T>,
    ) -> Result<Self::Output> {
        let effect = input();
        machine
            .borrow_mut()
            .get_mut()
            .apply(effect)
            .await
            .map_err(Into::into)
    }
}

impl<'run, M: 'run, I: 'run, C: ?Sized + 'run, S: 'run, D: 'run, T: 'run>
    Operation<'run, M, I, C, T> for AsyncHandleBetween<S, D>
where
    M: AsyncHandleEffect<S, D, T, C, Effect: 'run>,
{
    #[allow(clippy::await_holding_refcell_ref)]
    async fn run(
        machine: Machine<'run, M>,
        _: &'run I,
        context: &'run C,
        input: Inlet<'run, T>,
    ) -> Result<Self::Output> {
        let effect = input();
        machine.borrow_mut().handle_effect(effect, context).await
    }
}
