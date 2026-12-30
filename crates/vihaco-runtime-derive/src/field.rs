// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Shared marker naming and declaration-path lookup.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Path, Result};

pub(crate) use vihaco_inventory::__private::field_module_ident as module_ident;

/// Components publish an empty namespace so nested field paths always use
/// the same lookup rules, regardless of which kind of child they reach.
pub(crate) fn namespace(
    item: &syn::ItemStruct,
    root: &Path,
    markers: TokenStream,
    children: TokenStream,
) -> TokenStream {
    let marker_module = module_ident(&item.ident);
    let namespace_root = crate::paths::Scope::Fields.rebase(root.clone());
    let gates = crate::common::gates(&item.attrs);
    quote! {
        #(#[#gates])*
        #[doc(hidden)]
        #[allow(non_snake_case)]
        pub mod #marker_module {
            #[allow(unused_imports)]
            use super::*;

            #[doc(hidden)]
            #[allow(unused_imports)]
            pub use #namespace_root::__private::FieldPath as __FieldPath;

            #[doc(hidden)]
            pub mod __markers { #markers }

            #[doc(hidden)]
            pub mod __children {
                #[allow(unused_imports)]
                use super::super::*;
                #children
            }
        }
    }
}

/// Resolve a field declaration or nested route to its nominal marker type.
pub(crate) fn expand(input: TokenStream) -> Result<TokenStream> {
    let path: Path = syn::parse2(input)?;
    if path.leading_colon.is_some() || path.segments.len() < 2 {
        return Err(syn::Error::new_spanned(
            path,
            "expected Root::field followed by optional nested fields",
        ));
    }
    let mut segments = path.segments.iter();
    let parent = segments.next().expect("root segment");
    if parent.ident == "crate"
        || parent.ident == "self"
        || parent.ident == "super"
        || parent.ident == "Self"
    {
        return Err(syn::Error::new_spanned(
            parent,
            "the first identifier must name the composite declaration",
        ));
    }
    if !parent.arguments.is_none() {
        return Err(syn::Error::new_spanned(
            &parent.arguments,
            "remove the generic arguments from the composite declaration name",
        ));
    }
    let module = module_ident(&parent.ident);
    let mut namespace = quote!(#module);
    let mut markers = Vec::new();
    for segment in segments {
        if !segment.arguments.is_none() {
            return Err(syn::Error::new_spanned(
                &segment.arguments,
                "field names cannot have generic arguments",
            ));
        }
        let field = &segment.ident;
        markers.push(quote!(#namespace::__markers::#field));
        namespace = quote!(#namespace::__children::#field);
    }
    let mut route = markers.pop().expect("at least one field");
    while let Some(head) = markers.pop() {
        route = quote!(#module::__FieldPath<#head, #route>);
    }
    Ok(route)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn emits_marker_paths_without_name_encoding() {
        let marker = quote!(__vihaco_fields_Machine::__markers::r#type);
        assert_eq!(
            expand(quote!(Machine::r#type)).unwrap().to_string(),
            marker.to_string()
        );
        let nested = expand(quote!(Machine::controller::cpu::a::b::c)).unwrap();
        let text = nested.to_string();
        assert_eq!(text.matches("FieldPath").count(), 4);
        assert!(text.contains("__children :: controller :: __children :: cpu"));
        syn::parse2::<syn::Type>(nested).unwrap();
        assert!(
            expand(quote!(r#type::Δ))
                .unwrap()
                .to_string()
                .contains("__vihaco_fields_type :: __markers :: Δ")
        );
    }
    #[test]
    fn rejects_invalid_roots_and_field_segments() {
        for input in [
            quote!(cpu),
            quote!(::Machine::cpu),
            quote!(self::cpu),
            quote!(Self::cpu),
            quote!(Machine<T>::cpu),
            quote!(Machine::<T>::cpu),
            quote!(Machine::cpu<u8>),
            quote!(<T as Trait>::Child::cpu),
            quote!(Machine::cpu, other),
        ] {
            assert!(expand(input).is_err());
        }
    }
}
