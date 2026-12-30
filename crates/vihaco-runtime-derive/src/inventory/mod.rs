// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Collection is private to declarations. Generators parse the published
//! inventory through the same query as an independent procedural macro.
//!
//! The private continuation in `collect` queries children in declaration order.
//! `publish` emits the type associations, a rebased view for future parents,
//! and the versioned export. `query` forwards that export without walking
//! the children again. `generate` only sees the public inventory API.
//!
//! Keep `inspection` independently compilable. The dialect fixture includes
//! that source directly in a downstream proc-macro crate.

mod adapter;
mod collect;
mod constructors;
mod dispatch;
mod generate;
mod inspection;
mod publish;
mod query;
mod sst;

pub(crate) use collect::{Request, collect, start};
pub(crate) use generate::generate;
pub(crate) use publish::producer;
pub(crate) use query::Query;
