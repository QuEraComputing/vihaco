#[path = "../../support/routes.rs"]
mod support;

use support::{SinkField, Cpu, CpuField, Issue, Machine, Relay, Sink};
use vihaco_runtime::{NoMessage, route::*};

struct Prepared;

fn main() {
    let route = step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>().stage::<Prepared>())
        .then(execute_instruction_at::<CpuField>().after::<Prepared>())
        .then(apply_effect_at::<SinkField>())
        .finish::<Machine, str>();
    let mut machine = Machine { cpu: Cpu, relay: Relay, sink: Sink };
    let _ = route.run_inline(&mut machine, &Issue, "");
}
