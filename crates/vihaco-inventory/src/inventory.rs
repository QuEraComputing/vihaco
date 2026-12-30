// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Declaration metadata and ordered leaf iteration.

use crate::{Any, Component, Composite, Entry, Kind, names, transport::Record};
use syn::{Ident, Path, Type};

/// A complete declaration viewed from the caller of `with_inventory!`.
pub struct Inventory<K: Kind = Any> {
    pub(crate) origin: proc_macro2::Span,
    kind: K,
    signature: syn::ItemStruct,
    target: Path,
    root: Path,
    provider: Type,
    pub(crate) records: Vec<Record>,
}

impl Inventory {
    pub(crate) fn new(
        kind: Any,
        signature: syn::ItemStruct,
        target: Path,
        root: Path,
        records: Vec<Record>,
    ) -> Self {
        let companion = names::companion(&target);
        let provider = syn::parse_quote!(#companion::Provider);
        Self {
            origin: proc_macro2::Span::call_site(),
            kind,
            signature,
            target,
            root,
            provider,
            records,
        }
    }

    // Only the checked conversions and exhaustive dispatch can change the
    // constraint. Move the parsed data intact, including the query span.
    fn with_kind<K: Kind>(self, kind: K) -> Inventory<K> {
        Inventory {
            kind,
            origin: self.origin,
            signature: self.signature,
            target: self.target,
            root: self.root,
            provider: self.provider,
            records: self.records,
        }
    }

    /// Require a component, reporting a mismatch at the query target.
    pub fn into_component(self) -> syn::Result<Inventory<Component>> {
        match self.kind {
            Any::Component => Ok(self.with_kind(Component)),
            Any::Composite => Err(syn::Error::new_spanned(
                self.target,
                "expected a component inventory, found a composite",
            )),
        }
    }

    /// Require a composite, reporting a mismatch at the query target.
    pub fn into_composite(self) -> syn::Result<Inventory<Composite>> {
        match self.kind {
            Any::Composite => Ok(self.with_kind(Composite)),
            Any::Component => Err(syn::Error::new_spanned(
                self.target,
                "expected a composite inventory, found a component",
            )),
        }
    }

    /// Run the generator for the published kind without parsing the inventory again.
    pub fn visit<R>(
        self,
        component: impl FnOnce(&Inventory<Component>) -> R,
        composite: impl FnOnce(&Inventory<Composite>) -> R,
    ) -> R {
        match self.kind {
            Any::Component => component(&self.with_kind(Component)),
            Any::Composite => composite(&self.with_kind(Composite)),
        }
    }
}

impl<K: Kind> Inventory<K> {
    /// Span of the query in its invoking declaration.
    ///
    /// Use this with `quote_spanned!` when emitting related bindings and
    /// references. It keeps diagnostics anchored at the invocation across
    /// the intermediate export and callback expansions.
    pub fn span(&self) -> proc_macro2::Span {
        self.origin
    }

    /// Component or composite, including when the inventory is empty.
    pub fn kind(&self) -> K {
        self.kind
    }

    /// The queried path, including the caller's concrete type arguments.
    pub fn target(&self) -> &Path {
        &self.target
    }

    /// The original declaration name and generics, represented by a unit
    /// struct. Its bounds are meaningful in the declaration's scope.
    pub fn signature(&self) -> &syn::ItemStruct {
        &self.signature
    }

    /// The framework path in the caller's scope.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The companion type on which Rust resolves instruction projections.
    pub fn provider(&self) -> &Type {
        &self.provider
    }

    pub(crate) fn target_ident(&self) -> &Ident {
        &self
            .target
            .segments
            .last()
            .expect("nonempty declaration path")
            .ident
    }

    // Aliases affect companion lookup, but the declaration determines the
    // names of generated items. Resolve them in the caller's context.
    fn declaration_ident(&self) -> Ident {
        let mut ident = self.signature.ident.clone();
        ident.set_span(self.target_ident().span());
        ident
    }

    /// Local aggregate name for code emitted beside a composite declaration.
    pub fn runtime_ident(&self) -> Ident {
        names::runtime_ident(&self.declaration_ident())
    }

    /// Local phase trait used by nonempty composite instruction sets.
    pub fn phase_ident(&self) -> Ident {
        names::phase_ident(&self.declaration_ident())
    }

    /// All leaves in declaration order. Repeated types retain distinct slots.
    pub fn entries(&self) -> impl ExactSizeIterator<Item = Entry<'_, K>> + Clone {
        self.records.iter().enumerate().map(|(slot, record)| Entry {
            inventory: self,
            slot,
            record,
        })
    }
}
