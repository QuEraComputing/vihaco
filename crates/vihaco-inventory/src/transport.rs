// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Keep the versioned export separate from the collector's child responses.
//!
//! An export retains each row's child slot. A response to a parent rewrites
//! only the slot to the local index. In both cases the originating dialect
//! index and opcode stay fixed because they are part of the VBC3 key.

use crate::{Any, Component, Composite, Inventory, Segment};
use proc_macro2::TokenStream;
use quote::{ToTokens, quote};
use syn::{
    Ident, LitInt, LitStr, Path, Result, Token, Type, bracketed, parenthesized,
    parse::{Parse, ParseStream},
};

impl Parse for Segment {
    /// Read a structural field identifier and its accepted source spellings.
    fn parse(input: ParseStream) -> Result<Self> {
        let body;
        parenthesized!(body in input);
        let name: Ident = body.parse()?;
        let source;
        bracketed!(source in body);
        let source = source.parse_terminated(<LitStr as Parse>::parse, Token![,])?;
        if source.is_empty() {
            return Err(syn::Error::new(
                name.span(),
                "inventory segment requires a canonical source spelling",
            ));
        }
        Ok(Self {
            name,
            source: source.into_iter().collect(),
        })
    }
}

impl ToTokens for Segment {
    /// Serialize a field segment for inventory transport between macro expansions.
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let Self { name, source } = self;
        tokens.extend(quote!((#name [#(#source),*])));
    }
}

/// A row in transit carries the slot assigned by the immediate child.
/// Once published to a parent it receives the new provider's local slot.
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
    /// A dialect assigns the original opcode. Its component sets the dialect index.
    pub fn dialect_leaf(dialect: &Ident, leaf: &Ident, slot: usize, unit: bool) -> Self {
        Self {
            dialect: dialect.clone(),
            leaf: leaf.clone(),
            slot,
            opcode: slot,
            unit,
            dialect_index: 0,
            segments: Vec::new(),
            codes: Vec::new(),
        }
    }

    fn at_slot(&self, slot: usize) -> TokenStream {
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

impl Record {
    pub(crate) fn instruction(&self, root: &Path, provider: &Type, slot: usize) -> Type {
        let slot = LitInt::new(&slot.to_string(), self.leaf.span());
        syn::parse_quote!(<#provider as #root::__private::LeafAt<#slot>>::Instruction)
    }
}

impl ToTokens for Any {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        tokens.extend(match self {
            Any::Component => quote!(component),
            Any::Composite => quote!(composite),
        });
    }
}

/// Bind a declaration to its own provider before publication.
pub fn declaration(
    kind: Any,
    item: syn::ItemStruct,
    root: Path,
    records: Vec<Record>,
) -> Inventory {
    let target = Path::from(item.ident.clone());
    Inventory::new(kind, item, target, root, records)
}

/// Rebase slots only for the parent collecting this inventory as a child.
pub fn child_records(inventory: &Inventory) -> TokenStream {
    inventory
        .entries()
        .map(|e| e.record.at_slot(e.slot()))
        .collect()
}

/// Only the declaration travels across crates. The query supplies both paths.
pub fn export_item(inventory: &Inventory) -> TokenStream {
    let kind = inventory.kind();
    let signature = inventory.signature();
    let records = &inventory.records;
    quote!(inventory_v1! { #kind #signature #(#records)* })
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
