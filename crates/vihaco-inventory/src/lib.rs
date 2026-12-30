// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Structural metadata and Rust type projections for Vihaco procedural macros.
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

#[cfg(test)]
mod tests {
    use super::*;
    use syn::parse_quote;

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
