// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Emit inspection data from the logical graph. Execution code comes from
//! the optimized program; a removed handle binding cannot erase its logical
//! stage, names or descriptor edges.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Expr, GenericArgument, GenericParam, Ident, ItemFn, Path, PathArguments, Result, Type};

use crate::{
    route_graph::{Graph, Site},
    route_syntax::ident,
};

fn optional(tokens: Option<TokenStream>) -> TokenStream {
    match tokens {
        Some(t) => quote!(::core::option::Option::Some(#t)),
        None => quote!(::core::option::Option::None),
    }
}

fn site(api: &TokenStream, site: &Site<'_>) -> TokenStream {
    let name = optional(site.name.map(|n| quote!(#n)));
    let tags = &site.annotations;
    quote!(#api::CompiledSite {name: #name, annotations: &[#(#api::CompiledTag::of::<#tags>()),*]})
}

/// Reflect the logical operation and its payload source for topology inspection.
fn node_descriptor(
    api: &TokenStream,
    n: &crate::route_graph::Node<'_>,
    source: Option<&Type>,
) -> Result<TokenStream> {
    let (name, field) = if let Some(c) = n.operation {
        let Expr::Path(p) = &*c.func else {
            unreachable!()
        };
        let field = p.path.segments.last().and_then(|s| match &s.arguments {
            PathArguments::AngleBracketed(a) => match a.args.first() {
                Some(GenericArgument::Type(ty)) => Some(ty),
                _ => None,
            },
            _ => None,
        });
        (ident(c)?.to_string(), field)
    } else {
        ("join".into(), None)
    };
    let source = if matches!(name.as_str(), "handle_effect_at" | "async_handle_effect_at") {
        source
    } else {
        None
    };
    let reflect = |ty: Option<&Type>| optional(ty.map(|t| quote!(::core::any::type_name::<#t>)));
    let field = reflect(field);
    let source_field = reflect(source);
    let meta = site(api, &n.site);
    let key = optional(n.stage.map(|k| quote!(#k)));
    Ok(
        quote!(#api::CompiledNode {operation: #name, field: #field, source_field: #source_field, site: #meta, stage_key: #key}),
    )
}

/// Emit nodes in authored order, even when scheduling moves an operation.
pub(super) fn descriptor(root: &Path, graph: &Graph<'_>) -> Result<TokenStream> {
    let api = quote!(#root::runtime::route);
    let mut incoming = vec![None; graph.nodes.len()];
    for e in &graph.edges {
        incoming[e.to] = graph.nodes[e.from].origin;
    }
    let mut nodes = Vec::new();
    for (n, source) in graph.nodes.iter().zip(incoming) {
        nodes.push(node_descriptor(&api, n, source)?);
    }
    let edges = graph.edges.iter().map(|e| {
        let (from,to) = (e.from,e.to);
        let outlet = optional(e.outlet.map(|f| quote!(#f)));
        let meta = site(&api,&e.site);
        quote!(#api::CompiledEdge {from: #api::NodeId(#from),to: #api::NodeId(#to),tuple_field: #outlet,site:#meta})
    });
    let controls = graph.controls.iter().map(|(p,d)| quote!(#api::ControlEdge {prerequisite:#api::NodeId(#p),dependent:#api::NodeId(#d)}));
    Ok(
        quote!(&#api::CompiledTopology {nodes:&[#(#nodes),*],edges:&[#(#edges),*],controls:&[#(#controls),*]}),
    )
}

/// Add each distinct hook obligation once. Synchronous binding requires
/// its associated wait type to prove that the hook completes immediately.
fn policy_generics(
    generics: &syn::Generics,
    graph: &Graph<'_>,
    api: &TokenStream,
    synchronous: bool,
) -> (syn::Generics, bool) {
    let mut generics = generics.clone();
    generics.params.insert(0, syn::parse_quote!('__vihaco_bind));
    generics
        .params
        .push(syn::parse_quote!(__VihacoPolicy: ?Sized + '__vihaco_bind));
    let mut required = std::collections::BTreeSet::new();
    for (hook, tags) in [
        (
            quote!(Admit),
            graph
                .nodes
                .iter()
                .flat_map(|n| &n.site.annotations)
                .collect::<Vec<_>>(),
        ),
        (
            quote!(Deliver),
            graph
                .edges
                .iter()
                .flat_map(|e| &e.site.annotations)
                .collect::<Vec<_>>(),
        ),
    ] {
        for tag in tags {
            let bound = if synchronous {
                quote!(#api::#hook<#tag, Wait<'__vihaco_bind> = ::core::future::Ready<()>>)
            } else {
                quote!(#api::#hook<#tag>)
            };
            if required.insert(bound.to_string()) {
                generics
                    .make_where_clause()
                    .predicates
                    .push(syn::parse_quote!(__VihacoPolicy:#bound));
            }
        }
    }
    (generics, !required.is_empty())
}

/// Name the body alongside its declaration so a consumer can resolve its
/// hook bounds using a backend type defined in another crate.
pub(super) fn marker(
    root: &Path,
    route: &ItemFn,
    name: &Ident,
    types: (&Type, &Type, &Type),
    topology: TokenStream,
    flow: &crate::route_flow::Program<'_>,
    graph: &Graph<'_>,
) -> Result<(TokenStream, TokenStream)> {
    let (instruction, machine, context) = types;
    let visibility = &route.vis;
    let generics = &route.sig.generics;
    let (implementation, params, bounds) = generics.split_for_impl();
    let turbo = params.as_turbofish();
    let api = quote!(#root::runtime::route);
    let markers = generics.params.iter().filter_map(|p| match p {
        GenericParam::Type(t) => {
            let n = &t.ident;
            Some(quote!(*const #n))
        }
        GenericParam::Lifetime(l) => {
            let lt = &l.lifetime;
            Some(quote!(&#lt ()))
        }
        GenericParam::Const(_) => None,
    });
    let mut bodies = TokenStream::new();
    for synchronous in [false, true] {
        if synchronous && !flow.is_synchronous() {
            continue;
        }
        let (g, has_hooks) = policy_generics(generics, graph, &api, synchronous);
        let (ig, _, wg) = g.split_for_impl();
        use crate::route_flow::Hooks;
        let body = flow.body(
            root,
            graph,
            if synchronous {
                Hooks::Synchronous
            } else {
                Hooks::Asynchronous
            },
        )?;
        let (capability, bind, callable, asynchronous) = if synchronous {
            (
                quote!(SyncRouteBody),
                quote!(bind_sync),
                quote!(FnOnce),
                quote!(),
            )
        } else {
            (
                quote!(AsyncRouteBody),
                quote!(bind_async),
                quote!(AsyncFnOnce),
                quote!(async),
            )
        };
        let binding = quote!(#asynchronous move |machine:&mut #machine| #body);
        let binding = if !synchronous && has_hooks {
            let plain = flow.body(root, graph, Hooks::Immediate)?;
            quote!(<__VihacoPolicy as #api::RoutePolicy>::select_async(async move |machine:&mut #machine| #plain,#binding))
        } else {
            binding
        };
        bodies.extend(quote! {
            impl #ig #api::#capability<'__vihaco_bind,#instruction,#machine,#context,__VihacoPolicy> for #name #params #wg {
                #[inline]
                fn #bind<'__inputs>(instruction:&'__inputs #instruction,context:&'__inputs #context,_policy:&'__vihaco_bind __VihacoPolicy)
                    -> impl ::core::ops::#callable(&mut #machine)->#root::runtime::eyre::Result<()> {
                    #binding
                }
            }
        });
    }
    Ok((
        quote! {
            #[doc(hidden)]
            #[allow(non_camel_case_types)]
            #visibility struct #name #implementation (::core::marker::PhantomData<fn()->(#(#markers,)*)>) #bounds;
            impl #implementation #api::RouteBodyMetadata<#instruction,#machine,#context> for #name #params #bounds {
                const TOPOLOGY:&'static #api::CompiledTopology=#topology;
            }
            #bodies
        },
        quote!(#name #turbo (::core::marker::PhantomData)),
    ))
}
