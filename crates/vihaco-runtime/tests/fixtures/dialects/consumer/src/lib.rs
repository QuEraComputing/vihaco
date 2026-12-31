// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

#![allow(dead_code)]

use producer::exported as imported;

#[cfg(test)]
use rt::__private::{DialectSpec, InstructionSpec, require_coverage};

#[cfg(test)]
use rt::{Parse, chumsky::Parser};

#[rt::component]
#[instructions { ::producer::exported }]
struct Cpu;

macro_rules! execute {
    ($($instruction:ty),*) => {$(
        impl rt::Execute<$instruction> for Cpu {
            type Message = (); type Effect = (); type Error = std::convert::Infallible;

            fn execute(&mut self, _: &$instruction, _: ()) -> Result<(), Self::Error> { Ok(()) }
        }
    )*};
}

execute!(imported::Add, imported::Halt);

// The component's own generic bound must suffice for async support of a
// leaf in a dialect published by another crate.
#[rt::component]
#[instructions { imported }]
struct AsyncCpu<T: Copy>(T);

impl<T: Copy> rt::AsyncExecute<imported::Add> for AsyncCpu<T> {
    type Message = ();
    type Effect = ();
    type Error = std::convert::Infallible;

    async fn execute(&mut self, _: &imported::Add, _: ()) -> Result<(), Self::Error> { Ok(()) }
}

impl<T: Copy> rt::AsyncExecute<imported::Halt> for AsyncCpu<T> {
    type Message = ();
    type Effect = ();
    type Error = std::convert::Infallible;

    async fn execute(&mut self, _: &imported::Halt, _: ()) -> Result<(), Self::Error> { Ok(()) }
}

impl<T: Copy> rt::Execute<imported::Halt> for AsyncCpu<T> {
    type Message = ();
    type Effect = ();
    type Error = std::convert::Infallible;

    fn execute(&mut self, _: &imported::Halt, _: ()) -> Result<(), Self::Error> { Ok(()) }
}

#[rt::composite]
struct AsyncMachine {
    #[device(9)]
    cpu: AsyncCpu<u8>,
}

impl<I> rt::Step<rt::field!(AsyncMachine::cpu), I> for AsyncMachine
where AsyncCpu<u8>: rt::ExecutionCapability<I> {
    fn step(&mut self, _: &I, _: &()) -> rt::eyre::Result<()> { self.cpu.0 += 1; Ok(()) }
}

#[test]
fn generated_dispatch_accepts_async_only_and_dual_mode_leaves() {
    use rt::Dispatch;
    let mut machine = AsyncMachine { cpu: AsyncCpu(0) };
    machine.dispatch(&__vihaco_AsyncMachineInstruction::V_cpu__arithmetic__Add(imported::Add(2)), &()).unwrap();
    machine.dispatch(&__vihaco_AsyncMachineInstruction::V_cpu__arithmetic__Halt(imported::Halt), &()).unwrap();
    assert_eq!(machine.cpu.0, 2);
}

#[test]
fn cross_crate_imports_preserve_identity_and_parser() {
    type Identity = <imported::Add as InstructionSpec>::Dialect;

    fn same<I: InstructionSpec<Dialect = Identity>>() {}
    same::<producer::arithmetic::Halt>();
    require_coverage::<Cpu, Identity>();
    assert_eq!(Identity::LEAVES[0].dialect, "arithmetic");
    assert_eq!(Identity::LEAVES[1].mnemonic, "halt");
    rt::__private::require_available::<Cpu, imported::Halt>();
    assert_eq!(rt::__private::capabilities::<Cpu>().count(), 2);
    let value = imported::Add::<rt::Syntax>::parser()
        .parse("add -8")
        .into_result()
        .unwrap();
    assert_eq!(value.0, -8);
    let runtime: imported::Add = rt::Lower::lower(value, &mut ()).unwrap();
    assert_eq!(runtime.0, -8);
}

#[test]
fn instruction_patterns_use_the_runtime_alias_of_a_reexported_machine() {
    type Instruction = <producer::PatternMachine as rt::HasInstructionSet>::Runtime;
    type SourceInstruction = <producer::PatternMachine as rt::HasInstructionSet>::Syntax;

    fn operand(instruction: &Instruction) -> Option<i64> {
        match instruction {
            rt::instruction_pat!(cpu::arithmetic::Add(add) in Instruction) => Some(add.0),
            rt::instruction_pat!(cpu::arithmetic::Halt(_) in Instruction) => None,
        }
    }

    for (source, expected) in [
        ("cpu::arithmetic::add -8", Some(-8)),
        ("cpu::arithmetic::halt", None),
    ] {
        let syntax = SourceInstruction::parser()
            .parse(source)
            .into_result()
            .unwrap();
        let instruction = rt::Lower::lower(syntax, &mut ()).unwrap();
        assert_eq!(operand(&instruction), expected);
    }
}

