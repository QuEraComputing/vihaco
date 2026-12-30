// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use crate::common::resolve_root;
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Result};

/// Generate the Message marker implementation using the declaration's framework root.
pub(crate) fn expand(input: TokenStream) -> Result<TokenStream> {
    let mut input: DeriveInput = syn::parse2(input)?;
    let root = resolve_root(&input.attrs)?;
    let ident = input.ident;
    // Message requires the complete type to be 'static, even when its
    // declaration allows shorter-lived instantiations.
    input
        .generics
        .make_where_clause()
        .predicates
        .push(syn::parse_quote!(Self: 'static));
    let (impl_generics, type_generics, where_clause) = input.generics.split_for_impl();
    Ok(quote! {
        impl #impl_generics #root::runtime::Message for #ident #type_generics #where_clause {}
    })
}
