// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Leaf operations used by the builder's payload and origin checks.
//!
//! For example, preparing a message produces `Prepared<Message>`. The
//! execution leaf accepts that input when the selected child implements
//! `Execute<I, Message = Message>`; its associated effect becomes the next
//! leaf's input. Origin is tracked separately: `attribute_to` changes which
//! field a handler sees as the source while forwarding the same payload type.

use std::{any::type_name, marker::PhantomData};

use crate::{
    Apply, AsyncApply, AsyncBuildMessage, AsyncExecute, AsyncHandleEffect,
    AsyncReusableMessageRecipe, BuildMessage, Execute, Field, HandleEffect, ReusableMessageRecipe,
};

use super::{
    annotations::Unannotated,
    builder::{
        BindOrigin, EmitsFrom, FieldOrigin, Fork, NoInstruction, Node, NodePlan, OneInstruction,
        PreserveOrigin, ResolveOperation, node, split_with,
    },
    inspection::Label,
    payload::{Entry, Payload, Prepared},
};

macro_rules! field_operation {
    ($(#[$doc:meta])* $constructor:ident => $operation:ident<$field:ident $(, $parameter:ident)?>,
     $count:ty, $origin:ty, $label:literal) => {
        pub struct $operation<$field $(, $parameter)?>(PhantomData<fn() -> ($field, $($parameter)?)>);

        $(#[$doc])*
        pub fn $constructor<$field $(, $parameter)?>() -> NodePlan<
            $operation<$field $(, $parameter)?>, $count, $origin
        > {
            node()
        }

        impl<$field $(, $parameter)?> Label for $operation<$field $(, $parameter)?> {
            const LABEL: &'static str = $label;

            fn field() -> Option<&'static str> {
                Some(type_name::<$field>())
            }
        }
    };
}

field_operation!(
    /// Prepares a message using a reusable recipe.
    prepare_message_at => PrepareAt<F, Message>,
    NoInstruction, PreserveOrigin, "prepare message"
);
field_operation!(
    /// Prepares a message using an asynchronous reusable recipe.
    async_prepare_message_at => AsyncPrepareAt<F, Message>,
    NoInstruction, PreserveOrigin, "prepare async message"
);
field_operation!(
    /// Prepares a message using the composite's message builder.
    build_message_at => BuildAt<F, Message>,
    NoInstruction, PreserveOrigin, "build message"
);
field_operation!(
    /// Prepares a message using the composite's asynchronous message builder.
    async_build_message_at => AsyncBuildAt<F>,
    NoInstruction, PreserveOrigin, "build async message"
);
field_operation!(
    /// Executes the prepared instruction at the selected field.
    execute_instruction_at => ExecuteAt<F>,
    OneInstruction, EmitsFrom<F>, "execute instruction"
);
field_operation!(
    /// Executes the prepared instruction asynchronously at the selected field.
    execute_async_instruction_at => AsyncExecuteAt<F>,
    OneInstruction, EmitsFrom<F>, "execute async instruction"
);
field_operation!(
    /// Applies an effect at the selected field and forwards its output.
    apply_effect_at => ApplyAt<F>,
    NoInstruction, EmitsFrom<F>, "apply effect"
);
field_operation!(
    /// Applies an effect asynchronously at the selected field and forwards its output.
    async_apply_effect_at => AsyncApplyAt<F>,
    NoInstruction, EmitsFrom<F>, "apply async effect"
);
field_operation!(
    /// Attributes a payload to a field without changing the payload.
    ///
    /// Use this after a join to select the source for a composite effect handler.
    attribute_to => AttributeTo<F>,
    NoInstruction, EmitsFrom<F>, "attribute payload"
);

impl<M, I, C: ?Sized, F, Message> Payload<M, I, C, Entry> for PrepareAt<F, Message>
where
    M: Field<F>,
    Message: ReusableMessageRecipe<M, F, I, C>,
{
    type Output = Prepared<Message>;
}

impl<M, I, C: ?Sized, F, Message> Payload<M, I, C, Entry> for AsyncPrepareAt<F, Message>
where
    M: Field<F>,
    Message: AsyncReusableMessageRecipe<M, F, I, C>,
{
    type Output = Prepared<Message>;
}

impl<M, I, C: ?Sized, F, Message> Payload<M, I, C, Entry> for BuildAt<F, Message>
where
    M: BuildMessage<F, I, C, Message>,
{
    type Output = Prepared<Message>;
}

impl<M, I, C: ?Sized, F> Payload<M, I, C, Entry> for AsyncBuildAt<F>
where
    M: AsyncBuildMessage<F, I, C>,
{
    type Output = Prepared<M::Message>;
}

impl<M, I, C: ?Sized, F, Message> Payload<M, I, C, Prepared<Message>> for ExecuteAt<F>
where
    M: Field<F>,
    M::Child: Execute<I, Message = Message>,
{
    type Output = <M::Child as Execute<I>>::Effect;
}

impl<M, I, C: ?Sized, F, Message> Payload<M, I, C, Prepared<Message>> for AsyncExecuteAt<F>
where
    M: Field<F>,
    M::Child: AsyncExecute<I, Message = Message>,
{
    type Output = <M::Child as AsyncExecute<I>>::Effect;
}

impl<M, I, C: ?Sized, F, E> Payload<M, I, C, E> for ApplyAt<F>
where
    M: Field<F>,
    M::Child: Apply<E>,
{
    type Output = <M::Child as Apply<E>>::Effect;
}

impl<M, I, C: ?Sized, F, E> Payload<M, I, C, E> for AsyncApplyAt<F>
where
    M: Field<F>,
    M::Child: AsyncApply<E>,
{
    type Output = <M::Child as AsyncApply<E>>::Effect;
}

impl<M: Field<F>, I, C: ?Sized, F, E> Payload<M, I, C, E> for AttributeTo<F> {
    type Output = E;
}

// The author names a destination D. Origin resolution supplies the source S
// from the incoming path, and the resolved operation selects the machine's
// handler for (S, D, payload, context). Its result originates at D.
macro_rules! composite_handler {
    ($(#[$doc:meta])* $constructor:ident, $unbound:ident, $resolved:ident,
     $handler:ident, $label:literal) => {
        pub struct $unbound<D>(PhantomData<fn() -> D>);
        pub struct $resolved<S, D>(PhantomData<fn() -> (S, D)>);

        $(#[$doc])*
        pub fn $constructor<D>() -> NodePlan<$unbound<D>, NoInstruction, BindOrigin> {
            node()
        }

        impl<S, D> ResolveOperation<$unbound<D>, FieldOrigin<S>> for BindOrigin {
            type Operation = $resolved<S, D>;
            type Origin = FieldOrigin<D>;
        }

        impl<S, D> Label for $resolved<S, D> {
            const LABEL: &'static str = $label;

            fn source_field() -> Option<&'static str> {
                Some(type_name::<S>())
            }

            fn field() -> Option<&'static str> {
                Some(type_name::<D>())
            }
        }

        impl<M: $handler<S, D, E, C>, I, C: ?Sized, S, D, E> Payload<M, I, C, E>
            for $resolved<S, D>
        {
            type Output = M::Effect;
        }
    };
}

composite_handler!(
    /// Selects composite effect policy using the incoming origin and destination.
    handle_effect_at, HandleAt, HandleBetween, HandleEffect, "handle composite effect"
);
composite_handler!(
    /// Selects asynchronous composite effect policy using the incoming origin and destination.
    async_handle_effect_at, AsyncHandleAt, AsyncHandleBetween, AsyncHandleEffect,
    "handle async composite effect"
);

pub struct Duplicate;

/// Starts a two-branch fork by cloning the input once and moving the original.
pub fn duplicate() -> Fork<Node<Duplicate, Unannotated, NoInstruction>, ()> {
    split_with(node())
}

impl Label for Duplicate {
    const LABEL: &'static str = "duplicate payload";
}

impl<M, I, C: ?Sized, E: Clone> Payload<M, I, C, E> for Duplicate {
    type Output = (E, E);
}

/// A handle that supplies a result when pending work completes.
///
/// [`await_work`] uses the result type as the outgoing route payload.
pub trait WorkHandle {
    /// Value delivered on successful completion.
    type Output;

    /// Returns a future that resolves when the work completes.
    ///
    /// A handle can use the future's drop to request cancellation.
    fn wait(self) -> impl Future<Output = eyre::Result<Self::Output>>;
}

pub struct AwaitWork;

/// Marks where a route may park until a [WorkHandle] completes.
///
/// The handle's output continues along the route and retains the input's field origin.
pub fn await_work() -> NodePlan<AwaitWork> {
    node()
}

impl Label for AwaitWork {
    const LABEL: &'static str = "await completion";
}

impl<M, I, C: ?Sized, H: WorkHandle> Payload<M, I, C, H> for AwaitWork {
    type Output = H::Output;
}
