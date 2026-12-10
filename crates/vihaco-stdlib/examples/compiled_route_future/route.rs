// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Machine author code. Declares only the logical route and its annotation.

use vihaco_runtime::{NoMessage, route::*};

use super::machine::{
    Calibrate, Machine, PublisherField, RecorderField, RunJob, ValidatorField, WorkerField,
};

pub(crate) struct OutputTransfer;

impl Annotation for OutputTransfer {
    type Value = &'static str;
    const VALUE: &'static Self::Value = &"output_transfer";
}

pub(crate) struct Validation;

impl Annotation for Validation {
    type Value = ();
    const VALUE: &'static () = &();
}

#[route(compile)]
pub(crate) fn run_job() -> impl RouteDeclaration<RunJob, Machine, ()> {
    step_graph::<RunJob>()
        .begin(prepare_message_at::<WorkerField, NoMessage>())
        .then(execute_instruction_at::<WorkerField>().named("submit"))
        .then(await_work().named("await"))
        .then(fork_join(
            duplicate()
                .then_via(
                    edge().named("to_publish").annotate::<OutputTransfer>(),
                    apply_effect_at::<PublisherField>()
                        .after::<ValidatedJob>()
                        .named("publish"),
                )
                .then(
                    apply_effect_at::<ValidatorField>()
                        .stage::<ValidatedJob>()
                        .annotate::<Validation>()
                        .named("validate"),
                ),
        ))
        .then(apply_effect_at::<RecorderField>().named("record"))
}

#[route(compile)]
#[vihaco(crate = ::vihaco_runtime)]
pub(crate) fn calibrate() -> impl RouteDeclaration<Calibrate, Machine, ()> {
    step_graph::<Calibrate>()
        .begin(prepare_message_at::<WorkerField, NoMessage>())
        .then(execute_instruction_at::<WorkerField>())
}
