// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Typed field access and nested marker visibility.
use super::Composite;
use crate::{
    common::gates,
    paths::{Scope, marker_visibility},
};
use proc_macro2::TokenStream;
use quote::quote;

pub(super) fn emit(declaration: &Composite) -> TokenStream {
    let relations = relations(declaration);
    let namespace = namespace(declaration);
    quote!(#relations #namespace)
}

fn relations(declaration: &Composite) -> TokenStream {
    let Composite { item, root, fields } = declaration;
    let name = &item.ident;
    let (impl_generics, type_generics, where_clause) = item.generics.split_for_impl();
    let gates = gates(&item.attrs);
    let marker_module = crate::field::module_ident(name);
    let tail = crate::names::FreshNames::from_tokens(quote!(#item #root)).fresh("__VihacoTail");
    let relations = fields.iter().map(|field| {
        let marker = &field.ident;
        let ty = &field.ty;
        let source = &field.source;
        let aliases = field.device.iter().flat_map(|args| &args.aliases);
        let field_gates = &field.gates;
        let mut nested_generics = item.generics.clone();
        nested_generics.params.push(syn::parse_quote!(#tail));
        nested_generics.make_where_clause().predicates.push(syn::parse_quote!(#ty: #root::Field<#tail>));
        let (nested_impl, _, nested_where) = nested_generics.split_for_impl();
        quote! {
            #(#[#gates])*
            #(#[#field_gates])*
            impl #impl_generics #root::Field<#marker_module::__markers::#marker> for #name #type_generics #where_clause {
                type Child = #ty;
                const SOURCE: &'static [&'static str] = &[#source, #(#aliases),*];
                #[inline(always)]
                fn get(&self) -> &Self::Child { &self.#marker }
                #[inline(always)]
                fn get_mut(&mut self) -> &mut Self::Child { &mut self.#marker }
            }
            // Use the actual child field rather than an unconstrained associated
            // type, so intermediate borrows need no additional lifetime bounds.
            #(#[#gates])*
            #(#[#field_gates])*
            impl #nested_impl #root::Field<#root::__private::FieldPath<#marker_module::__markers::#marker, #tail>> for #name #type_generics #nested_where {
                type Child = <#ty as #root::Field<#tail>>::Child;
                const SOURCE: &'static [&'static str] = <#ty as #root::Field<#tail>>::SOURCE;
                #[inline(always)]
                fn get(&self) -> &Self::Child { <#ty as #root::Field<#tail>>::get(&self.#marker) }
                #[inline(always)]
                fn get_mut(&mut self) -> &mut Self::Child { <#ty as #root::Field<#tail>>::get_mut(&mut self.#marker) }
            }
        }
    });
    quote!(#(#relations)*)
}

fn namespace(declaration: &Composite) -> TokenStream {
    let Composite { item, root, fields } = declaration;
    let markers = fields.iter().map(|field| {
        let marker = &field.ident;
        let visibility = marker_visibility(&field.visibility);
        let field_gates = &field.gates;
        quote! {
            #[doc(hidden)]
            #[allow(non_camel_case_types)]
            #(#[#field_gates])*
            #visibility struct #marker;
        }
    });
    let children = declaration.devices().map(|(field, device)| {
        let mut path = device.path.clone();
        let last = path.segments.last_mut().expect("named device");
        last.ident = crate::field::module_ident(&last.ident);
        last.arguments = syn::PathArguments::None;
        let namespace = Scope::Children.rebase(path);
        let visibility = marker_visibility(&field.visibility);
        let name = &field.ident;
        quote!(#[allow(unused_imports)] #visibility use #namespace as #name;)
    });
    crate::field::namespace(item, root, markers.collect(), children.collect())
}
