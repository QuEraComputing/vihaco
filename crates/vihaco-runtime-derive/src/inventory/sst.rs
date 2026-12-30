// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Source parsing, printing, lowering and raising for a composite.

use proc_macro2::TokenStream;
use quote::quote_spanned;

use syn::{Ident, LitStr, ext::IdentExt};
use vihaco_inventory::{Composite, Inventory};

use super::generate::ProjectedEntry;

/// Generate the parser and printer for routed SST instructions and the
/// conversions between their syntax and runtime forms.
///
/// In this example, a composite `Rack` contains a device of type `Port`.
/// The port supports the `tone` dialect, whose `Stop` instruction is spelled
/// `stop`. The field declaration gives the device a second name in SST.
///
/// ```text
/// #[device(8, alias = "rf")]
/// channel: Port,
/// ```
///
/// When the parser reads `rf::tone::stop`, it resolves `rf` to `channel`,
/// matches the dialect `tone` and delegates `stop` to the leaf parser.
/// The resulting variant is the same one that `channel::tone::stop` produces.
/// Its print arm always writes the canonical prefix `channel::tone::` and
/// lets the leaf print its mnemonic.
///
/// ```text
/// Self::V_channel__tone__Stop(instruction) => {
///     out.write_str("channel::tone::")?;
///     Print::print(instruction, out)
/// }
/// ```
///
/// The generated enum implements `Parse` and `Print` when every leaf in the
/// chosen phase implements the respective trait. `Lower<C>` converts syntax
/// to runtime and `Raise<C>` converts runtime to syntax. Each preserves the
/// route and forwards the context `C` to the leaf, whose output must match
/// the opposite phase's type.
/// For an [empty] inventory, parsing always fails and the other methods
/// match the uninhabited enum.
pub(super) fn emit(
    inventory: &Inventory<Composite>,
    rows: &[ProjectedEntry<'_>],
    phase_parameter: &Ident,
    context_parameter: &Ident,
) -> TokenStream {
    if rows.is_empty() {
        return empty(inventory, context_parameter);
    }
    let parser = parser(inventory, rows, phase_parameter);
    let print = print(inventory, rows, phase_parameter);
    let conversions = conversions(inventory, rows, context_parameter);
    quote::quote!(#parser #print #conversions)
}

/// The empty enum has no phase parameter. Parsing must always fail and
/// the remaining methods exhaustively match an uninhabited value.
fn empty(inventory: &Inventory<Composite>, context_parameter: &Ident) -> TokenStream {
    let span = inventory.span();
    let root = inventory.root();
    let runtime = inventory.runtime_ident();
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
        impl #root::Print for #runtime {
            fn print(&self, _: &mut dyn ::core::fmt::Write) -> ::core::fmt::Result {
                match *self {}
            }
        }
        impl<#context_parameter: ?Sized> #root::Lower<#context_parameter> for #runtime {
            type Runtime = Self;
            fn lower(self, _: &mut #context_parameter) -> #root::eyre::Result<Self> { match self {} }
        }
        impl<#context_parameter: ?Sized> #root::Raise<#context_parameter> for #runtime {
            type Syntax = Self;
            fn raise(&self, _: &#context_parameter) -> #root::eyre::Result<Self> { match *self {} }
        }
    }
}

fn print(
    inventory: &Inventory<Composite>,
    rows: &[ProjectedEntry<'_>],
    phase_parameter: &Ident,
) -> TokenStream {
    let span = inventory.span();
    let root = inventory.root();
    let runtime = inventory.runtime_ident();
    let phase = inventory.phase_ident();
    let members = rows.iter().map(|row| &row.member);
    let arms = rows.iter().map(|row| {
        let entry = row.entry;
        let variant = &row.variant;
        let mut route = String::new();
        for segment in entry.route() {
            // The transport validates that the first spelling is present.
            route.push_str(&segment.source[0].value());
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
}

fn parser(
    inventory: &Inventory<Composite>,
    rows: &[ProjectedEntry<'_>],
    phase_parameter: &Ident,
) -> TokenStream {
    let span = inventory.span();
    let root = inventory.root();
    let runtime = inventory.runtime_ident();
    let phase = inventory.phase_ident();
    let members = rows.iter().map(|row| &row.member);
    let parsers = rows.iter().map(|row| {
        let entry = row.entry;
        let variant = &row.variant;
        let member = &row.member;
        let mut prefix = quote_spanned!(span=>#root::chumsky::primitive::empty());
        for segment in entry.route() {
            let branches = segment.source.iter().map(|source| quote_spanned! {span=>
                #root::chumsky::primitive::just(#source)
                    .then_ignore(#root::chumsky::primitive::just("::"))
            });
            prefix = quote_spanned! {span=>
                #prefix.ignore_then(#root::chumsky::primitive::choice(vec![#(#branches),*]))
            };
        }
        let dialect = LitStr::new(&entry.dialect().unraw().to_string(), entry.dialect().span());
        quote_spanned!(span=>#prefix.ignore_then(#root::chumsky::primitive::just(#dialect))
            .then_ignore(#root::chumsky::primitive::just("::"))
            .ignore_then(<#phase_parameter::#member as #root::Parse<'src>>::parser()).map(Self::#variant).boxed())
    });
    quote_spanned! {span=>
        impl<'src, #phase_parameter: #phase + 'src> #root::Parse<'src> for #runtime<#phase_parameter>
        where #(#phase_parameter::#members: #root::Parse<'src> + 'src),* {
            fn parser() -> impl #root::chumsky::Parser<'src, &'src str, Self,
                #root::chumsky::extra::Err<#root::chumsky::error::Simple<'src, char>>> {
                use #root::chumsky::Parser as _;
                #root::chumsky::primitive::choice(vec![#(#parsers),*])
            }
        }
    }
}

fn conversions(
    inventory: &Inventory<Composite>,
    rows: &[ProjectedEntry<'_>],
    context_parameter: &Ident,
) -> TokenStream {
    let span = inventory.span();
    let root = inventory.root();
    let runtime = inventory.runtime_ident();
    let types: Vec<_> = rows.iter().map(|row| &row.runtime).collect();
    let syntax_types: Vec<_> = rows.iter().map(|row| &row.syntax).collect();
    let lower_arms = rows.iter().map(|row| {
        let variant = &row.variant;
        let ty = &row.syntax;
        quote_spanned! {span=>
            Self::#variant(instruction) => Ok(#runtime::#variant(<#ty as #root::Lower<#context_parameter>>::lower(instruction, context)?))
        }
    });
    let raise_arms = rows.iter().map(|row| {
        let variant = &row.variant;
        let ty = &row.runtime;
        quote_spanned! {span=>
            Self::#variant(instruction) => Ok(#runtime::#variant(<#ty as #root::Raise<#context_parameter>>::raise(instruction, context)?))
        }
    });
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
    }
}
