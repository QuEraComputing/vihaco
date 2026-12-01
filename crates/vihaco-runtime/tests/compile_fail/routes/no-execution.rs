#[path = "../../support/routes.rs"]
mod support;

use support::{CpuField, Issue, Machine};
use vihaco_runtime::{NoMessage, route::*};

fn main() {
    step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>())
        .finish::<Machine, str>();
}
