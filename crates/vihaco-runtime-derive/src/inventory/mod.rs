// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Collection is private to declarations. Generators parse the published
//! inventory through the same query as an independent procedural macro.

mod adapter;
mod collect;
mod generate;
mod inspection;
mod publish;
mod query;
mod sst;

pub(crate) use collect::{Request, collect, start};
pub(crate) use generate::generate;
pub(crate) use publish::producer;
pub(crate) use query::Query;

use proc_macro2::TokenStream;
use syn::Ident;
/// Keep generated aggregate parameters distinct from authored framework paths.
pub(crate) fn fresh_aggregate_ident(base: &str, tokens: TokenStream) -> Ident {
    fn collect(tokens: TokenStream, names: &mut std::collections::HashSet<String>) {
        for token in tokens {
            match token {
                proc_macro2::TokenTree::Ident(ident) => {
                    names.insert(ident.to_string());
                }
                proc_macro2::TokenTree::Group(group) => collect(group.stream(), names),
                _ => {}
            }
        }
    }
    let mut names = std::collections::HashSet::new();
    collect(tokens, &mut names);
    let mut candidate = base.to_owned();
    while names.contains(&candidate) {
        candidate.push('_');
    }
    Ident::new(&candidate, proc_macro2::Span::call_site())
}
