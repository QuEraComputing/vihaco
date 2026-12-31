// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Compare handler error types syntactically. Ignore redundant parentheses,
//! groups and leading qualification, then compare path arguments recursively.
//! Rust still resolves aliases and checks the emitted calls.

use quote::ToTokens;
use syn::{GenericArgument, Path, PathArguments, ReturnType, Type};

/// Compare authored method types structurally when validating observer signatures.
pub(super) fn types_equivalent(lhs: &Type, rhs: &Type) -> bool {
    match (lhs, rhs) {
        (Type::Array(lhs), Type::Array(rhs)) => {
            expr_tokens_eq(&lhs.len, &rhs.len) && types_equivalent(&lhs.elem, &rhs.elem)
        }
        (Type::Group(lhs), rhs) => types_equivalent(&lhs.elem, rhs),
        (lhs, Type::Group(rhs)) => types_equivalent(lhs, &rhs.elem),
        (Type::Paren(lhs), rhs) => types_equivalent(&lhs.elem, rhs),
        (lhs, Type::Paren(rhs)) => types_equivalent(lhs, &rhs.elem),
        (Type::Path(lhs), Type::Path(rhs)) => paths_equivalent(&lhs.path, &rhs.path),
        (Type::Ptr(lhs), Type::Ptr(rhs)) => {
            lhs.mutability.is_some() == rhs.mutability.is_some()
                && types_equivalent(&lhs.elem, &rhs.elem)
        }
        (Type::Reference(lhs), Type::Reference(rhs)) => {
            lhs.mutability.is_some() == rhs.mutability.is_some()
                && lhs.lifetime == rhs.lifetime
                && types_equivalent(&lhs.elem, &rhs.elem)
        }
        (Type::Slice(lhs), Type::Slice(rhs)) => types_equivalent(&lhs.elem, &rhs.elem),
        (Type::Tuple(lhs), Type::Tuple(rhs)) => {
            lhs.elems.len() == rhs.elems.len()
                && lhs
                    .elems
                    .iter()
                    .zip(rhs.elems.iter())
                    .all(|(lhs, rhs)| types_equivalent(lhs, rhs))
        }
        _ => lhs.to_token_stream().to_string() == rhs.to_token_stream().to_string(),
    }
}

/// Compare path segments and arguments, treating leading qualification as equivalent.
fn paths_equivalent(lhs: &Path, rhs: &Path) -> bool {
    lhs.segments.len() == rhs.segments.len()
        && lhs
            .segments
            .iter()
            .zip(rhs.segments.iter())
            .all(|(lhs, rhs)| {
                lhs.ident == rhs.ident && path_arguments_equivalent(&lhs.arguments, &rhs.arguments)
            })
}

/// Compare generic or function-style path arguments used in observer method types.
fn path_arguments_equivalent(lhs: &PathArguments, rhs: &PathArguments) -> bool {
    match (lhs, rhs) {
        (PathArguments::None, PathArguments::None) => true,
        (PathArguments::AngleBracketed(lhs), PathArguments::AngleBracketed(rhs)) => {
            lhs.args.len() == rhs.args.len()
                && lhs
                    .args
                    .iter()
                    .zip(rhs.args.iter())
                    .all(|(lhs, rhs)| generic_arguments_equivalent(lhs, rhs))
        }
        (PathArguments::Parenthesized(lhs), PathArguments::Parenthesized(rhs)) => {
            lhs.inputs.len() == rhs.inputs.len()
                && lhs
                    .inputs
                    .iter()
                    .zip(rhs.inputs.iter())
                    .all(|(lhs, rhs)| types_equivalent(lhs, rhs))
                && match (&lhs.output, &rhs.output) {
                    (ReturnType::Default, ReturnType::Default) => true,
                    (ReturnType::Type(_, lhs), ReturnType::Type(_, rhs)) => {
                        types_equivalent(lhs, rhs)
                    }
                    _ => false,
                }
        }
        _ => false,
    }
}

/// Compare type, lifetime, const, and associated arguments in observer signatures.
fn generic_arguments_equivalent(lhs: &GenericArgument, rhs: &GenericArgument) -> bool {
    match (lhs, rhs) {
        (GenericArgument::Type(lhs), GenericArgument::Type(rhs)) => types_equivalent(lhs, rhs),
        (GenericArgument::Lifetime(lhs), GenericArgument::Lifetime(rhs)) => lhs == rhs,
        (GenericArgument::Const(lhs), GenericArgument::Const(rhs)) => expr_tokens_eq(lhs, rhs),
        (GenericArgument::AssocType(lhs), GenericArgument::AssocType(rhs)) => {
            lhs.ident == rhs.ident && types_equivalent(&lhs.ty, &rhs.ty)
        }
        (GenericArgument::AssocConst(lhs), GenericArgument::AssocConst(rhs)) => {
            lhs.ident == rhs.ident && expr_tokens_eq(&lhs.value, &rhs.value)
        }
        (GenericArgument::Constraint(lhs), GenericArgument::Constraint(rhs)) => {
            lhs.ident == rhs.ident
                && lhs.bounds.len() == rhs.bounds.len()
                && lhs.bounds.iter().zip(rhs.bounds.iter()).all(|(lhs, rhs)| {
                    lhs.to_token_stream().to_string() == rhs.to_token_stream().to_string()
                })
        }
        _ => false,
    }
}

/// Compare expression spellings for array lengths and const generic arguments.
fn expr_tokens_eq(lhs: &syn::Expr, rhs: &syn::Expr) -> bool {
    lhs.to_token_stream().to_string() == rhs.to_token_stream().to_string()
}
