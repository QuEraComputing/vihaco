// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Playback instructions and the component that executes them.

use std::convert::Infallible;

use vihaco_runtime::{
    Apply, Execute, NoMessage, component, dialect,
    eyre::{Result, ensure, eyre},
};

#[dialect]
#[vihaco(crate = ::vihaco_runtime)]
pub(crate) mod playback {
    #[instruction]
    #[pattern = "'play $0 `,` $1"]
    pub struct Play(pub u64, pub u64);

    #[instruction]
    #[pattern = "'mark"]
    pub struct Mark;

    #[instruction]
    #[pattern = "'read_sample"]
    pub struct ReadSample;

    #[instruction]
    #[pattern = "'process_sample"]
    pub struct ProcessSample;

    #[instruction]
    #[pattern = "'recv"]
    pub struct Recv;
}

pub(crate) use playback::{Mark, Play, ProcessSample, ReadSample, Recv};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stream {
    Requester,
    Worker,
}

pub(crate) struct Sample(pub(crate) u64);

pub(crate) struct Reply(pub(crate) u64);

pub(crate) struct PlayRequest {
    pub(crate) duration: u64,
    pub(crate) sample: u64,
}

pub(crate) struct MarkReached;

pub(crate) struct SampleRequest;

pub(crate) struct ProcessRequest(pub(crate) u64);

pub(crate) struct ReadReply;

#[component]
#[vihaco(crate = ::vihaco_runtime)]
#[instructions { playback }]
pub(crate) struct Port {
    pub(super) stream: Stream,
    sample: Option<u64>,
}

impl Port {
    pub(crate) fn new(stream: Stream) -> Self {
        Self {
            stream,
            sample: None,
        }
    }
}

impl Execute<Play> for Port {
    type Message = NoMessage;
    type Effect = PlayRequest;
    type Error = vihaco_runtime::eyre::Report;

    fn execute(&mut self, Play(duration, sample): &Play, _: NoMessage) -> Result<PlayRequest> {
        ensure!(
            self.stream == Stream::Requester,
            "only the requester can submit playback"
        );
        Ok(PlayRequest {
            duration: *duration,
            sample: *sample,
        })
    }
}

impl Execute<Mark> for Port {
    type Message = NoMessage;
    type Effect = MarkReached;
    type Error = Infallible;

    fn execute(&mut self, _: &Mark, _: NoMessage) -> Result<MarkReached, Infallible> {
        Ok(MarkReached)
    }
}

impl Execute<ReadSample> for Port {
    type Message = NoMessage;
    type Effect = SampleRequest;
    type Error = vihaco_runtime::eyre::Report;

    fn execute(&mut self, _: &ReadSample, _: NoMessage) -> Result<Self::Effect> {
        ensure!(
            self.stream == Stream::Worker,
            "only the worker can receive samples"
        );
        Ok(SampleRequest)
    }
}

impl Apply<Sample> for Port {
    type Effect = ();
    type Error = Infallible;

    fn apply(&mut self, Sample(value): Sample) -> Result<(), Infallible> {
        self.sample = Some(value);
        Ok(())
    }
}

impl Execute<ProcessSample> for Port {
    type Message = NoMessage;
    type Effect = ProcessRequest;
    type Error = vihaco_runtime::eyre::Report;

    fn execute(&mut self, _: &ProcessSample, _: NoMessage) -> Result<Self::Effect> {
        let sample = self
            .sample
            .take()
            .ok_or_else(|| eyre!("processing requires a sample"))?;
        let value = sample
            .checked_mul(2)
            .ok_or_else(|| eyre!("processed sample overflow"))?;
        Ok(ProcessRequest(value))
    }
}

impl Execute<Recv> for Port {
    type Message = NoMessage;
    type Effect = ReadReply;
    type Error = vihaco_runtime::eyre::Report;

    fn execute(&mut self, _: &Recv, _: NoMessage) -> Result<Self::Effect> {
        ensure!(
            self.stream == Stream::Requester,
            "only the requester can receive replies"
        );
        Ok(ReadReply)
    }
}
