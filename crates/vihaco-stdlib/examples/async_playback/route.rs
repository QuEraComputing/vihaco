// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Machine author code. Playback acceptance and the later waits are separate routes.

use vihaco_runtime::{HandleEffect, NoMessage, eyre::Result, instruction_pat, route::*};
use vihaco_stdlib::execution_state::FetchedInstruction;

use super::{
    backend::{After, Backend, Event, Receive},
    machine::{Instruction, Machine, PortField, Program},
    port::{
        Mark, MarkReached, Play, PlayRequest, ProcessRequest, ProcessSample, ReadReply, ReadSample,
        Recv, Reply, Sample, SampleRequest,
    },
};

#[static_route(compile)]
pub(crate) fn play()
-> impl RouteDeclaration<Play, Machine, Backend, Path: FuturePath<Machine, Play, Backend, Output = ()>>
{
    step_graph::<Play>()
        .begin(prepare_message_at::<PortField, NoMessage>())
        .then(execute_instruction_at::<PortField>())
        .then(handle_effect_at::<PortField>())
}

#[static_route(compile)]
pub(crate) fn mark()
-> impl RouteDeclaration<Mark, Machine, Backend, Path: FuturePath<Machine, Mark, Backend, Output = ()>>
{
    step_graph::<Mark>()
        .begin(prepare_message_at::<PortField, NoMessage>())
        .then(execute_instruction_at::<PortField>())
        .then(handle_effect_at::<PortField>())
}

#[static_route(compile)]
pub(crate) fn read_sample() -> impl RouteDeclaration<
    ReadSample,
    Machine,
    Backend,
    Path: FuturePath<Machine, ReadSample, Backend, Output = ()>,
> {
    step_graph::<ReadSample>()
        .begin(prepare_message_at::<PortField, NoMessage>())
        .then(execute_instruction_at::<PortField>())
        .then(handle_effect_at::<PortField>())
        .then(await_work())
        .then(apply_effect_at::<PortField>())
}

#[static_route(compile)]
pub(crate) fn process_sample() -> impl RouteDeclaration<
    ProcessSample,
    Machine,
    Backend,
    Path: FuturePath<Machine, ProcessSample, Backend, Output = ()>,
> {
    step_graph::<ProcessSample>()
        .begin(prepare_message_at::<PortField, NoMessage>())
        .then(execute_instruction_at::<PortField>())
        .then(handle_effect_at::<PortField>())
        .then(await_work())
        .then(handle_effect_at::<PortField>())
        .then(await_work())
}

#[static_route(compile)]
pub(crate) fn recv()
-> impl RouteDeclaration<Recv, Machine, Backend, Path: FuturePath<Machine, Recv, Backend, Output = ()>>
{
    step_graph::<Recv>()
        .begin(prepare_message_at::<PortField, NoMessage>())
        .then(execute_instruction_at::<PortField>())
        .then(handle_effect_at::<PortField>())
        .then(await_work())
        .then(handle_effect_at::<PortField>())
}

// Match the generated instruction aggregate and lend each leaf to its route.
macro_rules! get_route_for {
    ($($instruction:ident => $route:ident),+ $(,)?) => {
        impl Machine {
            pub(crate) fn get_route_for<'a>(
                fetched: FetchedInstruction<'a, Instruction>,
                program: &'a Program,
            ) -> impl AsyncFnOnce(&mut Self, &Backend) -> Result<()> + 'a {
                async move |machine: &mut Self, backend: &Backend| {
                    match fetched.instruction() {
                        $(instruction_pat!(port::playback::$instruction(instruction) in Instruction) => {
                            fetched.run_route(machine, async |machine| {
                                $route().finish().run_future(machine, instruction, backend, &()).await
                            }).await
                        }),+
                        _ => fetched.dispatch(machine, program),
                    }
                }
            }
        }
    };
}

get_route_for! {
    Play => play,
    Mark => mark,
    ReadSample => read_sample,
    ProcessSample => process_sample,
    Recv => recv,
}

pub(crate) struct ProcessedSample(u64);

impl HandleEffect<PortField, PortField, PlayRequest, Backend> for Machine {
    type Effect = ();

    fn handle_effect(&mut self, request: PlayRequest, backend: &Backend) -> Result<()> {
        backend.accept(request.duration, request.sample)
    }
}

impl HandleEffect<PortField, PortField, MarkReached, Backend> for Machine {
    type Effect = ();

    fn handle_effect(&mut self, _: MarkReached, backend: &Backend) -> Result<()> {
        backend.record(Event::Mark);
        Ok(())
    }
}

impl HandleEffect<PortField, PortField, SampleRequest, Backend> for Machine {
    type Effect = Receive<Sample>;

    fn handle_effect(&mut self, _: SampleRequest, backend: &Backend) -> Result<Self::Effect> {
        Ok(backend.receive_sample())
    }
}

impl HandleEffect<PortField, PortField, ProcessRequest, Backend> for Machine {
    type Effect = After<ProcessedSample>;

    fn handle_effect(
        &mut self,
        ProcessRequest(value): ProcessRequest,
        backend: &Backend,
    ) -> Result<Self::Effect> {
        backend.after(5, ProcessedSample(value))
    }
}

impl HandleEffect<PortField, PortField, ProcessedSample, Backend> for Machine {
    type Effect = After<()>;

    fn handle_effect(
        &mut self,
        ProcessedSample(value): ProcessedSample,
        backend: &Backend,
    ) -> Result<Self::Effect> {
        let cleanup = backend.after(5, ())?;
        backend.send_reply(value);
        Ok(cleanup)
    }
}

impl HandleEffect<PortField, PortField, ReadReply, Backend> for Machine {
    type Effect = Receive<Reply>;

    fn handle_effect(&mut self, _: ReadReply, backend: &Backend) -> Result<Self::Effect> {
        Ok(backend.receive_reply())
    }
}

impl HandleEffect<PortField, PortField, Reply, Backend> for Machine {
    type Effect = ();

    fn handle_effect(&mut self, Reply(value): Reply, backend: &Backend) -> Result<()> {
        backend.record(Event::ReplyRead(value));
        Ok(())
    }
}
