// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Emit inspection data from the logical graph. Execution code comes from
//! the optimized program; a removed handle binding cannot erase its logical
//! stage, names or descriptor edges.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Expr, GenericArgument, GenericParam, Generics, Path, PathArguments, Result, Type};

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

pub(super) fn marker(
    root: &Path,
    generics: &Generics,
    types: (&Type, &Type, &Type),
    topology: TokenStream,
    body: TokenStream,
    synchronous: bool,
) -> (TokenStream, TokenStream) {
    let (instruction, machine, context) = types;
    let (implementation, params, bounds) = generics.split_for_impl();
    let turbo = params.as_turbofish();
    let api = quote!(#root::runtime::route);
    let markers = generics.params.iter().filter_map(|p| match p {
        GenericParam::Type(t) => {
            let name = &t.ident;
            Some(quote!(*const #name))
        }
        GenericParam::Lifetime(l) => {
            let lt = &l.lifetime;
            Some(quote!(&#lt ()))
        }
        GenericParam::Const(_) => None,
    });
    let sync_impl = synchronous.then(|| quote! {
        impl #implementation #api::SyncRouteBody<#instruction,#machine,#context> for __VihacoBody #params #bounds {
            #[inline]
            fn bind_sync<'__vihaco_bind>(instruction: &'__vihaco_bind #instruction, context: &'__vihaco_bind #context, _policy: &'__vihaco_bind ())
                -> impl ::core::ops::FnOnce(&mut #machine) -> #root::runtime::eyre::Result<()>
            {
                move |machine: &mut #machine| #body
            }
        }
    });
    let asynchronous = if synchronous {
        quote!(async move |machine: &mut #machine| {
            <Self as #api::SyncRouteBody<#instruction,#machine,#context>>::bind_sync(instruction,context,_policy)(machine)
        })
    } else {
        quote!(async move |machine: &mut #machine| #body)
    };
    let declaration = quote! {
        struct __VihacoBody #implementation (::core::marker::PhantomData<fn() -> (#(#markers,)*)>) #bounds;
        #sync_impl
        impl #implementation #api::AsyncRouteBody<#instruction,#machine,#context> for __VihacoBody #params #bounds {
            const TOPOLOGY: &'static #api::CompiledTopology = #topology;
            #[inline]
            fn bind_async<'__vihaco_bind>(instruction: &'__vihaco_bind #instruction, context: &'__vihaco_bind #context, _policy: &'__vihaco_bind ())
                -> impl ::core::ops::AsyncFnOnce(&mut #machine) -> #root::runtime::eyre::Result<()>
            {
                #asynchronous
            }
        }
    };
    (
        declaration,
        quote!(__VihacoBody #turbo (::core::marker::PhantomData)),
    )
}
