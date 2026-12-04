// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

#![allow(dead_code)]

use pyo3::exceptions::PyTypeError;
use pyo3::prelude::*;
use pyo3::types::PyDict;
use vihaco_python::{Instruction, OperandConversions, register_machine, register_machine_with};
use vihaco_runtime::chumsky::Parser;
use vihaco_runtime::{Execute, HasInstructionSet, Parse, component, composite, dialect};

#[composite]
struct Machine {
    #[device(0)]
    #[program]
    execution: vihaco_stdlib::ExecutionState,
    #[device(1, alias = "secondary")]
    other: vihaco_stdlib::ExecutionState,
}

#[composite]
struct OtherMachine {
    #[device(0)]
    #[program]
    execution: vihaco_stdlib::ExecutionState,
}

#[dialect]
mod application {
    #[derive(Clone, Debug, PartialEq, vihaco_runtime::Parse)]
    #[syntax_class(value)]
    #[pattern = "$0"]
    pub struct Custom(pub u32);

    #[instruction]
    pub struct Accept(pub Custom);

    #[instruction]
    #[pattern = "'instruction"]
    pub struct MethodName;
}

#[component]
#[instructions { application }]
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
struct ApplicationMachine {
    #[device(0)]
    device: Device,
}

#[test]
fn python_discovers_and_constructs_standard_instructions() -> PyResult<()> {
    Python::initialize();
    Python::attach(|py| {
        let module = PyModule::new(py, "machine_bindings")?;
        register_machine::<Machine>(&module)?;
        let namespace = PyDict::new(py);
        namespace.set_item("bindings", &module)?;
        py.run(
            cr"
machine = bindings.machine
constants = [
    (row.device_path, row.operand_types)
    for row in machine.instructions()
    if row.dialect == 'program' and row.mnemonic == 'const_u64'
]
assert [(tuple(path), types) for path, types in constants] == [
    (('execution',), ['u64']),
    (('other',), ['u64']),
]
left = machine.device('execution').dialect('program')
right = machine.device('other').dialect('program')
const = left.const_u64(42)
branch = right.br(bindings.Label('done'))
literal = left.const_i32(-42)
string = right.const_string('line\nvalue')
assert const.device_path == ['execution']
assert branch.device_path == ['other']
assert branch.dialect == 'program'
assert branch.mnemonic == 'br'
for args, expected in [
    ((), TypeError),
    ((1, 2), TypeError),
    (('42',), TypeError),
    ((-1,), OverflowError),
    ((2**64,), OverflowError),
]:
    try:
        left.const_u64(*args)
    except expected:
        pass
    else:
        raise AssertionError((args, expected))
try:
    left.const_f32(1e300)
except OverflowError:
    pass
else:
    raise AssertionError('oversized f32 accepted')
assert not hasattr(left, 'unknown')
try:
    machine.device('secondary')
except KeyError:
    pass
else:
    raise AssertionError('source alias appeared as a device route')
",
            Some(&namespace),
            None,
        )?;
        for (name, sst) in [
            ("const", "execution::program::const_u64 42"),
            ("branch", "secondary::program::br @done"),
            ("literal", "execution::program::const_i32 -42"),
            (
                "string",
                r#"secondary::program::const_string "line\nvalue""#,
            ),
        ] {
            let actual = namespace
                .get_item(name)?
                .expect("script produced the instruction")
                .cast_into::<Instruction>()?;
            let expected = <Machine as HasInstructionSet>::Syntax::parser()
                .parse(sst)
                .into_result()
                .unwrap();
            assert_eq!(actual.get().syntax::<Machine>(), Some(&expected));
            assert!(actual.get().syntax::<OtherMachine>().is_none());
        }
        Ok(())
    })
}

#[test]
fn python_registration_accepts_a_custom_operand_conversion() -> PyResult<()> {
    Python::initialize();
    Python::attach(|py| {
        let module = PyModule::new(py, "machine_bindings")?;
        let error = register_machine::<ApplicationMachine>(&module).unwrap_err();
        assert!(error.is_instance_of::<PyTypeError>(py));
        assert!(error.to_string().contains("device::application::accept"));
        assert!(error.to_string().contains("operand 1"));
        assert!(error.to_string().contains("application::Custom"));
        assert!(!module.hasattr("machine")?);

        let mut conversions = OperandConversions::default();
        conversions.insert(|arg| Ok(application::Custom(arg.extract()?)));
        register_machine_with::<ApplicationMachine>(&module, conversions)?;
        let namespace = PyDict::new(py);
        namespace.set_item("bindings", module)?;
        py.run(
            cr"
dialect = bindings.machine.device('device').dialect('application')
assert dialect.instruction('instruction')().mnemonic == 'instruction'
custom = dialect.accept(7)
",
            Some(&namespace),
            None,
        )?;
        let instruction = namespace
            .get_item("custom")?
            .unwrap()
            .cast_into::<Instruction>()?;
        let expected = <ApplicationMachine as HasInstructionSet>::Syntax::parser()
            .parse("device::application::accept 7")
            .into_result()
            .unwrap();
        assert_eq!(
            instruction.get().syntax::<ApplicationMachine>(),
            Some(&expected)
        );
        Ok(())
    })
}
