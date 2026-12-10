// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Parse the native builder before assigning occurrences or resolving labels.
//! A fragment call remains a reference here. A second use can share its
//! parsed definition while acquiring fresh nodes during graph construction.

use std::collections::BTreeMap;

use proc_macro2::TokenStream;
use quote::{ToTokens, quote};
use syn::{Block, Error, Expr, ExprCall, ExprMethodCall, Ident, Result, Stmt};

pub(super) type Fragments = BTreeMap<String, Box<Block>>;

/// Each constructor and method borrows its source token (including its span).
/// Child paths are separate from ordinary Rust arguments such as a site name.
/// This distinction lets later passes traverse a route without interpreting
/// a Rust expression embedded in its metadata.
pub(super) enum Builder<'a> {
    Leaf(&'a ExprCall),
    Fragment(&'a ExprCall),
    Fork(&'a ExprCall, Box<Self>),
    Method(&'a ExprMethodCall, Box<Self>, Vec<Self>),
    Rust(&'a Expr),
}

// Rebuild the typed witness from the parsed declaration. Retain the authored
// paths and type arguments so renamed crates and field aliases resolve in the
// caller's scope. Rust uses this witness for its independent payload proof.
impl ToTokens for Builder<'_> {
    fn to_tokens(&self, out: &mut TokenStream) {
        match self {
            Self::Leaf(call) | Self::Fragment(call) => call.to_tokens(out),
            Self::Fork(call, path) => {
                call.func.to_tokens(out);
                call.paren_token.surround(out, |out| path.to_tokens(out));
            }
            Self::Method(call, receiver, args) => {
                let name = &call.method;
                let generics = &call.turbofish;
                receiver.to_tokens(out);
                call.dot_token.to_tokens(out);
                out.extend(quote!(#name #generics));
                call.paren_token
                    .surround(out, |out| out.extend(quote!(#(#args),*)));
            }
            Self::Rust(expr) => expr.to_tokens(out),
        }
    }
}

pub(super) fn ident(call: &ExprCall) -> Result<&Ident> {
    if let Expr::Path(path) = call.func.as_ref()
        && let Some(segment) = path.path.segments.last()
    {
        return Ok(&segment.ident);
    }
    Err(Error::new_spanned(
        &call.func,
        "expected a route constructor",
    ))
}

fn method<'a>(
    call: &'a ExprMethodCall,
    receiver: Builder<'a>,
    args: Vec<Builder<'a>>,
) -> Builder<'a> {
    Builder::Method(call, Box::new(receiver), args)
}

fn site<'a>(expr: &'a Expr) -> Result<Builder<'a>> {
    match expr {
        Expr::Call(c) if ident(c)? == "edge" && c.args.is_empty() => Ok(Builder::Leaf(c)),
        Expr::MethodCall(c) if c.method == "named" && c.args.len() == 1 => Ok(method(
            c,
            site(&c.receiver)?,
            vec![Builder::Rust(&c.args[0])],
        )),
        Expr::MethodCall(c) if c.method == "annotate" && c.args.is_empty() => {
            Ok(method(c, site(&c.receiver)?, vec![]))
        }
        _ => Err(Error::new_spanned(expr, "expected an edge builder")),
    }
}

/// Parse a connection's arguments separately from its receiver. Both paths
/// and the outer instruction builder accept the same two connection methods.
fn connection<'a>(call: &'a ExprMethodCall, fragments: &Fragments) -> Result<Vec<Builder<'a>>> {
    if call.method == "then" && call.args.len() == 1 {
        return Ok(vec![path(&call.args[0], fragments)?]);
    }
    if call.method == "then_via" && call.args.len() == 2 {
        return Ok(vec![site(&call.args[0])?, path(&call.args[1], fragments)?]);
    }
    Err(Error::new_spanned(
        &call.method,
        "expected then or then_via",
    ))
}

pub(super) fn path<'a>(expr: &'a Expr, fragments: &Fragments) -> Result<Builder<'a>> {
    match expr {
        Expr::Paren(p) => path(&p.expr, fragments),
        Expr::Group(g) => path(&g.expr, fragments),
        Expr::MethodCall(c) => {
            let receiver = path(&c.receiver, fragments)?;
            let args = match c.method.to_string().as_str() {
                "named" if c.args.len() == 1 => vec![Builder::Rust(&c.args[0])],
                "annotate" | "stage" | "after" if c.args.is_empty() => vec![],
                _ => connection(c, fragments)?,
            };
            Ok(method(c, receiver, args))
        }
        Expr::Call(c) => {
            let name = ident(c)?;
            if (name == "fork_join" || name == "split_with") && c.args.len() == 1 {
                return Ok(Builder::Fork(c, Box::new(path(&c.args[0], fragments)?)));
            }
            if !c.args.is_empty() {
                return Err(Error::new_spanned(
                    c,
                    "unexpected route constructor arguments",
                ));
            }
            if let Expr::Path(p) = &*c.func
                && p.path.get_ident().is_some()
                && fragments.contains_key(&name.to_string())
            {
                return Ok(Builder::Fragment(c));
            }
            match name.to_string().as_str() {
                "prepare_message_at"
                | "async_prepare_message_at"
                | "build_message_at"
                | "async_build_message_at"
                | "execute_instruction_at"
                | "execute_async_instruction_at"
                | "apply_effect_at"
                | "async_apply_effect_at"
                | "handle_effect_at"
                | "async_handle_effect_at"
                | "attribute_to"
                | "duplicate"
                | "await_work" => Ok(Builder::Leaf(c)),
                _ => Err(Error::new_spanned(
                    name,
                    "unknown compiled route operation or fragment",
                )),
            }
        }
        _ => Err(Error::new_spanned(expr, "expected a visible route path")),
    }
}

fn instruction<'a>(expr: &'a Expr, fragments: &Fragments) -> Result<Builder<'a>> {
    let Expr::MethodCall(c) = expr else {
        return Err(Error::new_spanned(
            expr,
            "expected a visible step_graph builder",
        ));
    };
    if c.method == "begin"
        && c.args.len() == 1
        && let Expr::Call(start) = c.receiver.as_ref()
        && ident(start)? == "step_graph"
        && start.args.is_empty()
    {
        return Ok(method(
            c,
            Builder::Leaf(start),
            vec![path(&c.args[0], fragments)?],
        ));
    }
    Ok(method(
        c,
        instruction(&c.receiver, fragments)?,
        connection(c, fragments)?,
    ))
}

pub(super) fn declaration<'a>(block: &'a Block, fragments: &Fragments) -> Result<Builder<'a>> {
    match block.stmts.as_slice() {
        [Stmt::Expr(expr, None)] => instruction(expr, fragments),
        [stmt, ..] => Err(Error::new_spanned(
            stmt,
            "compiled routes require a single builder expression",
        )),
        [] => Err(Error::new_spanned(block, "expected a route builder")),
    }
}
