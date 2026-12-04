// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use vihaco_runtime::{Execute, HasInstructionSet, component, composite, dialect, instruction_pat};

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
struct Machine {
    #[device(0)]
    left: Cpu,
    #[device(1)]
    right: Cpu,
}

fn handle(instruction: <Machine as HasInstructionSet>::Runtime) {
    match instruction {
        instruction_pat!(Machine::left::control::Halt(_)) => {}
    }
}

fn main() {}
