#[path = "../../support/routes.rs"]
mod support;

use support::{SinkField, CpuField, Issue, Machine};
use vihaco_runtime::{NoMessage, route::*};

type Issued = KeyZero;

fn unused_route() -> impl StaticRouteDeclaration<Issue, Machine, str> {
    step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>().stage::<Issued>())
        .then(execute_instruction_at::<CpuField>().stage::<Issued>())
        .then(apply_effect_at::<SinkField>())
}

fn main() {}
