#[path = "../../support/routes.rs"]
mod support;

use support::{CpuField, Issue, Machine, SinkField};
use vihaco_runtime::{NoMessage, route::*};

#[route]
fn unused_route() -> impl RouteDeclaration<Issue, Machine, str> {
    step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>())
        .then(execute_instruction_at::<CpuField>())
        .then(duplicate().then(attribute_to::<CpuField>().stage::<Produced>()).then(apply_effect_at::<SinkField>().after::<Produced>()))
}

fn main() {}
