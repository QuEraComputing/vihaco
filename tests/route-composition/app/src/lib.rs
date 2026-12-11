// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! ```compile_fail
//! let _ = left_routes::group().merge(left_routes::group());
//! ```
//! ```compile_fail
//! let _ = left_routes::group().finish();
//! ```
//! ```compile_fail
//! use vihaco_stdlib::route_builder::BuildRoutes;
//! let _ = left_routes::group().merge(inventory::Machine::routes().add_context::<()>());
//! ```
//! ```compile_fail
//! use inventory::{Machine, Backend, machine_routes::left};
//! use vihaco_stdlib::route_builder::BuildRoutes;
//! let _ = Machine::routes().add_context::<Backend>().at(left::ops::Play, || 42);
//! ```
