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
    ExecutionState, FetchedInstruction, NoCustomState, RunState, fetch_instruction,
};

pub mod image;

pub use image::Image;

pub mod loadable;

pub use loadable::Loadable;

#[doc(hidden)]
pub use execution_state::{__vihaco_fields_ExecutionState, __vihaco_inventory_ExecutionState};
