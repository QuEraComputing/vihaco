// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::{Error, Pat, Path, Result, Token, parenthesized};

use crate::inventory::{runtime_ident, variant_ident};

struct InstructionPattern {
    path: Path,
    route: Option<Path>,
    payload: Pat,
}

impl Parse for InstructionPattern {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let path = input.parse()?;
        let route = if input.parse::<Option<Token![,]>>()?.is_some() {
            Some(input.parse()?)
        } else {
            None
        };
        let content;
        parenthesized!(content in input);
        let payload = content.call(Pat::parse_multi_with_leading_vert)?;
        if !content.is_empty() {
            return Err(content.error("expected one leaf pattern"));
        }
        Ok(Self {
            path,
            route,
            payload,
        })
    }
}

pub(crate) fn expand(input: TokenStream) -> Result<TokenStream> {
    let InstructionPattern {
        path,
        route,
        payload,
    } = syn::parse2(input)?;
    let mut names = route.as_ref().unwrap_or(&path).segments.iter();
    let mut runtime = if let Some(route) = &route {
        if route.leading_colon.is_some() || route.segments.len() < 3 {
            return Err(Error::new_spanned(
                route,
                "expected field::dialect::Leaf(pattern)",
            ));
        }
        path.clone()
    } else {
        if path.leading_colon.is_some() || path.segments.len() < 4 {
            return Err(Error::new_spanned(
                path,
                "expected Composite::field::dialect::Leaf(pattern)",
            ));
        }
        Path::from(names.next().expect("composite segment").clone())
    };
    let composite = &mut runtime.segments.last_mut().expect("composite path").ident;
    if matches!(
        composite.to_string().as_str(),
        "crate" | "self" | "super" | "Self"
    ) {
        return Err(Error::new_spanned(
            &*composite,
            "expected the composite declaration name",
        ));
    }
    *composite = runtime_ident(composite);
    if let Some(segment) = path
        .segments
        .iter()
        .chain(route.iter().flat_map(|path| &path.segments))
        .find(|segment| !segment.arguments.is_none())
    {
        return Err(Error::new_spanned(
            &segment.arguments,
            "use declaration names without generic arguments",
        ));
    }

    let leaf = names.clone().next_back().expect("leaf segment");
    let variant = variant_ident(names.map(|segment| &segment.ident), leaf.ident.span());
    Ok(quote!(#runtime::#variant(#payload)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_to_the_variant_with_the_given_leaf_pattern() {
        let pattern = expand(quote!(Machine::r#type::aux_cpu::program::Call(
            program::Call(_, n)
        )))
        .unwrap();
        assert_eq!(
            pattern.to_string(),
            quote!(
                __vihaco_MachineInstruction::V_type__aux_ucpu__program__Call(program::Call(_, n))
            )
            .to_string()
        );
    }

    #[test]
    fn resolves_a_module_qualified_composite() {
        let pattern = expand(quote!(crate::machines::Machine, cpu::control::Halt(_))).unwrap();
        assert_eq!(
            pattern.to_string(),
            quote!(crate::machines::__vihaco_MachineInstruction::V_cpu__control__Halt(_))
                .to_string()
        );
    }

    #[test]
    fn rejects_invalid_paths_and_multiple_leaf_patterns() {
        for input in [
            quote!(::Machine::cpu::control::Halt(_)),
            quote!(Self::cpu::control::Halt(_)),
            quote!(Machine::control::Halt(_)),
            quote!(Machine::<u8>::cpu::control::Halt(_)),
            quote!(Machine::cpu::control::Halt(x, y)),
        ] {
            assert!(expand(input).is_err());
        }
    }
}
