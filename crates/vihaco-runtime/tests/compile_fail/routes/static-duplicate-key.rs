#[path = "../../support/routes.rs"]
mod support;

use support::{CpuField, Issue, Machine};
use vihaco_runtime::{NoMessage, route::*};

#[static_route]
fn unused_route() -> impl RouteDeclaration<Issue, Machine, str> {
    step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>().stage::<Issued>())
        .then(execute_instruction_at::<CpuField>().stage::<Issued>())
}

fn main() {}
