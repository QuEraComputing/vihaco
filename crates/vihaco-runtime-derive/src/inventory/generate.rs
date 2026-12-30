// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Built-in consumer of the published instruction inventory.

use super::{adapter, fresh_aggregate_ident, inspection, sst};
use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::{LitInt, Result};
use vihaco_inventory::{Inventory, Kind};

pub(crate) fn generate(inventory: &Inventory) -> Result<TokenStream> {
    match inventory.kind() {
        Kind::Composite => aggregate(inventory),
        Kind::Component => Ok(coverage(inventory)),
    }
}

fn coverage(inventory: &Inventory) -> TokenStream {
    let root = inventory.root();
    let item = inventory.signature();
    let name = &inventory.target().segments.last().unwrap().ident;
    let (impl_generics, type_generics, where_clause) = item.generics.split_for_impl();
    let instructions = inventory.entries().map(|entry| entry.instruction_type());
    let checks = instructions.map(|instruction| {
        quote_spanned! {name.span()=>
            (&&#root::__private::ExecutionProbe::<#name #type_generics, #instruction>(
                ::core::marker::PhantomData,
            )).check_execution();
        }
    });
    quote! {
        const _: () = {
            // Rust checks this unused body under the exact authored bounds.
            #[allow(dead_code, clippy::multiple_bound_locations)]
            fn __vihaco_check_coverage #impl_generics () #where_clause {
                use #root::__private::CheckExecution as _;
                #(#checks)*
            }
        };
    }
}

