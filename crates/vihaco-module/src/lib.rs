// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

extern crate self as vihaco_module;

pub mod color;
pub mod loader;
pub mod module;
pub mod raising;

mod builder;
mod lowering;
mod names;
mod program_header;
mod program_metadata;
/// Typed operand access for program-owned execution storage.
pub mod stack;
mod types;

pub use stack::{PopStack, PushStack, StackValue};
