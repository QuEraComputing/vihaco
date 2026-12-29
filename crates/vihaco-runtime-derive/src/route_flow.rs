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
    /// IDs of directly consumed waits, in evaluation order. The logical
    /// graph retains each wait for inspection. Only the body is fused.
    waits: Vec<usize>,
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
    // Gather operands in declaration order before scheduling. A prerequisite
    // may make the right arm run first, but the join still takes (left, right).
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
        let source = operands
            .first()
            .and_then(|v| graph.nodes[v.producer].origin);
        let (operation, span) = match graph.nodes[id].operation {
            Some(call) => lower_operation(call, source)?,
            None => (Operation::Join, Span::mixed_site()),
        };
        steps.push(Step {
            id,
            waits: Vec::new(),
            inputs: operands,
            operation,
            span,
        });
    }
    Ok(Program { steps })
}

/// Decode one authored constructor. A handler also needs the origin of its
/// incoming payload to select the correct machine implementation.
fn lower_operation<'a>(
    call: &'a syn::ExprCall,
    source: Option<&'a Type>,
) -> Result<(Operation<'a>, Span)> {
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
    Ok((op, segment.span()))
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Hooks {
    Immediate,
    Synchronous,
    Asynchronous,
}

/// Indices used to order annotation delivery against logical prerequisites.
struct DeliverySchedule<'graph, 'syntax> {
    transfers: Vec<&'graph [&'syntax Type]>,
    prerequisites: Vec<Vec<usize>>,
    positions: Vec<usize>,
}

impl<'graph, 'syntax> DeliverySchedule<'graph, 'syntax> {
    /// Resolve occurrence IDs against the final schedule after wait fusion.
    fn new(graph: &'graph Graph<'syntax>, steps: &[Step<'_>], hooks: Hooks) -> Self {
        let mut transfers = vec![&[][..]; graph.nodes.len()];
        let mut prerequisites = vec![Vec::new(); graph.nodes.len()];
        for e in &graph.edges {
            if hooks != Hooks::Immediate && !e.site.annotations.is_empty() {
                transfers[e.to] = &e.site.annotations;
            }
        }
        for &(p, d) in &graph.controls {
            prerequisites[d].push(p);
        }
        let mut positions = vec![0; graph.nodes.len()];
        // Prerequisites refer to logical occurrences. A fused wait completes
        // in its producer's step, so both IDs map to the same schedule position.
        for (index, step) in steps.iter().enumerate() {
            positions[step.id] = index;
            for &wait in &step.waits {
                positions[wait] = index;
            }
        }
        Self {
            transfers,
            prerequisites,
            positions,
        }
    }
}

impl Program<'_> {
    /// Inspect the optimized program, including waits folded into a producer.
    /// A fork's operations appear in this same schedule, so a wait in either
    /// arm makes the complete route capable of suspension.
    pub fn is_synchronous(&self) -> bool {
        self.steps.iter().all(|step| {
            step.waits.is_empty()
                && match step.operation {
                    Operation::Recipe(_, _, asynchronous)
                    | Operation::Execute(_, asynchronous)
                    | Operation::Apply(_, asynchronous)
                    | Operation::Handle(_, _, asynchronous) => !asynchronous,
                    Operation::Wait | Operation::AsyncBuild(_) => false,
                    Operation::Build(_, _)
                    | Operation::Duplicate
                    | Operation::Move
                    | Operation::Join => true,
                }
        })
    }

