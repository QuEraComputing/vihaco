// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

mod attr_observe;
mod attr_static_route;
mod emit_static_route;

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
/// Use `#[static_route(sync)]` to emit synchronous Rust and a static descriptor
/// from a visible builder chain. The return bound specifies its output through
/// `SynchronousPath`. It executes fork arms in declaration order.
///
/// Use `#[static_route(compile)]` for the async form with `FuturePath`. It
/// supports straight-line routes and a two-arm join in which the first arm
/// depends on the second. The generated body calls typed backend waits for
/// stage and handoff annotations.
/// In both forms, expressions passed to `named` must be constant.
/// An `after` label can refer to a `stage` written later in the same function.
///
/// ```ignore
/// #[static_route]
/// fn issue_route() -> impl RouteDeclaration<Issue, Machine, str> {
///     step_graph::<Issue>()
///         .begin(prepare_message_at::<CpuField, NoMessage>().stage::<Prepared>())
///         .then(execute_instruction_at::<CpuField>().after::<Prepared>())
/// }
/// ```
#[proc_macro_attribute]
pub fn static_route(attr: TokenStream, item: TokenStream) -> TokenStream {
    attr_static_route::expand(attr.into(), item.into())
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
