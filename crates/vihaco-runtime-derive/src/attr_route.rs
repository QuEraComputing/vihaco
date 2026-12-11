// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Expand `#[route]` into a builder that Rust checks at the function definition.
//!
//! The macro can see the names and syntax in the declaration. It resolves
//! fragment uses and turns bare stage labels into comparable Rust types.
//! Rust then checks the concrete builder returned by the function against
//! `StaticRouteDeclaration`, including field capabilities, closure, and cycles.
//! For example, a label on a discarded builder may be spelled correctly but
//! absent from the returned path. Only the latter check can detect that error.
//!
//! With `#[route(compile)]`, the same declaration also supplies an executable
//! body. Follow it through `route_syntax` (builder expressions), `route_graph`
//! (fragment occurrences, payload edges and prerequisites), then `route_flow`
//! (scheduled calls). `route_emit` pairs the body with an inspection descriptor.
//! The expansion retains the resolved builder as a witness so rustc checks the
//! machine's actual trait implementations even when the body fuses two stages.

use std::collections::BTreeMap;

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::{
    Block, Expr, ExprMethodCall, GenericArgument, Ident, Item, ItemFn, ItemMod, Path, Result,
    ReturnType, Type, TypeParamBound, parse_quote,
    visit_mut::{self, VisitMut},
};

use crate::common::{resolve_root, strip_vihaco_attrs};
use crate::route_syntax;

fn compile_option(attribute: TokenStream) -> Result<bool> {
    if attribute.is_empty() {
        return Ok(false);
    }
    if syn::parse2::<Ident>(attribute.clone()).is_ok_and(|option| option == "compile") {
        return Ok(true);
    }
    Err(syn::Error::new_spanned(
        attribute,
        "expected #[route] or #[route(compile)]",
    ))
}