/// Generate a phase-aware flat enum, lowering, qualified parsing, and runtime Step dispatch.
fn aggregate(inventory: &Inventory) -> Result<TokenStream> {
    let root = inventory.root();
    let item = inventory.signature();
    // Keep generated bindings and uses in the same hygiene context. The
    // export macro's span would also leak its generated name into diagnostics.
    let span = inventory.span();
    let machine = inventory.target();
    let runtime = inventory.runtime_ident();
    let phase = inventory.phase_ident();
    let provider = inventory.provider();
    let (impl_generics, _, where_clause) = item.generics.split_for_impl();
    let variants: Vec<_> = inventory
        .entries()
        .map(|entry| entry.variant_ident())
        .collect();
    let types: Vec<_> = inventory
        .entries()
        .map(|entry| entry.instruction_type())
        .collect();
    let authored = quote_spanned!(span=>#root #item #(#types)*);
    let phase_parameter = fresh_aggregate_ident("__VihacoPhase", authored.clone());
    let context_parameter = fresh_aggregate_ident("__VihacoLoader", authored);
    let execution_context = fresh_aggregate_ident(
        "__VihacoExecutionContext",
        quote_spanned!(span=>#root #item),
    );
    let mut leaf_generics = item.generics.clone();
    leaf_generics
        .params
        .push(syn::parse_quote_spanned!(span=>#execution_context: ?Sized));
    let mut dispatch_generics = leaf_generics.clone();
    let mut arms = Vec::new();
    let mut leaf_dispatch_impls = Vec::new();
    for (slot, ((entry, variant), ty)) in inventory.entries().zip(&variants).zip(&types).enumerate()
    {
        let field = entry.field_marker().expect("composite entry has a device");
        let (bound, body) = if entry.route().len() > 1 {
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
        };
        let bound: syn::WherePredicate = bound;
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
    let members: Vec<_> = inventory
        .entries()
        .map(|entry| entry.phase_member())
        .collect();
    let syntax_types: Vec<_> = inventory
        .entries()
        .map(|entry| entry.syntax_type())
        .collect();
    let (declaration, syntax) = if variants.is_empty() {
        (
            quote_spanned!(span=>pub enum #runtime {}),
            quote_spanned!(span=>#runtime),
        )
    } else {
        (
            quote_spanned! {span=>
                pub enum #runtime<#phase_parameter: #phase = #root::Runtime> { #(#variants(#phase_parameter::#members)),* }
                #[doc(hidden)]
                #[allow(non_camel_case_types)]
                pub trait #phase: ::core::clone::Clone + ::core::fmt::Debug + ::core::cmp::PartialEq {
                    #(type #members: ::core::clone::Clone + ::core::fmt::Debug + ::core::cmp::PartialEq;)*
                }
                impl #phase for #root::Syntax { #(type #members = #syntax_types;)* }
                impl #phase for #root::Runtime { #(type #members = #types;)* }
            },
            quote_spanned!(span=>#runtime<#root::Syntax>),
        )
    };
    let sst = sst::emit(inventory, &phase_parameter, &context_parameter);
    let bytecode = adapter::emit(inventory, &phase_parameter);
    let inspection = inspection::emit(inventory);
    // A distinct inventory slot keeps constructor impls disjoint during
    // coherence checking, including when leaf types resolve in another crate.
    let constructors = inventory.entries().zip(&types).zip(&variants).enumerate().map(
        |(slot, ((entry, ty), variant))| {
            let head = entry.field_marker().expect("composite entry has a device");
            let (generics, route, bounds) = if entry.route().len() > 1 {
                let child_provider = entry.child_provider();
                let child_slot = entry.child_slot();
                let tail = fresh_aggregate_ident("__VihacoRouteTail", quote_spanned!(span=>#root #item #ty));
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
        },
    );
    let dispatch_body = if variants.is_empty() {
        quote_spanned!(span=>match *instruction {})
    } else {
        quote_spanned!(span=>match instruction { #(#arms),* })
    };
    Ok(quote_spanned! {span=>
        #[doc(hidden)] #[allow(non_camel_case_types, clippy::enum_variant_names)] #[derive(Clone, Debug, PartialEq)]
        #declaration

        impl #impl_generics #root::HasInstructionSet for #machine #where_clause {
            type Runtime = #runtime;
            type Syntax = #syntax;
        }
        #inspection
        #bytecode
        #(#constructors)*
        #(#leaf_dispatch_impls)*

        #sst
        impl #root::SurfaceInstruction for #syntax {}

        impl #dispatch_impl_generics #root::Dispatch<#execution_context> for #machine #dispatch_where_clause {
            type Instruction = #runtime;
            #[inline(always)]
            fn dispatch(&mut self, instruction: &#runtime, context: &#execution_context) -> #root::eyre::Result<()> {
                #dispatch_body
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::{Ident, ItemStruct, Type};
    use vihaco_inventory::{Record, Segment};

    #[test]
    fn dispatch_preserves_original_type_arguments_and_adds_execution_context() {
        let root = syn::parse_quote!(framework);
        let item: ItemStruct = syn::parse_quote!(
            struct Machine<T: Clone>
            where
                T: Default,
            {
                state: T,
            }
        );
        let record = Record {
            segments: vec![Segment {
                name: syn::parse_quote!(cpu),
                source: vec![],
            }],
            dialect: syn::parse_quote!(arithmetic),
            leaf: syn::parse_quote!(Add),
            slot: 0,
            dialect_index: 0,
            opcode: 0,
            unit: false,
            codes: vec![],
        };
        let inventory = Inventory::new(
            Kind::Composite,
            item,
            syn::parse_quote!(Machine<T>),
            root,
            vec![record],
        );
        let output: syn::File = syn::parse2(aggregate(&inventory).unwrap()).unwrap();
        let implementation = output
            .items
            .iter()
            .find_map(|item| {
                let syn::Item::Impl(implementation) = item else {
                    return None;
                };
                implementation
                    .trait_
                    .as_ref()
                    .filter(|(_, path, _)| path.segments.last().unwrap().ident == "Dispatch")
                    .map(|_| implementation)
            })
            .expect("direct Dispatch implementation");
        let Type::Path(target) = implementation.self_ty.as_ref() else {
            panic!("named target")
        };
        assert_eq!(target.path.segments.len(), 1);
        assert_eq!(target.path.segments[0].ident, "Machine");
        let syn::PathArguments::AngleBracketed(arguments) = &target.path.segments[0].arguments
        else {
            panic!("original type arguments")
        };
        assert_eq!(arguments.args.len(), 1);
        assert!(
            matches!(&arguments.args[0], syn::GenericArgument::Type(Type::Path(ty)) if ty.path.is_ident("T"))
        );
        assert_eq!(implementation.generics.params.len(), 2);
        let syn::GenericParam::Type(parameter) = &implementation.generics.params[0] else {
            panic!("original parameter")
        };
        assert_eq!(parameter.ident, "T");
        assert_eq!(parameter.bounds.len(), 1);
        assert!(
            matches!(&parameter.bounds[0], syn::TypeParamBound::Trait(bound) if bound.path.is_ident("Clone"))
        );
        let predicates = &implementation
            .generics
            .where_clause
            .as_ref()
            .unwrap()
            .predicates;
        assert_eq!(predicates.len(), 2);
        let syn::WherePredicate::Type(predicate) = &predicates[0] else {
            panic!("original where predicate")
        };
        assert!(matches!(&predicate.bounded_ty, Type::Path(ty) if ty.path.is_ident("T")));
        assert_eq!(predicate.bounds.len(), 1);
        assert!(
            matches!(&predicate.bounds[0], syn::TypeParamBound::Trait(bound) if bound.path.is_ident("Default"))
        );
        let syn::WherePredicate::Type(step) = &predicates[1] else {
            panic!("generated step predicate")
        };
        assert!(matches!(&step.bounded_ty, Type::Path(ty) if ty.path.is_ident("Self")));
        assert_eq!(step.bounds.len(), 1);
        assert!(matches!(&step.bounds[0], syn::TypeParamBound::Trait(bound)
                if bound.path.segments.last().is_some_and(|segment| segment.ident == "Step")));
    }

    #[test]
    fn readable_names_preserve_segment_boundaries_and_underscores() {
        fn name(fields: &[&str]) -> String {
            let parts = fields
                .iter()
                .copied()
                .chain(["arithmetic", "Add"])
                .map(|part| syn::parse_str::<Ident>(part).unwrap())
                .collect::<Vec<_>>();
            vihaco_inventory::__private::variant_ident(&parts, proc_macro2::Span::call_site())
                .to_string()
        }
        assert_eq!(name(&["cpu"]), "V_cpu__arithmetic__Add");
        assert_eq!(name(&["cpu_2"]), "V_cpu_u2__arithmetic__Add");
        assert_ne!(name(&["a", "bc"]), name(&["ab", "c"]));
        assert_ne!(name(&["a__b"]), name(&["a", "b"]));
        assert_eq!(name(&["r#type", "Δ"]), "V_type__Δ__arithmetic__Add");
    }
}
