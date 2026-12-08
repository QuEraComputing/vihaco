// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Machine author code. Defines the ISA, component hooks, and the Step handoff.

use std::{convert::Infallible, rc::Rc};

use vihaco_runtime::{
    Apply, Execute, HasInstructionSet, NoMessage, ReusableMessageRecipe, Step, component,
    composite, dialect,
    eyre::{Result, ensure},
    field,
    route::{RouteDeclaration, WorkHandle},
};

use vihaco_stdlib::ExecutionState;

use super::{
    backend::{
        ProgramContext,
        device::{Device, JobTicket},
    },
    route::{calibrate, run_job},
};

#[dialect]
#[vihaco(crate = ::vihaco_runtime)]
pub(crate) mod jobs {
    #[instruction]
    #[pattern = "'run_job $0"]
    pub struct RunJob(pub i64);

    #[instruction]
    #[pattern = "'calibrate $0"]
    pub struct Calibrate(pub i64);
}
pub(crate) use jobs::{Calibrate, RunJob};

impl WorkHandle for JobTicket {
    type Output = Sample;

    async fn wait(self) -> Result<Sample> {
        Ok(Sample(self.receive().await))
    }
}

#[component]
#[vihaco(crate = ::vihaco_runtime)]
#[instructions { jobs }]
pub(crate) struct Worker {
    device: Rc<Device>,
    submitted: u32,
    bias: i64,
}

impl Execute<RunJob> for Worker {
    type Message = NoMessage;
    type Effect = JobTicket;
    type Error = vihaco_runtime::eyre::Report;

    fn execute(&mut self, RunJob(sample): &RunJob, _: NoMessage) -> Result<JobTicket, Self::Error> {
        let adjusted = sample
            .checked_add(self.bias)
            .ok_or_else(|| vihaco_runtime::eyre::eyre!("sample and bias overflow"))?;
        self.submitted += 1;
        Ok(Device::submit(&self.device, adjusted))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Sample(i64);

impl Execute<Calibrate> for Worker {
    type Message = NoMessage;
    type Effect = ();
    type Error = Infallible;

    fn execute(&mut self, Calibrate(bias): &Calibrate, _: NoMessage) -> Result<(), Self::Error> {
        self.bias = *bias;
        Ok(())
    }
}
pub(crate) struct Published(u32);
pub(crate) struct Validated(i64);

#[derive(Default)]
pub(crate) struct Publisher(u32);

impl Apply<Sample> for Publisher {
    type Effect = Published;
    type Error = Infallible;

    fn apply(&mut self, _: Sample) -> Result<Published, Infallible> {
        self.0 += 1;
        Ok(Published(self.0))
    }
}

pub(crate) struct Validator;

impl Apply<Sample> for Validator {
    type Effect = Validated;
    type Error = vihaco_runtime::eyre::Report;

    fn apply(&mut self, Sample(value): Sample) -> Result<Validated> {
        ensure!(value >= 0, "rejected sample {value}");
        Ok(Validated(value))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Record {
    pub(crate) publication: u32,
    pub(crate) sample: i64,
}

#[derive(Default)]
pub(crate) struct Recorder(Vec<Record>);

impl Apply<(Published, Validated)> for Recorder {
    type Effect = Record;
    type Error = Infallible;

    fn apply(
        &mut self,
        (Published(publication), Validated(sample)): (Published, Validated),
    ) -> Result<Record, Infallible> {
        let record = Record {
            publication,
            sample,
        };
        self.0.push(record);
        Ok(record)
    }
}

#[composite]
#[vihaco(crate = ::vihaco_runtime)]
pub(crate) struct Machine {
    #[device(0)]
    #[program]
    execution: vihaco_stdlib::ExecutionState,
    #[device(1)]
    pub(crate) worker: Worker,
    pub(crate) publisher: Publisher,
    pub(crate) validator: Validator,
    pub(crate) recorder: Recorder,
}

pub(crate) type WorkerField = field!(Machine::worker);
pub(crate) type PublisherField = field!(Machine::publisher);
pub(crate) type ValidatorField = field!(Machine::validator);
pub(crate) type RecorderField = field!(Machine::recorder);

impl<T: vihaco_runtime::route::RoutePolicy>
    Step<WorkerField, RunJob, ProgramContext<'_, Instruction, T>> for Machine
{
    fn step(
        &mut self,
        instruction: &RunJob,
        context: &ProgramContext<'_, Instruction, T>,
    ) -> Result<()> {
        context
            .backend
            .run_route(run_job().finish(), self, instruction, &())
            .map(|_| ())
    }
}

impl<T: vihaco_runtime::route::RoutePolicy>
    Step<WorkerField, Calibrate, ProgramContext<'_, Instruction, T>> for Machine
{
    fn step(
        &mut self,
        instruction: &Calibrate,
        context: &ProgramContext<'_, Instruction, T>,
    ) -> Result<()> {
        context
            .backend
            .run_route(calibrate().finish(), self, instruction, &())
    }
}

type ProgramField = field!(Machine::execution);

impl<I, Message, T> Step<ProgramField, I, ProgramContext<'_, Instruction, T>> for Machine
where
    ExecutionState:
        Execute<I, Message = Message, Effect = (), Error = vihaco_runtime::eyre::Report>,
    Message: ReusableMessageRecipe<
            Self,
            ProgramField,
            I,
            vihaco_module::module::LocalModule<Instruction, vihaco_abi::Value, vihaco_abi::Type>,
        >,
{
    fn step(
        &mut self,
        instruction: &I,
        context: &ProgramContext<'_, Instruction, T>,
    ) -> Result<()> {
        let message = Message::prepare(self, instruction, context.module)?;
        self.execution.execute(instruction, message)
    }
}

pub(crate) type Instruction = <Machine as HasInstructionSet>::Runtime;
pub(crate) type Syntax = <Machine as HasInstructionSet>::Syntax;

impl Machine {
    pub(crate) fn new(device: &Rc<Device>) -> Self {
        Self {
            execution: ExecutionState::default(),
            worker: Worker {
                device: device.clone(),
                submitted: 0,
                bias: 0,
            },
            publisher: Publisher::default(),
            validator: Validator,
            recorder: Recorder::default(),
        }
    }

    pub(crate) fn records(&self) -> &[Record] {
        &self.recorder.0
    }

    pub(crate) fn submitted(&self) -> u32 {
        self.worker.submitted
    }

    pub(crate) fn published(&self) -> u32 {
        self.publisher.0
    }
}
