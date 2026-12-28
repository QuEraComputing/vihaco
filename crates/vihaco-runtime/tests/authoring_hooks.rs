// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

#![cfg(feature = "derive")]

use vihaco_runtime::{
    Apply, BuildMessage, Field, HandleEffect, ReusableMessageRecipe, composite, field,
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

#[composite]
#[derive(Default)]
struct Machine {
    source: i32,
    records: Recorder,
}

type Source = field!(Machine::source);
type Records = field!(Machine::records);

impl<Parent: Field<Source, Child = i32>> ReusableMessageRecipe<Parent, Source, Capture, i32>
    for Input
{
    fn prepare(parent: &mut Parent, _: &Capture, offset: &i32) -> eyre::Result<Self> {
        Ok(Self(*parent.get() + offset))
    }
}

impl BuildMessage<Source, Capture, i32, Input> for Machine {
    fn build_message(&mut self, instruction: &Capture, offset: &i32) -> eyre::Result<Input> {
        Input::prepare(self, instruction, offset)
    }
}

impl HandleEffect<Source, Records, Reading> for Machine {
    type Effect = i32;

    fn handle_effect(&mut self, effect: Reading, _: &()) -> eyre::Result<i32> {
        self.source += 1;
        self.records.apply(effect)
    }
}

#[test]
fn authoring_hooks_prepare_input_and_preserve_effect_errors() -> eyre::Result<()> {
    let mut machine = Machine {
        source: 1,
        ..Machine::default()
    };
    let Input(message) = machine.build_message(&Capture, &7)?;
    assert_eq!(message, 8);

    assert_eq!(machine.handle_effect(Reading(message), &())?, 0);
    assert_eq!(machine.handle_effect(Reading(9), &())?, message);
    assert_eq!(machine.source, 3);
    let error = machine.handle_effect(Reading(-2), &()).unwrap_err();
    assert_eq!(error.to_string(), "negative reading");
    assert_eq!(machine.source, 4);
    assert_eq!(machine.records.0, -2);
    Ok(())
}
