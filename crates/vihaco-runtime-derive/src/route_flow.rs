// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Turn occurrence dependencies into straight-line, fallible Rust operations.
//! The graph keeps descriptor order. The program owns a separate schedule and
//! refers to payloads by producer ID, including the tuple field for a fork arm.
//! An error returns from the invocation before any subsequent step is reached.

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote, quote_spanned};
use syn::{Error, Expr, GenericArgument, Path, PathArguments, Result, Type, spanned::Spanned};

use crate::{route_graph::Graph, route_syntax};

pub(super) struct Program<'a> {
    steps: Vec<Step<'a>>,
}

struct Step<'a> {
    id: usize,
    span: Span,
    inputs: Vec<Value>,
    operation: Operation<'a>,
}

#[derive(Clone, Copy)]
struct Value {
    producer: usize,
    field: Option<usize>,
}

enum Operation<'a> {
    Recipe(&'a Type, &'a Type, bool),
    Build(&'a Type, &'a Type),
    AsyncBuild(&'a Type),
    Execute(&'a Type, bool),
    Apply(&'a Type, bool),
    Handle(&'a Type, &'a Type, bool),
    Wait,
    Duplicate,
    Move,
    Join,
}

pub(super) fn lower<'a>(graph: &Graph<'a>) -> Result<Program<'a>> {
    let mut inputs: Vec<Vec<Value>> = (0..graph.nodes.len()).map(|_| Vec::new()).collect();
    for edge in &graph.edges {
        inputs[edge.to].push(Value {
            producer: edge.from,
            field: edge.outlet,
        });
    }
    let mut steps = Vec::with_capacity(graph.nodes.len());
    for id in graph.execution_order()? {
        let operands = std::mem::take(&mut inputs[id]);
        let (operation, span) = if let Some(call) = graph.nodes[id].operation {
            let Expr::Path(path) = &*call.func else {
                unreachable!("parsed route constructor")
            };
            let segment = path.path.segments.last().unwrap();
            let mut types = Vec::new();
            if let PathArguments::AngleBracketed(args) = &segment.arguments {
                for arg in &args.args {
                    let GenericArgument::Type(ty) = arg else {
                        return Err(Error::new_spanned(
                            arg,
                            "expected a route operation type argument",
                        ));
                    };
                    types.push(ty);
                }
            }
            let name = route_syntax::ident(call)?.to_string();
            let source = operands
                .first()
                .and_then(|v| graph.nodes[v.producer].origin);
            let op = match (name.as_str(), types.as_slice()) {
                ("prepare_message_at" | "async_prepare_message_at", &[field, msg]) => {
                    Operation::Recipe(field, msg, name.starts_with("async"))
                }
                ("build_message_at", &[field, msg]) => Operation::Build(field, msg),
                ("async_build_message_at", &[field]) => Operation::AsyncBuild(field),
                ("execute_instruction_at" | "execute_async_instruction_at", &[field]) => {
                    Operation::Execute(field, name == "execute_async_instruction_at")
                }
                ("apply_effect_at" | "async_apply_effect_at", &[field]) => {
                    Operation::Apply(field, name.starts_with("async"))
                }
                ("handle_effect_at" | "async_handle_effect_at", &[dest]) => Operation::Handle(
                    source.ok_or_else(|| {
                        Error::new_spanned(call, "effect handler needs a single source field")
                    })?,
                    dest,
                    name.starts_with("async"),
                ),
                ("attribute_to", &[_]) => Operation::Move,
                ("duplicate", &[]) => Operation::Duplicate,
                ("await_work", &[]) => Operation::Wait,
                _ => {
                    return Err(Error::new_spanned(
                        segment,
                        "unsupported compiled route operation type arguments",
                    ));
                }
            };
            (op, segment.span())
        } else {
            (Operation::Join, Span::mixed_site())
        };
        steps.push(Step {
            id,
            inputs: operands,
            operation,
            span,
        });
    }
    Ok(Program { steps })
}

fn variable(id: usize) -> syn::Ident {
    format_ident!("__vihaco_value_{id}", span = Span::mixed_site())
}

