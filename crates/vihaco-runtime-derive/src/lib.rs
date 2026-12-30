// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Entry points for runtime declarations, inventory consumers and derives.
//!
//! Component and composite attributes validate authored syntax and collect
//! ordered child inventories. Collection uses a private continuation for each
//! child. Publication emits provider associations and an inventory export.
//! Built-in generators and downstream procedural macros query that same
//! export through `with_inventory!` and parse `vihaco_inventory::Inventory`.
//! Keep compiler stream conversions here so expansions can be unit tested.

mod common;
mod component;
mod composite;
mod derive_message;
mod dialect;
mod field;
mod instruction_pat;
mod inventory;
mod names;
mod observe;
mod paths;

use proc_macro::TokenStream;

fn finish(result: syn::Result<proc_macro2::TokenStream>) -> TokenStream {
    result.unwrap_or_else(syn::Error::into_compile_error).into()
}

/// Mark a runtime-supplied message type with the Message trait.
#[proc_macro_derive(Message, attributes(vihaco))]
pub fn derive_message(input: TokenStream) -> TokenStream {
    finish(derive_message::expand(input.into()))
}

/// Generate effect observer implementations from the annotated methods.
#[proc_macro_attribute]
pub fn observe(attr: TokenStream, item: TokenStream) -> TokenStream {
    finish(observe::expand(attr.into(), item.into()))
}

/// Declare complete dialect support on a struct with `#[instructions { dialects }]`.
#[proc_macro_attribute]
pub fn component(attr: TokenStream, item: TokenStream) -> TokenStream {
    finish(component::expand(attr.into(), item.into()))
}

/// Declare public runtime instructions and their direct parsers.
///
/// The framework root is discovered automatically from a dependency on `vihaco`
/// or `vihaco-runtime`, including renamed dependencies. Apply
/// `#[vihaco(crate = path)]` to the dialect module to select an explicit root.
/// The path must name a module exposing the framework API and is resolved in
/// the annotated module's parent scope. Relative `self` and `super` paths are
/// supported. Operand types retain their authored scope.
#[proc_macro_attribute]
pub fn dialect(attr: TokenStream, item: TokenStream) -> TokenStream {
    finish(dialect::expand(attr.into(), item.into()))
}

/// Declare typed device fields and complete capabilities.
#[proc_macro_attribute]
pub fn composite(attr: TokenStream, item: TokenStream) -> TokenStream {
    finish(composite::expand(attr.into(), item.into()))
}

/// Name an eligible composite field or nested route in type position.
#[proc_macro]
pub fn field(input: TokenStream) -> TokenStream {
    finish(field::expand(input.into()))
}

/// Generate the standard implementations from the published inventory.
#[doc(hidden)]
#[proc_macro]
pub fn __generate_inventory(input: TokenStream) -> TokenStream {
    let inventory = syn::parse_macro_input!(input as vihaco_inventory::Inventory);
    inventory::generate(inventory).into()
}

/// Forward a published component or composite inventory to a procedural macro.
#[proc_macro]
pub fn with_inventory(input: TokenStream) -> TokenStream {
    let query = syn::parse_macro_input!(input as inventory::Query);
    query.expand().into()
}

/// Match a routed composite instruction in pattern position.
#[proc_macro]
pub fn instruction_pat(input: TokenStream) -> TokenStream {
    finish(instruction_pat::expand(input.into()))
}

/// Internal collector invoked by generated inventory callbacks.
#[doc(hidden)]
#[proc_macro]
pub fn __inventory_collect(input: TokenStream) -> TokenStream {
    finish(inventory::collect(input.into()))
}
