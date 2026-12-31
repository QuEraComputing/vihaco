// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Discover handlers by event name and validate them before generating Observe impls.

mod equivalence;
mod generate;
mod signature;

use crate::common::{resolve_root, strip_attrs};
use convert_case::{Case, Casing};
use proc_macro2::{Span, TokenStream};
use quote::quote;
use signature::Handler;
use syn::{
    Error, ImplItem, ImplItemFn, ItemImpl, Path, Result, Token, Type,
    parse::{Parse, ParseStream},
};

struct ObserveArgs {
    entries: Vec<Path>,
    composite_effect: Option<Type>,
}

impl Parse for ObserveArgs {
    /// Read observed effect types and an optional composite effect type.
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut entries = Vec::new();
        let mut composite_effect = None;

        while !input.is_empty() {
            if input.peek(syn::Ident) && input.peek2(Token![=]) {
                let ident: syn::Ident = input.parse()?;
                if ident == "snapshot" {
                    return Err(syn::Error::new_spanned(
                        ident,
                        "snapshot = ... is no longer supported in #[observe]",
                    ));
                }
                if ident != "effect" {
                    return Err(syn::Error::new_spanned(
                        ident,
                        "unsupported #[observe] metadata; expected `effect = ...`",
                    ));
                }
                if composite_effect.is_some() {
                    return Err(syn::Error::new_spanned(
                        ident,
                        "duplicate `effect = ...` in #[observe]",
                    ));
                }

                input.parse::<Token![=]>()?;
                composite_effect = Some(input.parse()?);
            } else {
                entries.push(input.parse()?);
            }

            if input.peek(Token![,]) {
                input.parse::<Token![,]>()?;
            }
        }

        if entries.is_empty() {
            return Err(syn::Error::new(
                Span::call_site(),
                "#[observe] requires at least one effect type",
            ));
        }

        Ok(Self {
            entries,
            composite_effect,
        })
    }
}

pub(crate) fn expand(attr: TokenStream, item: TokenStream) -> Result<TokenStream> {
    let args: ObserveArgs = syn::parse2(attr)?;
    let mut item: ItemImpl = syn::parse2(item)?;
    let root = resolve_root(&item.attrs)?;
    strip_attrs(&mut item.attrs, &["vihaco"]);
    let mut implementations = TokenStream::new();
    for event in &args.entries {
        implementations.extend(expand_event(&item, &root, event, &args)?);
    }
    Ok(quote!(#item #implementations))
}

fn matching_handlers<'a>(
    item: &'a ItemImpl,
    prefix: &'a str,
) -> impl Iterator<Item = &'a ImplItemFn> {
    item.items.iter().filter_map(move |item| {
        let ImplItem::Fn(method) = item else {
            return None;
        };
        let name = method.sig.ident.to_string();
        let suffix = name.strip_prefix(prefix)?;
        (suffix.is_empty() || suffix.starts_with('_')).then_some(method)
    })
}

fn expand_event(
    item: &ItemImpl,
    root: &Path,
    event: &Path,
    args: &ObserveArgs,
) -> Result<TokenStream> {
    let name = event
        .segments
        .last()
        .expect("nonempty event path")
        .ident
        .to_string();
    let prefix = format!("observe_{}", name.to_case(Case::Snake));
    let mut methods = matching_handlers(item, &prefix);
    let method = methods.next().ok_or_else(|| {
        Error::new_spanned(
            event,
            format!(
                "missing handler method `{prefix}` (or `{prefix}_*`) for observed effect `{name}`"
            ),
        )
    })?;
    let default_error = syn::parse_quote!(#root::eyre::Report);
    let mut handlers = vec![Handler::parse(method)?];
    for method in methods {
        let handler = Handler::parse(method)?;
        handler.check_error(&handlers[0], &default_error, &name)?;
        handlers.push(handler);
    }
    let composed =
        args.entries.len() > 1 || handlers.len() > 1 || handlers.iter().any(|h| !h.is_unit());
    if composed && args.composite_effect.is_none() {
        return Err(Error::new_spanned(
            event,
            "generated #[observe] impls that compose multiple observed events, multiple handlers, or typed follow-up effects must declare `effect = ...` in #[observe(...)]",
        ));
    }
    let unit = syn::parse_quote!(());
    let effect = args.composite_effect.as_ref().unwrap_or(&unit);
    Ok(generate::emit(
        root,
        item,
        event,
        &handlers,
        effect,
        handlers[0].error.unwrap_or(&default_error),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handler_names_require_a_boundary_and_preserve_authored_order() {
        let item: ItemImpl = syn::parse_quote! {
            impl Recorder {
                fn observe_tick_second() {}
                fn observe_ticker() {}
                fn observe_tick() {}
            }
        };
        let names: Vec<_> = matching_handlers(&item, "observe_tick")
            .map(|method| method.sig.ident.to_string())
            .collect();
        assert_eq!(names, ["observe_tick_second", "observe_tick"]);
    }

    #[test]
    fn accepts_explicit_and_default_eyre_errors() {
        for error in [quote!(eyre::Report), quote!(::rt::eyre::Report)] {
            expand(quote!(Tick, effect = ()), quote! {
                #[vihaco(crate = ::rt)]
                impl Recorder {
                    fn observe_tick(&mut self, _: &Tick) -> Result<Effects<()>> { todo!() }
                    fn observe_tick_last(&mut self, _: &Tick) -> Result<Effects<()>, #error> { todo!() }
                }
            }).unwrap();
        }
    }

    #[test]
    fn incompatible_error_types_are_reported_on_the_later_handler() {
        let err = expand(
            quote!(Tick, effect = ()),
            quote! {
                #[vihaco(crate = crate)]
                impl Recorder {
                    fn observe_tick(&mut self, _: &Tick) -> Result<Effects<()>, First> { todo!() }
                    fn observe_tick_last(&mut self, _: &Tick) -> Result<Effects<()>, Second> { todo!() }
                }
            },
        )
        .unwrap_err();
        assert!(
            err.to_string()
                .contains("must use the same error type; expected `First`")
        );
    }
}
