#[path = "../../support/routes.rs"]
mod support;

use support::{SinkField, CpuField, Issue, Machine};
use vihaco_runtime::{NoMessage, route::*};

type Missing = KeyZero;

fn unused_route() -> impl StaticRouteDeclaration<Issue, Machine, str> {
    step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>())
        .then(execute_instruction_at::<CpuField>().after::<Missing>())
        .then(apply_effect_at::<SinkField>())
}

fn main() {}
