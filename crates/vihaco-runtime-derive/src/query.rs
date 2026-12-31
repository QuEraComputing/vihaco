// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Look up a published inventory in the caller's scope.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{
    Attribute, Path, Result, Token,
    parse::{Parse, ParseStream},
    parse_quote,
};
use vihaco_inventory::__private::companion;

pub(crate) struct Query {
    root: Path,
    target: Path,
    export: Option<syn::Ident>,
    consumer: Path,
    arrow: Token![=>],
}

impl Parse for Query {
    fn parse(input: ParseStream) -> Result<Self> {
        let attrs = input.call(Attribute::parse_outer)?;
        for attr in &attrs {
            if !attr.path().is_ident("vihaco") {
                return Err(syn::Error::new_spanned(
                    attr,
                    "expected #[vihaco(crate = path)]",
                ));
            }
        }
        let root = crate::common::resolve_root(&attrs)?;
        let target = input.parse()?;
        // A declaration can supply the lexical name of its own export. Its
        // generic arguments may only be in scope inside the generated impls.
        let export = if input.parse::<Option<Token![@]>>()?.is_some() {
            Some(input.parse()?)
        } else {
            None
        };
        let arrow = input.parse::<Token![=>]>()?;
        let consumer = input.call(Path::parse_mod_style)?;
        Ok(Self {
            root,
            target,
            export,
            consumer,
            arrow,
        })
    }
}

impl Query {
    pub(crate) fn expand(self) -> TokenStream {
        let Self {
            root,
            target,
            export,
            consumer,
            arrow,
        } = self;
        // Forward the query span through the callback for diagnostics.
        let marker = syn::token::Semi(arrow.spans[0]);
        let module = companion(&target);
        let (export, check) = match export {
            Some(local) => (Path::from(local), TokenStream::new()),
            None => (
                macro_magic::mm_core::export_tokens_macro_path(&parse_quote!(#module::Rows)),
                quote! {
                    const _: () = {
                        fn check() {
                            #root::__private::require_inventory::<#target, #module::Provider>();
                        }
                    };
                },
            ),
        };
        // macro_magic 0.6 rebuilds callback paths from identifiers, dropping
        // a leading ::. Forward the whole path through its opaque extra tokens.
        quote! {
            macro_rules! __vihaco_forward_inventory {
                (rows, $version:ident ! $body:tt, { $callback:path, { $($context:tt)* } }) => {
                    #check
                    $callback! { $($context)* $version ! $body }
                };
            }
            #export! { rows, __vihaco_forward_inventory, { #consumer, { #target #marker #root; } } }
        }
    }
}
