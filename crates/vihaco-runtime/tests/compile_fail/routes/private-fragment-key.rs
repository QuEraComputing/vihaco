#[path = "../../support/routes.rs"]
mod support;

use vihaco_runtime::route::route;

#[route]
mod declarations {
    use super::support::{CpuField, Issue, Machine, SinkField};
    use vihaco_runtime::{NoMessage, route::*};

    #[fragment]
    fn issue() {
        prepare_message_at::<CpuField, NoMessage>()
            .then(execute_instruction_at::<CpuField>().stage::<Issued>())
    }

    #[route]
    fn unused() -> impl RouteDeclaration<Issue, Machine, str> {
        step_graph::<Issue>()
            .begin(issue())
            .then(apply_effect_at::<SinkField>().after::<Issued>())
    }
}

fn main() {}
