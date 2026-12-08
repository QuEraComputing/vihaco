#[path = "../../support/routes.rs"]
mod support;

use vihaco_runtime::route::*;

#[static_route(sync)]
fn route() -> impl RouteDeclaration<
    support::Issue,
    support::Machine,
    str,
    Path: SynchronousPath<support::Machine, support::Issue, str, Output = support::Message>,
> {
    step_graph::<support::Issue>()
        .begin(prepare_message_at::<support::CpuField, vihaco_runtime::NoMessage>().stage::<Prepared>())
        .then(execute_instruction_at::<support::CpuField>().after::<Prepared>())
}

fn main() {}
