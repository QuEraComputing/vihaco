// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

#![cfg(feature = "derive")]
#![allow(dead_code)]

use std::any::Any;

use vihaco_runtime::__private::{LeafAt, RouteAt};
use vihaco_runtime::chumsky::Parser;
use vihaco_runtime::{
    Dispatch, Execute, HasInstructionRegistry, HasInstructionSet, InstructionOperands,
    InstructionRegistryVisitor, InstructionSelector, Lower, OperandReader, OperandType, Parse,
    Step, component, composite, dialect, field, instruction_pat,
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
}

impl<T, I> Step<field!(Inner::cpu), I> for Inner<T> {
    fn step(&mut self, instruction: &I, _: &()) -> vihaco_runtime::eyre::Result<()> {
        self.cpu.execute(instruction, ())?;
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

impl<T> Step<field!(Machine::right::cpu), arithmetic::Add> for Machine<T> {
    fn step(&mut self, instruction: &arithmetic::Add, _: &()) -> vihaco_runtime::eyre::Result<()> {
        self.total += 10 * instruction.0;
        Ok(())
    }
}

impl<T> Step<field!(Machine::left::cpu), arithmetic::Halt> for Machine<T> {
    fn step(&mut self, _: &arithmetic::Halt, _: &()) -> vihaco_runtime::eyre::Result<()> {
        self.total = -1;
        Ok(())
    }
}

impl<T> Step<field!(Machine::right::cpu), arithmetic::Halt> for Machine<T> {
    fn step(&mut self, _: &arithmetic::Halt, _: &()) -> vihaco_runtime::eyre::Result<()> {
        self.total = -2;
        Ok(())
    }
}

#[test]
fn flat_payloads_and_generated_dispatch_keep_distinct_destinations() {
    let mut machine = Machine {
        left: Inner {
            cpu: Cpu(0u8),
            image: Image,
        },
        right: Inner {
            cpu: Cpu(0u8),
            image: Image,
        },
        excluded: Inner {
            cpu: Cpu(0u8),
            image: Image,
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
    assert_eq!(machine.total, 32);
    machine
        .dispatch(&left.build(arithmetic::Halt), &())
        .unwrap();
    assert_eq!(machine.total, -1);
    machine
        .dispatch(&right.build(arithmetic::Halt), &())
        .unwrap();
    assert_eq!(machine.total, -2);
    assert_eq!(
        <__vihaco_inventory_Machine::Provider as LeafAt<0>>::DEVICE_CODES,
        [42, 7]
    );
    assert_eq!(
        <__vihaco_inventory_Machine::Provider as LeafAt<2>>::DEVICE_CODES,
        [43, 7]
    );
    assert_eq!(
        std::any::TypeId::of::<<__vihaco_inventory_Machine::Provider as RouteAt<0>>::Field>(),
        std::any::TypeId::of::<field!(Machine::left::cpu)>()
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

#[test]
fn executable_registry_constructs_instructions_at_canonical_routes() {
    struct Arguments;

    impl OperandReader for Arguments {
        type Error = &'static str;

        fn read<T: 'static>(&mut self, index: usize) -> Result<T, Self::Error> {
            assert_eq!(index, 0);
            let value: Box<dyn Any> = Box::new(17_i64);
            value
                .downcast::<T>()
                .map(|value| *value)
                .map_err(|_| "wrong operand type")
        }
    }

    #[derive(Default)]
    struct Visitor {
        selectors: Vec<InstructionSelector>,
        instructions: Vec<<Machine<u8> as HasInstructionSet>::Runtime>,
    }

    impl InstructionRegistryVisitor<<Machine<u8> as HasInstructionSet>::Syntax> for Visitor {
        fn instruction<Leaf: InstructionOperands>(
            &mut self,
            selector: InstructionSelector,
            wrap: fn(Leaf) -> <Machine<u8> as HasInstructionSet>::Syntax,
        ) {
            let expected = match selector.mnemonic {
                "add" => vec![OperandType::of::<i64>()],
                "halt" => vec![],
                name => panic!("unexpected mnemonic: {name}"),
            };
            assert_eq!(Leaf::operand_types(), expected);
            let syntax = wrap(Leaf::from_operands(&mut Arguments).unwrap());
            self.selectors.push(selector);
            self.instructions.push(syntax.lower(&mut ()).unwrap());
        }
    }

    let mut visitor = Visitor::default();
    Machine::<u8>::visit_instructions(&mut visitor);
    let selectors = [
        (&["left", "cpu"][..], "add"),
        (&["left", "cpu"][..], "halt"),
        (&["right", "cpu"][..], "add"),
        (&["right", "cpu"][..], "halt"),
    ]
    .map(|(device_path, mnemonic)| InstructionSelector {
        device_path,
        dialect: "arithmetic",
        mnemonic,
    });
    assert_eq!(visitor.selectors, selectors);

    let left = Machine::<u8>::instruction_at::<field!(Machine::left::cpu)>();
    let right = Machine::<u8>::instruction_at::<field!(Machine::right::cpu)>();
    assert_eq!(
        visitor.instructions,
        [
            left.build(arithmetic::Add(17)),
            left.build(arithmetic::Halt),
            right.build(arithmetic::Add(17)),
            right.build(arithmetic::Halt),
        ]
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