#[rt::composite]
struct Machine {
    #[device(7, alias = "host")]
    r#type: Cpu,
}

type MachineAlias = Machine;

#[test]
fn composite_preserves_actual_child_and_source_identity() {
    fn same<T>(_: std::marker::PhantomData<T>, _: std::marker::PhantomData<T>) {}
    same(
        std::marker::PhantomData::<<MachineAlias as rt::Field<rt::field!(Machine::r#type)>>::Child>,
        std::marker::PhantomData::<Cpu>,
    );
    assert_eq!(<MachineAlias as rt::Field<rt::field!(Machine::r#type)>>::SOURCE, ["type", "host"]);
    let rows: Vec<_> = rt::__private::capabilities::<MachineAlias>().collect();
    assert!(!rows.is_empty());
    assert!(rows.iter().all(|row| row.target == ["type"]));
}

#[rt::composite]
struct ExternalRoot {
    #[device(1)] main: producer::Machine,
    #[device(2)] spare: producer::Machine,
}

#[test]
fn markers_resolve_across_crates() {
    use rt::HasInstructionSet;

    type Main = rt::field!(ExternalRoot::main::cpu);

    type Spare = rt::field!(ExternalRoot::spare::cpu);

    fn same<T>(_: std::marker::PhantomData<T>, _: std::marker::PhantomData<T>) {}
    same(std::marker::PhantomData::<<ExternalRoot as rt::Field<Main>>::Child>, std::marker::PhantomData::<producer::Cpu>);
    assert_eq!(<ExternalRoot as rt::Field<Main>>::SOURCE, ["cpu", "host"]);
    assert_ne!(std::any::TypeId::of::<Main>(), std::any::TypeId::of::<Spare>());
    let main = ExternalRoot::instruction_at::<Main>().build(imported::Add(1));
    let spare = ExternalRoot::instruction_at::<Spare>().build(imported::Add(1));
    assert_ne!(main, spare);
}

use producer::Cpu as ImportedCpu;
pub use producer::__vihaco_fields_Cpu as __vihaco_fields_ImportedCpu;
pub use producer::__vihaco_inventory_Cpu as __vihaco_inventory_ImportedCpu;

#[rt::composite]
struct FlatMachine {
    #[device(42, alias = "host")] primary: ImportedCpu,
    #[device(43)] spare: producer::Cpu,
    total: i64,
}

impl rt::Step<rt::field!(FlatMachine::primary), imported::Add> for FlatMachine {
    fn step(&mut self, instruction: &imported::Add, _: &()) -> rt::eyre::Result<()> { self.total += instruction.0; Ok(()) }
}

impl rt::Step<rt::field!(FlatMachine::spare), imported::Add> for FlatMachine {
    fn step(&mut self, instruction: &imported::Add, _: &()) -> rt::eyre::Result<()> { self.total += 10 * instruction.0; Ok(()) }
}

impl rt::Step<rt::field!(FlatMachine::primary), imported::Halt> for FlatMachine {
    fn step(&mut self, _: &imported::Halt, _: &()) -> rt::eyre::Result<()> { self.total = -1; Ok(()) }
}

impl rt::Step<rt::field!(FlatMachine::spare), imported::Halt> for FlatMachine {
    fn step(&mut self, _: &imported::Halt, _: &()) -> rt::eyre::Result<()> { self.total = -2; Ok(()) }
}

#[test]
fn generated_flat_enum_and_dispatch_cross_crate_and_renamed_framework() {
    use rt::{Dispatch, HasInstructionSet};
    let mut machine = FlatMachine { primary: producer::Cpu, spare: producer::Cpu, total: 0 };
    machine.dispatch(&__vihaco_FlatMachineInstruction::V_primary__arithmetic__Add(imported::Add(2)), &()).unwrap();
    machine.dispatch(&__vihaco_FlatMachineInstruction::V_spare__arithmetic__Add(imported::Add(3)), &()).unwrap();
    assert_eq!(machine.total, 32);
    let source = <FlatMachine as HasInstructionSet>::Syntax::parser().parse("host::arithmetic::add -8").into_result().unwrap();
    let source = rt::Lower::lower(source, &mut ()).unwrap();
    assert_eq!(source, __vihaco_FlatMachineInstruction::V_primary__arithmetic__Add(imported::Add(-8)));
    assert_eq!(<__vihaco_inventory_FlatMachine::Provider as rt::__private::LeafAt<0>>::DEVICE_CODES, [42]);
}

#[rt::composite]
struct PrivateMachine {
    #[device(99)] secret: producer::PrivateDevice,
    stopped: bool,
}

impl rt::Step<rt::field!(PrivateMachine::secret), producer::PrivateStop> for PrivateMachine {
    fn step(&mut self, _: &producer::PrivateStop, _: &()) -> rt::eyre::Result<()> { self.stopped = true; Ok(()) }
}

#[test]
fn private_dialect_types_cross_crate_through_generated_provider_projections() {
    use rt::{Dispatch, HasInstructionSet};
    let mut machine = PrivateMachine { secret: producer::PrivateDevice, stopped: false };
    machine.dispatch(&__vihaco_PrivateMachineInstruction::V_secret__private_ucontrol__Stop(producer::PrivateStop), &()).unwrap();
    assert!(machine.stopped);
    assert!(<PrivateMachine as HasInstructionSet>::Runtime::parser().parse("secret::private_control::stop").has_output());
}

impl<I> rt::Step<rt::field!(Machine::r#type), I> for Machine
where Cpu: rt::Execute<I, Message = (), Error = std::convert::Infallible> {
    fn step(&mut self, instruction: &I, _: &()) -> rt::eyre::Result<()> { rt::Execute::execute(&mut self.r#type, instruction, ())?; Ok(()) }
}

#[rt::composite]
struct NestedMachine {
    #[device(8)]
    controller: producer::Encapsulated,
}

#[test]
fn uses_child_steps_for_private_cross_crate_destinations() {
    use rt::{Dispatch, HasInstructionSet, __private::LeafAt};
    let mut machine = NestedMachine { controller: producer::Encapsulated::new() };
    for source in ["controller::host::arithmetic::add -8", "controller::second::arithmetic::add -4"] {
        let syntax = <NestedMachine as HasInstructionSet>::Syntax::parser().parse(source).into_result().unwrap();
        let instruction = rt::Lower::lower(syntax, &mut ()).unwrap();
        machine.dispatch(&instruction, &8).unwrap();
    }
    assert_eq!(machine.controller.hits(), [8, -8]);
    assert_eq!(<__vihaco_inventory_NestedMachine::Provider as LeafAt<0>>::DEVICE_CODES, [8, 5]);
    assert_eq!(<__vihaco_inventory_NestedMachine::Provider as LeafAt<2>>::DEVICE_CODES, [8, 6]);
}

#[cfg(test)]
mod published {
    // Caller paths must survive shadowing and a renamed runtime.
    mod probe {}
    mod rt {}
    ::rt::generate!(::probe::leaf_types for producer::Encapsulated);
    ::rt::generate!(::probe::describe for producer::Encapsulated);

    #[test]
    fn repeated_private_destinations_keep_their_slots() {
        use producer::arithmetic::{Add, Halt};
        let _: Target = producer::Encapsulated::new();
        let _: Leaves = (Add(1), Halt, Add(2), Halt);
        assert_eq!(ROWS[0], (0, 0, &["first", "host"][..], &[5][..], "add"));
        assert_eq!(ROWS[2], (2, 0, &["second"][..], &[6][..], "add"));
    }

    #[deny(dead_code)]
    mod renamed {
        use producer::Encapsulated as Machine;
        use producer::__vihaco_inventory_Encapsulated as __vihaco_inventory_Machine;

        use probe::leaf_types as bindings;
        use rt::generate;

        generate!(bindings for Machine);

        #[test]
        fn companion_follows_the_import_name() {
            use producer::arithmetic::{Add, Halt};
            let _: Target = Machine::new();
            let _: Leaves = (Add(1), Halt, Add(2), Halt);
        }
    }

    mod private {
        rt::generate!(probe::leaf_types for producer::PrivateDevice);
        #[test]
        fn private_dialect() {
            let _: Target = producer::PrivateDevice;
            let _: Leaves = (producer::PrivateStop,);
        }
    }

    mod nested {
        rt::generate!(probe::describe for super::super::NestedMachine);
        #[test]
        fn nested_device_codes() {
            assert_eq!(ROWS[2], (2, 2, &["controller", "second"][..], &[8, 6][..], "add"));
        }
    }
}
