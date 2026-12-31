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

/// Public requests resolve the companion in the caller's scope and check
/// provider identity. A declaration has the lexical export in hand and
/// supplies its own generic parameters, which only exist inside its impls.
enum Lookup {
    Companion,
    LocalExport(syn::Ident),
}

pub(crate) struct Query {
    root: Path,
    target: Path,
    lookup: Lookup,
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
        let lookup = if input.parse::<Option<Token![@]>>()?.is_some() {
            Lookup::LocalExport(input.parse()?)
        } else {
            Lookup::Companion
        };
        let arrow = input.parse::<Token![=>]>()?;
        let consumer = input.call(Path::parse_mod_style)?;
        Ok(Self {
            root,
            target,
            lookup,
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
            lookup,
            consumer,
            arrow,
        } = self;
        // The first separator carries the arrow span through the callback.
        // Inventory::span recovers it so diagnostics point at the query
        // instead of the generated macro_magic export.
        let marker = syn::token::Semi(arrow.spans[0]);
        let (export, check) = match lookup {
            Lookup::LocalExport(local) => (Path::from(local), TokenStream::new()),
            Lookup::Companion => {
                let module = companion(&target);
                (
                    macro_magic::mm_core::export_tokens_macro_path(&parse_quote!(#module::Rows)),
                    quote! {
                        const _: () = {
                            fn check() {
                                #root::__private::require_inventory::<#target, #module::Provider>();
                            }
                        };
                    },
                )
            }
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
