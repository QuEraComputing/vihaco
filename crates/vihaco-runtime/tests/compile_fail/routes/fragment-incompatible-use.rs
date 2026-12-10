#[path = "../../support/routes.rs"]
mod support;

#[vihaco_runtime::route::route]
mod declarations {
    use super::support::{CpuField, Issue, Machine, RelayField, SinkField};
    use vihaco_runtime::{NoMessage, route::*};

    #[fragment]
    fn deliver() {
        handle_effect_at::<RelayField>().then(apply_effect_at::<SinkField>())
    }

    #[route]
    fn unused() -> impl RouteDeclaration<Issue, Machine, str> {
        step_graph::<Issue>()
            .begin(prepare_message_at::<CpuField, NoMessage>())
            .then(execute_instruction_at::<CpuField>())
            .then(deliver())
            .then(deliver())
    }
}

fn main() {}
