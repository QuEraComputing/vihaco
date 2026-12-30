// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use proc_macro::TokenStream;
use quote::quote;
use syn::parse_macro_input;
use vihaco_inventory::Inventory;

// Compile the actual generator without the derive crate or its collector.
#[path = "../../../../../../vihaco-runtime-derive/src/inventory/inspection.rs"]
mod inspection;

#[proc_macro]
pub fn leaf_types(input: TokenStream) -> TokenStream {
    let inventory = parse_macro_input!(input as Inventory);
    let types = inventory.entries().map(|entry| entry.instruction_type());
    let target = inventory.target();
    quote! {
        type Target = #target;
        type Leaves = (#(#types,)*);
    }
    .into()
}

#[proc_macro]
pub fn describe(input: TokenStream) -> TokenStream {
    let inventory = parse_macro_input!(input as Inventory);
    if inventory.kind() == vihaco_inventory::Kind::Composite {
        // The declaration already emits this impl. Check the expansion without
        // installing a second implementation on the same instruction type.
        if let Err(err) = syn::parse2::<syn::ItemImpl>(inspection::emit(&inventory)) {
            return err.into_compile_error().into();
        }
    }
    let rows = inventory.entries().map(|entry| {
        let codes = entry.device_codes();
        let sources = entry.route().iter().flat_map(|segment| &segment.source);
        let mnemonic = entry.mnemonic();
        let slot = entry.slot();
        let child = entry.child_slot();
        quote!((#slot, #child, &[#(#sources),*], &[#(#codes),*], #mnemonic))
    });
    quote! {
        const ROWS: &[(usize, usize, &[&str], &[u8], &str)] = &[#(#rows),*];
    }
    .into()
}
