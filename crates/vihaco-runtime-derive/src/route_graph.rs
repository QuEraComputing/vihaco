// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Resolve builder syntax to a graph whose indices identify *occurrences*.
//! Each use of a fragment traverses the same parsed definition with a new
//! label scope. Pending success edges retain that scope until every target
//! has an ID, allowing a later sibling to satisfy an earlier prerequisite.

use std::collections::BTreeMap;

use proc_macro2::TokenStream;
use quote::{ToTokens, format_ident, quote};
use syn::{Error, Expr, ExprCall, ExprMethodCall, GenericArgument, Path, Result, Type};

use crate::route_syntax::{self, Builder, Fragments};

#[derive(Default)]
pub(super) struct Site<'a> {
    pub name: Option<&'a Expr>,
    pub annotations: Vec<&'a Type>,
}

pub(super) struct Node<'a> {
    /// A synthetic join has no authored operation.
    pub operation: Option<&'a ExprCall>,
    pub site: Site<'a>,
    pub origin: Option<&'a Type>,
    pub stage: Option<usize>,
}

pub(super) struct Edge<'a> {
    pub from: usize,
    pub to: usize,
    /// A split produces one tuple. Each arm moves its own tuple field.
    pub outlet: Option<usize>,
    pub site: Site<'a>,
}

#[derive(Default)]
pub(super) struct Graph<'a> {
    pub nodes: Vec<Node<'a>>,
    pub edges: Vec<Edge<'a>>,
    pub controls: Vec<(usize, usize)>,
}

impl Graph<'_> {
    /// Kahn's algorithm counts payload and control edges independently. Two
    /// edges with the same endpoints contribute two counts and two decrements.
    /// The typed witness remains the final check for field and payload types.
    pub fn execution_order(&self) -> Result<Vec<usize>> {
        let mut remaining = vec![0usize; self.nodes.len()];
        let mut next = vec![Vec::new(); self.nodes.len()];
        // An edge into a synthetic join is implicit. Its metadata belongs to
        // the incoming arm, and tuple projection belongs to the split.
        debug_assert!(
            self.edges
                .iter()
                .all(|edge| self.nodes[edge.to].operation.is_some()
                    || (edge.outlet.is_none()
                        && edge.site.annotations.is_empty()
                        && edge.site.name.is_none()))
        );
        for (from, to) in self
            .edges
            .iter()
            .map(|e| (e.from, e.to))
            .chain(self.controls.iter().copied())
        {
            remaining[to] += 1;
            next[from].push(to);
        }
        // Prefer the earliest authored occurrence among eligible stages. A
        // prerequisite may reverse two calls, but it never renumbers either
        // one's payload slot in the descriptor or in the joined result.
        let mut ready: std::collections::BinaryHeap<_> = (0..remaining.len())
            .filter(|&i| remaining[i] == 0)
            .map(std::cmp::Reverse)
            .collect();
        let mut order = Vec::with_capacity(remaining.len());
        while let Some(std::cmp::Reverse(id)) = ready.pop() {
            order.push(id);
            for &dependent in &next[id] {
                remaining[dependent] -= 1;
                if remaining[dependent] == 0 {
                    ready.push(std::cmp::Reverse(dependent));
                }
            }
        }
        for (node, count) in self.nodes.iter().zip(remaining) {
            if count != 0
                && let Some(operation) = node.operation
            {
                return Err(Error::new_spanned(
                    operation,
                    "cycle in route payload and control dependencies",
                ));
            }
        }
        Ok(order)
    }
}

/// Payload cursor while visiting an expression. Building a fork keeps the
/// split as the cursor and appends an exit for each arm. Only fork_join
/// consumes those exits and replaces the cursor with a synthetic join.
struct Exit {
    node: usize,
    arms: Option<Vec<usize>>,
}

type Incoming<'a> = Option<(usize, Option<usize>, Site<'a>)>;

#[derive(Default)]
struct Scope {
    keys: BTreeMap<String, usize>,
}

struct Key<'a> {
    spelling: &'a Type,
    node: Option<usize>,
}

pub(super) struct Resolved<'a> {
    pub graph: Graph<'a>,
    pub witness: TokenStream,
    pub aliases: Vec<syn::Stmt>,
}

struct Resolver<'a, 'f> {
    graph: Graph<'a>,
    definitions: &'f BTreeMap<String, Builder<'a>>,
    stack: Vec<String>,
    keys: Vec<Key<'a>>,
    requests: Vec<(usize, usize)>,
}

