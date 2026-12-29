// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use super::support::{CpuField, Issue, Machine, SinkField};
use vihaco_runtime::{NoMessage, route::*};

pub struct Bus;

impl Annotation for Bus {
    type Value = ();
    const VALUE: &'static () = &();
}

#[route(compile)]
pub fn publish() -> impl RouteDeclaration<Issue, Machine, str> {
    step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>().annotate::<Bus>())
        .then(execute_instruction_at::<CpuField>().annotate::<Bus>())
        .then_via(edge().annotate::<Bus>(), apply_effect_at::<SinkField>())
}
