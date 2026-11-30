// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

#![cfg(feature = "derive")]

use std::future::ready;
use std::task::{Context, Poll, Waker};
use vihaco_runtime::{
    Apply, AsyncApply, AsyncBuildMessage, AsyncHandleEffect, AsyncReusableMessageRecipe, Field,
    HandleEffect, composite, field,
};

struct Capture;
struct Input(i32);
struct Reading(i32);

#[derive(Default)]
struct Recorder(i32);

impl Apply<Reading> for Recorder {
    type Effect = i32;
    type Error = eyre::Report;

    fn apply(&mut self, reading: Reading) -> eyre::Result<i32> {
        let prev = self.0;
        self.0 = reading.0;
        eyre::ensure!(reading.0 >= 0, "negative reading");
        Ok(prev)
    }
}

impl AsyncApply<Reading> for Recorder {
    type Effect = i32;
    type Error = eyre::Report;

    fn apply(&mut self, reading: Reading) -> impl Future<Output = eyre::Result<i32>> + 'static {
        ready(Apply::apply(self, reading))
    }
}

#[composite]
#[derive(Default)]
struct Machine {
    source: i32,
    records: Recorder,
}

type Source = field!(Machine::source);
type Records = field!(Machine::records);

impl<Parent: Field<Source, Child = i32>> AsyncReusableMessageRecipe<Parent, Source, Capture, i32>
    for Input
{
    type Error = eyre::Report;

    fn prepare(
        parent: &mut Parent,
        _: &Capture,
        offset: &i32,
    ) -> impl Future<Output = eyre::Result<Self>> + 'static {
        ready(Ok(Self(*parent.get() + offset)))
    }
}

impl AsyncBuildMessage<Source, Capture, i32> for Machine {
    type Message = Input;
    type Error = eyre::Report;

    fn build_message(
        &mut self,
        instruction: &Capture,
        offset: &i32,
    ) -> impl Future<Output = eyre::Result<Input>> + 'static {
        Input::prepare(self, instruction, offset)
    }
}

impl HandleEffect<Source, Records, Reading> for Machine {
    type Effect = i32;

    fn handle_effect(&mut self, effect: Reading, _: &()) -> eyre::Result<i32> {
        self.source += 1;
        Apply::apply(&mut self.records, effect)
    }
}

impl AsyncHandleEffect<Source, Records, Reading> for Machine {
    type Effect = i32;

    fn handle_effect(
        &mut self,
        effect: Reading,
        _: &(),
    ) -> impl Future<Output = eyre::Result<i32>> + 'static {
        self.source += 1;
        AsyncApply::apply(&mut self.records, effect)
    }
}

fn finish<T>(future: impl Future<Output = T>) -> T {
    match std::pin::pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("fixture future must be ready"),
    }
}

#[test]
fn authoring_hooks_return_owned_work_and_preserve_effect_errors() -> eyre::Result<()> {
    let mut machine = Machine::default();
    let work = machine.build_message(&Capture, &7);
    machine.source = 1;
    let Input(message) = finish(work)?;
    assert_eq!(message, 7);

    assert_eq!(
        HandleEffect::handle_effect(&mut machine, Reading(message), &())?,
        0
    );
    let work = AsyncHandleEffect::handle_effect(&mut machine, Reading(8), &());
    assert_eq!(machine.source, 3);
    assert_eq!(finish(work)?, message);
    let work = AsyncHandleEffect::handle_effect(&mut machine, Reading(-2), &());
    assert_eq!(finish(work).unwrap_err().to_string(), "negative reading");
    assert_eq!(machine.source, 4);
    assert_eq!(machine.records.0, -2);
    Ok(())
}
