// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use vihaco_runtime::{Field, component, composite, dialect, field};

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
        #[device(4)]
        pub(in crate::owner) restricted: Cpu,
    }

    impl vihaco_runtime::Step<field!(Machine::restricted), control::Stop> for Machine {
        fn step(&mut self, _: &control::Stop, _: &()) -> vihaco_runtime::eyre::Result<()> {
            Ok(())
        }
    }

    impl vihaco_runtime::Step<field!(Machine::cpu), control::Stop> for Machine {
        fn step(&mut self, _: &control::Stop, _: &()) -> vihaco_runtime::eyre::Result<()> {
            Ok(())
        }
    }
}

mod wrapper {
    use super::*;

    #[composite]
    pub struct Outer {
        #[device(2)]
        pub wrapped: owner::Machine,
        #[device(3)]
        hidden: owner::Machine,
    }
}

use wrapper::{Outer, __vihaco_fields_Outer};

fn leaks_via_slot(machine: &mut owner::Machine) {
    type ViaSlot = <owner::__vihaco_inventory_Machine::Provider
        as vihaco_runtime::__private::RouteAt<0>>::Field;
    let _ = <owner::Machine as Field<ViaSlot>>::get_mut(machine);
}

fn leaks_direct_route(machine: &mut owner::Machine) {
    use owner::{Machine, __vihaco_fields_Machine};
    let _ = <Machine as Field<field!(Machine::cpu)>>::get_mut(machine);
    let _: Option<field!(Machine::restricted)> = None;
}

fn leaks_nested_route(machine: &mut Outer) {
    let _ = <Outer as Field<field!(Outer::wrapped::cpu)>>::get_mut(machine);
}

mod sibling {
    use super::*;
    fn leaks_nested_namespace() {
        use __vihaco_fields_Outer::__children::hidden;
    }
}

fn main() {}
