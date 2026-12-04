// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use std::marker::PhantomData;

use eyre::Result;
use vihaco_module::module::ModuleBuilder;

use crate::Effects;

/// The instruction types exposed by a device to its two execution layers.
pub trait HasInstructionSet {
    /// The instruction consumed by the runtime device.
    type Runtime;

    /// The instruction parsed from source syntax.
    type Syntax;

    /// Start building a module for this machine with the standard value and type model.
    fn module_builder<'a>() -> ModuleBuilder<'a, Self::Runtime>
    where
        Self: Sized,
    {
        ModuleBuilder::new()
    }

    /// Select the device route for constructing runtime instructions.
    ///
    /// Select the route with `field!`, for example
    /// `Machine::instruction_at::<field!(Machine::cpu)>().build(control::Halt)`.
    fn instruction_at<Route>() -> InstructionBuilder<Self::Runtime, Route>
    where
        Self: Sized,
    {
        InstructionBuilder(PhantomData)
    }
}

/// Constructs runtime instructions for one device route.
pub struct InstructionBuilder<Runtime, Route>(PhantomData<fn() -> (Runtime, Route)>);

impl<Runtime, Route> InstructionBuilder<Runtime, Route> {
    /// Build a runtime instruction from a leaf declared at this route.
    pub fn build<Slot>(&self, leaf: impl IntoInstruction<Runtime, Route, Slot>) -> Runtime {
        leaf.into_instruction()
    }
}

/// Convert a leaf into a composite runtime instruction for a specific device route.
///
/// `#[composite]` implements this trait for each declared route and leaf pair.
/// Call [`HasInstructionSet::instruction_at`] to construct an instruction for a
/// concrete machine, or use this trait as a bound in generic code. The slot
/// is inferred from the declared route and leaf.
pub trait IntoInstruction<Runtime, Route, Slot> {
    /// Wrap the leaf in the runtime instruction for `Route`.
    fn into_instruction(self) -> Runtime;
}

/// An execution-capable device, independent of its executable instruction set.
pub trait Component {}

/// A machine assembled from device fields, independent of executable selection.
pub trait Composite {}

pub fn expect_exactly_one_effect<E>(effects: Effects<E>) -> Result<E> {
    match effects {
        Effects::None => Err(eyre::eyre!("expected exactly one effect, got 0")),
        Effects::One(effect) => Ok(effect),
        Effects::Many(mut effects) => match effects.len() {
            0 => Err(eyre::eyre!("expected exactly one effect, got 0")),
            1 => Ok(effects.pop().expect("one effect is present")),
            effect_count => Err(eyre::eyre!(
                "expected exactly one effect, got {}",
                effect_count
            )),
        },
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompositeMetadata {
    pub devices: &'static [vihaco_abi::metadata::DeviceMetadata],
    pub source_symbol_aliases: &'static [vihaco_abi::metadata::SourceSymbolAliasMetadata],
}

impl CompositeMetadata {
    pub fn devices(&self) -> &'static [vihaco_abi::metadata::DeviceMetadata] {
        self.devices
    }

    pub fn device_by_name(
        &self,
        name: &str,
    ) -> Option<&'static vihaco_abi::metadata::DeviceMetadata> {
        self.devices.iter().find(|device| device.name == name)
    }

    pub fn source_symbol_aliases(
        &self,
    ) -> &'static [vihaco_abi::metadata::SourceSymbolAliasMetadata] {
        self.source_symbol_aliases
    }

    pub fn source_symbol_device_code(&self, name: &str) -> Option<u8> {
        if let Some(alias) = self
            .source_symbol_aliases
            .iter()
            .find(|alias| alias.name == name)
        {
            return Some(alias.device_code);
        }
        self.device_by_name(name).map(|device| device.code)
    }

    pub fn validate_source_symbols<I, V, Ty, Info>(
        &self,
        module: &vihaco_module::module::LocalModule<I, V, Ty, Info>,
    ) -> Result<()> {
        let unresolved: Vec<String> = module
            .source_symbols
            .iter()
            .filter(|symbol| self.source_symbol_device_code(&symbol.name).is_none())
            .map(|symbol| format!("{}: {}", symbol.index, symbol.name))
            .collect();

        if unresolved.is_empty() {
            return Ok(());
        }

        Err(eyre::eyre!(
            "module declares unresolved source symbols for this machine: {}",
            unresolved.join(", ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::expect_exactly_one_effect;
    use crate::Effects;

    #[test]
    fn expect_exactly_one_effect_accepts_single_effect() {
        let effect = expect_exactly_one_effect(Effects::one(7)).unwrap();

        assert_eq!(effect, 7);
    }

    #[test]
    fn expect_exactly_one_effect_rejects_zero_effects() {
        let err = expect_exactly_one_effect::<u8>(Effects::none()).unwrap_err();

        assert_eq!(err.to_string(), "expected exactly one effect, got 0");
    }

    #[test]
    fn expect_exactly_one_effect_rejects_multiple_effects() {
        let err = expect_exactly_one_effect(Effects::from(vec![1, 2])).unwrap_err();

        assert_eq!(err.to_string(), "expected exactly one effect, got 2");
    }

    #[test]
    fn expect_exactly_one_effect_accepts_one_item_in_many() {
        let effects = Effects::Many([7].into_iter().collect());

        assert_eq!(expect_exactly_one_effect(effects).unwrap(), 7);
    }

    #[test]
    fn expect_exactly_one_effect_rejects_empty_many() {
        let effects = Effects::Many([].into_iter().collect());
        let err = expect_exactly_one_effect::<u8>(effects).unwrap_err();

        assert_eq!(err.to_string(), "expected exactly one effect, got 0");
    }
}
