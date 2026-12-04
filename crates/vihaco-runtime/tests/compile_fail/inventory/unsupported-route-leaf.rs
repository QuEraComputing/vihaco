// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use vihaco_runtime::{Execute, HasInstructionSet, component, composite, dialect, field};

#[dialect]
mod control {
    #[instruction]
    pub struct Halt;
}

#[component]
#[instructions { control }]
struct Cpu;

impl Execute<control::Halt> for Cpu {
    type Message = ();
    type Effect = ();
    type Error = std::convert::Infallible;

    fn execute(&mut self, _: &control::Halt, _: ()) -> Result<(), Self::Error> {
        Ok(())
    }
}

#[composite]
struct Empty {}

#[composite]
struct Machine {
    #[device(0)]
    cpu: Cpu,
    #[device(1)]
    empty: Empty,
}

fn main() {
    let _ = Machine::instruction_at::<field!(Machine::empty)>().build(control::Halt);
}
