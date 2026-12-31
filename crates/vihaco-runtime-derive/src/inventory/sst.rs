// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Source parsing, printing, lowering and raising for a composite.

use proc_macro2::TokenStream;
use quote::quote_spanned;

use syn::{Ident, LitStr, ext::IdentExt};
use vihaco_inventory::{Composite, Inventory};

pub(super) fn emit(
    inventory: &Inventory<Composite>,
    phase_parameter: &Ident,
    context_parameter: &Ident,
) -> TokenStream {
    let span = inventory.span();
    let root = inventory.root();
    let runtime = inventory.runtime_ident();
    let phase = inventory.phase_ident();
    let variants: Vec<_> = inventory
        .entries()
        .map(|entry| entry.variant_ident())
        .collect();
    let members: Vec<_> = inventory
        .entries()
        .map(|entry| entry.phase_member())
        .collect();
    let syntax_types: Vec<_> = inventory
        .entries()
        .map(|entry| entry.syntax_type())
        .collect();
    let types: Vec<_> = inventory
        .entries()
        .map(|entry| entry.instruction_type())
        .collect();
    // Print the canonical route: each segment's field name (never an alias),
    // then the dialect, then the leaf's own spelling.
    let print_impl = if variants.is_empty() {
        quote_spanned! {span=>
            impl #root::Print for #runtime {
                fn print(&self, _: &mut dyn ::core::fmt::Write) -> ::core::fmt::Result {
                    match *self {}
                }
            }
        }
    } else {
        let arms = inventory.entries().zip(&variants).map(|(entry, variant)| {
            let mut route = String::new();
            for segment in entry.route() {
                match segment.source.first() {
                    Some(source) => route.push_str(&source.value()),
                    None => route.push_str(&segment.name.unraw().to_string()),
                }
                route.push_str("::");
            }
            route.push_str(&entry.dialect().unraw().to_string());
            route.push_str("::");
            quote_spanned! {span=>
                Self::#variant(instruction) => {
                    out.write_str(#route)?;
                    #root::Print::print(instruction, out)
                }
            }
        });
        quote_spanned! {span=>
            impl<#phase_parameter: #phase> #root::Print for #runtime<#phase_parameter>
            where #(#phase_parameter::#members: #root::Print),* {
                fn print(&self, out: &mut dyn ::core::fmt::Write) -> ::core::fmt::Result {
                    match self { #(#arms),* }
                }
            }
        }
    };
    let (parser_impl, lowering) = if variants.is_empty() {
        (
            quote_spanned! {span=>
                impl<'src> #root::Parse<'src> for #runtime {
                    fn parser() -> impl #root::chumsky::Parser<'src, &'src str, Self,
                        #root::chumsky::extra::Err<#root::chumsky::error::Simple<'src, char>>> {
                        use #root::chumsky::Parser as _;
                        #root::chumsky::primitive::empty().try_map(|_, span| -> ::core::result::Result<Self, #root::chumsky::error::Simple<'src, char>> {
                            Err(#root::chumsky::error::Simple::new(None, span))
                        })
                    }
                }
            },
            quote_spanned! {span=>
                impl<#context_parameter: ?Sized> #root::Lower<#context_parameter> for #runtime {
                    type Runtime = Self;
                    fn lower(self, _: &mut #context_parameter) -> #root::eyre::Result<Self> { match self {} }
                }
                impl<#context_parameter: ?Sized> #root::Raise<#context_parameter> for #runtime {
                    type Syntax = Self;
                    fn raise(&self, _: &#context_parameter) -> #root::eyre::Result<Self> { match *self {} }
                }
            },
        )
    } else {
        let parsers = inventory.entries().zip(&variants).zip(&members).map(|((entry, variant), member)| {
            let mut prefix = quote_spanned!(span=>#root::chumsky::primitive::empty());
            for segment in entry.route() {
                let source = &segment.source;
                let branches = source.iter().map(|source| quote_spanned!(span=>#root::chumsky::primitive::just(#source).then_ignore(#root::chumsky::primitive::just("::"))));
                prefix = quote_spanned!(span=>#prefix.ignore_then(#root::chumsky::primitive::choice(vec![#(#branches),*])));
            }
            let dialect = LitStr::new(&entry.dialect().unraw().to_string(), entry.dialect().span());
            quote_spanned!(span=>#prefix.ignore_then(#root::chumsky::primitive::just(#dialect))
                .then_ignore(#root::chumsky::primitive::just("::"))
                .ignore_then(<#phase_parameter::#member as #root::Parse<'src>>::parser()).map(Self::#variant).boxed())
        }).collect::<Vec<_>>();
        let lower_arms = variants.iter().zip(&syntax_types).map(|(variant, ty)| quote_spanned! {span=>
            Self::#variant(instruction) => Ok(#runtime::#variant(<#ty as #root::Lower<#context_parameter>>::lower(instruction, context)?))
        });
        let raise_arms = variants.iter().zip(&types).map(|(variant, ty)| quote_spanned! {span=>
            Self::#variant(instruction) => Ok(#runtime::#variant(<#ty as #root::Raise<#context_parameter>>::raise(instruction, context)?))
        });
        (
            quote_spanned! {span=>
                impl<'src, #phase_parameter: #phase + 'src> #root::Parse<'src> for #runtime<#phase_parameter>
                where #(#phase_parameter::#members: #root::Parse<'src> + 'src),* {
                    fn parser() -> impl #root::chumsky::Parser<'src, &'src str, Self,
                        #root::chumsky::extra::Err<#root::chumsky::error::Simple<'src, char>>> {
                        use #root::chumsky::Parser as _;
                        #root::chumsky::primitive::choice(vec![#(#parsers),*])
                    }
                }
            },
            quote_spanned! {span=>
                impl<#context_parameter: ?Sized> #root::Lower<#context_parameter> for #runtime<#root::Syntax>
                where #(#syntax_types: #root::Lower<#context_parameter, Runtime = #types>),* {
                    type Runtime = #runtime;
                    fn lower(self, context: &mut #context_parameter) -> #root::eyre::Result<Self::Runtime> {
                        match self { #(#lower_arms),* }
                    }
                }
                impl<#context_parameter: ?Sized> #root::Raise<#context_parameter> for #runtime
                where #(#types: #root::Raise<#context_parameter, Syntax = #syntax_types>),* {
                    type Syntax = #runtime<#root::Syntax>;
                    fn raise(&self, context: &#context_parameter) -> #root::eyre::Result<Self::Syntax> {
                        match self { #(#raise_arms),* }
                    }
                }
            },
        )
    };

    quote_spanned! {span=> #parser_impl #print_impl #lowering }
}
