// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Route matching and conversion into the flat instruction enum.

use super::generate::ProjectedEntry;
use proc_macro2::TokenStream;
use quote::quote_spanned;
use syn::Ident;
use vihaco_inventory::{Composite, Inventory};

/// Generate the conversions that wrap a leaf in the runtime enum variant
/// for a chosen device.
///
/// Consider a composite `Rack` with one device, `channel`. Its instruction
/// inventory starts with `tone::Play` and `tone::Stop`. A caller can build a stop
/// instruction with `Rack::instruction_at::<field!(Rack::channel)>().build(tone::Stop)`.
/// The builder infers slot 1 because `Stop` is the second entry in the rack's
/// zero-based inventory. Here `Channel` names the field marker and
/// `RackInstruction` stands for the generated runtime enum.
///
/// ```text
/// impl IntoInstruction<RackInstruction, Channel, InstructionSlot<1>> for tone::Stop {
///     fn into_instruction(self) -> RackInstruction {
///         RackInstruction::V_channel__tone__Stop(self)
///     }
/// }
/// ```
///
/// The generator also implements `RouteMatches<1, Channel>` for the rack's
/// inventory provider. If a parent has two racks, each gets its own `Stop`
/// slot in the parent. For a nested `FieldPath<Head, Tail>`, the parent
/// checks `Tail` against slot 1 of the rack selected by `Head`. This lets
/// each rack define its own routes. An empty inventory emits neither impl.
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
