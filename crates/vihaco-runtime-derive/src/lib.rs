// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

mod attr_observe;
mod attr_route;
mod route_emit;
mod route_flow;
mod route_graph;
mod route_syntax;

mod attr_typed_composite;

mod common;

mod derive_message;

use proc_macro::TokenStream;

/// Mark a runtime-supplied message type with the Message trait.
#[proc_macro_derive(Message, attributes(vihaco))]
pub fn derive_message(input: TokenStream) -> TokenStream {
    derive_message::expand(input)
}

/// Generate effect observer implementations from the annotated methods.
#[proc_macro_attribute]
pub fn observe(attr: TokenStream, item: TokenStream) -> TokenStream {
    attr_observe::expand(attr, item)
}

/// Check a route declaration at compile time using route-local stage labels.
///
/// Put this attribute on a function returning `impl RouteDeclaration<…>`.
/// Write a bare identifier in `stage::<Label>()` and `after::<Label>()` in
/// the function body. The attribute supplies the corresponding key types and
/// requires the checked form of the declaration, including for unused routes.
/// An `after` label can refer to a `stage` written later in the same function.
///
/// To share fragments, apply this attribute to an inline module. Inside the
/// module, mark each complete declaration with `#[route]` and each reusable
/// builder expression with `#[fragment]`. A fragment takes no arguments:
/// `#[fragment] fn receive_reply() { await_work().then(apply_effect_at::<Inbox>()) }`.
/// Call it wherever a path is accepted, for example `.then(receive_reply())`.
/// Rust checks the expanded path in the caller's instruction and field context.
/// Each use has its own stage labels, including uses inside another fragment.
///
/// ```ignore
/// #[route]
/// fn issue_route() -> impl RouteDeclaration<Issue, Machine, str> {
///     step_graph::<Issue>()
///         .begin(prepare_message_at::<CpuField, NoMessage>().stage::<Prepared>())
///         .then(execute_instruction_at::<CpuField>().after::<Prepared>())
///         .then(apply_effect_at::<SinkField>())
/// }
/// ```
#[proc_macro_attribute]
pub fn route(attr: TokenStream, item: TokenStream) -> TokenStream {
    attr_route::expand(attr.into(), item.into())
        .unwrap_or_else(|error| error.into_compile_error())
        .into()
}

mod attr_dialect;

mod attr_typed_component;

/// Declare complete dialect support on a struct with `#[instructions { dialects }]`.
#[proc_macro_attribute]
pub fn component(attr: TokenStream, item: TokenStream) -> TokenStream {
    attr_typed_component::expand(attr.into(), item.into())
        .unwrap_or_else(|error| error.into_compile_error())
        .into()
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
    attr_dialect::expand(attr.into(), item.into())
        .unwrap_or_else(|error| error.into_compile_error())
        .into()
}

/// Declare typed device fields and complete capabilities.
#[proc_macro_attribute]
pub fn composite(attr: TokenStream, item: TokenStream) -> TokenStream {
    attr_typed_composite::expand(attr.into(), item.into())
        .unwrap_or_else(|error| error.into_compile_error())
        .into()
}

mod field;

/// Name an eligible composite field or nested route in type position.
#[proc_macro]
pub fn field(input: TokenStream) -> TokenStream {
    field::expand(input.into())
        .unwrap_or_else(|error| error.into_compile_error())
        .into()
}

mod inventory;

mod instruction_pat;
mod instruction_routes;

/// Query or consume the composite inventory for the stdlib mapping macro.
#[doc(hidden)]
#[proc_macro]
pub fn __instruction_routes(input: TokenStream) -> TokenStream {
    instruction_routes::expand(input.into())
        .unwrap_or_else(|error| error.into_compile_error())
        .into()
}

/// Match a routed composite instruction in pattern position.
#[proc_macro]
pub fn instruction_pat(input: TokenStream) -> TokenStream {
    instruction_pat::expand(input.into())
        .unwrap_or_else(|error| error.into_compile_error())
        .into()
}

/// Internal collector invoked by generated inventory callbacks.
#[doc(hidden)]
#[proc_macro]
pub fn __inventory_collect(input: TokenStream) -> TokenStream {
    inventory::collect(input.into())
        .unwrap_or_else(|error| error.into_compile_error())
        .into()
}
