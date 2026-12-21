#[path = "../../support/routes.rs"]
mod support;

#[vihaco_runtime::route::route]
mod declarations {
    use super::support::{CpuField, Issue, Machine, SinkField};
    use vihaco_runtime::{NoMessage, route::*};

    #[fragment]
    fn issue() {
        prepare_message_at::<CpuField, NoMessage>()
            .then(execute_instruction_at::<CpuField>())
    }

    #[route]
    fn unused() -> impl RouteDeclaration<Issue, Machine, str> {
        step_graph::<Issue>()
            .begin(issue())
            .then(issue())
            .then(apply_effect_at::<SinkField>())
    }
}

fn main() {}
