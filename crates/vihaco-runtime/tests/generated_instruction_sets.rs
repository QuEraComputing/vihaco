// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

#![cfg(feature = "derive")]
#![allow(dead_code)]

use vihaco_runtime::__private::LeafAt;
use vihaco_runtime::chumsky::Parser;
use vihaco_runtime::{
    Dispatch, Execute, Field, FieldPath, HasInstructionSet, Parse, Step, component, composite,
    dialect, field, instruction_pat,
};

#[dialect]
mod arithmetic {
    #[instruction]
    pub struct Add(pub i64);

    #[instruction]
    pub struct Halt;

    pub struct Helper;
}

#[component]
#[instructions { arithmetic }]
struct Cpu<T>(T);

impl<T, I> Execute<I> for Cpu<T> {
    type Message = ();

    type Effect = ();

    type Error = std::convert::Infallible;

    fn execute(&mut self, _: &I, _: ()) -> Result<(), Self::Error> {
        Ok(())
    }
}
// A narrower executable association does not limit aggregate availability.
impl<T> HasInstructionSet for Cpu<T> {
    type Runtime = arithmetic::Halt;
    type Syntax = arithmetic::Halt;
}

type Alias<T> = Cpu<T>;

pub use __vihaco_fields_Cpu as __vihaco_fields_Alias;
pub use __vihaco_inventory_Cpu as __vihaco_inventory_Alias;

#[composite]
struct Inner<T> {
    #[device(7, alias = "core", alias = "core-v2")]
    cpu: Alias<T>,
    image: Image,
    total: i64,
}

impl<T> Step<field!(Inner::cpu), arithmetic::Add> for Inner<T> {
    fn step(&mut self, instruction: &arithmetic::Add, _: &()) -> vihaco_runtime::eyre::Result<()> {
        self.cpu.execute(instruction, ())?;
        self.total += instruction.0;
        Ok(())
    }
}

impl<T> Step<field!(Inner::cpu), arithmetic::Halt> for Inner<T> {
    fn step(&mut self, instruction: &arithmetic::Halt, _: &()) -> vihaco_runtime::eyre::Result<()> {
        self.cpu.execute(instruction, ())?;
        self.total = -1;
        Ok(())
    }
}

struct Image;

#[composite]
struct Machine<T> {
    #[device(42)]
    left: Inner<T>,
    #[device(43)]
    right: Inner<T>,
    excluded: Inner<T>,
    total: i64,
}

impl<T> Step<field!(Machine::left::cpu), arithmetic::Add> for Machine<T> {
    fn step(&mut self, instruction: &arithmetic::Add, _: &()) -> vihaco_runtime::eyre::Result<()> {
        self.total += instruction.0;
        Ok(())
    }
}

#[test]
fn flat_payloads_and_generated_dispatch_keep_distinct_destinations() {
    let mut machine = Machine {
        left: Inner {
            cpu: Cpu(0u8),
            image: Image,
            total: 0,
        },
        right: Inner {
            cpu: Cpu(0u8),
            image: Image,
            total: 0,
        },
        excluded: Inner {
            cpu: Cpu(0u8),
            image: Image,
            total: 0,
        },
        total: 0,
    };
    let left = Machine::<u8>::instruction_at::<field!(Machine::left::cpu)>();
    let right = Machine::<u8>::instruction_at::<field!(Machine::right::cpu)>();
    machine
        .dispatch(&left.build(arithmetic::Add(2)), &())
        .unwrap();
    machine
        .dispatch(&right.build(arithmetic::Add(3)), &())
        .unwrap();
    assert_eq!(
        (machine.left.total, machine.right.total, machine.total),
        (2, 3, 0)
    );
    <Machine<u8> as Step<field!(Machine::left::cpu), _>>::step(
        &mut machine,
        &arithmetic::Add(4),
        &(),
    )
    .unwrap();
    assert_eq!(
        (machine.left.total, machine.right.total, machine.total),
        (2, 3, 4)
    );
    machine
        .dispatch(&left.build(arithmetic::Halt), &())
        .unwrap();
    assert_eq!((machine.left.total, machine.right.total), (-1, 3));
    machine
        .dispatch(&right.build(arithmetic::Halt), &())
        .unwrap();
    assert_eq!((machine.left.total, machine.right.total), (-1, -1));
    assert_eq!(
        <__vihaco_inventory_Machine::Provider as LeafAt<0>>::DEVICE_CODES,
        [42, 7]
    );
    assert_eq!(
        <__vihaco_inventory_Machine::Provider as LeafAt<2>>::DEVICE_CODES,
        [43, 7]
    );
    fn left_add<T>(value: i64) -> <Machine<T> as HasInstructionSet>::Runtime {
        Machine::<T>::instruction_at::<field!(Machine::left::cpu)>().build(arithmetic::Add(value))
    }
    assert_eq!(
        left_add::<u16>(1),
        __vihaco_MachineInstruction::V_left__cpu__arithmetic__Add(arithmetic::Add(1))
    );
}

