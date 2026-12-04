// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

#![allow(dead_code)]

use pyo3::exceptions::PyTypeError;
use pyo3::prelude::*;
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

fn run_python_check<'py>(
    bindings: &Bound<'py, PyModule>,
    check: &str,
) -> PyResult<Bound<'py, PyAny>> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/registration_checks.py");
    let checks = PyModule::import(bindings.py(), "runpy")?.call_method1("run_path", (path,))?;
    checks.get_item(check)?.call1((bindings,))
}

#[test]
fn python_discovers_and_constructs_standard_instructions() -> PyResult<()> {
    Python::initialize();
    Python::attach(|py| {
        let module = PyModule::new(py, "machine_bindings")?;
        register_machine::<Machine>(&module)?;
        let instructions = run_python_check(&module, "construct_standard_instructions")?;
        for (name, sst) in [
            ("const", "execution::program::const_u64 42"),
            ("branch", "secondary::program::br @done"),
            ("literal", "execution::program::const_i32 -42"),
            (
                "string",
                r#"secondary::program::const_string "line\nvalue""#,
            ),
        ] {
            let actual = instructions.get_item(name)?.cast_into::<Instruction>()?;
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
        let instruction = run_python_check(&module, "construct_custom_instruction")?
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
