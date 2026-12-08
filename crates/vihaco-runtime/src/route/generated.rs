// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Bridge between the checked builder and code emitted by the route macro.

use std::marker::PhantomData;

use crate::{
    Apply, BuildMessage, Execute, Field, HandleEffect, ReusableMessageRecipe, eyre::Result,
};

use super::{
    CompiledTopology, FuturePath, Route, RouteDeclaration, RoutePolicy, StaticPath,
    SynchronousPath, Topology,
    builder::TypeMarker,
    inspection::Inspect,
    payload::{Entry, Payload},
};

pub use super::WorkHandle;
pub use super::compiled::CompiledTag;

pub trait Descriptor {
    const TOPOLOGY: &'static CompiledTopology;
}

#[allow(async_fn_in_trait)]
pub trait Body<M, I, C: ?Sized>: Descriptor {
    type Output;

    async fn run<Q: RoutePolicy>(
        machine: &mut M,
        instruction: &I,
        context: &C,
        policy: &Q,
    ) -> Result<Self::Output>;
}

pub trait SyncBody<M, I, C: ?Sized>: Descriptor {
    type Output;

    fn run(machine: &mut M, instruction: &I, context: &C) -> Result<Self::Output>;
}

pub struct Declaration<D, B>(TypeMarker<(D, B)>);

impl<D, B> Declaration<D, B> {
    pub fn new(_: impl FnOnce() -> D, _: B) -> Self {
        Self(PhantomData)
    }
}

impl<I, M, C: ?Sized, D, B> RouteDeclaration<I, M, C> for Declaration<D, B>
where
    D: RouteDeclaration<I, M, C>,
    B: Descriptor,
{
    type Path = Path<D::Path, B>;

    fn finish(self) -> Route<I, Self::Path, M, C> {
        Route(PhantomData, PhantomData)
    }

    fn registered_topology(&self) -> Topology {
        B::TOPOLOGY.inspection(true)
    }
}

pub struct Path<P, B>(TypeMarker<(P, B)>);

impl<P, B: Descriptor> Inspect for Path<P, B> {
    fn topology() -> Topology {
        B::TOPOLOGY.inspection(false)
    }
}

impl<P, B: Descriptor> StaticPath for Path<P, B> {
    const COMPILED: &'static CompiledTopology = B::TOPOLOGY;
}

impl<M, I, C: ?Sized, P, B> FuturePath<M, I, C> for Path<P, B>
where
    P: Payload<M, I, C, Entry>,
    B: Body<M, I, C, Output = P::Output>,
{
    type Output = P::Output;

    async fn drive<Q: RoutePolicy>(
        machine: &mut M,
        instruction: &I,
        context: &C,
        policy: &Q,
    ) -> Result<Self::Output> {
        B::run(machine, instruction, context, policy).await
    }
}

impl<M, I, C: ?Sized, P, B> SynchronousPath<M, I, C> for Path<P, B>
where
    P: Payload<M, I, C, Entry>,
    B: SyncBody<M, I, C, Output = P::Output>,
{
    type Output = P::Output;

    #[inline]
    fn execute(machine: &mut M, instruction: &I, context: &C) -> Result<Self::Output> {
        B::run(machine, instruction, context)
    }
}

pub fn prepare<M, F, I, C: ?Sized, Message>(
    machine: &mut M,
    instruction: &I,
    context: &C,
) -> Result<Message>
where
    Message: ReusableMessageRecipe<M, F, I, C>,
{
    Message::prepare(machine, instruction, context)
}

pub fn build<M, F, I, C: ?Sized, Message>(
    machine: &mut M,
    instruction: &I,
    context: &C,
) -> Result<Message>
where
    M: BuildMessage<F, I, C, Message>,
{
    machine.build_message(instruction, context)
}

pub fn handle<M, Source, Dest, C: ?Sized, Input>(
    machine: &mut M,
    input: Input,
    context: &C,
) -> Result<<M as HandleEffect<Source, Dest, Input, C>>::Effect>
where
    M: HandleEffect<Source, Dest, Input, C>,
{
    machine.handle_effect(input, context)
}

pub fn execute<M, F, I, Message>(
    machine: &mut M,
    instruction: &I,
    message: Message,
) -> Result<<M::Child as Execute<I>>::Effect>
where
    M: Field<F>,
    M::Child: Execute<I, Message = Message, Error: Into<crate::eyre::Report>>,
{
    <M as Field<F>>::get_mut(machine)
        .execute(instruction, message)
        .map_err(Into::into)
}

pub fn apply<M, F, Input>(
    machine: &mut M,
    input: Input,
) -> Result<<M::Child as Apply<Input>>::Effect>
where
    M: Field<F>,
    M::Child: Apply<Input, Error: Into<crate::eyre::Report>>,
{
    <M as Field<F>>::get_mut(machine)
        .apply(input)
        .map_err(Into::into)
}

pub fn duplicate<T: Clone>(input: T) -> (T, T) {
    (input.clone(), input)
}

pub use super::future::join_branches;
