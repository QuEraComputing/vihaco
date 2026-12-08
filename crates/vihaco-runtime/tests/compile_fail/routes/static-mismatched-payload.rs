#[path = "../../support/routes.rs"]
mod support;

use support::{CpuField, Issue, Machine, RelayField, SinkField};
use vihaco_runtime::{NoMessage, route::*};

#[static_route]
fn unused_route() -> impl RouteDeclaration<Issue, Machine, str> {
    step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>())
        .then(execute_instruction_at::<CpuField>())
        .then(apply_effect_at::<RelayField>())
        .then(apply_effect_at::<SinkField>())
}

fn main() {}
