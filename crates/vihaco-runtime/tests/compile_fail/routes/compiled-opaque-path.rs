#![allow(unused_imports)]

#[path = "../../support/routes.rs"]
mod support;

use support::{CpuField, Issue, Machine, SinkField};
use vihaco_runtime::{NoMessage, route::*};

#[route(compile)]
fn hidden() -> impl RouteDeclaration<Issue, Machine, str> {
    step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>())
        .then(execute_instruction_at::<CpuField>())
        .then(if true { apply_effect_at::<SinkField>() } else { apply_effect_at::<SinkField>() })
}

fn main() {}
