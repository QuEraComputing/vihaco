// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Validate the declaration once before emitting independent field,
//! capability and inventory implementations.

mod capabilities;
mod fields;
mod parse;

use crate::common::gates;
use proc_macro2::TokenStream;
use quote::quote;
use syn::{Ident, ItemStruct, LitStr, Meta, Path, Result, Type, Visibility};

/// All devices have a unique u8 code and a resolvable child declaration.
struct Device {
    code: u8,
    aliases: Vec<LitStr>,
    path: Path,
}

struct Field {
    ident: Ident,
    ty: Type,
    device: Option<Device>,
    source: String,
    visibility: Visibility,
    gates: Vec<Meta>,
    program: bool,
}

struct Composite {
    item: ItemStruct,
    root: Path,
    fields: Vec<Field>,
}

impl Composite {
    fn devices(&self) -> impl Iterator<Item = (&Field, &Device)> {
        self.fields
            .iter()
            .filter_map(|field| field.device.as_ref().map(|device| (field, device)))
    }
}

/// Generate typed field routes, capabilities, and flat instruction inventory queries.
pub(crate) fn expand(options: TokenStream, item: TokenStream) -> Result<TokenStream> {
    if !options.is_empty() {
        return Err(syn::Error::new_spanned(
            options,
            "#[composite] takes no arguments",
        ));
    }
    let declaration = parse::parse(syn::parse2(item)?)?;
    let item = &declaration.item;
    let inventory = inventory(&declaration);
    let fields = fields::emit(&declaration);
    let capabilities = capabilities::emit(&declaration);
    let execution = execution_wiring(item, &declaration.root, &declaration.fields);
    Ok(quote!(#item #inventory #fields #capabilities #execution))
}

/// Query the same provider checked under the composite's original bounds.
fn inventory(declaration: &Composite) -> TokenStream {
    let Composite { item, root, .. } = declaration;
    let (impl_generics, _, where_clause) = item.generics.split_for_impl();
    let gates = gates(&item.attrs);
    let mut requests = Vec::new();
    let mut inventory_checks = Vec::new();
    for (field, device) in declaration.devices() {
        let companion = vihaco_inventory::__private::companion(&device.path);
        let child_type = &field.ty;
        inventory_checks.push(
            quote! { #root::__private::require_inventory::<#child_type, #companion::Provider>(); },
        );
        let marker = &field.ident;
        let code = device.code;
        let mut source = vec![LitStr::new(&field.source, marker.span())];
        source.extend_from_slice(&device.aliases);
        let segment = vihaco_inventory::Segment {
            name: marker.clone(),
            source,
        };
        let code = syn::LitInt::new(&code.to_string(), marker.span());
        requests.push(crate::inventory::Request::device(&companion, segment, code));
    }
    let inventory = crate::inventory::start(vihaco_inventory::Any::Composite, root, item, requests);
    quote! {
        #(#[#gates])*
        #inventory
        #(#[#gates])*
        const _: () = {
            #[allow(dead_code, clippy::multiple_bound_locations)]
            fn __vihaco_check_inventory #impl_generics () #where_clause { #(#inventory_checks)* }
        };
    }
}

/// Describe which field owns the program; execution policy is ordinary Rust.
fn execution_wiring(item: &ItemStruct, root: &Path, fields: &[Field]) -> TokenStream {
    let Some(program) = fields.iter().find(|f| f.program) else {
        return TokenStream::new();
    };
    let name = &item.ident;
    let field = &program.ident;
    let ty = &program.ty;
    let gates = gates(&item.attrs);
    let (impl_generics, type_generics, where_clause) = item.generics.split_for_impl();
    quote! {
        #(#[#gates])*
        impl #impl_generics #root::HasProgram for #name #type_generics #where_clause {
            type Program = #ty;
            #[inline]
            fn program(&self) -> &Self::Program { &self.#field }
            #[inline]
            fn program_mut(&mut self) -> &mut Self::Program { &mut self.#field }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_declaration_local_collisions_and_invalid_helpers() {
        for fields in [
            "#[device] #[device] a: u8",
            "#[device(1)] a: u8, #[device(1)] b: u8",
            "#[device(1, alias = \"b\")] a: u8, #[device(2)] b: u8",
            "#[device(1, alias = \"a\")] a: u8",
            "#[device(1, alias = \"x\", alias = \"x\")] a: u8",
            "#[device(1, alias = \"\")] a: u8",
            "#[device(1, alias = \"a::b\")] a: u8",
            "#[device(1, alias = \"a b\")] a: u8",
            "#[device(1, alias = \"a\\n\")] a: u8",
            "#[device(1, alias = \"a\\u{7f}\")] a: u8",
            "#[device(1, alias = \"a\\u{2003}b\")] a: u8",
            "#[device(code = 2)] a: u8",
            "#[device(256)] a: u8",
            "#[loadable] a: u8",
            "#[device(1)] #[loadable] a: u8",
            "#[cfg(any())] #[device(1)] a: u8",
        ] {
            let item: TokenStream =
                format!("#[vihaco(crate = crate)] struct Parent {{ {fields} }}")
                    .parse()
                    .unwrap();
            assert!(expand(TokenStream::new(), item).is_err(), "{fields}");
        }
        for item in [
            quote!(
                struct Tuple(u8);
            ),
            quote!(
                struct Unit;
            ),
            quote!(
                enum Enum {}
            ),
        ] {
            assert!(expand(TokenStream::new(), item).is_err());
        }
        assert!(
            expand(
                quote!(unknown),
                quote!(
                    struct Empty {}
                )
            )
            .is_err()
        );
        assert!(
            expand(
                TokenStream::new(),
                quote!(
                    #[vihaco(crate = crate, crate = crate)]
                    struct Empty {}
                )
            )
            .is_err()
        );
    }
}
