// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use vihaco_runtime::{Field, component, composite, dialect};

mod owner {
    use super::*;

    #[dialect]
    pub mod control { #[instruction] pub struct Stop; }

    #[component]
    #[instructions { control }]
    pub struct Cpu;

    impl vihaco_runtime::Execute<control::Stop> for Cpu {
        type Message = ();
        type Effect = ();
        type Error = std::convert::Infallible;

        fn execute(&mut self, _: &control::Stop, _: ()) -> Result<(), Self::Error> {
            Ok(())
        }
    }

    #[composite]
    pub struct Machine {
        #[device(1)]
        cpu: Cpu,
    }

    #[allow(private_interfaces)]
    pub fn marker() -> __vihaco_fields_Machine::__markers::cpu {
        __vihaco_fields_Machine::__markers::cpu
    }
}

fn project<F>(_: F, machine: &mut owner::Machine) where owner::Machine: Field<F> {
    let _ = <owner::Machine as Field<F>>::get_mut(machine);
}

fn leaks_inferred_marker(machine: &mut owner::Machine) {
    project(owner::marker(), machine);
}

fn main() {}
