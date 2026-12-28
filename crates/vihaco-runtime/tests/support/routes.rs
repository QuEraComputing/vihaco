// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

#![allow(dead_code)]

use std::convert::Infallible;

use vihaco_runtime::{
    Apply, BuildMessage, Execute, HandleEffect, NoMessage, ReusableMessageRecipe, Step, component,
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

pub struct StartWork;

impl Execute<StartWork> for Cpu {
    type Message = Message;
    type Effect = Pending;
    type Error = Infallible;

    fn execute(&mut self, _: &StartWork, _: Message) -> Result<Pending, Infallible> {
        Ok(Pending)
    }
}

impl BuildMessage<CpuField, StartWork, str> for Machine {
    fn build_message(&mut self, instruction: &StartWork, context: &str) -> Result<Message> {
        Message::prepare(self, instruction, context)
    }
}

impl ReusableMessageRecipe<Machine, CpuField, StartWork, str> for Message {
    fn prepare(_: &mut Machine, _: &StartWork, _: &str) -> Result<Self> {
        Ok(Message)
    }
}

pub struct Pending;
impl WorkHandle for Pending {
    type Output = u32;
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

impl Apply<u16> for Relay {
    type Effect = u64;
    type Error = Infallible;

    fn apply(&mut self, value: u16) -> Result<u64, Infallible> {
        Ok(u64::from(value))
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
