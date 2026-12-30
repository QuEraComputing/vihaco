// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Publish type associations and one export for local and downstream queries.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use std::sync::atomic::{AtomicUsize, Ordering};
use syn::{Ident, LitInt, Result, Type};
use vihaco_inventory::{
    __private::{self, module_ident},
    Inventory,
};

/// Generate a companion enumerator that returns records while forwarding opaque collector state.
pub(crate) fn producer(
    module: &Ident,
    records: TokenStream,
    export: Option<TokenStream>,
) -> TokenStream {
    static NEXT_EXPORT: AtomicUsize = AtomicUsize::new(0);
    let suffix = NEXT_EXPORT.fetch_add(1, Ordering::Relaxed);
    let exported = format_ident!("__vihaco_inventory_export_{suffix}");
    let declaration = export.map(|export| {
        quote!(
            #[doc(hidden)]
            pub struct Provider;
            #export
        )
    });
    quote! {
        #[doc(hidden)]
        #[macro_export]
        #[allow(non_local_definitions)]
        macro_rules! #exported {
            // The producer only forwards continuation state; the collector owns
            // its grammar and resolves the returned slots against the provider.
            ($callback:path, {$($context:tt)*}) => {
                $callback! { resume {$($context)*} [#records] }
            };
        }

        #[doc(hidden)]
        #[allow(non_snake_case)]
        pub mod #module {
            #declaration
            #[doc(hidden)]
            pub use #exported as __enumerate;
        }
    }
}

struct Export {
    definition: TokenStream,
    local: Ident,
    alias: TokenStream,
}

/// macro_magic 0.6 emits a macro and its re-export. Keep the only
/// dependency on that expansion shape here. On upgrades run the dialect
/// fixtures and generated instruction trybuild cases to check absolute
/// callback paths, local declarations, shadowing and diagnostic spans.
fn export(inventory: &Inventory) -> Result<Export> {
    let name = &inventory.signature().ident;
    let export = macro_magic::mm_core::export_tokens_internal(
        quote!(Rows),
        __private::export_item(inventory),
        false,
        true,
    )?;
    // Bind the export lexically for this declaration. A module-qualified
    // invocation can conflict with a parent glob import, while self:: is
    // unavailable for function-local declarations.
    let file = syn::parse2::<syn::File>(export)?;
    let [syn::Item::Macro(definition), syn::Item::Use(alias)] = &file.items[..] else {
        return Err(syn::Error::new(
            name.span(),
            "unexpected macro_magic export",
        ));
    };
    let local = definition
        .ident
        .as_ref()
        .ok_or_else(|| syn::Error::new(name.span(), "missing inventory macro name"))?;
    Ok(Export {
        definition: quote!(#definition),
        local: local.clone(),
        alias: quote!(#alias),
    })
}

pub(super) fn emit(inventory: &Inventory, sources: &[Type]) -> Result<TokenStream> {
    let root = inventory.root();
    let item = inventory.signature();
    let name = &item.ident;
    let module = module_ident(name);
    let provider = inventory.provider();
    let records = __private::child_records(inventory);
    let Export {
        definition,
        local,
        alias,
    } = export(inventory)?;
    let producer = producer(&module, records, Some(alias));
    let associations = inventory.entries().zip(sources).map(|(entry, source)| {
        let child_slot = LitInt::new(&entry.child_slot().to_string(), entry.leaf().span());
        let codes = entry.device_codes();
        let slot = LitInt::new(&entry.slot().to_string(), entry.leaf().span());
        quote! {
            impl #root::__private::LeafAt<#slot> for #provider {
                type Instruction = <#source as #root::__private::LeafAt<#child_slot>>::Instruction;
                type Source = #source;
                const DEVICE_CODES: &'static [u8] = &[#(#codes),*];
            }
        }
    });
    let (impl_generics, type_generics, where_clause) = item.generics.split_for_impl();
    Ok(quote! {
        #[allow(non_local_definitions)]
        #definition
        #producer
        impl #impl_generics #root::__private::HasInventory for #name #type_generics #where_clause {
            type Provider = #provider;
        }
        #(#associations)*
        #root::with_inventory! {
            #[vihaco(crate = #root)]
            #name #type_generics @ #local => #root::__private::__generate_inventory
        }
    })
}
