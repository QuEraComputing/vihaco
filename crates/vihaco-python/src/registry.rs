// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use std::any::{Any, TypeId};
use std::sync::Arc;

use pyo3::exceptions::{PyAttributeError, PyKeyError, PyTypeError};
use pyo3::prelude::*;
use pyo3::types::PyTuple;
use vihaco_runtime::{
    HasInstructionRegistry, HasInstructionSet, InstructionOperands, InstructionRegistryVisitor,
    InstructionSelector, OperandType,
};

use crate::operand::{OperandConversions, PythonOperands};

type ErasedSyntax = Box<dyn Any + Send + Sync>;
type Construct = dyn Fn(&mut PythonOperands<'_, '_>) -> PyResult<ErasedSyntax> + Send + Sync;

struct Entry {
    selector: InstructionSelector,
    operands: Vec<OperandType>,
    construct: Box<Construct>,
}

struct Registry {
    machine: TypeId,
    entries: Vec<Entry>,
    conversions: OperandConversions,
}

impl<S: Send + Sync + 'static> InstructionRegistryVisitor<S> for Registry {
    fn instruction<Leaf: InstructionOperands>(
        &mut self,
        selector: InstructionSelector,
        wrap: fn(Leaf) -> S,
    ) {
        self.entries.push(Entry {
            selector,
            operands: Leaf::operand_types(),
            construct: Box::new(move |reader| Ok(Box::new(wrap(Leaf::from_operands(reader)?)))),
        });
    }
}

/// A registered machine's instruction set.
#[pyclass(frozen)]
pub struct Machine {
    registry: Arc<Registry>,
}

impl Machine {
    pub(crate) fn new<M>(conversions: OperandConversions) -> PyResult<Self>
    where
        M: HasInstructionRegistry + 'static,
        M::Syntax: Send + Sync + 'static,
    {
        let mut registry = Registry {
            machine: TypeId::of::<M>(),
            entries: Vec::new(),
            conversions,
        };
        M::visit_instructions(&mut registry);
        for entry in &registry.entries {
            for (index, operand) in entry.operands.iter().enumerate() {
                if !registry.conversions.contains(operand.id) {
                    let name = entry.selector.qualified_name();
                    return Err(PyTypeError::new_err(format!(
                        "no Python conversion registered for {name} operand {} ({})",
                        index + 1,
                        operand.name,
                    )));
                }
            }
        }
        Ok(Self {
            registry: Arc::new(registry),
        })
    }
}

#[pymethods]
impl Machine {
    /// List executable instructions in declaration order.
    fn instructions(&self) -> Vec<InstructionInfo> {
        self.registry
            .entries
            .iter()
            .map(|entry| InstructionInfo {
                device_path: entry.selector.device_path,
                dialect: entry.selector.dialect,
                mnemonic: entry.selector.mnemonic,
                operand_types: entry.operands.iter().map(|operand| operand.name).collect(),
            })
            .collect()
    }

    /// Select an executable device by its canonical path. Pass nested fields
    /// as separate arguments, such as `machine.device("left", "cpu")`.
    #[pyo3(signature = (*path))]
    fn device(&self, path: &Bound<'_, PyTuple>) -> PyResult<Device> {
        let path = path.extract::<Vec<String>>()?;
        let entry = self
            .registry
            .entries
            .iter()
            .find(|entry| {
                entry
                    .selector
                    .device_path
                    .iter()
                    .copied()
                    .eq(path.iter().map(String::as_str))
            })
            .ok_or_else(|| PyKeyError::new_err(path.join("::")))?;
        Ok(Device {
            registry: Arc::clone(&self.registry),
            path: entry.selector.device_path,
        })
    }
}

#[pyclass(frozen)]
struct InstructionInfo {
    #[pyo3(get)]
    device_path: &'static [&'static str],
    #[pyo3(get)]
    dialect: &'static str,
    #[pyo3(get)]
    mnemonic: &'static str,
    /// Rust syntax operand type names, in declaration order.
    #[pyo3(get)]
    operand_types: Vec<&'static str>,
}

#[pyclass(frozen)]
struct Device {
    registry: Arc<Registry>,
    path: &'static [&'static str],
}

#[pymethods]
impl Device {
    fn dialect(&self, name: &str) -> PyResult<Dialect> {
        let entry = self
            .registry
            .entries
            .iter()
            .find(|entry| entry.selector.device_path == self.path && entry.selector.dialect == name)
            .ok_or_else(|| PyKeyError::new_err(name.to_owned()))?;
        Ok(Dialect {
            registry: Arc::clone(&self.registry),
            path: self.path,
            name: entry.selector.dialect,
        })
    }
}

#[pyclass(frozen)]
struct Dialect {
    registry: Arc<Registry>,
    path: &'static [&'static str],
    name: &'static str,
}

impl Dialect {
    fn find(&self, mnemonic: &str) -> Option<InstructionConstructor> {
        let index = self.registry.entries.iter().position(|entry| {
            let selector = entry.selector;
            selector.device_path == self.path
                && selector.dialect == self.name
                && selector.mnemonic == mnemonic
        })?;
        Some(InstructionConstructor {
            registry: Arc::clone(&self.registry),
            index,
        })
    }
}

#[pymethods]
impl Dialect {
    /// Look up a constructor by mnemonic, including names that cannot be
    /// accessed as Python attributes.
    fn instruction(&self, mnemonic: &str) -> PyResult<InstructionConstructor> {
        self.find(mnemonic)
            .ok_or_else(|| PyKeyError::new_err(mnemonic.to_owned()))
    }

    fn __getattr__(&self, mnemonic: &str) -> PyResult<InstructionConstructor> {
        self.find(mnemonic)
            .ok_or_else(|| PyAttributeError::new_err(mnemonic.to_owned()))
    }
}

#[pyclass(frozen)]
struct InstructionConstructor {
    registry: Arc<Registry>,
    index: usize,
}

#[pymethods]
impl InstructionConstructor {
    #[pyo3(signature = (*args))]
    fn __call__(&self, args: &Bound<'_, PyTuple>) -> PyResult<Instruction> {
        let entry = &self.registry.entries[self.index];
        if args.len() != entry.operands.len() {
            let name = entry.selector.qualified_name();
            return Err(PyTypeError::new_err(format!(
                "{name} takes {} operands, got {}",
                entry.operands.len(),
                args.len(),
            )));
        }
        let syntax = (entry.construct)(&mut PythonOperands {
            args,
            conversions: &self.registry.conversions,
        })?;
        Ok(Instruction {
            machine: self.registry.machine,
            selector: entry.selector,
            syntax,
        })
    }
}

/// A syntax instruction bound to its machine and device route.
#[pyclass(frozen)]
pub struct Instruction {
    machine: TypeId,
    selector: InstructionSelector,
    syntax: ErasedSyntax,
}

impl Instruction {
    /// Borrow the syntax instruction if it belongs to the requested machine.
    pub fn syntax<M: HasInstructionSet + 'static>(&self) -> Option<&M::Syntax>
    where
        M::Syntax: 'static,
    {
        if self.machine != TypeId::of::<M>() {
            return None;
        }
        self.syntax.downcast_ref()
    }
}

#[pymethods]
impl Instruction {
    #[getter]
    fn device_path(&self) -> Vec<&'static str> {
        self.selector.device_path.to_vec()
    }

    #[getter]
    fn dialect(&self) -> &'static str {
        self.selector.dialect
    }

    #[getter]
    fn mnemonic(&self) -> &'static str {
        self.selector.mnemonic
    }
}
