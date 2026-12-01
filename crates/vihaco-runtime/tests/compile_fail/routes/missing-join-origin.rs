#[path = "../../support/routes.rs"]
mod support;

use support::{CpuField, Issue, Machine, RelayField, SinkField};
use vihaco_runtime::{NoMessage, route::*};

fn main() {
    step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>())
        .then(execute_instruction_at::<CpuField>())
        .then(fork_join(
            split_with(apply_effect_at::<RelayField>())
                .then(async_apply_effect_at::<RelayField>())
                .then(attribute_to::<RelayField>()),
        ))
        .then(handle_effect_at::<SinkField>())
        .finish::<Machine, str>();
}