    /// Move a handle straight into its wait when nothing observes the value
    /// between production and consumption. Tuple projections have independent
    /// ownership and keep their explicit moves. Policy calls and success edges
    /// are observable boundaries, even on routes run with an immediate policy.
    pub fn optimize(self, graph: &Graph<'_>) -> Self {
        let mut consumers = vec![0; graph.nodes.len()];
        let mut barrier: Vec<_> = graph
            .nodes
            .iter()
            .map(|n| !n.site.annotations.is_empty())
            .collect();
        let mut annotated_input = vec![false; graph.nodes.len()];
        for edge in &graph.edges {
            consumers[edge.from] += 1;
            annotated_input[edge.to] |= !edge.site.annotations.is_empty();
        }
        for &(prerequisite, dependent) in &graph.controls {
            barrier[prerequisite] = true;
            barrier[dependent] = true;
        }
        let mut steps: Vec<Step<'_>> = Vec::with_capacity(self.steps.len());
        for step in self.steps {
            if matches!(step.operation, Operation::Wait)
                && let [
                    Value {
                        producer,
                        field: None,
                    },
                ] = step.inputs.as_slice()
                && consumers[*producer] == 1
                && !barrier[*producer]
                && !barrier[step.id]
                && !annotated_input[step.id]
                && let Some(previous) = steps.last_mut()
                && previous.output() == *producer
            {
                previous.waits.push(step.id);
            } else {
                steps.push(step);
            }
        }
        Self { steps }
    }

