// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Cross-crate contracts emitted by the typed declaration macros.
//!
//! These traits are visible for generated code, not a manual producer API.
//! Their contracts may change with the owning macros; user implementations
//! are unsupported.
//! Actual types carry identity; static descriptions carry ordered source names.
//! Coverage is checked under the declaration's original generic bounds.
//!
//! Owning macros must force `validate` in a declaration-level const when the
//! description is fixed, and at concrete instruction-set association. An unused
//! generic associated constant is insufficient. Internal capability reporting
//! forces validation for its concrete monomorphization at code generation.

use crate::{AsyncExecute, Component, Execute, ExecutionCapability};
use std::marker::PhantomData;

pub use crate::inspection::{
    InspectInstruction, InspectOperands, InstructionOperand, InstructionView,
};

#[cfg(feature = "derive")]
pub use vihaco_parser_derive::__dialect_parsers;
#[cfg(feature = "derive")]
pub use vihaco_runtime_derive::{__generate_inventory, __inventory_collect};

/// Runtime-only consumers do not link the binary package.
#[doc(hidden)]
#[macro_export]
macro_rules! __vihaco_runtime_bytecode {
    ($($items:tt)*) => {};
}
pub use crate::__vihaco_runtime_bytecode as with_bytecode;

/// Constructor for a leaf with no operands, including an empty tuple struct.
pub trait UnitInstruction: Sized {
    const UNIT: Self;
}

/// Indexed instruction types; slots are not bytecode identities.
pub trait LeafAt<const SLOT: usize> {
    type Instruction: InstructionSpec;
    /// Immediate provider from which this slot was collected.
    type Source;
    const DEVICE_CODES: &'static [u8] = &[];
}

/// Distinguishes generated leaf constructors during trait resolution.
pub struct InstructionSlot<const SLOT: usize>;

/// Checks a named route against an inventory slot without exposing its marker.
pub trait RouteMatches<const SLOT: usize, Route> {}

/// The nominal inventory producer associated with a declaration.
pub trait HasInventory {
    type Provider;
}

pub fn require_inventory<C: HasInventory<Provider = P>, P>() {}

/// Dispatch a borrowed leaf through a child composite's own execution policy.
///
/// A slot selects a path in the child's inventory, including repeated leaf
/// types at different destinations. This contract exposes no field borrow.
pub trait DispatchLeaf<const SLOT: usize, I, Context: ?Sized> {
    fn dispatch_leaf(&mut self, instruction: &I, context: &Context) -> eyre::Result<()>;
}

pub use crate::capability::{InstructionCapability, capabilities};

/// One actual runtime instruction and its dialect identity.
pub trait InstructionSpec {
    /// Source representation selected by the instruction's generated types.
    type Syntax: Clone + std::fmt::Debug + PartialEq;
    type Dialect: DialectSpec;
    const MNEMONIC: &'static str;
}

/// Nominal dialect identity and its complete ordered instruction description.
pub trait DialectSpec {
    /// Generated leaves share one canonical dialect name and have distinct
    /// mnemonics, checked by the dialect macro before emission.
    const LEAVES: &'static [Leaf];
}

/// Declared dialect membership, independent of arbitrary Execute impls.
pub trait Supports<D: DialectSpec>: Component {}

/// Emitted by a dialect for components declaring that dialect.
pub trait Coverage<C: Component>: DialectSpec {}

/// Checks a component's declared coverage of a dialect.
pub fn require_coverage<C: Component, D: Coverage<C>>() {}

pub fn require_available<C, I>()
where
    I: InstructionSpec,
    C: ExecutionCapability<I>,
{
}

/// Checks execution support for a known component and instruction.
pub struct ExecutionProbe<C, I>(pub PhantomData<fn() -> (C, I)>);

/// Generated probes try the async receiver first and dereference for sync.
pub trait CheckExecution {
    fn check_execution(self);
}

impl<C: Execute<I>, I> CheckExecution for &ExecutionProbe<C, I> {
    fn check_execution(self) {}
}

impl<C: AsyncExecute<I>, I> CheckExecution for &&ExecutionProbe<C, I> {
    fn check_execution(self) {}
}

pub use crate::FieldPath;

/// Declaration-local device metadata.
/// Every device has an explicit code, independent of marker type identity.
/// Ordinary state fields are absent.
pub struct CompositeDevice {
    pub name: &'static str,
    pub code: u8,
    pub source: &'static [&'static str],
}

pub trait CompositeSpec {
    const DEVICES: &'static [CompositeDevice];
}

/// Canonical source selector for one declared instruction.
pub struct Leaf {
    pub dialect: &'static str,
    pub mnemonic: &'static str,
}

/// Borrowed immutable descriptions; no registry or dispatch table is needed.
pub enum Description {
    Component(&'static [&'static [Leaf]]),
    Composite(&'static [Device]),
}

pub struct Device {
    /// Canonical field name; parser aliases live in Field::SOURCE.
    pub name: &'static str,
    pub child: &'static Description,
}

/// Complete availability, independent of `HasInstructionSet` selection.
/// Composites reference every eligible child description in field order; a
/// child's executable set never filters these descriptions. Repeated child
/// types at distinct fields are distinct destinations. Parsing aliases live in
/// source metadata, so reports use one canonical path per instruction.
pub trait Capabilities {
    /// Raw generated data. Internal reporting uses the validated `capabilities`.
    const DESCRIPTION: &'static Description;
}

// str/slice PartialEq is not const-stable (including on Rust 1.96).
// Required only for cross-crate selector checks during const evaluation.
const fn equal(a: &str, b: &str) -> bool {
    let a = a.as_bytes();
    let b = b.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

// Each generated dialect list has one canonical dialect name. Different names
// cannot overlap; only matching names require instruction-pair comparisons.
const fn assert_disjoint_dialects(mut left: &[Leaf], right: &[Leaf]) {
    let (Some(left_head), Some(right_head)) = (left.first(), right.first()) else {
        return;
    };
    if !equal(left_head.dialect, right_head.dialect) {
        return;
    }
    while let Some((leaf, tail)) = left.split_first() {
        let mut candidates = right;
        while let Some((other, other_tail)) = candidates.split_first() {
            assert!(
                !equal(leaf.mnemonic, other.mnemonic),
                "overlapping canonical instruction selector"
            );
            candidates = other_tail;
        }
        left = tail;
    }
}

/// Check complete canonical selectors across dialects in a const context.
/// Source-name syntax and local alias collisions are checked by owning macros
/// with standard string/character operations before descriptions are emitted.
///
/// Repeated instruction selectors reject within one component. The same leaf
/// at distinct device destinations is valid. Every child is checked, including
/// children omitted from a downstream executable selection.
/// Dialect pairs are compared once. Different heads skip leaf comparisons;
/// matching heads use allocation-free pairwise mnemonic checks.
pub const fn validate(description: &Description) {
    match description {
        Description::Component(dialects) => {
            let mut remaining = *dialects;
            while let Some((dialect, tail)) = remaining.split_first() {
                let mut others = tail;
                while let Some((other, other_tail)) = others.split_first() {
                    assert_disjoint_dialects(dialect, other);
                    others = other_tail;
                }
                remaining = tail;
            }
        }
        Description::Composite(devices) => {
            let mut remaining = *devices;
            while let Some((device, tail)) = remaining.split_first() {
                validate(device.child);
                remaining = tail;
            }
        }
    }
}
