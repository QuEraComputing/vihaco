// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

pub mod program;
pub mod route_builder;

pub mod clock;
pub mod observer;
pub mod simulation;

pub mod debugger;

pub mod execution_state;
mod instruction_stream;
pub use instruction_stream::{InstructionAdmission, InstructionStream, IssueEvent, Retirement};

pub use execution_state::{
    ExecutionState, FetchedInstruction, GetRouteFor, NoCustomState, RunState, fetch_instruction,
};

pub mod image;

pub use image::Image;

pub mod loadable;

pub use loadable::Loadable;

#[doc(hidden)]
pub use vihaco_runtime as __runtime;
#[doc(hidden)]
pub use vihaco_runtime_derive::__instruction_routes;

/// Implement checked instruction lookup for a composite. Each inventory leaf
/// must match exactly one binding. A leaf names a compiled route factory.
/// A control family names a synchronous function taking the machine, borrowed
/// leaf, and originating module. Only control families may replace the PC.
///
/// ```ignore
/// instruction_routes! {
///     for Machine {
///         context = Backend;
///         port::playback::Play => play,
///         control execution::* => control_route,
///     }
/// }
/// ```
/// After `context`, an optional `module = (V, Ty, Info);` selects custom
/// module value, type and metadata types.
#[macro_export]
macro_rules! instruction_routes {
    ($($mapping:tt)*) => {
        $crate::__instruction_routes! { start { [$crate] $($mapping)* } }
    };
}

#[doc(hidden)]
pub use execution_state::{__vihaco_fields_ExecutionState, __vihaco_inventory_ExecutionState};
