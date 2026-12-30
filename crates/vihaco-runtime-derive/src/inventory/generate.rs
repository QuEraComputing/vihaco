// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Built-in consumer of the published instruction inventory.

use super::{adapter, constructors, dispatch, inspection, sst};
use crate::names::FreshNames;
use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::{Ident, Type};
use vihaco_inventory::{Component, Composite, Entry, Inventory};

pub(crate) fn generate(inventory: Inventory) -> TokenStream {
    inventory.visit(coverage, aggregate)
}

fn coverage(inventory: &Inventory<Component>) -> TokenStream {
    let root = inventory.root();
    let item = inventory.signature();
    let name = &inventory
        .target()
        .segments
        .last()
        .expect("named component")
        .ident;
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

/// Compute the shared projections once. Each row keeps the provider slot,
/// projected types and generated names together through all emission passes.
pub(super) struct ProjectedEntry<'a> {
    pub entry: Entry<'a, Composite>,
    pub variant: Ident,
    pub member: Ident,
    pub runtime: Type,
    pub syntax: Type,
}

impl<'a> From<Entry<'a, Composite>> for ProjectedEntry<'a> {
    fn from(entry: Entry<'a, Composite>) -> Self {
        Self {
            entry,
            variant: entry.variant_ident(),
            member: entry.phase_member(),
            runtime: entry.instruction_type(),
            syntax: entry.syntax_type(),
        }
    }
}

/// Generate the composite's instruction types and trait implementations
/// from its published inventory.
///
/// Each entry in the inventory identifies a route to a leaf instruction.
/// The same instruction type can occur at several destinations, each of
/// which occupies a distinct slot. All generators share the same slot
/// ordering and variant names.
fn aggregate(inventory: &Inventory<Composite>) -> TokenStream {
    let rows: Vec<_> = inventory.entries().map(ProjectedEntry::from).collect();
    let root = inventory.root();
    let item = inventory.signature();
    let types = rows.iter().map(|row| &row.runtime);
    let mut names = FreshNames::from_tokens(quote!(#root #item #(#types)*));
    let phase = names.fresh("__VihacoPhase");
    let context = names.fresh("__VihacoLoader");
    let execution = names.fresh("__VihacoExecutionContext");
    let tail = names.fresh("__VihacoRouteTail");

    let set = instruction_set(inventory, &rows, &phase);
    let inspection = inspection::emit(inventory);
    let bytecode = adapter::emit(inventory, &rows, &phase);
    let constructors = constructors::emit(inventory, &rows, &tail);
    let dispatch = dispatch::emit(inventory, &rows, &execution);
    let sst = sst::emit(inventory, &rows, &phase, &context);
    quote!(#set #inspection #bytecode #constructors #dispatch #sst)
}

/// Generate the composite instruction enum and its phase trait.
///
/// Each inventory entry contributes one variant. The phase determines
/// its payload type, selecting the leaf instruction for `Runtime` and
/// its `InstructionSpec::Syntax` for `Syntax`.
///
/// The composite exposes both forms through `HasInstructionSet`. The
/// syntax form also implements `SurfaceInstruction`.
///
/// An empty inventory produces a single uninhabited enum shared by both
/// forms, without a phase parameter.
fn instruction_set(
    inventory: &Inventory<Composite>,
    rows: &[ProjectedEntry<'_>],
    phase_parameter: &Ident,
) -> TokenStream {
    let span = inventory.span();
    let root = inventory.root();
    let runtime = inventory.runtime_ident();
    let machine = inventory.target();
    let (impl_generics, _, where_clause) = inventory.signature().generics.split_for_impl();
    let (declaration, syntax) = if rows.is_empty() {
        (
            quote_spanned!(span=>pub enum #runtime {}),
            quote_spanned!(span=>#runtime),
        )
    } else {
        let declaration = phase_declaration(inventory, rows, phase_parameter);
        (declaration, quote_spanned!(span=>#runtime<#root::Syntax>))
    };
    quote_spanned! {span=>
        #[doc(hidden)] #[allow(non_camel_case_types, clippy::enum_variant_names)] #[derive(Clone, Debug, PartialEq)]
        #declaration
        impl #impl_generics #root::HasInstructionSet for #machine #where_clause {
            type Runtime = #runtime;
            type Syntax = #syntax;
        }
        impl #root::SurfaceInstruction for #syntax {}
    }
}

fn phase_declaration(
    inventory: &Inventory<Composite>,
    rows: &[ProjectedEntry<'_>],
    phase_parameter: &Ident,
) -> TokenStream {
    let span = inventory.span();
    let root = inventory.root();
    let phase = inventory.phase_ident();
    let runtime = inventory.runtime_ident();
    let variants = rows.iter().map(|row| &row.variant);
    let types = rows.iter().map(|row| &row.runtime);
    let syntax_types = rows.iter().map(|row| &row.syntax);
    let members: Vec<_> = rows.iter().map(|row| &row.member).collect();
    quote_spanned! {span=>
        pub enum #runtime<#phase_parameter: #phase = #root::Runtime> { #(#variants(#phase_parameter::#members)),* }
        #[doc(hidden)]
        #[allow(non_camel_case_types)]
        pub trait #phase: ::core::clone::Clone + ::core::fmt::Debug + ::core::cmp::PartialEq {
            #(type #members: ::core::clone::Clone + ::core::fmt::Debug + ::core::cmp::PartialEq;)*
        }
        impl #phase for #root::Syntax { #(type #members = #syntax_types;)* }
        impl #phase for #root::Runtime { #(type #members = #types;)* }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::{Ident, Type};

    #[test]
    fn dispatch_preserves_original_type_arguments_and_adds_execution_context() {
        let inventory: Inventory<Composite> = syn::parse_quote! {
            Machine<T>; framework; inventory_v1! {
                composite struct Machine<T: Clone> where T: Default;
                ([(cpu ["cpu"])] arithmetic Add 0 [7] 0 0 false)
            }
        };
        let output: syn::File = syn::parse2(aggregate(&inventory)).unwrap();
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