pub(super) fn resolve<'a>(
    syntax: &Builder<'a>,
    fragments: &'a Fragments,
    root: &Path,
) -> Result<Resolved<'a>> {
    let mut definitions = BTreeMap::new();
    for (name, block) in fragments {
        let [syn::Stmt::Expr(expr, None)] = block.stmts.as_slice() else {
            return Err(Error::new_spanned(
                block,
                "expected a fragment builder expression",
            ));
        };
        definitions.insert(name.clone(), route_syntax::path(expr, fragments)?);
    }
    let mut resolver = Resolver {
        graph: Graph::default(),
        definitions: &definitions,
        stack: vec![],
        keys: vec![],
        requests: vec![],
    };
    let (_, witness) = resolver.walk(syntax, None, &mut Scope::default())?;
    let mut unique = std::collections::HashSet::new();
    for (key, dependent) in resolver.requests {
        let target = &resolver.keys[key];
        let prerequisite = target
            .node
            .ok_or_else(|| Error::new_spanned(target.spelling, "unknown route stage key"))?;
        if unique.insert((prerequisite, dependent)) {
            resolver.graph.controls.push((prerequisite, dependent));
        }
    }
    let mut aliases = Vec::new();
    let mut ty = quote!(#root::runtime::route::KeyZero);
    for i in 0..resolver.keys.len() {
        let name = key_ident(i);
        aliases.push(syn::parse_quote!(type #name = #ty;));
        ty = quote!(#root::runtime::route::KeyNext<#name>);
    }
    Ok(Resolved {
        graph: resolver.graph,
        witness,
        aliases,
    })
}

fn key_ident(i: usize) -> syn::Ident {
    format_ident!(
        "__VihacoStageKey{i}",
        span = proc_macro2::Span::mixed_site()
    )
}

fn type_arg(call: &ExprMethodCall) -> Result<&Type> {
    if let Some(args) = &call.turbofish
        && args.args.len() == 1
        && let GenericArgument::Type(ty) = &args.args[0]
    {
        return Ok(ty);
    }
    Err(Error::new_spanned(
        &call.method,
        "expected one type argument",
    ))
}

fn metadata<'a>(builder: &Builder<'a>) -> Result<Site<'a>> {
    if let Builder::Method(call, receiver, _) = builder {
        let mut site = metadata(receiver)?;
        if call.method == "annotate" {
            site.annotations.push(type_arg(call)?);
        } else {
            site.name = call.args.first();
        }
        return Ok(site);
    }
    Ok(Site::default())
}

impl<'a> Resolver<'a, '_> {
    fn walk(
        &mut self,
        syntax: &Builder<'a>,
        input: Incoming<'a>,
        scope: &mut Scope,
    ) -> Result<(Exit, TokenStream)> {
        match syntax {
            Builder::Fragment(c) => {
                let name = route_syntax::ident(c)?.to_string();
                if self.stack.contains(&name) {
                    return Err(Error::new_spanned(c, "recursive route fragment"));
                }
                self.stack.push(name.clone());
                let result = self.walk(&self.definitions[&name], input, &mut Scope::default());
                self.stack.pop();
                result
            }
            Builder::Leaf(c) => {
                let name = route_syntax::ident(c)?;
                let incoming_origin = input
                    .as_ref()
                    .and_then(|(n, _, _)| self.graph.nodes[*n].origin);
                let origin = match name.to_string().as_str() {
                    "prepare_message_at"
                    | "async_prepare_message_at"
                    | "build_message_at"
                    | "async_build_message_at"
                    | "await_work"
                    | "duplicate" => incoming_origin,
                    _ => {
                        let Expr::Path(p) = &*c.func else {
                            unreachable!()
                        };
                        p.path.segments.last().and_then(|s| match &s.arguments {
                            syn::PathArguments::AngleBracketed(args) => match args.args.first() {
                                Some(GenericArgument::Type(ty)) => Some(ty),
                                _ => None,
                            },
                            _ => None,
                        })
                    }
                };
                let node = self.graph.nodes.len();
                self.graph.nodes.push(Node {
                    operation: Some(c),
                    site: Site::default(),
                    origin,
                    stage: None,
                });
                if let Some((from, outlet, site)) = input {
                    self.graph.edges.push(Edge {
                        from,
                        to: node,
                        outlet,
                        site,
                    });
                }
                Ok((
                    Exit {
                        node,
                        arms: (name == "duplicate").then(Vec::new),
                    },
                    quote!(#c),
                ))
            }
            Builder::Fork(c, path) => {
                let (mut exit, body) = self.walk(path, input, scope)?;
                if route_syntax::ident(c)? == "split_with" {
                    exit.arms = Some(vec![]);
                } else {
                    let exits = exit
                        .arms
                        .take()
                        .ok_or_else(|| Error::new_spanned(c, "expected a fork to join"))?;
                    exit.node = self.graph.nodes.len();
                    self.graph.nodes.push(Node {
                        operation: None,
                        site: Site::default(),
                        origin: None,
                        stage: None,
                    });
                    self.graph.edges.extend(exits.into_iter().map(|from| Edge {
                        from,
                        to: exit.node,
                        outlet: None,
                        site: Site::default(),
                    }));
                }
                let constructor = &c.func;
                Ok((exit, quote!(#constructor(#body))))
            }
            Builder::Method(c, receiver, args) => {
                let method = &c.method;
                if method == "begin" {
                    let (mut exit, child) = self.walk(&args[0], input, scope)?;
                    // begin returns a StepBuilder, even when its argument was a fork.
                    exit.arms = None;
                    return Ok((exit, quote!(#receiver.#method(#child))));
                }
                let (mut exit, previous) = self.walk(receiver, input, scope)?;
                if method == "then" || method == "then_via" {
                    let (edge, tokens, path) = match args.as_slice() {
                        [path] => (Site::default(), quote!(), path),
                        [edge, path] => (metadata(edge)?, quote!(#edge,), path),
                        _ => unreachable!("parser checked connection arity"),
                    };
                    let outlet = exit.arms.as_ref().map(Vec::len);
                    let (child, body) = self.walk(path, Some((exit.node, outlet, edge)), scope)?;
                    if let Some(arms) = &mut exit.arms {
                        arms.push(child.node);
                    } else {
                        exit.node = child.node;
                    }
                    return Ok((exit, quote!(#previous.#method(#tokens #body))));
                }
                let node = &mut self.graph.nodes[exit.node];
                let generics = if method == "after" || method == "stage" {
                    let ty = type_arg(c)?;
                    let Type::Path(label) = ty else {
                        return Err(Error::new_spanned(ty, "expected a route-local stage label"));
                    };
                    let name = label.path.get_ident().ok_or_else(|| {
                        Error::new_spanned(ty, "compiled stage labels must be bare identifiers")
                    })?;
                    let key = *scope.keys.entry(name.to_string()).or_insert_with(|| {
                        self.keys.push(Key {
                            spelling: ty,
                            node: None,
                        });
                        self.keys.len() - 1
                    });
                    if method == "stage" {
                        if self.keys[key].node.replace(exit.node).is_some() {
                            return Err(Error::new_spanned(ty, "duplicate route stage key"));
                        }
                        node.stage = Some(key);
                    } else {
                        self.requests.push((key, exit.node));
                    }
                    let alias = key_ident(key);
                    quote!(::<#alias>)
                } else {
                    if method == "annotate" {
                        node.site.annotations.push(type_arg(c)?);
                    } else {
                        node.site.name = c.args.first();
                    }
                    c.turbofish.to_token_stream()
                };
                Ok((exit, quote!(#previous.#method #generics (#(#args),*))))
            }
            Builder::Rust(expr) => Err(Error::new_spanned(expr, "expected a route path")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::parse_quote;

    #[test]
    fn two_waiting_fragment_uses_match_handwritten_arms() -> Result<()> {
        let arm = |label: syn::Ident| {
            quote! {
                apply_effect_at::<Device>().stage::<#label>()
                    .then_via(edge().annotate::<Bus>(), await_work().after::<#label>())
            }
        };
        let route = |left: TokenStream, right: TokenStream| -> syn::Block {
            parse_quote!({
                step_graph::<Issue>().begin(prepare_message_at::<Cpu, Msg>())
                    .then(execute_instruction_at::<Cpu>())
                    .then(fork_join(duplicate().then(#left).then(#right)))
                    .then(apply_effect_at::<Sink>())
            })
        };
        let body = arm(parse_quote!(Produced));
        let fragments = Fragments::from([("receive".into(), Box::new(parse_quote!({ #body })))]);
        let shared = route(quote!(receive()), quote!(receive()));
        let manual = route(arm(parse_quote!(Left)), arm(parse_quote!(Right)));
        let root = parse_quote!(::vihaco);
        let shape = |block: &syn::Block| -> Result<_> {
            let parsed = route_syntax::declaration(block, &fragments)?;
            let resolved = resolve(&parsed, &fragments, &root)?;
            resolved.graph.execution_order()?;
            let nodes: Vec<_> = resolved
                .graph
                .nodes
                .iter()
                .map(|n| {
                    (
                        n.operation.map(|op| op.func.to_token_stream().to_string()),
                        n.origin.map(|o| o.to_token_stream().to_string()),
                        n.stage,
                    )
                })
                .collect();
            let links: Vec<_> = resolved
                .graph
                .edges
                .iter()
                .map(|e| {
                    (
                        e.from,
                        e.to,
                        e.outlet,
                        e.site
                            .annotations
                            .iter()
                            .map(|ty| ty.to_token_stream().to_string())
                            .collect::<Vec<_>>(),
                    )
                })
                .collect();
            Ok((nodes, links, resolved.graph.controls))
        };
        let expanded = shape(&shared)?;
        assert_eq!(expanded.0.len(), 9);
        assert_eq!(expanded.2, [(3, 4), (5, 6)]);
        assert_eq!(expanded, shape(&manual)?);
        Ok(())
    }
}
