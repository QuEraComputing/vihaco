// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Rust projections retain caller hygiene and resolve through the local slot.

use crate::{Any, Composite, Inventory, Kind, names, transport::Record};
use syn::{Ident, LitInt, LitStr, Path, Type};

/// A field along an instruction route.
#[derive(Clone)]
pub struct Segment {
    /// Rust field identifier, including its raw prefix if present.
    pub name: Ident,
    /// Canonical source spelling followed by aliases in declaration order.
    pub source: Vec<LitStr>,
}

/// One destination in a published inventory.
#[derive(Clone, Copy)]
pub struct Entry<'a, K: Kind = Any> {
    pub(crate) inventory: &'a Inventory<K>,
    pub(crate) slot: usize,
    pub(crate) record: &'a Record,
}

impl<'a, K: Kind> Entry<'a, K> {
    /// Position in this declaration, used for instruction projections.
    pub fn slot(self) -> usize {
        self.slot
    }

    /// Original position in the immediate device or dialect.
    ///
    /// Two identical devices each have a child slot zero. Their parent
    /// assigns different [local slots](Self::slot) to those two leaves.
    pub fn child_slot(self) -> usize {
        self.record.slot
    }

    /// Outer-to-inner field names and accepted source spellings.
    pub fn route(self) -> &'a [Segment] {
        &self.record.segments
    }

    /// Canonical dialect identifier.
    pub fn dialect(self) -> &'a Ident {
        &self.record.dialect
    }

    /// Rust leaf name. Use [Self::mnemonic] for its SST spelling.
    pub fn leaf(self) -> &'a Ident {
        &self.record.leaf
    }

    /// Device codes in route order, retaining the original literal spans.
    pub fn device_codes(self) -> &'a [LitInt] {
        &self.record.codes
    }

    /// Position of the dialect in the originating component.
    pub fn dialect_index(self) -> usize {
        self.record.dialect_index
    }

    /// Position of the leaf in the originating dialect.
    pub fn opcode(self) -> usize {
        self.record.opcode
    }

    /// Whether the instruction has no operands, including empty tuples.
    pub fn is_unit(self) -> bool {
        self.record.unit
    }

    /// Flat variant identifier used by composite instruction patterns.
    pub fn variant_ident(self) -> Ident {
        let names = self
            .route()
            .iter()
            .map(|s| &s.name)
            .chain([self.dialect(), self.leaf()]);
        // Point diagnostics at the authored leaf but resolve the generated
        // name beside the query, including when the export crosses crates.
        let origin = self.inventory.target_ident().span();
        names::variant_ident(names, self.leaf().span().resolved_at(origin))
    }

    /// Associated type name for this slot in the composite phase trait.
    pub fn phase_member(self) -> Ident {
        quote::format_ident!("Instruction{}", self.slot)
    }

    fn first_marker(self) -> Option<Path> {
        let field = &self.route().first()?.name;
        let path = names::field_companion(self.inventory.target());
        Some(syn::parse_quote!(#path::__markers::#field))
    }

    /// Project the provider of the immediate child without naming its module.
    pub fn child_provider(self) -> Type {
        let root = self.inventory.root();
        let provider = self.inventory.provider();
        let slot = self.slot;
        syn::parse_quote!(<#provider as #root::__private::LeafAt<#slot>>::Source)
    }

    /// Project the Rust instruction type without naming its defining module.
    pub fn instruction_type(self) -> Type {
        self.record
            .instruction(self.inventory.root(), self.inventory.provider(), self.slot)
    }

    /// Project the instruction's syntax representation.
    pub fn syntax_type(self) -> Type {
        let root = self.inventory.root();
        let ty = self.instruction_type();
        syn::parse_quote_spanned!(self.inventory.span()=> <#ty as #root::__private::InstructionSpec>::Syntax)
    }

    /// Project the nominal dialect identity.
    pub fn dialect_type(self) -> Type {
        let root = self.inventory.root();
        let ty = self.instruction_type();
        syn::parse_quote!(<#ty as #root::__private::InstructionSpec>::Dialect)
    }

    /// Rust expression for the instruction's canonical mnemonic.
    pub fn mnemonic(self) -> syn::Expr {
        let root = self.inventory.root();
        let ty = self.instruction_type();
        syn::parse_quote!(<#ty as #root::__private::InstructionSpec>::MNEMONIC)
    }
}

impl Entry<'_, Any> {
    /// The marker of the first device, or `None` for a component instruction.
    pub fn field_marker(self) -> Option<Path> {
        self.first_marker()
    }
}

impl Entry<'_, Composite> {
    /// The first device marker. Every composite entry has a nonempty route.
    pub fn field_marker(self) -> Path {
        self.first_marker().expect("validated composite route")
    }
}
