// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Validate fixed child types eagerly and retain authored generic bounds.

use super::Composite;
use crate::common::gates;
use proc_macro2::TokenStream;
use quote::quote;
use std::collections::HashSet;
use syn::{Path, Type, visit::Visit};

/// Determine whether validating a child type requires the declaration's generic scope.
// Only fixed child types can be validated outside the owning generic impl.
// Rust still checks all projected child obligations under the original bounds.
fn depends_on_generics(ty: &Type, generics: &syn::Generics) -> bool {
    struct Dependencies {
        names: HashSet<String>,
        found: bool,
    }

    impl<'ast> Visit<'ast> for Dependencies {
        fn visit_path(&mut self, path: &'ast Path) {
            // A qualified module's later segment may happen to share a generic
            // parameter's name without referring to that parameter.
            if path.leading_colon.is_none() {
                self.found |= path
                    .segments
                    .first()
                    .is_some_and(|s| self.names.contains(&s.ident.to_string()));
            }
            for segment in &path.segments {
                self.visit_path_arguments(&segment.arguments);
            }
        }

        fn visit_lifetime(&mut self, lifetime: &'ast syn::Lifetime) {
            self.found |= self.names.contains(&lifetime.ident.to_string());
        }

        fn visit_macro(&mut self, _: &'ast syn::Macro) {
            // Type/const macros may refer to parameters inside opaque tokens.
            self.found = true;
        }
    }
    let mut dependencies = Dependencies {
        names: generics
            .params
            .iter()
            .map(|p| match p {
                syn::GenericParam::Type(p) => p.ident.to_string(),
                syn::GenericParam::Const(p) => p.ident.to_string(),
                syn::GenericParam::Lifetime(p) => p.lifetime.ident.to_string(),
            })
            .chain(["Self".to_owned()])
            .collect(),
        found: false,
    };
    dependencies.visit_type(ty);
    dependencies.found
}

pub(super) fn emit(declaration: &Composite) -> TokenStream {
    let Composite { item, root, .. } = declaration;
    let name = &item.ident;
    let (impl_generics, type_generics, where_clause) = item.generics.split_for_impl();
    let gates = gates(&item.attrs);
    let marker_module = crate::field::module_ident(name);
    let capabilities = declaration.devices().map(|(field, _)| {
        let marker = &field.ident;
        let source = &field.source;
        quote! { #root::__private::Device {
            name: #source,
            child: <<Self as #root::Field<#marker_module::__markers::#marker>>::Child as #root::__private::Capabilities>::DESCRIPTION,
        } }
    });
    let metadata = declaration.devices().map(|(field, device)| {
        let source = &field.source;
        let aliases = &device.aliases;
        let code = &device.code;
        quote! { #root::__private::CompositeDevice {
            name: #source, code: #code, source: &[#source, #(#aliases),*]
        } }
    });
    let fixed_checks = fixed_checks(declaration);
    quote! {
        #(#[#gates])*
        const _: () = { #fixed_checks };
        #(#[#gates])*
        impl #impl_generics #root::Composite for #name #type_generics #where_clause {}
        #(#[#gates])*
        impl #impl_generics #root::__private::Capabilities for #name #type_generics #where_clause {
            const DESCRIPTION: &'static #root::__private::Description =
                &#root::__private::Description::Composite(&[#(#capabilities),*]);
        }
        #(#[#gates])*
        impl #impl_generics #root::__private::CompositeSpec for #name #type_generics #where_clause {
            const DEVICES: &'static [#root::__private::CompositeDevice] = &[#(#metadata),*];
        }
    }
}

fn fixed_checks(declaration: &Composite) -> TokenStream {
    let Composite { item, root, .. } = declaration;
    let name = &item.ident;
    if item.generics.params.is_empty() {
        quote!(#root::__private::validate(<#name as #root::__private::Capabilities>::DESCRIPTION);)
    } else {
        declaration.devices().filter(|(field,_)| !depends_on_generics(&field.ty,&item.generics)).map(|(field,_)|{
            let ty=&field.ty;
            quote!(#root::__private::validate(<#ty as #root::__private::Capabilities>::DESCRIPTION);)
        }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_distinguishes_fixed_and_generic_child_types() {
        let generics = syn::parse_quote!(<'a, T, const N: usize>);
        for source in [
            "T",
            "<T as Trait>::Child",
            "Cpu<'a, N>",
            "[Cpu; N]",
            "Cpu<{ N + 1 }>",
            "ty!(T)",
            "Self::Child",
        ] {
            assert!(
                depends_on_generics(&syn::parse_str(source).unwrap(), &generics),
                "{source}"
            );
        }
        for source in [
            "module::T",
            "::module::T",
            "[Cpu; 3]",
            "Cpu<'static, 2>",
            "std::marker::PhantomData<u8>",
        ] {
            assert!(
                !depends_on_generics(&syn::parse_str(source).unwrap(), &generics),
                "{source}"
            );
        }
    }
}
