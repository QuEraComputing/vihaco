#[path = "../../support/routes.rs"]
mod support;

use support::{CpuField, Issue, Machine};
use vihaco_runtime::{NoMessage, route::*};

fn main() {
    step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>())
        .then(execute_instruction_at::<CpuField>())
        .then(execute_instruction_at::<CpuField>())
        .finish::<Machine, str>();
}
