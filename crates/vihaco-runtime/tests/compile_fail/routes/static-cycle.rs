#[path = "../../support/routes.rs"]
mod support;

use support::{CpuField, Issue, Machine, RelayField, SinkField};
use vihaco_runtime::{NoMessage, route::*};

type Recorded = KeyZero;

fn unused_route() -> impl StaticRouteDeclaration<Issue, Machine, str> {
    step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>())
        .then(execute_instruction_at::<CpuField>())
        .then(fork_join(
            duplicate()
                .then(handle_effect_at::<RelayField>().after::<Recorded>())
                .then(apply_effect_at::<SinkField>()),
        ))
        .then(attribute_to::<CpuField>().stage::<Recorded>())
        .then(apply_effect_at::<SinkField>())
}

fn main() {}
