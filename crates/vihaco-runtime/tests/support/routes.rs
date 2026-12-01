// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

#![allow(dead_code)]

use std::convert::Infallible;

use vihaco_runtime::{
    Apply, AsyncApply, AsyncBuildMessage, AsyncExecute, AsyncHandleEffect,
    AsyncReusableMessageRecipe, BuildMessage, Execute, HandleEffect, NoMessage, Step, component,
    composite, dialect, eyre::Result, field, route::WorkHandle,
};

#[dialect]
mod control {
    #[instruction]
    pub struct Issue;
}

pub use control::Issue;

#[component]
#[instructions { control }]
pub struct Cpu;

pub struct Relay;
pub struct Sink;
pub struct Message;

#[composite]
pub struct Machine {
    #[device(1)]
    pub(super) cpu: Cpu,
    pub(super) relay: Relay,
    pub(super) sink: Sink,
}

pub(super) type CpuField = field!(Machine::cpu);
pub(super) type RelayField = field!(Machine::relay);
pub(super) type SinkField = field!(Machine::sink);

impl Step<CpuField, Issue> for Machine {
    fn step(&mut self, instruction: &Issue, _: &()) -> Result<()> {
        let effect = Execute::execute(&mut self.cpu, instruction, NoMessage::new())?;
        Apply::apply(&mut self.sink, effect)?;
        Ok(())
    }
}

impl Execute<Issue> for Cpu {
    type Message = NoMessage;
    type Effect = u32;
    type Error = Infallible;

    fn execute(&mut self, _: &Issue, _: NoMessage) -> Result<u32, Infallible> {
        Ok(0)
    }
}

impl AsyncExecute<Issue> for Cpu {
    type Message = Message;
    type Effect = Pending;
    type Error = Infallible;

    async fn execute(&mut self, _: &Issue, _: Message) -> Result<Pending, Infallible> {
        Ok(Pending)
    }
}

impl BuildMessage<CpuField, Issue, str, Message> for Machine {
    fn build_message(&mut self, _: &Issue, _: &str) -> Result<Message> {
        Ok(Message)
    }
}

impl AsyncBuildMessage<CpuField, Issue, str> for Machine {
    type Message = NoMessage;
    type Error = Infallible;

    fn build_message(
        &mut self,
        _: &Issue,
        _: &str,
    ) -> impl Future<Output = Result<NoMessage, Infallible>> + 'static {
        std::future::ready(Ok(NoMessage::new()))
    }
}

impl AsyncReusableMessageRecipe<Machine, CpuField, Issue, str> for Message {
    type Error = Infallible;

    fn prepare(
        _: &mut Machine,
        _: &Issue,
        _: &str,
    ) -> impl Future<Output = Result<Self, Infallible>> + 'static {
        std::future::ready(Ok(Message))
    }
}

pub struct Pending;
impl WorkHandle for Pending {
    type Output = u32;

    fn wait(self) -> impl Future<Output = Result<u32>> + 'static {
        std::future::ready(Ok(0))
    }
}

impl Apply<u32> for Relay {
    type Effect = (u16, u8);
    type Error = Infallible;

    fn apply(&mut self, effect: u32) -> Result<Self::Effect, Infallible> {
        Ok((effect as u16, effect as u8))
    }
}

macro_rules! consume {
    ($($payload:ty),+ $(,)?) => {
        $(impl Apply<$payload> for Sink {
            type Effect = ();
            type Error = Infallible;

            fn apply(&mut self, _: $payload) -> Result<(), Infallible> {
                Ok(())
            }
        })+
    };
}

consume!(u32, u16, u8, ());

impl AsyncApply<u16> for Relay {
    type Effect = u64;
    type Error = Infallible;

    fn apply(&mut self, value: u16) -> impl Future<Output = Result<u64, Infallible>> + 'static {
        std::future::ready(Ok(u64::from(value)))
    }
}

impl HandleEffect<CpuField, RelayField, u32, str> for Machine {
    type Effect = u32;

    fn handle_effect(&mut self, effect: u32, _: &str) -> Result<Self::Effect> {
        Ok(effect)
    }
}

impl HandleEffect<RelayField, SinkField, u32, str> for Machine {
    type Effect = ();

    fn handle_effect(&mut self, _: u32, _: &str) -> Result<()> {
        Ok(())
    }
}

impl HandleEffect<RelayField, SinkField, (u64, u8), str> for Machine {
    type Effect = ();

    fn handle_effect(&mut self, _: (u64, u8), _: &str) -> Result<()> {
        Ok(())
    }
}

impl AsyncHandleEffect<CpuField, RelayField, u32, str> for Machine {
    type Effect = u32;

    fn handle_effect(
        &mut self,
        effect: u32,
        _: &str,
    ) -> impl Future<Output = Result<u32>> + 'static {
        std::future::ready(Ok(effect))
    }
}
