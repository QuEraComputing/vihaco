// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Preserve the scope of paths written on an item when emitting a nested module.

use syn::{Path, Visibility, parse_quote};

/// Bare names in a dialect refer to the parent. Field companion modules
/// import their parent scope. A single-name child import needs an explicit
/// prefix to avoid resolving to its own re-export.
#[derive(Clone, Copy)]
pub(crate) enum Scope {
    Dialect,
    Fields,
    Children,
}

impl Scope {
    pub(crate) fn rebase(self, mut path: Path) -> Path {
        let first = &path.segments[0].ident;
        if path.leading_colon.is_some() || first == "crate" {
            return path;
        }
        let explicit = first == "self" || first == "super";
        let bare = match self {
            Self::Dialect => true,
            Self::Fields => false,
            Self::Children => path.segments.len() == 1,
        };
        if explicit || bare {
            let prefix: Path = match self {
                Self::Children => parse_quote!(super::super),
                _ => parse_quote!(super),
            };
            let skip = usize::from(first == "self");
            path.segments = prefix
                .segments
                .into_iter()
                .chain(path.segments.into_iter().skip(skip))
                .collect();
        }
        path
    }
}

/// Markers and child re-exports live two modules below their source field.
pub(crate) fn marker_visibility(visibility: &Visibility) -> Visibility {
    match visibility {
        Visibility::Inherited => parse_quote!(pub(in super::super)),
        Visibility::Restricted(v)
            if v.path.segments[0].ident == "super" || v.path.segments[0].ident == "self" =>
        {
            let path = Scope::Children.rebase((*v.path).clone());
            parse_quote!(pub(in #path))
        }
        _ => visibility.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quote::ToTokens;
    #[test]
    fn paths_resolve_in_their_original_scope() {
        for (input, expected) in [
            ("::vm", ["::vm"; 3]),
            ("crate::vm", ["crate::vm"; 3]),
            ("self::vm", ["super::vm", "super::vm", "super::super::vm"]),
            (
                "super::vm",
                [
                    "super::super::vm",
                    "super::super::vm",
                    "super::super::super::vm",
                ],
            ),
            ("vm", ["super::vm", "vm", "super::super::vm"]),
            ("vm::cpu", ["super::vm::cpu", "vm::cpu", "vm::cpu"]),
        ] {
            for (scope, expected) in [Scope::Dialect, Scope::Fields, Scope::Children]
                .into_iter()
                .zip(expected)
            {
                let path = scope.rebase(syn::parse_str(input).unwrap());
                assert_eq!(
                    path.to_token_stream().to_string().replace(' ', ""),
                    expected
                );
            }
        }
    }
}
