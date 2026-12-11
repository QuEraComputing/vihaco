#[path = "../../support/routes.rs"]
mod support;

use support::{CpuField, Issue, Machine, SinkField};
use vihaco_runtime::route::*;

#[route(compile)]
fn waiting() -> impl RouteDeclaration<Issue, Machine, str> {
    step_graph::<Issue>()
        .begin(build_message_at::<CpuField, support::Message>())
        .then(execute_async_instruction_at::<CpuField>())
        .then(await_work())
        .then(apply_effect_at::<SinkField>())
}

fn main() {
    let _ = waiting().bind_sync(&Issue, "", &());
}
