// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Validate the two supported observer return forms before quoting any calls.

use quote::ToTokens;
use syn::{Error, GenericArgument, ImplItemFn, PathArguments, Result, ReturnType, Type};

const OUTPUT_ERROR: &str = "observer handlers must return Result<Effects<Effect>, Error>";

pub(super) struct Handler<'a> {
    pub method: &'a ImplItemFn,
    pub effect: &'a Type,
    pub error: Option<&'a Type>,
}

impl<'a> Handler<'a> {
    pub fn parse(method: &'a ImplItemFn) -> Result<Self> {
        let sig = &method.sig;
        if sig.inputs.len() != 2 {
            return Err(Error::new_spanned(
                sig,
                format!(
                    "handler `{}` must have 2 parameters: &mut self, effect",
                    sig.ident
                ),
            ));
        }
        let ReturnType::Type(_, ty) = &sig.output else {
            return Err(Error::new_spanned(sig, OUTPUT_ERROR));
        };
        let (effect, error) = parse_output(ty)?;
        Ok(Self {
            method,
            effect,
            error,
        })
    }

    pub fn is_unit(&self) -> bool {
        matches!(self.effect, Type::Tuple(tuple) if tuple.elems.is_empty())
    }

    pub fn check_error(&self, first: &Self, default: &Type, event: &str) -> Result<()> {
        // Compare the conventional eyre path and the runtime re-export as
        // the same default when mixing short and explicit Result signatures.
        let equivalent = super::equivalence::types_equivalent;
        let expected = first.error.unwrap_or(default);
        let actual = self.error.unwrap_or(default);
        let is_default = |ty: &Type| {
            equivalent(ty, default) || equivalent(ty, &syn::parse_quote!(::eyre::Report))
        };
        if !(equivalent(expected, actual) || is_default(expected) && is_default(actual)) {
            return Err(Error::new_spanned(
                &self.method.sig.output,
                format!(
                    "observer handlers for `{event}` must use the same error type; expected `{}`",
                    expected.to_token_stream()
                ),
            ));
        }
        Ok(())
    }
}

fn arguments<'a>(ty: &'a Type, name: &str) -> Result<&'a syn::AngleBracketedGenericArguments> {
    if let Type::Path(path) = ty
        && let Some(segment) = path.path.segments.last()
        && segment.ident == name
        && let PathArguments::AngleBracketed(args) = &segment.arguments
    {
        return Ok(args);
    }
    Err(Error::new_spanned(ty, OUTPUT_ERROR))
}

fn type_argument(argument: &GenericArgument) -> Result<&Type> {
    match argument {
        GenericArgument::Type(ty) => Ok(ty),
        other => Err(Error::new_spanned(other, OUTPUT_ERROR)),
    }
}

/// A single argument denotes the eyre Result alias.
fn parse_output(ty: &Type) -> Result<(&Type, Option<&Type>)> {
    let result = &arguments(ty, "Result")?.args;
    if !(1..=2).contains(&result.len()) {
        return Err(Error::new_spanned(ty, OUTPUT_ERROR));
    }
    let success = type_argument(&result[0])?;
    let effects = &arguments(success, "Effects")?.args;
    let Some(GenericArgument::Type(effect)) = effects.first().filter(|_| effects.len() == 1) else {
        return Err(Error::new_spanned(success, OUTPUT_ERROR));
    };
    let error = result.get(1).map(type_argument).transpose()?;
    Ok((effect, error))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_invalid_result_and_effect_arguments() {
        for output in [
            "()",
            "Result<()>",
            "Result<Effects<()>, E, F>",
            "Result<Effects<T, E>>",
            "Result<Effects<1>>",
            "Result<Effects<T>, 1>",
        ] {
            let ty = syn::parse_str(output).unwrap();
            let Err(err) = parse_output(&ty) else {
                panic!("accepted {output}")
            };
            assert_eq!(err.to_string(), OUTPUT_ERROR);
        }
    }
}
