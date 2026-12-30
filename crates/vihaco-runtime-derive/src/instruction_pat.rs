// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::{Error, Pat, Path, Result, Token, parenthesized};

use vihaco_inventory::__private::{runtime_ident, variant_ident};

struct InstructionPattern {
    route: Path,
    target: PatternTarget,
    payload: Pat,
}

enum PatternTarget {
    Composite(Path),
    Instruction(Path),
}

impl Parse for InstructionPattern {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let first: Path = input.parse()?;
        let (composite, mut route) = if input.parse::<Option<Token![,]>>()?.is_some() {
            (Some(first), input.parse()?)
        } else {
            (None, first)
        };
        let content;
        parenthesized!(content in input);
        let payload = content.call(Pat::parse_multi_with_leading_vert)?;
        if !content.is_empty() {
            return Err(content.error("expected one leaf pattern"));
        }
        let target = if let Some(composite) = composite {
            PatternTarget::Composite(composite)
        } else if input.parse::<Option<Token![in]>>()?.is_some() {
            PatternTarget::Instruction(input.call(Path::parse_mod_style)?)
        } else {
            if route.leading_colon.is_some() || route.segments.len() < 4 {
                return Err(Error::new_spanned(
                    route,
                    "expected Composite::field::dialect::Leaf(pattern)",
                ));
            }
            let mut segments = std::mem::take(&mut route.segments).into_iter();
            let composite = Path::from(segments.next().expect("composite segment"));
            route.segments = segments.collect();
            PatternTarget::Composite(composite)
        };
        Ok(Self {
            route,
            target,
            payload,
        })
    }
}

pub(crate) fn expand(input: TokenStream) -> Result<TokenStream> {
    let InstructionPattern {
        route,
        target,
        payload,
    } = syn::parse2(input)?;
    if route.leading_colon.is_some() || route.segments.len() < 3 {
        return Err(Error::new_spanned(
            route,
            "expected field::dialect::Leaf(pattern)",
        ));
    }
    check_declaration_names(&route)?;
    let runtime = match target {
        PatternTarget::Composite(composite) => composite_runtime(composite)?,
        PatternTarget::Instruction(instruction) => instruction,
    };

    let names = route.segments.iter();
    let leaf = names.clone().next_back().expect("leaf segment");
    let variant = variant_ident(names.map(|segment| &segment.ident), leaf.ident.span());
    Ok(quote!(#runtime::#variant(#payload)))
}

fn composite_runtime(mut path: Path) -> Result<Path> {
    check_declaration_names(&path)?;
    let composite = &mut path.segments.last_mut().expect("composite path").ident;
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
    Ok(path)
}

fn check_declaration_names(path: &Path) -> Result<()> {
    if let Some(segment) = path
        .segments
        .iter()
        .find(|segment| !segment.arguments.is_none())
    {
        return Err(Error::new_spanned(
            &segment.arguments,
            "use declaration names without generic arguments",
        ));
    }
    Ok(())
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
    fn uses_the_instruction_type_path_verbatim() {
        let pattern = expand(quote!(cpu::control::Halt(_) in crate::api::Instruction)).unwrap();
        assert_eq!(
            pattern.to_string(),
            quote!(crate::api::Instruction::V_cpu__control__Halt(_)).to_string()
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
            quote!(control::Halt(_) in Instruction),
            quote!(cpu::control::Halt(_) in),
            quote!(Machine, cpu::control::Halt(_) in Instruction),
        ] {
            assert!(expand(input).is_err());
        }
    }
}