pub(crate) fn expand(attribute: TokenStream, item: TokenStream) -> Result<TokenStream> {
    let compile = compile_option(attribute)?;

    match syn::parse2(item)? {
        Item::Mod(module) if !compile => expand_module(module),
        Item::Mod(module) => Err(syn::Error::new_spanned(
            module.ident,
            "apply #[route(compile)] to the route function",
        )),
        Item::Fn(mut route) => {
            let body = expand_function(&mut route, &BTreeMap::new(), compile)?;
            Ok(quote!(#route #body))
        }
        item => Err(syn::Error::new_spanned(
            item,
            "expected a route function or inline module",
        )),
    }
}

// Keep fragment definitions with the routes that use them. Reading one module
// lets expansion use the actual syntax supplied to rustc, including in tests
// and generated modules, without a proc-macro registry or filesystem reads.
fn expand_module(mut module: ItemMod) -> Result<TokenStream> {
    let Some((_, items)) = &mut module.content else {
        return Err(syn::Error::new_spanned(
            module,
            "route fragments need an inline module",
        ));
    };
    let mut fragments = BTreeMap::new();
    let mut retained = Vec::new();
    // Collect every definition before expanding any route, so declarations
    // can use fragments written later in the same module.
    for item in items.drain(..) {
        match item {
            Item::Fn(f) if f.attrs.iter().any(|a| a.path().is_ident("fragment")) => {
                for attr in &f.attrs {
                    if attr.path().is_ident("fragment") {
                        attr.meta.require_path_only()?;
                    } else if !attr.path().is_ident("doc") {
                        return Err(syn::Error::new_spanned(
                            attr,
                            "unsupported route fragment attribute",
                        ));
                    }
                }
                if !f.sig.inputs.is_empty()
                    || !f.sig.generics.params.is_empty()
                    || f.sig.generics.where_clause.is_some()
                    || f.sig.asyncness.is_some()
                    || f.sig.unsafety.is_some()
                    || f.sig.constness.is_some()
                    || f.sig.abi.is_some()
                    || f.sig.variadic.is_some()
                    || !matches!(f.vis, syn::Visibility::Inherited)
                    || !matches!(f.sig.output, ReturnType::Default)
                    || !matches!(f.block.stmts.as_slice(), [syn::Stmt::Expr(_, None)])
                {
                    return Err(syn::Error::new_spanned(
                        f,
                        "expected a parameterless fragment containing one builder expression",
                    ));
                }
                if fragments.insert(f.sig.ident.to_string(), f.block).is_some() {
                    return Err(syn::Error::new_spanned(
                        f.sig.ident,
                        "duplicate route fragment",
                    ));
                }
            }
            other => retained.push(other),
        }
    }
    let mut bodies = Vec::new();
    for item in &mut retained {
        if let Item::Fn(f) = item
            && let Some(index) = f.attrs.iter().position(|a| a.path().is_ident("route"))
        {
            let compile = match f.attrs.remove(index).meta {
                syn::Meta::List(options) => compile_option(options.tokens)?,
                meta => {
                    meta.require_path_only()?;
                    false
                }
            };
            bodies.push(Item::Verbatim(expand_function(f, &fragments, compile)?));
        }
    }
    retained.extend(bodies);
    *items = retained;
    Ok(quote!(#module))
}

fn expand_function(
    route: &mut ItemFn,
    fragments: &BTreeMap<String, Box<Block>>,
    compile: bool,
) -> Result<TokenStream> {
    let root = resolve_root(&route.attrs)?;
    strip_vihaco_attrs(&mut route.attrs);
    if compile {
        let parsed = route_syntax::declaration(&route.block, fragments)?;
        let resolved = crate::route_graph::resolve(&parsed, fragments, &root)?;
        let flow = crate::route_flow::lower(&resolved.graph)?.optimize(&resolved.graph);
        require_static_declaration(&mut route.sig.output, &root, "CompiledRouteDeclaration")?;
        let types = signature(&route.sig.output)?;
        let topology = crate::route_emit::descriptor(&root, &resolved.graph)?;
        let marker = format_ident!("__VihacoRouteBody_{}", route.sig.ident);
        let (declaration, value) = crate::route_emit::marker(
            &root,
            route,
            &marker,
            types,
            topology,
            &flow,
            &resolved.graph,
        )?;
        // Naming the body in the associated type preserves its policy-dependent
        // impls in downstream crates. The author still returns an opaque factory.
        let (_, params, _) = route.sig.generics.split_for_impl();
        if let ReturnType::Type(_, ty) = &mut route.sig.output
            && let Type::ImplTrait(opaque) = &mut **ty
        {
            for bound in &mut opaque.bounds {
                if let TypeParamBound::Trait(tr) = bound
                    && let Some(segment) = tr.path.segments.last_mut()
                    && segment.ident == "CompiledRouteDeclaration"
                    && let syn::PathArguments::AngleBracketed(arguments) = &mut segment.arguments
                {
                    arguments.args.push(parse_quote!(Body = #marker #params));
                    break;
                }
            }
        }
        let witness = resolved.witness;
        let aliases = resolved.aliases;
        *route.block = parse_quote!({
            #(#aliases)*
            #root::runtime::route::Compiled::new(#witness, #value)
        });
        return Ok(declaration);
    }

    require_static_declaration(&mut route.sig.output, &root, "StaticRouteDeclaration")?;
    let mut uses = FragmentUses {
        fragments,
        keys: Vec::new(),
        stack: Vec::new(),
        error: None,
    };
    uses.expand_scope(&mut route.block)?;
    // All scopes share one sequence of structural key types. Alias number
    // encodes identity only; dependency direction comes from the builder.
    let mut key = quote!(#root::runtime::route::KeyZero);
    let mut bindings = Vec::new();
    for binding in uses.keys {
        bindings.push(parse_quote!(type #binding = #key;));
        key = quote!(#root::runtime::route::KeyNext<#binding>);
    }
    route.block.stmts.splice(..0, bindings);
    Ok(TokenStream::new())
}

// Read the instruction, machine and context directly from the bound just
// strengthened by require_static_declaration. Associated path bounds may
// follow these three arguments and stay on the returned declaration.
fn signature(output: &ReturnType) -> Result<(&Type, &Type, &Type)> {
    if let ReturnType::Type(_, ty) = output
        && let Type::ImplTrait(opaque) = &**ty
    {
        for bound in &opaque.bounds {
            if let TypeParamBound::Trait(tr) = bound
                && let Some(segment) = tr.path.segments.last()
                && let syn::PathArguments::AngleBracketed(params) = &segment.arguments
            {
                let mut params = params.args.iter();
                if let (
                    Some(GenericArgument::Type(i)),
                    Some(GenericArgument::Type(m)),
                    Some(GenericArgument::Type(c)),
                ) = (params.next(), params.next(), params.next())
                {
                    return Ok((i, m, c));
                }
            }
        }
    }
    Err(syn::Error::new_spanned(
        output,
        "expected instruction, machine and context types",
    ))
}

struct FragmentUses<'a> {
    fragments: &'a BTreeMap<String, Box<Block>>,
    keys: Vec<Ident>,
    stack: Vec<String>,
    error: Option<syn::Error>,
}

impl FragmentUses<'_> {
    fn expand_scope(&mut self, block: &mut Block) -> Result<()> {
        // Resolve names *before* substituting child fragments. Otherwise a
        // caller could bind to a private label or two uses could share a key.
        // The global offset keeps independently resolved aliases distinct.
        let mut labels = Labels {
            offset: self.keys.len(),
            ..Labels::default()
        };
        labels.visit_block_mut(block);
        labels.check_references()?;
        self.keys.extend(labels.keys.into_iter().map(|l| l.binding));
        self.visit_block_mut(block);
        self.error.take().map_or(Ok(()), Err)
    }
}

impl VisitMut for FragmentUses<'_> {
    fn visit_item_mut(&mut self, _: &mut Item) {}

    fn visit_expr_mut(&mut self, expr: &mut Expr) {
        if self.error.is_some() {
            return;
        }
        if let Expr::Call(call) = expr
            && let Expr::Path(path) = &*call.func
            && let Some(name) = path.path.get_ident()
            && let Some(definition) = self.fragments.get(&name.to_string())
        {
            let name = name.to_string();
            if !call.args.is_empty() || self.stack.contains(&name) {
                let message = if call.args.is_empty() {
                    "recursive route fragment"
                } else {
                    "route fragments take no arguments"
                };
                self.error = Some(syn::Error::new_spanned(call, message));
                return;
            }
            // Only active ancestors participate in recursion detection. On
            // return a sibling is free to instantiate this same fragment.
            self.stack.push(name);
            let mut block = (**definition).clone();
            let result = self.expand_scope(&mut block);
            self.stack.pop();
            match result {
                Ok(()) => {
                    let Some(syn::Stmt::Expr(body, None)) = block.stmts.pop() else {
                        unreachable!()
                    };
                    *expr = body;
                }
                Err(error) => self.error = Some(error),
            }
        } else {
            visit_mut::visit_expr_mut(self, expr);
        }
    }
}

fn require_static_declaration(output: &mut ReturnType, root: &Path, contract: &str) -> Result<()> {
    // Keep the author's machine, instruction, context and extra bounds. By
    // strengthening the opaque return type, even an unused function must
    // prove its returned builder valid during ordinary type checking.
    if let ReturnType::Type(_, ty) = output
        && let Type::ImplTrait(declaration) = ty.as_mut()
    {
        for bound in &mut declaration.bounds {
            let TypeParamBound::Trait(bound) = bound else {
                continue;
            };
            let Some(name) = bound.path.segments.last() else {
                continue;
            };
            if name.ident == "RouteDeclaration" || name.ident == "StaticRouteDeclaration" {
                let arguments = &name.arguments;
                let name = format_ident!("{contract}");
                bound.path = parse_quote!(#root::runtime::route::#name #arguments);
                return Ok(());
            }
        }
    }
    Err(syn::Error::new_spanned(
        output,
        "expected a return type of impl RouteDeclaration<Instruction, Machine, Context>",
    ))
}

#[derive(Default)]
struct Labels {
    keys: Vec<Label>,
    offset: usize,
}

struct Label {
    name: Ident,
    binding: Ident,
    declared: bool,
    // Keep every use span until the whole scope has been scanned. A missing
    // label then points at each misspelling, while forward references succeed.
    references: Vec<Span>,
}

impl Labels {
    fn binding(&mut self, name: &Ident, declares: bool) -> Ident {
        let index = self
            .keys
            .iter()
            .position(|label| label.name == *name)
            .unwrap_or_else(|| {
                let index = self.keys.len();
                self.keys.push(Label {
                    name: name.clone(),
                    binding: format_ident!(
                        "__VihacoStageKey{}",
                        self.offset + index,
                        span = Span::mixed_site()
                    ),
                    declared: false,
                    references: Vec::new(),
                });
                index
            });
        let label = &mut self.keys[index];
        if declares {
            label.declared = true;
        } else {
            label.references.push(name.span());
        }
        label.binding.clone()
    }

    fn check_references(&self) -> Result<()> {
        let mut errors = self
            .keys
            .iter()
            .filter(|label| !label.declared)
            .flat_map(|label| {
                label.references.iter().map(|&span| {
                    syn::Error::new(span, format!("unknown route stage key `{}`", label.name))
                })
            });
        if let Some(mut error) = errors.next() {
            for other in errors {
                error.combine(other);
            }
            return Err(error);
        }
        Ok(())
    }
}

impl VisitMut for Labels {
    fn visit_item_mut(&mut self, _: &mut Item) {
        // Nested items have their own scope and can declare their own routes.
    }

    fn visit_expr_method_call_mut(&mut self, call: &mut ExprMethodCall) {
        visit_mut::visit_expr_method_call_mut(self, call);
        if call.method != "stage" && call.method != "after" {
            return;
        }
        let Some(arguments) = &mut call.turbofish else {
            return;
        };
        // Only bare type names are route-local labels. Leave qualified Rust
        // types intact for the builder's normal type checking.
        if arguments.args.len() == 1
            && let Some(GenericArgument::Type(Type::Path(path))) = arguments.args.first_mut()
            && path.qself.is_none()
            && let Some(label) = path.path.get_ident()
        {
            let binding = self.binding(label, call.method == "stage");
            path.path = parse_quote!(#binding);
        }
    }
}

#[cfg(test)]
mod expansion_profile {
    use super::*;
    use proc_macro2::TokenTree;
    use std::{hint::black_box, time::Instant};

    fn tokens(stream: TokenStream) -> usize {
        stream
            .into_iter()
            .map(|token| match token {
                TokenTree::Group(g) => 1 + tokens(g.stream()),
                _ => 1,
            })
            .sum()
    }

    // Time one entire macro expansion, including syn parsing and both emitters.
    // Count output outside the timed section. Multiple medians can be compared
    // without including Cargo startup or rustc's downstream trait checking.
    #[test]
    #[ignore = "release compiler-expansion measurement"]
    fn profile_route_expansion() -> Result<()> {
        for fork in [false, true] {
            for repeats in [1, 4, 16, 32, 64] {
                let segment = if fork {
                    quote!(.then(fork_join(duplicate().then(fragment()).then(fragment()))).then(apply_effect_at::<Combine>()))
                } else {
                    quote!(.then(apply_effect_at::<Pass>()))
                };
                let segments = std::iter::repeat_n(&segment, repeats);
                let route: ItemFn = parse_quote!(
                    #[vihaco(crate = ::vihaco_runtime)]
                    fn test() -> impl RouteDeclaration<I,M,()> {
                        step_graph::<I>().begin(prepare_message_at::<F,Msg>())
                            .then(execute_instruction_at::<F>()) #(#segments)*
                            .then(apply_effect_at::<Sink>())
                    }
                );
                let input = quote!(mod profile {
                    #[fragment] fn fragment() { apply_effect_at::<A>().stage::<Start>().then(apply_effect_at::<B>().after::<Start>()) }
                    #[route(compile)] #route
                });
                let mut samples = Vec::new();
                let mut count = 0;
                for _ in 0..11 {
                    let start = Instant::now();
                    let output = expand(TokenStream::new(), black_box(input.clone()))?;
                    samples.push(start.elapsed().as_micros());
                    count = tokens(output);
                }
                samples.sort_unstable();
                let fragments = route_syntax::Fragments::from([(
                    "fragment".into(),
                    Box::new(parse_quote!({
                        apply_effect_at::<A>()
                            .stage::<Start>()
                            .then(apply_effect_at::<B>().after::<Start>())
                    })),
                )]);
                let parsed = route_syntax::declaration(&route.block, &fragments)?;
                let g = crate::route_graph::resolve(
                    &parsed,
                    &fragments,
                    &parse_quote!(::vihaco_runtime),
                )?
                .graph;
                println!(
                    "{} repeats={repeats} nodes={} payload={} controls={} tokens={count} median_us={}",
                    if fork { "fork" } else { "chain" },
                    g.nodes.len(),
                    g.edges.len(),
                    g.controls.len(),
                    samples[5]
                );
            }
        }
        Ok(())
    }
}