#[test]
fn routed_patterns_match_exhaustively_and_borrow_the_leaf() {
    fn classify<T>(
        instruction: &<Machine<T> as HasInstructionSet>::Runtime,
    ) -> (bool, Option<i64>) {
        match instruction {
            instruction_pat!(Machine::left::cpu::arithmetic::Add(add)) => {
                let add: &arithmetic::Add = add;
                (true, Some(add.0))
            }
            instruction_pat!(
                crate::Machine,
                right::cpu::arithmetic::Add(arithmetic::Add(value))
            ) => (false, Some(*value)),
            instruction_pat!(Machine::left::cpu::arithmetic::Halt(_)) => (true, None),
            instruction_pat!(Machine::right::cpu::arithmetic::Halt(_)) => (false, None),
        }
    }

    let left = Machine::<u8>::instruction_at::<field!(Machine::left::cpu)>();
    let right = Machine::<u8>::instruction_at::<field!(Machine::right::cpu)>();
    assert_eq!(
        classify::<u8>(&left.build(arithmetic::Add(2))),
        (true, Some(2))
    );
    assert_eq!(
        classify::<u8>(&right.build(arithmetic::Add(2))),
        (false, Some(2))
    );
    assert_eq!(classify::<u8>(&left.build(arithmetic::Halt)), (true, None));
    assert_eq!(
        classify::<u8>(&right.build(arithmetic::Halt)),
        (false, None)
    );
}

#[test]
fn an_ordinary_intermediate_field_projects_without_lifting_its_inventory() {
    type State = field!(Machine::excluded);
    type Child = FieldPath<State, field!(Inner::cpu)>;
    let mut machine = Machine {
        left: Inner {
            cpu: Cpu(1),
            image: Image,
            total: 0,
        },
        right: Inner {
            cpu: Cpu(2),
            image: Image,
            total: 0,
        },
        excluded: Inner {
            cpu: Cpu(3),
            image: Image,
            total: 0,
        },
        total: 0,
    };

    assert_eq!(<Machine<u8> as Field<State>>::SOURCE, ["excluded"]);
    assert_eq!(
        <Machine<u8> as Field<Child>>::SOURCE,
        ["cpu", "core", "core-v2"]
    );
    <Machine<u8> as Field<Child>>::get_mut(&mut machine).0 += 4;
    assert_eq!(<Machine<u8> as Field<Child>>::get(&machine).0, 7);
    assert!(
        <Machine<u8> as HasInstructionSet>::Runtime::parser()
            .parse("excluded::cpu::arithmetic::add 1")
            .has_errors()
    );
}

#[test]
fn complete_runtime_parser_supports_aliases_and_preserves_leaf_values() {
    let source = <Machine<u8> as HasInstructionSet>::Runtime::parser()
        .parse("left::core-v2::arithmetic::add -3")
        .into_result()
        .unwrap();
    assert_eq!(
        source,
        __vihaco_MachineInstruction::V_left__cpu__arithmetic__Add(arithmetic::Add(-3))
    );
    assert!(
        <Machine<u8> as HasInstructionSet>::Runtime::parser()
            .parse("excluded::cpu::arithmetic::add 1")
            .has_errors()
    );
    assert!(
        <Machine<u8> as HasInstructionSet>::Runtime::parser()
            .parse("left::image::arithmetic::add 1")
            .has_errors()
    );
}

#[composite]
struct Empty {}

#[test]
fn empty_inventory_has_an_uninhabited_aggregate_and_rejects_source() {
    assert_eq!(
        std::mem::size_of::<<Empty as HasInstructionSet>::Runtime>(),
        0
    );
    assert!(
        <Empty as HasInstructionSet>::Runtime::parser()
            .parse("")
            .has_errors()
    );
}

