// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Match authored bindings to the composite's inventory during expansion.
//! Each record names the full field path, so two instances of the same
//! component can bind the same dialect leaf to different machine routes.

use crate::inventory::{Record, module_ident, runtime_ident, variant};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{
    Ident, Path, Result, Token, Type, TypeTuple, braced, bracketed,
    ext::IdentExt,
    parse::{Parse, ParseStream, Parser},
};

mod kw {
    syn::custom_keyword!(context);
    syn::custom_keyword!(module);
    syn::custom_keyword!(control);
    syn::custom_keyword!(start);
    syn::custom_keyword!(resume);
}

struct Binding {
    path: Vec<Ident>,
    control: bool,
    function: Path,
}

impl Parse for Binding {
    fn parse(input: ParseStream) -> Result<Self> {
        let control = input.parse::<Option<kw::control>>()?.is_some();
        let mut path = vec![input.parse::<Ident>()?.unraw()];
        while input.peek(Token![::]) && !input.peek3(Token![*]) {
            input.parse::<Token![::]>()?;
            path.push(input.parse::<Ident>()?.unraw());
        }
        if control {
            input.parse::<Token![::]>()?;
            input.parse::<Token![*]>()?;
        }
        input.parse::<Token![=>]>()?;
        Ok(Self {
            path,
            control,
            function: input.parse()?,
        })
    }
}

struct Mapping {
    stdlib: Path,
    machine: Path,
    context: Type,
    module: Option<TypeTuple>,
    bindings: Vec<Binding>,
}

impl Parse for Mapping {
    fn parse(input: ParseStream) -> Result<Self> {
        let root;
        bracketed!(root in input);
        let stdlib = root.parse()?;
        input.parse::<Token![for]>()?;
        let machine = input.call(Path::parse_mod_style)?;
        let body;
        braced!(body in input);
        body.parse::<kw::context>()?;
        body.parse::<Token![=]>()?;
        let context = body.parse()?;
        body.parse::<Token![;]>()?;
        let module = if body.peek(kw::module) {
            body.parse::<kw::module>()?;
            body.parse::<Token![=]>()?;
            let tuple: TypeTuple = body.parse()?;
            if tuple.elems.len() != 3 {
                return Err(syn::Error::new_spanned(
                    tuple,
                    "expected (Value, Type, Info)",
                ));
            }
            body.parse::<Token![;]>()?;
            Some(tuple)
        } else {
            None
        };
        let bindings = body
            .parse_terminated(Binding::parse, Token![,])?
            .into_iter()
            .collect();
        Ok(Self {
            stdlib,
            machine,
            context,
            module,
            bindings,
        })
    }
}

pub(crate) fn expand(tokens: TokenStream) -> Result<TokenStream> {
    (|input: ParseStream| {
        let start = input.parse::<Option<kw::start>>()?.is_some();
        if !start {
            input.parse::<kw::resume>()?;
        }
        let state;
        braced!(state in input);
        let state: TokenStream = state.parse()?;
        let mapping: Mapping = syn::parse2(state.clone())?;
        if start {
            let mut inventory = mapping.machine;
            let name = &mut inventory.segments.last_mut().unwrap().ident;
            *name = module_ident(name);
            let stdlib = mapping.stdlib;
            return Ok(
                quote!(#inventory::__enumerate! { #stdlib::__instruction_routes, {#state} }),
            );
        }
        let records;
        bracketed!(records in input);
        let mut leaves = Vec::new();
        while !records.is_empty() {
            leaves.push(records.parse()?);
        }
        emit(mapping, leaves)
    })
    .parse2(tokens)
}

fn emit(mapping: Mapping, leaves: Vec<Record>) -> Result<TokenStream> {
    let Mapping {
        stdlib,
        machine,
        context,
        module,
        bindings,
    } = mapping;
    let mut runtime = machine.clone();
    let name = &mut runtime.segments.last_mut().unwrap().ident;
    *name = runtime_ident(name);
    let mut used = vec![false; bindings.len()];
    let mut arms = Vec::new();
    for leaf in leaves {
        let names: Vec<_> = leaf.names().map(Ident::unraw).collect();
        let mut selected = None;
        for (index, binding) in bindings.iter().enumerate() {
            let matches = if binding.control {
                names.len() > binding.path.len() && names.starts_with(&binding.path)
            } else {
                names == binding.path
            };
            if matches {
                if selected.is_some() {
                    return Err(syn::Error::new_spanned(
                        &binding.function,
                        "overlapping instruction route bindings",
                    ));
                }
                used[index] = true;
                selected = Some(binding);
            }
        }
        let path = names
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("::");
        let binding = selected.ok_or_else(|| {
            syn::Error::new_spanned(&machine, format!("missing route binding for {path}"))
        })?;
        let function = &binding.function;
        let variant = variant(&leaf);
        // A control callback receives the checked module after run_control
        // installs the sequential PC. Ordinary routes own their suspension
        // points; pass the bound callable straight into sequential retirement.
        let invoke = if binding.control {
            quote!(fetched.run_control(machine, |machine, module| #function(machine, leaf, module)))
        } else {
            quote!(fetched.run_route(machine, #function().bind_async(leaf, context, &())).await)
        };
        arms.push(quote!(#runtime::#variant(leaf) => #invoke));
    }
    if let Some(index) = used.iter().position(|&used| !used) {
        return Err(syn::Error::new_spanned(
            &bindings[index].function,
            "binding matches no inventory leaf",
        ));
    }
    let types = module
        .iter()
        .flat_map(|tuple| &tuple.elems)
        .collect::<Vec<_>>();
    Ok(quote! {
        impl #stdlib::GetRouteFor<#context #(, #types)*> for #machine {
            fn get_route_for<'a>(fetched: #stdlib::FetchedInstruction<'a, Self::Runtime #(, #types)*>)
                -> impl ::core::ops::AsyncFnOnce(&mut Self, &#context) -> #stdlib::__runtime::eyre::Result<()> + 'a
            {
                #[allow(unused_imports)]
                use #stdlib::__runtime::route::CompiledRouteDeclaration as _;
                async move |machine: &mut Self, context: &#context| {
                    match fetched.instruction() { #(#arms,)* }
                }
            }
        }
    })
}
