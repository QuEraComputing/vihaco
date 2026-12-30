// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Inspection depends only on the published model. This module is also
//! compiled by the independent procedural macro in the dialect fixtures.

use proc_macro2::TokenStream;
use quote::quote;
use syn::ext::IdentExt;
use vihaco_inventory::{Composite, Inventory};

/// Implement `InspectInstruction` on the generated runtime enum.
///
/// For `rx::rf::tone::stop`, `rf` aliases the field `channel`. The match arm
/// for `V_rx__channel__tone__Stop(leaf)` passes this view to the callback
/// after resolving the mnemonic and borrowing the operands.
///
/// ```text
/// InstructionView {
///     device_path: &["rx", "channel"],
///     dialect: "tone",
///     mnemonic: "stop",
///     operands: Some(&[]),
///     leaf,
/// }
/// ```
///
/// The generator reads the public inventory directly. The emitted arms use
/// the dialect's `InstructionSpec::MNEMONIC` and `InspectOperands` impl.
/// A packed leaf reports `None` because its operands cannot be borrowed.
/// The empty enum uses an exhaustive match with no arms.
pub(super) fn emit(inventory: &Inventory<Composite>) -> TokenStream {
    let root = inventory.root();
    let runtime = inventory.runtime_ident();
    let inspect_arms = inventory.entries().map(|entry| {
        let variant = entry.variant_ident();
        let mnemonic = entry.mnemonic();
        let path = entry.route().iter().map(|segment| segment.name.unraw().to_string());
        let dialect = entry.dialect().unraw().to_string();
        quote! {
            Self::#variant(leaf) => #root::__private::InspectOperands::inspect_operands(leaf, |operands| {
                inspect(#root::__private::InstructionView {
                    device_path: &[#(#path),*],
                    dialect: #dialect,
                    mnemonic: #mnemonic,
                    operands,
                    leaf,
                })
            })
        }
    });
    let inspect_body = if inventory.entries().len() == 0 {
        quote!(match *self {})
    } else {
        quote!(match self { #(#inspect_arms),* })
    };
    quote! {
        impl #root::__private::InspectInstruction for #runtime {
            fn inspect<__VihacoResult>(
                &self,
                inspect: impl FnOnce(#root::__private::InstructionView<'_>) -> __VihacoResult,
            ) -> __VihacoResult {
                #inspect_body
            }
        }
    }
}
