// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Generate Rust items from a Vihaco component or composite.
//!
//! In the crate using the machine, call
//! `vihaco::with_inventory!(devices::Bench => tools::leaf_types);`.
//! Vihaco invokes the procedural macro once with the completed [Inventory].
//! The expansion appears at the call site. The same syntax works with
//! `vihaco_runtime::with_inventory!` when its `derive` feature is enabled.
//!
//! In the `tools` proc-macro crate, depend on `vihaco-inventory`, `syn` 2 and
//! `quote` 1. This consumer generates a type alias for the queried machine
//! and a tuple of its runtime instructions.
//!
//! ```no_run
//! # extern crate proc_macro;
//! use proc_macro::TokenStream;
//! use quote::quote;
//! use syn::parse_macro_input;
//! use vihaco_inventory::Inventory;
//!
//! pub fn leaf_types(input: TokenStream) -> TokenStream {
//!     let inventory = parse_macro_input!(input as Inventory);
//!     let types = inventory.entries().map(|entry| entry.instruction_type());
//!     let target = inventory.target();
//!     quote! {
//!         type Target = #target;
//!         type Leaves = (#(#types,)*);
//!     }
//!     .into()
//! }
//! ```
//!
//! Export the function with `#[proc_macro]`. Put each call in its own module
//! if the generated names would collide. An empty inventory produces
//! `type Leaves = ();`. A leaf reached through two devices appears twice.
//!
//! # Choosing an inventory kind
//!
//! The default `Inventory` accepts both declaration kinds. Its [`Inventory::kind`]
//! returns [`Any`], even for a composite with no devices. Use [`Inventory::visit`]
//! to dispatch to two differently typed generators.
//!
//! A generator for just one kind can parse `Inventory<Component>` or
//! `Inventory<Composite>` directly. A mismatched declaration produces a
//! diagnostic at the target path before the generator runs.
//!
//! ```no_run
//! # extern crate proc_macro;
//! # use proc_macro::TokenStream;
//! use syn::parse_macro_input;
//! use vihaco_inventory::{Composite, Inventory};
//!
//! pub fn devices(input: TokenStream) -> TokenStream {
//!     let inventory = parse_macro_input!(input as Inventory<Composite>);
//!     let fields = inventory.entries().map(|entry| entry.field_marker());
//!     quote::quote!(type Fields = (#(#fields,)*);).into()
//! }
//! ```
//!
//! # Paths and visibility
//!
//! [Inventory::target] preserves the path supplied by the caller, including
//! concrete arguments such as `devices::Cpu<u16>`. [Inventory::signature]
//! retains the declaration's original parameters and bounds. Those bounds
//! can refer to names visible only in the defining module.
//!
//! Use [Entry::instruction_type] and [Entry::syntax_type] to generate Rust
//! types. Rust resolves each projection through the declaration's provider,
//! even when the route crosses private fields. [Entry::mnemonic] returns a
//! Rust expression to interpolate in generated code. Parsing an inventory
//! does not evaluate types or constants.
//!
//! # Ordering and encoding
//!
//! [Inventory::entries] follows declaration order, expanding each device in
//! place. Components have empty routes. For composites, [Entry::route] starts
//! at the outermost device. Each [Segment] has a Rust field name and a list
//! of source spellings, canonical first. Aliases add no entries.
//!
//! [Entry::slot] indexes this inventory. [Entry::child_slot] indexes the
//! immediate child. Neither is a VBC3 opcode. A VBC3 key consists of the
//! [device codes](Entry::device_codes), [dialect index](Entry::dialect_index)
//! and [opcode](Entry::opcode), in that order. The bytecode adapter requires
//! distinct keys whose parts each fit in a byte.
//!
//! Use the [`syn::parse::Parse`] implementation to read the input. The token
//! layout is private and versioned. Unsupported versions produce a parse error.

mod kind;
pub use kind::{Any, Component, Composite, Kind};

