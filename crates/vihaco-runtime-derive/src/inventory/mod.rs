// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Collection is private to declarations. Generators parse the published
//! inventory through the same query as an independent procedural macro.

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