macro_rules! declarations {
    ($module:ident) => {
        mod $module {
            #[vihaco_runtime::dialect]
            mod control {
                #[instruction]
                pub struct Stop;
            }

            #[vihaco_runtime::component]
            #[instructions { control }]
            struct Cpu;

            impl vihaco_runtime::Execute<control::Stop> for Cpu {
                type Message = ();

                type Effect = ();

                type Error = std::convert::Infallible;

                fn execute(&mut self, _: &control::Stop, _: ()) -> Result<(), Self::Error> {
                    Ok(())
                }
            }

            #[vihaco_runtime::composite]
            struct Machine {
                #[device(255)]
                cpu: Cpu,
            }

            impl vihaco_runtime::Step<vihaco_runtime::field!(Machine::cpu), control::Stop> for Machine {
                fn step(&mut self, instruction: &control::Stop, _: &()) -> vihaco_runtime::eyre::Result<()> {
                    vihaco_runtime::Execute::execute(&mut self.cpu, instruction, ())?;
                    Ok(())
                }
            }
        }
    };
}

declarations!(one);

declarations!(two);

#[test]
fn inventory_and_step_contract_diagnostics() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/compile_fail/inventory/*.rs");
    cases.compile_fail("tests/compile_fail/program_image_inventory/missing-step.rs");
}

mod readable_names {
    use super::*;

    #[dialect]
    mod first {
        #[instruction]
        pub struct Add;
    }

    #[dialect]
    mod second {
        #[instruction]
        pub struct Add;
    }

    #[component]
    #[instructions { first, second }]
    struct Device;

    impl<I> Execute<I> for Device {
        type Message = ();

        type Effect = ();

        type Error = std::convert::Infallible;

        fn execute(&mut self, _: &I, _: ()) -> Result<(), Self::Error> {
            Ok(())
        }
    }

    #[composite]
    struct Machine {
        #[device(1)]
        cpu_2: Device,
        #[device(2)]
        r#type: Device,
    }

    impl<I> Step<field!(Machine::cpu_2), I> for Machine {
        fn step(&mut self, instruction: &I, _: &()) -> vihaco_runtime::eyre::Result<()> {
            self.cpu_2.execute(instruction, ())?;
            Ok(())
        }
    }

    impl<I> Step<field!(Machine::r#type), I> for Machine {
        fn step(&mut self, instruction: &I, _: &()) -> vihaco_runtime::eyre::Result<()> {
            self.r#type.execute(instruction, ())?;
            Ok(())
        }
    }

    #[test]
    fn readable_names_distinguish_dialects_and_escape_raw_and_underscore_fields() {
        let _: <Machine as HasInstructionSet>::Runtime =
            __vihaco_MachineInstruction::V_cpu_u2__first__Add(first::Add);
        let _: <Machine as HasInstructionSet>::Runtime =
            __vihaco_MachineInstruction::V_cpu_u2__second__Add(second::Add);
        assert_eq!(
            <Machine as HasInstructionSet>::Runtime::parser()
                .parse("type::second::add")
                .into_result()
                .unwrap(),
            __vihaco_MachineInstruction::V_type__second__Add(second::Add)
        );
    }
}

mod helper_capture {
    use vihaco_runtime as __VihacoMachine;

    #[__VihacoMachine::dialect]
    mod control {
        #[instruction]
        pub struct Halt;
    }

    #[__VihacoMachine::component]
    #[vihaco(crate = self::__VihacoMachine)]
    #[instructions { control }]
    struct Cpu;

    impl<I> __VihacoMachine::Execute<I> for Cpu {
        type Message = ();

        type Effect = ();

        type Error = std::convert::Infallible;

        fn execute(&mut self, _: &I, _: ()) -> Result<(), Self::Error> {
            Ok(())
        }
    }

    #[__VihacoMachine::composite]
    #[vihaco(crate = self::__VihacoMachine)]
    struct Machine {
        #[device(1)]
        cpu: self::Cpu,
    }

    impl<I> __VihacoMachine::Step<__VihacoMachine::field!(Machine::cpu), I> for Machine {
        fn step(&mut self, instruction: &I, _: &()) -> vihaco_runtime::eyre::Result<()> {
            __VihacoMachine::Execute::execute(&mut self.cpu, instruction, ())?;
            Ok(())
        }
    }

    #[test]
    fn direct_dispatch_preserves_authored_framework_root() {
        let _: <Machine as __VihacoMachine::HasInstructionSet>::Runtime =
            __vihaco_MachineInstruction::V_cpu__control__Halt(control::Halt);
    }
}
