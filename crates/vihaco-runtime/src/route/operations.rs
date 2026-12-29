// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use std::{any::type_name, marker::PhantomData};

use crate::{Apply, BuildMessage, Execute, Field, HandleEffect, ReusableMessageRecipe};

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
    /// Prepares a message using the composite's message builder.
    build_message_at => BuildAt<F, Message>,
    NoInstruction, PreserveOrigin, "build message"
);
field_operation!(
    /// Executes the prepared instruction at the selected field.
    execute_instruction_at => ExecuteAt<F>,
    OneInstruction, EmitsFrom<F>, "execute instruction"
);
field_operation!(
    /// Applies an effect at the selected field and forwards its output.
    apply_effect_at => ApplyAt<F>,
    NoInstruction, EmitsFrom<F>, "apply effect"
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

impl<M, I, C: ?Sized, F, Message> Payload<M, I, C, Entry> for BuildAt<F, Message>
where
    M: BuildMessage<F, I, C, Message>,
{
    type Output = Prepared<Message>;
}

impl<M, I, C: ?Sized, F, Message> Payload<M, I, C, Prepared<Message>> for ExecuteAt<F>
where
    M: Field<F>,
    M::Child: Execute<I, Message = Message>,
{
    type Output = <M::Child as Execute<I>>::Effect;
}

impl<M, I, C: ?Sized, F, E> Payload<M, I, C, E> for ApplyAt<F>
where
    M: Field<F>,
    M::Child: Apply<E>,
{
    type Output = <M::Child as Apply<E>>::Effect;
}

impl<M: Field<F>, I, C: ?Sized, F, E> Payload<M, I, C, E> for AttributeTo<F> {
    type Output = E;
}

pub struct HandleAt<D>(PhantomData<fn() -> D>);
pub struct HandleBetween<S, D>(PhantomData<fn() -> (S, D)>);

/// Selects composite effect policy using the incoming origin and destination.
pub fn handle_effect_at<D>() -> NodePlan<HandleAt<D>, NoInstruction, BindOrigin> {
    node()
}

impl<S, D> ResolveOperation<HandleAt<D>, FieldOrigin<S>> for BindOrigin {
    type Operation = HandleBetween<S, D>;
    type Origin = FieldOrigin<D>;
}

impl<S, D> Label for HandleBetween<S, D> {
    const LABEL: &'static str = "handle composite effect";

    fn source_field() -> Option<&'static str> {
        Some(type_name::<S>())
    }

    fn field() -> Option<&'static str> {
        Some(type_name::<D>())
    }
}

impl<M: HandleEffect<S, D, E, C>, I, C: ?Sized, S, D, E> Payload<M, I, C, E>
    for HandleBetween<S, D>
{
    type Output = M::Effect;
}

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

/// Declares the payload a pending-work handle supplies when it completes.
///
/// Used during route declaration to check the outgoing payload type.
pub trait WorkHandle {
    /// Value delivered on successful completion.
    type Output;
}

pub struct AwaitWork;

/// Declares a wait for a [WorkHandle], carrying the input's field origin forward.
pub fn await_work() -> NodePlan<AwaitWork> {
    node()
}

impl Label for AwaitWork {
    const LABEL: &'static str = "await completion";
}

impl<M, I, C: ?Sized, H: WorkHandle> Payload<M, I, C, H> for AwaitWork {
    type Output = H::Output;
}
