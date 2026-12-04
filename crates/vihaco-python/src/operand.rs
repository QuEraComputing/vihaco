// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use std::any::{Any, TypeId};
use std::collections::HashMap;

use pyo3::exceptions::{PyOverflowError, PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyString, PyTuple};
use vihaco_parser::{BareToken, Ident, Parse, QuotedString};
use vihaco_runtime::OperandReader;
use vihaco_runtime::chumsky::Parser;
use vihaco_stdlib::program::operand::{StringOperand, Target};
use vihaco_stdlib::program::{F32Literal, F64Literal, I32Literal, I64Literal};

type Convert = dyn Fn(&Bound<'_, PyAny>) -> PyResult<Box<dyn Any>> + Send + Sync;

/// Conversions from Python arguments to the Rust types in a machine's syntax.
///
/// The default conversions cover primitive operands and the standard program
/// dialect. Register custom types before exporting a machine that uses them.
pub struct OperandConversions {
    conversions: HashMap<TypeId, Box<Convert>>,
}

impl OperandConversions {
    /// Install or replace the conversion for one Rust syntax operand type.
    pub fn insert<T: 'static>(
        &mut self,
        convert: impl Fn(&Bound<'_, PyAny>) -> PyResult<T> + Send + Sync + 'static,
    ) {
        self.conversions.insert(
            TypeId::of::<T>(),
            Box::new(move |arg| Ok(Box::new(convert(arg)?))),
        );
    }

    pub(crate) fn contains(&self, id: TypeId) -> bool {
        self.conversions.contains_key(&id)
    }
}

impl Default for OperandConversions {
    fn default() -> Self {
        let mut conversions = Self {
            conversions: HashMap::new(),
        };
        conversions.insert(|arg| arg.extract::<bool>());
        conversions.insert(|arg| arg.extract::<u8>());
        conversions.insert(|arg| arg.extract::<u16>());
        conversions.insert(|arg| arg.extract::<u32>());
        conversions.insert(|arg| arg.extract::<u64>());
        conversions.insert(|arg| arg.extract::<i8>());
        conversions.insert(|arg| arg.extract::<i16>());
        conversions.insert(|arg| arg.extract::<i32>());
        conversions.insert(|arg| arg.extract::<i64>());
        conversions.insert(|arg| arg.extract::<String>());
        conversions.insert(read_f32);
        conversions.insert(|arg| arg.extract::<f64>());
        conversions.insert(|arg| Ok(I32Literal::from(arg.extract::<i32>()?)));
        conversions.insert(|arg| Ok(I64Literal::from(arg.extract::<i64>()?)));
        conversions.insert(|arg| Ok(F32Literal::from(read_f32(arg)?)));
        conversions.insert(|arg| Ok(F64Literal::from(arg.extract::<f64>()?)));
        conversions.insert(|arg| checked_token::<Ident>(&arg.extract::<String>()?));
        conversions.insert(|arg| checked_token::<BareToken>(&arg.extract::<String>()?));
        conversions.insert(|arg| Ok(QuotedString(arg.extract::<String>()?)));
        conversions.insert(|arg| {
            if let Ok(label) = arg.cast::<Label>() {
                Ok(Target::Symbol(label.borrow().name.clone()))
            } else {
                Ok(Target::Resolved(arg.extract()?))
            }
        });
        conversions.insert(|arg| {
            if arg.is_instance_of::<PyString>() {
                Ok(StringOperand::Literal(QuotedString(arg.extract()?)))
            } else {
                Ok(StringOperand::Resolved(arg.extract()?))
            }
        });
        conversions
    }
}

fn read_f32(arg: &Bound<'_, PyAny>) -> PyResult<f32> {
    let value: f64 = arg.extract()?;
    let narrowed = value as f32;
    if value.is_finite() && !narrowed.is_finite() {
        return Err(PyOverflowError::new_err(
            "value is outside the range of f32",
        ));
    }
    Ok(narrowed)
}

fn checked_token<T: for<'src> Parse<'src>>(text: &str) -> PyResult<T> {
    T::parser()
        .parse(text)
        .into_result()
        .map_err(|_| PyValueError::new_err(format!("invalid SST token {text:?}")))
}

/// A symbolic operand. The instruction decides how the symbol is resolved.
#[pyclass(frozen)]
pub struct Label {
    name: Ident,
}

#[pymethods]
impl Label {
    #[new]
    fn new(name: &str) -> PyResult<Self> {
        Ok(Self {
            name: checked_token(name)?,
        })
    }

    #[getter]
    fn name(&self) -> &str {
        self.name.as_str()
    }
}

pub(crate) struct PythonOperands<'a, 'py> {
    pub(crate) args: &'a Bound<'py, PyTuple>,
    pub(crate) conversions: &'a OperandConversions,
}

impl OperandReader for PythonOperands<'_, '_> {
    type Error = PyErr;

    fn read<T: 'static>(&mut self, index: usize) -> PyResult<T> {
        let convert = self
            .conversions
            .conversions
            .get(&TypeId::of::<T>())
            .ok_or_else(|| PyRuntimeError::new_err("missing registered operand conversion"))?;
        let value = convert(&self.args.get_item(index)?)?;
        value
            .downcast::<T>()
            .map(|value| *value)
            .map_err(|_| PyRuntimeError::new_err("operand conversion returned the wrong Rust type"))
    }
}