use proc_macro2::TokenStream;
use quote::{ToTokens, quote};
use syn::{
    Ident, LitInt, LitStr, Path, Result, Token, Type, bracketed, parenthesized,
    parse::{Parse, ParseStream},
};

/// A field along an instruction route.
#[derive(Clone)]
pub struct Segment {
    /// Rust field identifier, including its raw prefix if present.
    pub name: Ident,
    /// Canonical source spelling followed by aliases in declaration order.
    pub source: Vec<LitStr>,
}

impl Parse for Segment {
    /// Read a structural field identifier and its accepted source spellings.
    fn parse(input: ParseStream) -> Result<Self> {
        let body;
        parenthesized!(body in input);
        let name = body.parse()?;
        let source;
        bracketed!(source in body);
        let source = source
            .parse_terminated(<LitStr as Parse>::parse, Token![,])?
            .into_iter()
            .collect();
        Ok(Self { name, source })
    }
}

impl ToTokens for Segment {
    /// Serialize a field segment for inventory transport between macro expansions.
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let Self { name, source } = self;
        tokens.extend(quote!((#name [#(#source),*])));
    }
}

#[doc(hidden)]
#[derive(Clone)]
pub struct Record {
    pub segments: Vec<Segment>,
    pub dialect: Ident,
    pub leaf: Ident,
    pub slot: usize,
    // These are fixed by the originating declarations, even when the
    // provider assigns a different slot to the leaf at every level.
    pub dialect_index: usize,
    pub opcode: usize,
    pub unit: bool,
    pub codes: Vec<LitInt>,
}

impl Parse for Record {
    /// Read a producer's structural leaf identity, slot, and device code path.
    fn parse(input: ParseStream) -> Result<Self> {
        let body;
        parenthesized!(body in input);
        let fields;
        bracketed!(fields in body);
        let mut segments = Vec::new();
        while !fields.is_empty() {
            segments.push(fields.parse()?);
        }
        let dialect = body.parse()?;
        let leaf = body.parse()?;
        let slot = body.parse::<LitInt>()?.base10_parse()?;
        let codes;
        bracketed!(codes in body);
        let codes = codes
            .parse_terminated(LitInt::parse, Token![,])?
            .into_iter()
            .collect();
        Ok(Self {
            segments,
            dialect,
            leaf,
            slot,
            codes,
            dialect_index: body.parse::<LitInt>()?.base10_parse()?,
            opcode: body.parse::<LitInt>()?.base10_parse()?,
            unit: body.parse::<syn::LitBool>()?.value,
        })
    }
}

impl Record {
    pub fn at_slot(&self, slot: usize) -> TokenStream {
        let Self {
            segments,
            dialect,
            leaf,
            codes,
            dialect_index,
            opcode,
            unit,
            ..
        } = self;
        let slot = LitInt::new(&slot.to_string(), leaf.span());
        quote!(([#(#segments)*] #dialect #leaf #slot [#(#codes),*] #dialect_index #opcode #unit))
    }
}

impl ToTokens for Record {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        tokens.extend(self.at_slot(self.slot));
    }
}

/// Implementation details shared with the declaration macros.
#[doc(hidden)]
pub mod __private {
    use proc_macro2::Span;
    use quote::format_ident;
    use syn::{Ident, Path, PathArguments, ext::IdentExt};
    /// Derive the fixed companion namespace used to query a component or composite inventory.
    pub fn module_ident(name: &Ident) -> Ident {
        format_ident!("__vihaco_inventory_{}", name.unraw(), span = name.span())
    }

    /// Encode the field, dialect, and leaf names into a readable, unambiguous flat variant name.
    pub fn variant_ident<'a>(names: impl IntoIterator<Item = &'a Ident>, span: Span) -> Ident {
        let name = names
            .into_iter()
            .map(|name| name.unraw().to_string().replace('_', "_u"))
            .collect::<Vec<_>>()
            .join("__");
        format_ident!("V_{name}", span = span)
    }

    pub fn phase_ident(name: &Ident) -> Ident {
        format_ident!("__vihaco_{}InstructionPhase", name.unraw())
    }

    pub fn runtime_ident(composite: &Ident) -> Ident {
        format_ident!(
            "__vihaco_{}Instruction",
            composite.unraw(),
            span = composite.span()
        )
    }

    /// Derive the reproducible companion namespace used to look up field markers.
    pub fn field_module_ident(composite: &Ident) -> Ident {
        format_ident!(
            "__vihaco_fields_{}",
            composite.unraw(),
            span = composite.span()
        )
    }

    pub fn companion(target: &Path) -> Path {
        let mut path = target.clone();
        for segment in &mut path.segments {
            segment.arguments = PathArguments::None;
        }
        let last = path.segments.last_mut().expect("nonempty declaration path");
        last.ident = module_ident(&last.ident);
        path
    }
}

impl Record {
    pub fn instruction(&self, root: &Path, provider: &Type, slot: usize) -> Type {
        let slot = LitInt::new(&slot.to_string(), self.leaf.span());
        syn::parse_quote!(<#provider as #root::__private::LeafAt<#slot>>::Instruction)
    }
}

/// A complete declaration viewed from the caller of `with_inventory!`.
pub struct Inventory<K: Kind = Any> {
    origin: proc_macro2::Span,
    kind: K,
    signature: syn::ItemStruct,
    target: Path,
    root: Path,
    provider: Type,
    records: Vec<Record>,
}

impl Inventory {
    #[doc(hidden)]
    pub fn new(
        kind: Any,
        signature: syn::ItemStruct,
        target: Path,
        root: Path,
        records: Vec<Record>,
    ) -> Self {
        let companion = __private::companion(&target);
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

    // Aliases affect companion lookup, but the declaration determines the
    // names of generated items. Resolve them in the caller's context.
    fn declaration_ident(&self) -> Ident {
        let mut ident = self.signature.ident.clone();
        ident.set_span(self.target.segments.last().unwrap().ident.span());
        ident
    }

    /// Local aggregate name for code emitted beside a composite declaration.
    pub fn runtime_ident(&self) -> Ident {
        __private::runtime_ident(&self.declaration_ident())
    }

    /// Local phase trait used by nonempty composite instruction sets.
    pub fn phase_ident(&self) -> Ident {
        __private::phase_ident(&self.declaration_ident())
    }

    /// All leaves in declaration order. Repeated types retain distinct slots.
    pub fn entries(&self) -> impl ExactSizeIterator<Item = Entry<'_, K>> + Clone {
        self.records.iter().enumerate().map(|(slot, record)| Entry {
            inventory: self,
            slot,
            record,
        })
    }

    #[doc(hidden)]
    pub fn child_records(&self) -> TokenStream {
        self.entries().map(|e| e.record.at_slot(e.slot)).collect()
    }
}

/// One destination in a published inventory.
#[derive(Clone, Copy)]
pub struct Entry<'a, K: Kind = Any> {
    inventory: &'a Inventory<K>,
    slot: usize,
    record: &'a Record,
}

impl<'a, K: Kind> Entry<'a, K> {
    /// Position in this declaration, used for instruction projections.
    pub fn slot(self) -> usize {
        self.slot
    }

    /// Original position in the immediate device or dialect.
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
        let origin = self.inventory.target.segments.last().unwrap().ident.span();
        __private::variant_ident(names, self.leaf().span().resolved_at(origin))
    }

    /// Associated type name for this slot in the composite phase trait.
    pub fn phase_member(self) -> Ident {
        quote::format_ident!("Instruction{}", self.slot)
    }

    fn first_marker(self) -> Option<Path> {
        let field = &self.route().first()?.name;
        let mut path = self.inventory.target.clone();
        let last = path.segments.last_mut()?;
        last.ident = __private::field_module_ident(&last.ident);
        last.arguments = syn::PathArguments::None;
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

// The exported item contains only declaration metadata. The invoking crate
// supplies both paths, so aliases and renamed framework dependencies survive.
impl Inventory {
    #[doc(hidden)]
    pub fn export_item(&self) -> TokenStream {
        let kind = match self.kind {
            Any::Component => quote!(component),
            Any::Composite => quote!(composite),
        };
        let signature = &self.signature;
        let records = &self.records;
        quote!(inventory_v1! { #kind #signature #(#records)* })
    }
}

impl Parse for Inventory<Component> {
    fn parse(input: ParseStream) -> Result<Self> {
        Inventory::<Any>::parse(input)?.into_component()
    }
}

impl Parse for Inventory<Composite> {
    fn parse(input: ParseStream) -> Result<Self> {
        Inventory::<Any>::parse(input)?.into_composite()
    }
}

impl Parse for Inventory {
    fn parse(input: ParseStream) -> Result<Self> {
        let target = input.parse()?;
        let origin = input.parse::<Token![;]>()?.span;
        let root = input.parse()?;
        input.parse::<Token![;]>()?;
        let version: Ident = input.parse()?;
        if version != "inventory_v1" {
            return Err(syn::Error::new(
                version.span(),
                "unsupported Vihaco inventory version",
            ));
        }
        input.parse::<Token![!]>()?;
        let body;
        syn::braced!(body in input);
        let kind = body.parse()?;
        let signature = body.parse()?;
        let mut records = Vec::new();
        while !body.is_empty() {
            let record: Record = body.parse()?;
            if record.segments.len() != record.codes.len()
                || (kind == Any::Composite) == record.segments.is_empty()
            {
                return Err(syn::Error::new(
                    record.leaf.span(),
                    "invalid inventory route",
                ));
            }
            records.push(record);
        }
        let mut model = Self::new(kind, signature, target, root, records);
        model.origin = origin;
        Ok(model)
    }
}

impl Parse for Any {
    fn parse(input: ParseStream) -> Result<Self> {
        let ident: Ident = input.parse()?;
        match ident.to_string().as_str() {
            "component" => Ok(Self::Component),
            "composite" => Ok(Self::Composite),
            _ => Err(syn::Error::new(ident.span(), "invalid inventory kind")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::parse_quote;

    #[test]
    fn typed_queries_validate_the_declaration_even_without_entries() {
        let empty = quote!(Rack; rt; inventory_v1! { composite struct Rack; });
        let cpu =
            quote!(Cpu; rt; inventory_v1! { component struct Cpu; ([] gate Open 0 [] 0 0 true) });
        let rack = syn::parse2::<Inventory<Composite>>(empty.clone()).unwrap();
        assert_eq!(rack.kind(), Composite);
        assert_eq!(rack.entries().len(), 0);
        let component = syn::parse2::<Inventory<Component>>(cpu.clone()).unwrap();
        assert_eq!(component.kind(), Component);
        assert_eq!(component.entries().next().unwrap().leaf(), "Open");
        assert!(syn::parse2::<Inventory<Component>>(empty.clone()).is_err());
        assert!(syn::parse2::<Inventory<Composite>>(cpu.clone()).is_err());
        let inventory = syn::parse2::<Inventory>(cpu).unwrap();
        assert_eq!(inventory.kind(), Any::Component);
        assert!(inventory.into_composite().is_err());
        let inventory = syn::parse2::<Inventory>(empty).unwrap();
        assert_eq!(inventory.kind(), Any::Composite);
        assert!(inventory.into_component().is_err());
    }

    #[test]
    fn narrowing_preserves_caller_paths_and_device_markers() {
        let inventory: Inventory = parse_quote! {
            devices::Rack<u8>; ::vm; inventory_v1! {
                composite struct Rack<T>;
                ([(port ["port"])] gate Open 0 [7] 0 0 true)
            }
        };
        let marker = inventory.entries().next().unwrap().field_marker().unwrap();
        let rack = inventory.into_composite().unwrap();
        let entry: Entry<'_, Composite> = rack.entries().next().unwrap();
        let typed = entry.field_marker();
        assert_eq!(quote!(#marker).to_string(), quote!(#typed).to_string());
        assert_eq!(
            quote!(#typed).to_string(),
            quote!(devices::__vihaco_fields_Rack::__markers::port).to_string()
        );
        assert_eq!(rack.root().segments[0].ident, "vm");
    }

    #[test]
    fn local_slots_preserve_each_child_slot() {
        let row: Record =
            parse_quote!(([(tx ["tx"])(channel ["channel","rf"])] gate Open 2 [19,8] 1 0 true));
        let inventory = Inventory::new(
            Any::Composite,
            parse_quote!(
                struct Bench;
            ),
            parse_quote!(Bench),
            parse_quote!(::rt),
            vec![row],
        );
        let entry = inventory.entries().next().unwrap();
        assert_eq!((entry.slot(), entry.child_slot()), (0, 2));
        assert_eq!(entry.route()[1].source[1].value(), "rf");
        assert_eq!(entry.variant_ident(), "V_tx__channel__gate__Open");
        let syntax = entry.syntax_type();
        assert!(quote!(#syntax).to_string().contains("LeafAt < 0 >"));
        let parent_row: Record = syn::parse2(inventory.child_records()).unwrap();
        assert_eq!(
            (parent_row.slot, parent_row.dialect_index, parent_row.opcode),
            (0, 1, 0)
        );
        assert!(parent_row.unit);
    }

    #[test]
    fn lookup_strips_arguments_only_from_the_companion() {
        let target: Path = parse_quote!(::other::r#type<u8>);
        let path = __private::companion(&target);
        assert_eq!(
            quote!(#path).to_string(),
            quote!(::other::__vihaco_inventory_type).to_string()
        );
        assert_eq!(
            quote!(#target).to_string(),
            quote!(::other::r#type<u8>).to_string()
        );
    }

    #[test]
    fn exported_declarations_use_caller_paths() {
        for body in [
            quote!(composite struct Empty;),
            quote!(component struct Cpu<T> where T: Clone; ([] arithmetic Add 0 [] 0 0 false)),
            quote!(composite struct Rack; ([(channel ["channel","rf"])] tone Stop 1 [8] 0 1 true)),
        ] {
            let inv: Inventory = parse_quote!(other::Alias; ::vm; inventory_v1! { #body });
            let item = inv.export_item();
            let imported: Inventory = parse_quote!(devices::Port<u8>; ::rt; #item);
            assert_eq!(item.to_string(), imported.export_item().to_string());
            let provider = imported.provider();
            assert_eq!(
                quote!(#provider).to_string(),
                quote!(devices::__vihaco_inventory_Port::Provider).to_string()
            );
            assert_eq!(imported.root().segments[0].ident, "rt");
        }
    }

    #[test]
    fn rejects_unknown_versions_and_incomplete_routes() {
        for input in [
            quote!(Bench; rt; inventory_v2! { composite struct Bench; }),
            quote!(Bench; rt; inventory_v1! { composite struct Bench; ([] gate Open 0 [] 0 0 true) }),
            quote!(Bench; rt; inventory_v1! { composite struct Bench; ([(tx ["tx"])] gate Open 0 [] 0 0 true) }),
            quote!(Bench; rt; inventory_v1! { component struct Bench; ([] gate Open 0 []) }),
        ] {
            assert!(syn::parse2::<Inventory>(input).is_err());
        }
    }

    #[test]
    fn projection_uses_the_requested_provider_slot() {
        let row: Record =
            parse_quote!(([(r#type ["type", "host"])] arithmetic Add 2 [8] 0 1 false));
        let ty = row.instruction(&parse_quote!(::rt), &parse_quote!(BenchProvider), 5);
        let expected: Type =
            parse_quote!(<BenchProvider as ::rt::__private::LeafAt<5>>::Instruction);
        assert_eq!(quote!(#ty).to_string(), quote!(#expected).to_string());
        assert_eq!(row.segments[0].source[1].value(), "host");
    }
}
