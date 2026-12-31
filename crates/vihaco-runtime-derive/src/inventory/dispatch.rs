// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! A direct leaf calls Step. Nested routes delegate to the child's local slot.
//! Use the query span throughout so generated bindings share a hygiene context.

use super::generate::ProjectedEntry;
use proc_macro2::TokenStream;
use quote::quote_spanned;
use syn::{Ident, LitInt, WherePredicate};
use vihaco_inventory::{Composite, Inventory};

fn step(
    inventory: &Inventory<Composite>,
    row: &ProjectedEntry<'_>,
    execution_context: &Ident,
) -> (WherePredicate, TokenStream) {
    let entry = row.entry;
    let ty = &row.runtime;
    let span = inventory.span();
    let root = inventory.root();
    let field = entry.field_marker();
    if entry.route().len() > 1 {
        let child_slot = LitInt::new(&entry.child_slot().to_string(), entry.leaf().span());
        let child = quote_spanned!(span=><Self as #root::Field<#field>>::Child);
        let dispatch_leaf = quote_spanned!(span=>#root::__private::DispatchLeaf<#child_slot, #ty, #execution_context>);
        (
            syn::parse_quote_spanned!(span=>#child: #dispatch_leaf),
            quote_spanned! {span=>
                <#child as #dispatch_leaf>::dispatch_leaf(
                    <Self as #root::Field<#field>>::get_mut(self), instruction, context
                )
            },
        )
    } else {
        (
            syn::parse_quote_spanned!(span=>Self: #root::Step<#field, #ty, #execution_context>),
            quote_spanned!(span=><Self as #root::Step<#field, #ty, #execution_context>>::step(self, instruction, context)),
        )
    }
}

/// Generate `Dispatch` and `DispatchLeaf` implementations for the
/// composite.
///
/// Instructions addressed to a direct device invoke the composite's
/// `Step` implementation for that field. Nested instructions are
/// forwarded to the child composite through `DispatchLeaf`, using the
/// child's local slot and the original borrowed leaf.
///
/// Dispatching the instruction enum requires support for every route
/// in the given execution context. Dispatching a single leaf requires
/// support only for its route.
pub(super) fn emit(
    inventory: &Inventory<Composite>,
    rows: &[ProjectedEntry<'_>],
    execution_context: &Ident,
) -> TokenStream {
    let root = inventory.root();
    let item = inventory.signature();
    let runtime = inventory.runtime_ident();
    let machine = inventory.target();
    let span = inventory.span();
    let mut leaf_generics = item.generics.clone();
    leaf_generics
        .params
        .push(syn::parse_quote_spanned!(span=>#execution_context: ?Sized));
    let mut dispatch_generics = leaf_generics.clone();
    let mut arms = Vec::new();
    let mut leaf_dispatch_impls = Vec::new();
    for row in rows {
        let slot = row.entry.slot();
        let variant = &row.variant;
        let ty = &row.runtime;
        let (bound, body) = step(inventory, row, execution_context);
        dispatch_generics
            .make_where_clause()
            .predicates
            .push(bound.clone());
        arms.push(quote_spanned!(span=>#runtime::#variant(instruction) => #body));

        // A parent delegating this field passes the borrowed leaf directly.
        // The private route type stays within this composition's module.
        let mut generics = leaf_generics.clone();
        generics.make_where_clause().predicates.push(bound);
        let (impl_generics, _, where_clause) = generics.split_for_impl();
        leaf_dispatch_impls.push(quote_spanned! {span=>
            impl #impl_generics #root::__private::DispatchLeaf<#slot, #ty, #execution_context>
                for #machine #where_clause
            {
                #[inline]
                fn dispatch_leaf(
                    &mut self, instruction: &#ty, context: &#execution_context,
                ) -> #root::eyre::Result<()> {
                    #body
                }
            }
        });
    }
    let (dispatch_impl_generics, _, dispatch_where_clause) = dispatch_generics.split_for_impl();
    let dispatch_body = if rows.is_empty() {
        quote_spanned!(span=>match *instruction {})
    } else {
        quote_spanned!(span=>match instruction { #(#arms),* })
    };
    quote_spanned! {span=>
        #(#leaf_dispatch_impls)*
        impl #dispatch_impl_generics #root::Dispatch<#execution_context> for #machine #dispatch_where_clause {
            type Instruction = #runtime;
            #[inline(always)]
            fn dispatch(&mut self, instruction: &#runtime, context: &#execution_context) -> #root::eyre::Result<()> {
                #dispatch_body
            }
        }
    }
}