impl Value {
    fn read(self) -> TokenStream {
        let name = variable(self.producer);
        if let Some(index) = self.field {
            let field = syn::Index::from(index);
            quote!(#name.#field)
        } else {
            quote!(#name)
        }
    }
}

impl Program<'_> {
    pub fn body(&self, root: &Path) -> TokenStream {
        let rt = quote!(#root::runtime);
        let mut code = TokenStream::new();
        for step in &self.steps {
            let args: Vec<_> = step.inputs.iter().map(|v| v.read()).collect();
            // Rust checks arity and types on the builder witness. Missing inputs
            // in an invalid declaration must still yield a regular diagnostic.
            let arg = args.first().cloned().unwrap_or_else(|| quote!(()));
            let child = |field: &Type| quote!(<_ as #rt::Field<#field>>::get_mut(machine));
            let hook = |sync, asynchronous, flag| if flag { asynchronous } else { sync };
            let wait = |flag: bool| flag.then(|| quote!(.await));
            let error = quote!(.map_err(::core::convert::Into::<#rt::eyre::Report>::into)?);
            let expr = match &step.operation {
                Operation::Recipe(field, msg, a) => {
                    let tr = hook(
                        quote!(ReusableMessageRecipe),
                        quote!(AsyncReusableMessageRecipe),
                        *a,
                    );
                    let w = wait(*a);
                    quote!(<#msg as #rt::#tr<_,#field,_,_>>::prepare(machine,instruction,context)#w #error)
                }
                Operation::Build(field, msg) => {
                    quote!(<_ as #rt::BuildMessage<#field,_,_,#msg>>::build_message(machine,instruction,context)?)
                }
                Operation::AsyncBuild(field) => {
                    quote!(<_ as #rt::AsyncBuildMessage<#field,_,_>>::build_message(machine,instruction,context).await #error)
                }
                Operation::Execute(field, a) => {
                    let tr = hook(quote!(Execute), quote!(AsyncExecute), *a);
                    let w = wait(*a);
                    let child = child(field);
                    quote!(#rt::#tr::execute(#child,instruction,#arg)#w #error)
                }
                Operation::Apply(field, a) => {
                    let tr = hook(quote!(Apply), quote!(AsyncApply), *a);
                    let w = wait(*a);
                    let child = child(field);
                    quote!(#rt::#tr::apply(#child,#arg)#w #error)
                }
                Operation::Handle(src, dest, a) => {
                    let tr = hook(quote!(HandleEffect), quote!(AsyncHandleEffect), *a);
                    let w = wait(*a);
                    quote!(<_ as #rt::#tr<#src,#dest,_,_>>::handle_effect(machine,#arg,context)#w?)
                }
                Operation::Move => arg,
                Operation::Duplicate => quote!((::core::clone::Clone::clone(&#arg), #arg)),
                Operation::Wait => quote!(#rt::route::WorkHandle::wait(#arg).await?),
                Operation::Join => quote!((#(#args,)*)),
            };
            let output = variable(step.id);
            code.extend(quote_spanned!(step.span=> let #output = #expr;));
        }
        quote!({ #code ::core::result::Result::<(), #rt::eyre::Report>::Ok(()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::route_syntax::Fragments;
    use syn::parse_quote;

    #[test]
    fn prerequisite_orders_calls_and_join_keeps_declared_operand_order() -> Result<()> {
        let block = parse_quote!({
            step_graph::<I>()
                .begin(prepare_message_at::<Cpu, Msg>())
                .then(execute_instruction_at::<Cpu>())
                .then(fork_join(
                    duplicate()
                        .then(apply_effect_at::<Publish>().after::<Valid>())
                        .then(apply_effect_at::<Validate>().stage::<Valid>()),
                ))
                .then(apply_effect_at::<Sink>())
        });
        let fragments = Fragments::new();
        let root = parse_quote!(::vihaco);
        let syntax = route_syntax::declaration(&block, &fragments)?;
        let resolved = crate::route_graph::resolve(&syntax, &fragments, &root)?;
        let flow = lower(&resolved.graph)?;
        assert_eq!(
            flow.steps.iter().map(|s| s.id).collect::<Vec<_>>(),
            [0, 1, 2, 4, 3, 5, 6]
        );
        assert_eq!(flow.steps[3].inputs[0].field, Some(1));
        assert_eq!(flow.steps[4].inputs[0].field, Some(0));
        let join = &flow.steps[5];
        assert!(matches!(join.operation, Operation::Join));
        assert_eq!(
            join.inputs.iter().map(|v| v.producer).collect::<Vec<_>>(),
            [3, 4]
        );
        Ok(())
    }
}
