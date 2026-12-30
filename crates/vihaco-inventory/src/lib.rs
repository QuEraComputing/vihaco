// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Generate Rust items from a Vihaco component or composite.
//!
//! In the crate using the machine, call
//! `vihaco::with_inventory!(devices::Bench => tools::leaf_types);`.
//! Vihaco invokes the procedural macro once with the completed [Inventory].
//! The expansion appears at the call site. The same syntax works with
//! `vihaco_runtime::with_inventory!` when its `derive` feature is enabled.
//!
//! In the `tools` proc-macro crate, depend on `vihaco-inventory`, `syn` 2 and
//! `quote` 1. This consumer generates a type alias for the queried machine
//! and a tuple of its runtime instructions.
//!
//! ```no_run
//! # extern crate proc_macro;
//! use proc_macro::TokenStream;
//! use quote::quote;
//! use syn::parse_macro_input;
//! use vihaco_inventory::Inventory;
//!
//! pub fn leaf_types(input: TokenStream) -> TokenStream {
//!     let inventory = parse_macro_input!(input as Inventory);
//!     let types = inventory.entries().map(|entry| entry.instruction_type());
//!     let target = inventory.target();
//!     quote! {
//!         type Target = #target;
//!         type Leaves = (#(#types,)*);
//!     }
//!     .into()
//! }
//! ```
//!
//! Export the function with `#[proc_macro]`. Put each call in its own module
//! if the generated names would collide. An empty inventory produces
//! `type Leaves = ();`. A leaf reached through two devices appears twice.
//!
//! # Choosing an inventory kind
//!
//! The default `Inventory` accepts both declaration kinds. Its [`Inventory::kind`]
//! returns [`Any`], even for a composite with no devices. Use [`Inventory::visit`]
//! to dispatch to two differently typed generators.
//!
//! A generator for just one kind can parse `Inventory<Component>` or
//! `Inventory<Composite>` directly. A mismatched declaration produces a
//! diagnostic at the target path before the generator runs.
//!
//! ```no_run
//! # extern crate proc_macro;
//! # use proc_macro::TokenStream;
//! use syn::parse_macro_input;
//! use vihaco_inventory::{Composite, Inventory};
//!
//! pub fn devices(input: TokenStream) -> TokenStream {
//!     let inventory = parse_macro_input!(input as Inventory<Composite>);
//!     let fields = inventory.entries().map(|entry| entry.field_marker());
//!     quote::quote!(type Fields = (#(#fields,)*);).into()
//! }
//! ```
//!
//! # Paths and visibility
//!
//! [Inventory::target] preserves the path supplied by the caller, including
//! concrete arguments such as `devices::Cpu<u16>`. [Inventory::signature]
//! retains the declaration's original parameters and bounds. Those bounds
//! can refer to names visible only in the defining module.
//!
//! Use [Entry::instruction_type] and [Entry::syntax_type] to generate Rust
//! types. Rust resolves each projection through the declaration's provider,
//! even when the route crosses private fields. [Entry::mnemonic] returns a
//! Rust expression to interpolate in generated code. Parsing an inventory
//! does not evaluate types or constants.
//!
//! # Ordering and encoding
//!
//! [Inventory::entries] follows declaration order, expanding each device in
//! place. Components have empty routes. For composites, [Entry::route] starts
//! at the outermost device. Each [Segment] has a Rust field name and a list
//! of source spellings, canonical first. Aliases add no entries.
//!
//! [Entry::slot] indexes this inventory. [Entry::child_slot] indexes the
//! immediate child. Neither is a VBC3 opcode. A VBC3 key consists of the
//! [device codes](Entry::device_codes), [dialect index](Entry::dialect_index)
//! and [opcode](Entry::opcode), in that order. The bytecode adapter requires
//! distinct keys whose parts each fit in a byte.
//!
//! Use the [`syn::parse::Parse`] implementation to read the input. The token
//! layout is private and versioned. Unsupported versions produce a parse error.

mod entry;
mod inventory;
mod kind;
mod names;
mod transport;

pub use entry::{Entry, Segment};
pub use inventory::Inventory;
pub use kind::{Any, Component, Composite, Kind};

/// Shared with the declaration macros. The versioned format is internal.
#[doc(hidden)]
pub mod __private {
    pub use crate::names::{
        companion, field_companion, field_module_ident, module_ident, runtime_ident, variant_ident,
    };
    pub use crate::transport::{Record, child_records, declaration, export_item};
}

#[cfg(test)]
mod tests;
