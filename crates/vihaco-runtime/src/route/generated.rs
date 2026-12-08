// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Bridge between the checked builder and code emitted by the route macro.

use std::marker::PhantomData;

use crate::{Apply, Execute, Field, ReusableMessageRecipe, eyre::Result};

use super::{
    FuturePath, Route, RouteDeclaration, RoutePolicy, StaticPath, Topology,
    builder::TypeMarker,
    compiled::Fragment,
    inspection::{Describe, Incoming},
};

pub use super::WorkHandle;

#[allow(async_fn_in_trait)]
pub trait Body<M, I, C: ?Sized> {
    type Output;
    const NODES: usize;
    const EDGES: &'static [(usize, usize)];
    const CONTROLS: &'static [(usize, usize)];

    async fn run<Q: RoutePolicy>(
        machine: &mut M,
        instruction: &I,
        context: &C,
        policy: &Q,
    ) -> Result<Self::Output>;
}

pub struct Declaration<D, B>(D, TypeMarker<B>);

impl<D, B> Declaration<D, B> {
    pub fn new(declaration: D, _: B) -> Self {
        Self(declaration, PhantomData)
    }
}

impl<I, M, C: ?Sized, D, B> RouteDeclaration<I, M, C> for Declaration<D, B>
where
    D: RouteDeclaration<I, M, C>,
{
    type Path = Path<D::Path, B>;

    fn finish(self) -> Route<I, Self::Path, M, C> {
        Route(PhantomData, PhantomData)
    }

    fn registered_topology(&self) -> Topology {
        self.0.registered_topology()
    }
}

pub struct Path<P, B>(TypeMarker<(P, B)>);

impl<P: Describe, B> Describe for Path<P, B> {
    fn describe(
        from: Incoming,
        topology: &mut Topology,
        names: &mut impl Iterator<Item = &'static str>,
    ) -> usize {
        P::describe(from, topology, names)
    }
}

impl<P: StaticPath, B> StaticPath for Path<P, B> {
    const FRAGMENT: Fragment = P::FRAGMENT;
}

impl<M, I, C: ?Sized, P, B> FuturePath<M, I, C> for Path<P, B>
where
    P: FuturePath<M, I, C>,
    B: Body<M, I, C, Output = P::Output>,
{
    type Output = P::Output;

    async fn drive<Q: RoutePolicy>(
        machine: &mut M,
        instruction: &I,
        context: &C,
        policy: &Q,
    ) -> Result<Self::Output> {
        const {
            P::COMPILED.verify_compiled_body(B::NODES, B::EDGES, B::CONTROLS);
            assert!(
                Q::ANNOTATED_SITES_ONLY,
                "the compiled route requires a policy that gates only annotated sites"
            );
        }
        B::run(machine, instruction, context, policy).await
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

pub async fn admit(policy: &impl RoutePolicy, node: usize) {
    std::future::poll_fn(|cx| policy.poll_stage(super::NodeId(node), cx)).await;
}

pub async fn deliver(policy: &impl RoutePolicy, edge: usize) {
    std::future::poll_fn(|cx| policy.poll_delivery(super::EdgeId(edge), cx)).await;
}

pub use super::future::join_branches;
