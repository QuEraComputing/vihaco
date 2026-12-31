// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Decorate validated leaves in place and append their generated implementations.

use super::Dialect;
use proc_macro2::TokenStream;
use quote::{ToTokens, format_ident, quote};
use syn::{
    Fields, Ident, Item, ItemStruct, Meta, Path, Result, Token, ext::IdentExt, parse_quote,
    punctuated::Punctuated,
};
use vihaco_inventory::__private::Record;

pub(super) fn emit(dialect: Dialect) -> Result<TokenStream> {
    let Dialect {
        mut module,
        parent_root,
        root,
        leaves,
    } = dialect;
    // Keep ordinary declarations visible to expansion formatters. The
    // parser attribute consumes the helper attributes in the dialect scope.
    module
        .attrs
        .push(parse_quote!(#[#parent_root::__private::__dialect_parsers(#root)]));
    let items = &mut module.content.as_mut().expect("validated inline module").1;
    let mut instructions = Vec::with_capacity(leaves.len());
    let mut leaves = leaves.into_iter().peekable();
    for (index, item) in items.iter_mut().enumerate() {
        if leaves.next_if_eq(&index).is_some() {
            let Item::Struct(leaf) = item else {
                unreachable!("validated instruction struct")
            };
            annotate(leaf);
            instructions.push(&*leaf);
        }
    }
    let generated: syn::File = syn::parse2(declarations(&root, &module.ident, &instructions))?;
    items.extend(generated.items);
    Ok(quote!(#module))
}

/// Preserve an explicit pattern and synthesize a positional pattern otherwise.
fn annotate(leaf: &mut ItemStruct) {
    let runtime = &leaf.ident;
    leaf.attrs.push(parse_quote!(#[syntax_class(instruction)]));
    if !leaf
        .attrs
        .iter()
        .any(|attr| attr.path().is_ident("pattern"))
    {
        let mut pattern = format!("'{}", runtime.to_string().to_lowercase());
        if !leaf.fields.is_empty() {
            pattern.push(' ');
            pattern.push_str(
                &(0..leaf.fields.len())
                    .map(|i| format!("${i}"))
                    .collect::<Vec<_>>()
                    .join(" `,` "),
            );
        }
        let pattern = syn::LitStr::new(&pattern, runtime.span());
        leaf.attrs.push(parse_quote!(#[pattern = #pattern]));
    }
    leaf.attrs.push(parse_quote!(#[__vihaco_runtime(#runtime)]));
}

fn declarations(root: &Path, dialect_name: &Ident, leaves: &[&ItemStruct]) -> TokenStream {
    let head = dialect_name.unraw().to_string();
    let runtime_names: Vec<_> = leaves.iter().map(|leaf| &leaf.ident).collect();
    let operand_inspectors = leaves.iter().map(|leaf| inspection_impl(root, leaf));
    // A coverage parameter must not shadow an authored instruction type.
    let component = crate::names::FreshNames::from_tokens(quote!(#(#runtime_names)*))
        .fresh("__VihacoComponent");
    let slots = runtime_names.iter().enumerate().map(|(slot, runtime)| quote! {
        impl #root::__private::LeafAt<#slot> for __VihacoDialect { type Instruction = #runtime; type Source = Self; }
    });
    let records = leaves
        .iter()
        .enumerate()
        .map(|(slot, leaf)| {
            Record::dialect_leaf(dialect_name, &leaf.ident, slot, leaf.fields.is_empty())
                .into_token_stream()
        })
        .collect();
    let producer = crate::inventory::producer(&format_ident!("__vihaco_inventory"), records, None);
    let units = leaves.iter().filter(|leaf| leaf.fields.is_empty()).map(|leaf| {
        let name = &leaf.ident;
        let constructor = if matches!(leaf.fields, Fields::Unit) { quote!(Self) } else { quote!(Self()) };
        quote! { impl #root::__private::UnitInstruction for #name { const UNIT: Self = #constructor; } }
    });
    quote! {
        #(#units)*
        #producer
        #(#slots)*
        #(#operand_inspectors)*
        #[doc(hidden)]
        pub struct __VihacoDialect;

        impl #root::__private::DialectSpec for __VihacoDialect {
            const LEAVES: &'static [#root::__private::Leaf] = &[
                #(#root::__private::Leaf {
                    dialect: #head,
                    mnemonic: <#runtime_names as #root::__private::InstructionSpec>::MNEMONIC,
                }),*
            ];
        }

        impl<#component: #root::Component> #root::__private::Coverage<#component> for __VihacoDialect
        where #component: #root::__private::Supports<__VihacoDialect> {}
    }
}

/// Emit operand inspection for one runtime leaf.
fn inspection_impl(root: &Path, leaf: &ItemStruct) -> TokenStream {
    let runtime = &leaf.ident;
    let packed = leaf
        .attrs
        .iter()
        .filter(|attr| attr.path().is_ident("repr"))
        .any(|attr| {
            attr.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
                .is_ok_and(|args| args.iter().any(|meta| meta.path().is_ident("packed")))
        });
    let fields = (0..leaf.fields.len()).map(syn::Index::from);
    let operands = if packed {
        quote!(::core::option::Option::None)
    } else {
        quote!(::core::option::Option::Some(&[#(#root::__private::InstructionOperand {
            debug: &self.#fields,
            value: &self.#fields,
        }),*]))
    };
    quote! {
        impl #root::__private::InspectOperands for #runtime {
            fn inspect_operands<__VihacoResult>(
                &self,
                inspect: impl FnOnce(::core::option::Option<&[#root::__private::InstructionOperand<'_>]>) -> __VihacoResult,
            ) -> __VihacoResult {
                inspect(#operands)
            }
        }
    }
}
