// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::{
    ExprMethodCall, GenericArgument, Ident, Item, ItemFn, Path, Result, ReturnType, Type,
    TypeParamBound, parse_quote,
    visit_mut::{self, VisitMut},
};

use crate::common::{resolve_root, strip_vihaco_attrs};

pub(crate) fn expand(attribute: TokenStream, item: TokenStream) -> Result<TokenStream> {
    let sync = attribute.to_string() == "sync";
    let compile = attribute.to_string() == "compile";
    if !attribute.is_empty() && !compile && !sync {
        return Err(syn::Error::new_spanned(
            attribute,
            "expected #[static_route], #[static_route(sync)], or #[static_route(compile)]",
        ));
    }

    let mut route: ItemFn = syn::parse2(item)?;
    let root = resolve_root(&route.attrs)?;
    strip_vihaco_attrs(&mut route.attrs);
    require_static_declaration(&mut route.sig.output, &root)?;

    let mut labels = Labels::default();
    labels.visit_block_mut(&mut route.block);
    labels.check_references()?;
    let mut key = quote!(#root::runtime::route::KeyZero);
    let mut bindings = Vec::new();
    for Label { binding, .. } in labels.keys {
        bindings.push(parse_quote!(type #binding = #key;));
        key = quote!(#root::runtime::route::KeyNext<#binding>);
    }
    route.block.stmts.splice(..0, bindings);
    if compile || sync {
        crate::emit_static_route::emit(&mut route, &root, sync)?;
    }
    Ok(quote!(#route))
}

fn require_static_declaration(output: &mut ReturnType, root: &Path) -> Result<()> {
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
                bound.path = parse_quote!(#root::runtime::route::StaticRouteDeclaration #arguments);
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
}

struct Label {
    name: Ident,
    binding: Ident,
    declared: bool,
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
                    binding: format_ident!("__VihacoStageKey{index}", span = Span::mixed_site()),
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
