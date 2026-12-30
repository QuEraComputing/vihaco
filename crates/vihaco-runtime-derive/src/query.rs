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
    consumer: Path,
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
        input.parse::<Token![=>]>()?;
        let consumer = input.call(Path::parse_mod_style)?;
        Ok(Self {
            root,
            target,
            consumer,
        })
    }
}

impl Query {
    pub(crate) fn expand(self) -> TokenStream {
        let Self {
            root,
            target,
            consumer,
        } = self;
        let module = companion(&target);
        let export = macro_magic::mm_core::export_tokens_macro_path(&parse_quote!(#module::Rows));
        // macro_magic 0.6 rebuilds callback paths from identifiers, dropping
        // a leading ::. Forward the whole path through its opaque extra tokens.
        quote! {
            macro_rules! __vihaco_forward_inventory {
                (rows, $version:ident ! $body:tt, { $callback:path, { $($context:tt)* } }) => {
                    const _: () = {
                        fn check() {
                            #root::__private::require_inventory::<#target, #module::Provider>();
                        }
                    };
                    $callback! { $($context)* $version ! $body }
                };
            }
            #export! { rows, __vihaco_forward_inventory, { #consumer, { #target; #root; } } }
        }
    }
}