    /// Surround each scheduled operation with its delivery and admission hooks.
    pub fn body(&self, root: &Path, graph: &Graph<'_>, hooks: Hooks) -> Result<TokenStream> {
        let synchronous = hooks == Hooks::Synchronous;
        let rt = quote!(#root::runtime);
        let mut code = Vec::new();
        let DeliverySchedule {
            transfers,
            prerequisites,
            positions,
        } = DeliverySchedule::new(graph, &self.steps, hooks);
        for (index, step) in self.steps.iter().enumerate() {
            let args: Vec<_> = step.inputs.iter().map(|v| v.read()).collect();
            // Rust checks arity and types on the builder witness. Missing inputs
            // in an invalid declaration must still yield a regular diagnostic.
            let mut arg = args.first().cloned().unwrap_or_else(|| quote!(()));
            let tags = transfers[step.id];
            let consume = if synchronous {
                quote!(.into_inner())
            } else {
                quote!(.await)
            };
            let mut delivery = quote!(#(let () = <__VihacoPolicy as #rt::route::Deliver<#tags>>::deliver(_policy)#consume;)*);
            if !tags.is_empty()
                && let [input] = step.inputs.as_slice()
                && prerequisites[step.id]
                    .iter()
                    .any(|&p| positions[p] > positions[input.producer])
            {
                // An annotated handoff can begin as soon as its split produces
                // the payload. Waiting for the sibling first would serialize
                // independent clocks and could deadlock mutually waking policies.
                let previous = &self.steps[index - 1];
                if positions[input.producer] + 2 != index
                    || !prerequisites[step.id].contains(&previous.id)
                    || input.field.is_none()
                    || !matches!(previous.inputs.as_slice(), [v] if v.producer == input.producer && v.field.is_some())
                {
                    return Err(Error::new(
                        step.span,
                        "concurrent annotated delivery requires a direct sibling prerequisite",
                    ));
                }
                let sibling = variable(previous.output());
                let preceding = code
                    .pop()
                    .expect("sibling was emitted immediately before its dependent");
                let received =
                    format_ident!("__vihaco_received_{}", step.id, span = Span::mixed_site());
                delivery = if synchronous {
                    quote!(#delivery #preceding)
                } else {
                    quote! {
                        let #received = #arg;
                        let (#received,#sibling) = #rt::route::join_delivery(
                            async { #delivery Ok(#received) },
                            async { #preceding Ok(#sibling) },
                        ).await?;
                    }
                };
                if !synchronous {
                    arg = quote!(#received);
                }
            }
            let admission = if hooks == Hooks::Immediate {
                &[]
            } else {
                graph.nodes[step.id].site.annotations.as_slice()
            };
            let mut fallible = !matches!(
                step.operation,
                Operation::Move | Operation::Duplicate | Operation::Join
            );
            let mut expr = step.operation.emit_expression(&rt, arg, &args);
            for _ in &step.waits {
                let propagate = fallible.then(|| quote!(?));
                expr = quote!(#rt::route::WorkHandle::wait(#expr #propagate).await);
                fallible = true;
            }
            let enter = quote!(#delivery #(let () = <__VihacoPolicy as #rt::route::Admit<#admission>>::admit(_policy)#consume;)*);
            // The typed witness requires every terminal path to yield unit.
            // Return its final Result directly, including errors from fused waits.
            if fallible && index + 1 == self.steps.len() {
                return Ok(quote_spanned!(step.span=> { #(#code)* #enter #expr }));
            }
            let propagate = fallible.then(|| quote!(?));
            let output = variable(step.output());
            code.push(quote_spanned!(step.span=> #enter let #output = #expr #propagate;));
        }
        Ok(quote!({ #(#code)* ::core::result::Result::<(), #rt::eyre::Report>::Ok(()) }))
    }
}

impl Operation<'_> {
    /// Emit only the operation's payload computation. Its caller surrounds this
    /// expression with policy hooks, fused waits and terminal error handling.
    fn emit_expression(
        &self,
        rt: &TokenStream,
        arg: TokenStream,
        args: &[TokenStream],
    ) -> TokenStream {
        let child = |field: &Type| quote!(<_ as #rt::Field<#field>>::get_mut(machine));
        let hook = |sync, asynchronous, flag| if flag { asynchronous } else { sync };
        let wait = |flag: bool| flag.then(|| quote!(.await));
        let error = quote!(.map_err(::core::convert::Into::<#rt::eyre::Report>::into));
        match self {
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
                quote!(<_ as #rt::BuildMessage<#field,_,_,#msg>>::build_message(machine,instruction,context))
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
                quote!(<_ as #rt::#tr<#src,#dest,_,_>>::handle_effect(machine,#arg,context)#w)
            }
            Operation::Move => arg,
            Operation::Duplicate => quote!((::core::clone::Clone::clone(&#arg), #arg)),
            Operation::Wait => quote!(#rt::route::WorkHandle::wait(#arg).await),
            Operation::Join => quote!((#(#args,)*)),
        }
    }
}

impl Step<'_> {
    fn output(&self) -> usize {
        self.waits.last().copied().unwrap_or(self.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::route_syntax::Fragments;
    use syn::parse_quote;

    #[test]
    fn wait_fusion_preserves_policy_and_dependency_boundaries() -> Result<()> {
        let fragments = Fragments::new();
        let root = parse_quote!(::vihaco);
        for (producer, connection, fused) in [
            (
                quote!(execute_instruction_at::<F>()),
                quote!(then(await_work())),
                true,
            ),
            (
                quote!(execute_instruction_at::<F>().annotate::<A>()),
                quote!(then(await_work())),
                false,
            ),
            (
                quote!(execute_instruction_at::<F>()),
                quote!(then_via(edge().annotate::<A>(), await_work())),
                false,
            ),
            (
                quote!(execute_instruction_at::<F>()),
                quote!(then(await_work().annotate::<A>())),
                false,
            ),
            (
                quote!(execute_instruction_at::<F>().stage::<Issued>()),
                quote!(then(await_work().after::<Issued>())),
                false,
            ),
        ] {
            let block = parse_quote!({
                step_graph::<I>().begin(prepare_message_at::<F, Msg>()).then(#producer)
                    .#connection.then(apply_effect_at::<Sink>())
            });
            let syntax = route_syntax::declaration(&block, &fragments)?;
            let resolved = crate::route_graph::resolve(&syntax, &fragments, &root)?;
            let flow = lower(&resolved.graph)?.optimize(&resolved.graph);
            assert_eq!(resolved.graph.nodes.len(), 4);
            assert_eq!(flow.steps.len(), if fused { 3 } else { 4 });
            if fused {
                assert_eq!(flow.steps[1].waits, [2]);
                assert_eq!(flow.steps[2].inputs[0].producer, 2);
            }
        }
        Ok(())
    }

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
