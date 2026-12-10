// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Machine author code. Playback acceptance and the later waits are separate routes.

use vihaco_runtime::{HandleEffect, NoMessage, eyre::Result, route::*};
use vihaco_stdlib::instruction_routes;

use super::{
    backend::{After, Backend, Event, Receive},
    machine::{Machine, PortField, execute_control},
    port::{
        Mark, MarkReached, Play, PlayRequest, ProcessRequest, ProcessSample, ReadReply, ReadSample,
        Recv, Reply, Sample, SampleRequest,
    },
};

#[route(compile)]
pub(crate) fn play() -> impl RouteDeclaration<Play, Machine, Backend> {
    step_graph::<Play>()
        .begin(prepare_message_at::<PortField, NoMessage>())
        .then(execute_instruction_at::<PortField>())
        .then(handle_effect_at::<PortField>())
}

#[route(compile)]
pub(crate) fn mark() -> impl RouteDeclaration<Mark, Machine, Backend> {
    step_graph::<Mark>()
        .begin(prepare_message_at::<PortField, NoMessage>())
        .then(execute_instruction_at::<PortField>())
        .then(handle_effect_at::<PortField>())
}

#[route(compile)]
pub(crate) fn read_sample() -> impl RouteDeclaration<ReadSample, Machine, Backend> {
    step_graph::<ReadSample>()
        .begin(prepare_message_at::<PortField, NoMessage>())
        .then(execute_instruction_at::<PortField>())
        .then(handle_effect_at::<PortField>())
        .then(await_work())
        .then(apply_effect_at::<PortField>())
}

#[route(compile)]
pub(crate) fn process_sample() -> impl RouteDeclaration<ProcessSample, Machine, Backend> {
    step_graph::<ProcessSample>()
        .begin(prepare_message_at::<PortField, NoMessage>())
        .then(execute_instruction_at::<PortField>())
        .then(handle_effect_at::<PortField>())
        .then(await_work())
        .then(handle_effect_at::<PortField>())
        .then(await_work())
}

#[route(compile)]
pub(crate) fn recv() -> impl RouteDeclaration<Recv, Machine, Backend> {
    step_graph::<Recv>()
        .begin(prepare_message_at::<PortField, NoMessage>())
        .then(execute_instruction_at::<PortField>())
        .then(handle_effect_at::<PortField>())
        .then(await_work())
        .then(handle_effect_at::<PortField>())
}

instruction_routes! {
    for super::machine::Machine {
        context = Backend;
        port::playback::Play => play,
        port::playback::Mark => mark,
        port::playback::ReadSample => read_sample,
        port::playback::ProcessSample => process_sample,
        port::playback::Recv => recv,
        control execution::* => execute_control,
    }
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
        vihaco_runtime::PushStack::push(vihaco_runtime::HasProgram::program_mut(self), value);
        backend.record(Event::ReplyRead(value));
        Ok(())
    }
}
