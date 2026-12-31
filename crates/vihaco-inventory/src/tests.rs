// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use super::*;
use __private::{Record, child_records, export_item};
use quote::quote;
use syn::{Path, Type, parse_quote};

#[test]
fn typed_queries_validate_the_declaration_even_without_entries() {
    let empty = quote!(Rack; rt; inventory_v1! { composite struct Rack; });
    let cpu = quote!(Cpu; rt; inventory_v1! { component struct Cpu; ([] gate Open 0 [] 0 0 true) });
    let rack = syn::parse2::<Inventory<Composite>>(empty.clone()).unwrap();
    assert_eq!(rack.kind(), Composite);
    assert_eq!(rack.entries().len(), 0);
    let component = syn::parse2::<Inventory<Component>>(cpu.clone()).unwrap();
    assert_eq!(component.kind(), Component);
    assert_eq!(component.entries().next().unwrap().leaf(), "Open");
    assert!(syn::parse2::<Inventory<Component>>(empty.clone()).is_err());
    assert!(syn::parse2::<Inventory<Composite>>(cpu.clone()).is_err());
    let inventory = syn::parse2::<Inventory>(cpu).unwrap();
    assert_eq!(inventory.kind(), Any::Component);
    assert!(inventory.into_composite().is_err());
    let inventory = syn::parse2::<Inventory>(empty).unwrap();
    assert_eq!(inventory.kind(), Any::Composite);
    assert!(inventory.into_component().is_err());
}

#[test]
fn narrowing_preserves_caller_paths_and_device_markers() {
    let inventory: Inventory = parse_quote! {
        devices::Rack<u8>; ::vm; inventory_v1! {
            composite struct Rack<T>;
            ([(port ["port"])] gate Open 0 [7] 0 0 true)
        }
    };
    let marker = inventory.entries().next().unwrap().field_marker().unwrap();
    let rack = inventory.into_composite().unwrap();
    let entry: Entry<'_, Composite> = rack.entries().next().unwrap();
    let typed = entry.field_marker();
    assert_eq!(quote!(#marker).to_string(), quote!(#typed).to_string());
    assert_eq!(
        quote!(#typed).to_string(),
        quote!(devices::__vihaco_fields_Rack::__markers::port).to_string()
    );
    assert_eq!(rack.root().segments[0].ident, "vm");
}

#[test]
fn local_slots_preserve_each_child_slot() {
    let row: Record =
        parse_quote!(([(tx ["tx"])(channel ["channel","rf"])] gate Open 2 [19,8] 1 0 true));
    let inventory = Inventory::new(
        Any::Composite,
        parse_quote!(
            struct Bench;
        ),
        parse_quote!(Bench),
        parse_quote!(::rt),
        vec![row],
    );
    let entry = inventory.entries().next().unwrap();
    assert_eq!((entry.slot(), entry.child_slot()), (0, 2));
    assert_eq!(entry.route()[1].source[1].value(), "rf");
    assert_eq!(entry.variant_ident(), "V_tx__channel__gate__Open");
    let syntax = entry.syntax_type();
    assert!(quote!(#syntax).to_string().contains("LeafAt < 0 >"));
    let parent_row: Record = syn::parse2(child_records(&inventory)).unwrap();
    assert_eq!(
        (parent_row.slot, parent_row.dialect_index, parent_row.opcode),
        (0, 1, 0)
    );
    assert!(parent_row.unit);
}

#[test]
fn lookup_strips_arguments_only_from_the_companion() {
    let target: Path = parse_quote!(::other::r#type<u8>);
    let path = __private::companion(&target);
    assert_eq!(
        quote!(#path).to_string(),
        quote!(::other::__vihaco_inventory_type).to_string()
    );
    assert_eq!(
        quote!(#target).to_string(),
        quote!(::other::r#type<u8>).to_string()
    );
}

#[test]
fn exported_declarations_use_caller_paths() {
    for body in [
        quote!(composite struct Empty;),
        quote!(component struct Cpu<T> where T: Clone; ([] arithmetic Add 0 [] 0 0 false)),
        quote!(composite struct Rack; ([(channel ["channel","rf"])] tone Stop 1 [8] 0 1 true)),
    ] {
        let inv: Inventory = parse_quote!(other::Alias; ::vm; inventory_v1! { #body });
        let item = export_item(&inv);
        let imported: Inventory = parse_quote!(devices::Port<u8>; ::rt; #item);
        assert_eq!(item.to_string(), export_item(&imported).to_string());
        let provider = imported.provider();
        assert_eq!(
            quote!(#provider).to_string(),
            quote!(devices::__vihaco_inventory_Port::Provider).to_string()
        );
        assert_eq!(imported.root().segments[0].ident, "rt");
    }
}

#[test]
fn rejects_unknown_versions_and_incomplete_routes() {
    for input in [
        quote!(Bench; rt; inventory_v2! { composite struct Bench; }),
        quote!(Bench; rt; inventory_v1! { composite struct Bench; ([] gate Open 0 [] 0 0 true) }),
        quote!(Bench; rt; inventory_v1! { composite struct Bench; ([(tx ["tx"])] gate Open 0 [] 0 0 true) }),
        quote!(Bench; rt; inventory_v1! { component struct Bench; ([] gate Open 0 []) }),
    ] {
        assert!(syn::parse2::<Inventory>(input).is_err());
    }
}

#[test]
fn projection_uses_the_requested_provider_slot() {
    let row: Record = parse_quote!(([(r#type ["type", "host"])] arithmetic Add 2 [8] 0 1 false));
    let ty = row.instruction(&parse_quote!(::rt), &parse_quote!(BenchProvider), 5);
    let expected: Type = parse_quote!(<BenchProvider as ::rt::__private::LeafAt<5>>::Instruction);
    assert_eq!(quote!(#ty).to_string(), quote!(#expected).to_string());
    assert_eq!(row.segments[0].source[1].value(), "host");
}

#[test]
fn a_device_needs_a_canonical_source_spelling() {
    let input = quote!(Bench; rt; inventory_v1! {
        composite struct Bench;
        ([(tx [])] gate Open 0 [19] 0 0 true)
    });
    let Err(error) = syn::parse2::<Inventory>(input) else {
        panic!("accepted a route with no source spelling");
    };
    assert!(error.to_string().contains("canonical source spelling"));
}
