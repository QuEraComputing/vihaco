// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Route matching and conversion into the flat instruction enum.

use super::generate::ProjectedEntry;
use proc_macro2::TokenStream;
use quote::quote_spanned;
use syn::Ident;
use vihaco_inventory::{Composite, Inventory};

/// Generate the conversions used by `instruction_at::<Route>().build(leaf)`.
///
/// Selecting `field!(Bench::rx::channel)` and building `tone::Stop` picks
/// slot 4. With the provider and marker names shortened, the conversion is
///
/// ```text
/// impl<Tail> IntoInstruction<BenchInstruction, FieldPath<Rx, Tail>, InstructionSlot<4>>
///     for tone::Stop
/// where RackProvider: RouteMatches<1, Tail> {
///     fn into_instruction(self) -> BenchInstruction {
///         BenchInstruction::V_rx__channel__tone__Stop(self)
///     }
/// }
/// ```
///
/// Each row also implements `RouteMatches<slot, Route>` for the composite's
/// provider. A direct route uses its field marker. A nested route checks the
/// tail against the child provider's own slot, here 1 in `Rack`. The parent
/// slot keeps conversions for repeated leaves distinct. An empty inventory
/// emits neither impl.
pub(super) fn emit(
    inventory: &Inventory<Composite>,
    rows: &[ProjectedEntry<'_>],
    tail: &Ident,
) -> TokenStream {
    let span = inventory.span();
    let root = inventory.root();
    let provider = inventory.provider();
    let runtime = inventory.runtime_ident();
    // A distinct inventory slot keeps constructor impls disjoint during
    // coherence checking, including when leaf types resolve in another crate.
    rows.iter().map(|row| {
        let entry = row.entry;
        let slot = entry.slot();
        let ty = &row.runtime;
        let variant = &row.variant;
        let head = entry.field_marker();
        let (generics, route, bounds) = if entry.route().len() > 1 {
            let child_provider = entry.child_provider();
            let child_slot = entry.child_slot();
            (
                quote_spanned!(span=><#tail>),
                quote_spanned!(span=>#root::__private::FieldPath<#head, #tail>),
                quote_spanned!(span=>where #child_provider: #root::__private::RouteMatches<#child_slot, #tail>),
            )
        } else {
            (TokenStream::new(), quote_spanned!(span=>#head), TokenStream::new())
        };
        quote_spanned! {span=>
            impl #generics #root::__private::RouteMatches<#slot, #route> for #provider #bounds {}

            impl #generics #root::IntoInstruction<#runtime, #route, #root::__private::InstructionSlot<#slot>> for #ty #bounds {
                fn into_instruction(self) -> #runtime {
                    #runtime::#variant(self)
                }
            }
        }
    }).collect()
}
