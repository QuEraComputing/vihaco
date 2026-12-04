// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Export a concrete vihaco machine from a PyO3 extension.

mod operand;
mod registry;

use pyo3::prelude::*;
use vihaco_runtime::HasInstructionRegistry;

pub use operand::{Label, OperandConversions};
pub use registry::{Instruction, Machine};

/// Export the machine as the Python module's `machine` attribute.
///
/// Uses the standard operand conversions. Registration returns a Python
/// exception if any instruction needs an unregistered conversion.
pub fn register_machine<M>(module: &Bound<'_, PyModule>) -> PyResult<()>
where
    M: HasInstructionRegistry + 'static,
    M::Syntax: Send + Sync + 'static,
{
    register_machine_with::<M>(module, OperandConversions::default())
}

/// Export the machine with application-provided operand conversions.
pub fn register_machine_with<M>(
    module: &Bound<'_, PyModule>,
    conversions: OperandConversions,
) -> PyResult<()>
where
    M: HasInstructionRegistry + 'static,
    M::Syntax: Send + Sync + 'static,
{
    let machine = Machine::new::<M>(conversions)?;
    module.add_class::<Label>()?;
    module.add_class::<Machine>()?;
    module.add_class::<Instruction>()?;
    module.add("machine", machine)
}
