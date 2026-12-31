// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Choose expansion-local parameters without shadowing authored identifiers.

use proc_macro2::{Ident, Span, TokenStream, TokenTree};
use std::collections::HashSet;

#[derive(Default)]
pub(crate) struct FreshNames(HashSet<String>);

impl FreshNames {
    pub(crate) fn from_tokens(tokens: TokenStream) -> Self {
        let mut names = Self::default();
        names.collect(tokens);
        names
    }

    fn collect(&mut self, tokens: TokenStream) {
        for token in tokens {
            match token {
                TokenTree::Ident(name) => {
                    self.0.insert(name.to_string());
                }
                TokenTree::Group(group) => self.collect(group.stream()),
                _ => {}
            }
        }
    }

    pub(crate) fn fresh(&mut self, base: &str) -> Ident {
        let mut candidate = base.to_owned();
        while self.0.contains(&candidate) {
            candidate.push('_');
        }
        let ident = Ident::new(&candidate, Span::call_site());
        self.0.insert(candidate);
        ident
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn avoids_names_in_nested_groups_and_previous_requests() {
        let mut names = FreshNames::from_tokens(quote::quote!(
            fn f<T>(arg: (T_,)) {}
        ));
        assert_eq!(names.fresh("T"), "T__");
        assert_eq!(names.fresh("T"), "T___");
    }
}
