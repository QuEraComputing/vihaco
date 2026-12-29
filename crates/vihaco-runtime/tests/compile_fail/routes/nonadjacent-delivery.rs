#![allow(unused_imports)]

#[path = "../../support/routes.rs"]
mod support;

use support::{CpuField, Issue, Machine, SinkField};
use vihaco_runtime::{NoMessage, route::*};

struct Bus;
impl Annotation for Bus { type Value = (); const VALUE: &'static () = &(); }

#[route(compile)]
fn unused() -> impl RouteDeclaration<Issue, Machine, str> {
    step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>())
        .then(execute_instruction_at::<CpuField>())
        .then(duplicate()
            .then_via(edge().annotate::<Bus>(), apply_effect_at::<SinkField>().after::<Valid>())
            .then(attribute_to::<CpuField>().then(apply_effect_at::<SinkField>().stage::<Valid>())))
}

fn main() {}
