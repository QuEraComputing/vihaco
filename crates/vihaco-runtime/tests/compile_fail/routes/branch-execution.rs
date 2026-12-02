#[path = "../../support/routes.rs"]
mod support;

use support::{CpuField, Issue, Machine};
use vihaco_runtime::{NoMessage, route::*};

fn main() {
    step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>())
        .then(fork_join(
            duplicate()
                .then(execute_instruction_at::<CpuField>())
                .then(attribute_to::<CpuField>()),
        ))
        .finish::<Machine, str>();
}
