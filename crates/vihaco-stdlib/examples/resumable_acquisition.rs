// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Acquire a sample, wait for validation, then resolve its calibration in the image.
//!
//! cargo run -p vihaco-stdlib --example resumable_acquisition

use std::{
    cell::RefCell,
    collections::VecDeque,
    future::{Future, ready},
    pin::Pin,
    rc::Rc,
    task::{Context, Poll, Waker},
};

use eyre::{Result, eyre};
use vihaco_abi::{Type, Value};
use vihaco_module::module::{FunctionInfo, LocalModule, Signature};
use vihaco_runtime::{
    Apply, AsyncExecute, AsyncReusableMessageRecipe, Dispatch, Execute, HandleEffect,
    HasInstructionSet, ReusableMessageRecipe, Step, component, composite, dialect, field,
    route::{
        AsyncSlot, RoutePoll, RouteTicket, WorkHandle, async_prepare_message_at, await_work,
        execute_async_instruction_at, handle_effect_at, step_graph,
    },
};
use vihaco_stdlib::{
    ExecutionState, Image,
    execution_state::{RouteIssue, RoutedProgram},
    program::program,
};

#[dialect]
mod capture {
    #[instruction]
    pub struct Acquire(pub u32);
}

struct Completion<T> {
    result: Option<Result<T>>,
    waker: Option<Waker>,
    closed: bool,
}

struct Sender<T>(Rc<RefCell<Completion<T>>>);
struct Receive<T>(Rc<RefCell<Completion<T>>>);

fn completion<T>() -> (Sender<T>, Receive<T>) {
    let state = Rc::new(RefCell::new(Completion {
        result: None,
        waker: None,
        closed: false,
    }));
    (Sender(Rc::clone(&state)), Receive(state))
}

impl<T> Sender<T> {
    fn complete(self, result: Result<T>) -> bool {
        let waker = {
            let mut state = self.0.borrow_mut();
            if state.closed {
                return false;
            }
            state.result = Some(result);
            state.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
        true
    }
}

impl<T> Future for Receive<T> {
    type Output = Result<T>;

    fn poll(self: Pin<&mut Self>, task: &mut Context<'_>) -> Poll<Self::Output> {
        let mut state = self.0.borrow_mut();
        match state.result.take() {
            Some(result) => Poll::Ready(result),
            None => {
                state.waker = Some(task.waker().clone());
                Poll::Pending
            }
        }
    }
}

impl<T> Drop for Receive<T> {
    fn drop(&mut self) {
        let mut state = self.0.borrow_mut();
        state.closed = true;
        state.waker = None;
        state.result = None;
    }
}

struct Reading {
    calibration_index: u32,
    sample: i64,
}

#[component]
#[instructions { capture }]
#[derive(Default)]
struct Sensor {
    acquisitions: usize,
    last_sample: Option<i64>,
}

impl AsyncExecute<capture::Acquire> for Sensor {
    type Message = Receive<i64>;
    type Effect = Reading;
    type Error = eyre::Report;

    async fn execute(
        &mut self,
        instruction: &capture::Acquire,
        receive: Self::Message,
    ) -> Result<Reading> {
        self.acquisitions += 1;
        Ok(Reading {
            calibration_index: instruction.0,
            sample: receive.await?,
        })
    }
}

impl Apply<Reading> for Sensor {
    type Effect = Reading;
    type Error = std::convert::Infallible;

    fn apply(&mut self, reading: Reading) -> Result<Reading, Self::Error> {
        self.last_sample = Some(reading.sample);
        Ok(reading)
    }
}

type SensorSlot = AsyncSlot<Sensor>;
use __vihaco_fields_Sensor as __vihaco_fields_SensorSlot;
use __vihaco_inventory_Sensor as __vihaco_inventory_SensorSlot;

struct Validation {
    receive: Receive<()>,
    reading: Reading,
}

impl WorkHandle for Validation {
    type Output = Reading;

    async fn wait(self) -> Result<Reading> {
        self.receive.await?;
        Ok(self.reading)
    }
}

#[derive(Default)]
struct Validator(VecDeque<Receive<()>>);

impl Apply<Reading> for Validator {
    type Effect = Validation;
    type Error = eyre::Report;

    fn apply(&mut self, reading: Reading) -> Result<Validation> {
        let receive = self
            .0
            .pop_front()
            .ok_or_else(|| eyre!("no validation queued"))?;
        Ok(Validation { receive, reading })
    }
}

#[composite]
#[derive(Default)]
struct Machine {
    #[device(0)]
    #[program]
    execution: vihaco_stdlib::ExecutionState,
    #[device(1)]
    sensor: SensorSlot,
    inputs: VecDeque<Receive<i64>>,
    validator: Validator,
    delivered: Vec<i64>,
}

type Instruction = <Machine as HasInstructionSet>::Runtime;
type Program = LocalModule<Instruction, Value, Type>;
type ExecutionField = field!(Machine::execution);
type SensorField = field!(Machine::sensor);
type ValidatorField = field!(Machine::validator);
type DeliveredField = field!(Machine::delivered);
type Loaded = RoutedProgram<Machine, Instruction>;

impl AsyncReusableMessageRecipe<Machine, SensorField, capture::Acquire, Program> for Receive<i64> {
    type Error = eyre::Report;

    fn prepare(
        machine: &mut Machine,
        _: &capture::Acquire,
        _: &Program,
    ) -> impl Future<Output = Result<Self>> + 'static {
        ready(
            machine
                .inputs
                .pop_front()
                .ok_or_else(|| eyre!("no acquisition queued")),
        )
    }
}

impl HandleEffect<SensorField, ValidatorField, Reading, Program> for Machine {
    type Effect = Validation;

    fn handle_effect(&mut self, reading: Reading, _: &Program) -> Result<Validation> {
        let reading = self.sensor.apply(reading)?;
        self.validator.apply(reading)
    }
}

impl HandleEffect<ValidatorField, DeliveredField, Reading, Program> for Machine {
    type Effect = ();

    fn handle_effect(&mut self, reading: Reading, module: &Program) -> Result<()> {
        let Some(Value::I64(calibration)) =
            module.constants.get(reading.calibration_index as usize)
        else {
            return Err(eyre!("invalid calibration constant"));
        };
        let calibrated = reading
            .sample
            .checked_add(*calibration)
            .ok_or_else(|| eyre!("calibrated sample overflow"))?;
        self.delivered.push(calibrated);
        Ok(())
    }
}

// The program's ordinary control instructions still use authored Steps.
impl<I> Step<ExecutionField, I, Program> for Machine
where
    ExecutionState: Execute<I, Effect = (), Error = eyre::Report>,
    <ExecutionState as Execute<I>>::Message:
        ReusableMessageRecipe<Machine, ExecutionField, I, Program>,
{
    fn step(&mut self, instruction: &I, module: &Program) -> Result<()> {
        let message = <ExecutionState as Execute<I>>::Message::prepare(self, instruction, module)?;
        self.execution.execute(instruction, message)
    }
}

impl Step<SensorField, capture::Acquire, Program> for Machine {
    fn step(&mut self, _: &capture::Acquire, _: &Program) -> Result<()> {
        Err(eyre!("acquisition requires the resumable runner"))
    }
}

fn acquisition(instruction: &Instruction) -> Option<&capture::Acquire> {
    match instruction {
        Instruction::V_sensor__capture__Acquire(acquire) => Some(acquire),
        _ => None,
    }
}

fn dispatch(machine: &mut Machine, issue: RouteIssue<'_, '_, Machine, Instruction>) -> Result<()> {
    if acquisition(issue.instruction()).is_some() {
        let route = step_graph::<capture::Acquire>()
            .begin(async_prepare_message_at::<SensorField, Receive<i64>>())
            .then(execute_async_instruction_at::<SensorField>())
            .then(handle_effect_at::<ValidatorField>())
            .then(await_work())
            .then(handle_effect_at::<DeliveredField>())
            .finish::<Machine, Program>();
        issue.start(machine, &route, acquisition)
    } else {
        machine.dispatch(issue.instruction(), issue.module())
    }
}

fn image(calibration: i64) -> Image<Instruction> {
    Image::new(Program {
        code: vec![
            Instruction::V_sensor__capture__Acquire(capture::Acquire(0)),
            Instruction::V_execution__program__Return(program::Return(0)),
        ],
        functions: vec![FunctionInfo {
            name: 0,
            signature: Signature {
                params: vec![],
                ret: vec![],
            },
            local_count: 0,
            start_address: 0,
            end_address: 2,
            file: 0,
        }],
        constants: vec![Value::I64(calibration)],
        strings: vec!["main".into()],
        main_function: Some(0),
        ..Default::default()
    })
}

fn ticket(status: RoutePoll) -> RouteTicket {
    let RoutePoll::Pending(ticket) = status else {
        panic!("expected a pending route");
    };
    ticket
}

fn main() -> Result<()> {
    let (sample, input) = completion();
    let (validated, validation) = completion();
    let machine = Machine {
        inputs: [input].into(),
        validator: Validator([validation].into()),
        ..Default::default()
    };
    let mut program = Loaded::new(image(2), machine);
    let mut task = Context::from_waker(Waker::noop());

    program.start(&[])?;
    let pending = ticket(program.issue(&mut task, dispatch)?);
    assert!(sample.complete(Ok(40)));
    assert_eq!(
        program.resume(pending, &mut task)?,
        RoutePoll::Pending(pending)
    );
    assert!(validated.complete(Ok(())));
    assert_eq!(program.resume(pending, &mut task)?, RoutePoll::Complete(()));
    assert_eq!(program.issue(&mut task, dispatch)?, RoutePoll::Complete(()));
    assert!(program.machine().execution.is_halted());
    println!("Calibrated samples: {:?}", program.machine().delivered);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        task::Wake,
    };

    use super::*;

    #[derive(Default)]
    struct Wakes(AtomicUsize);

    impl Wake for Wakes {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[test]
    fn two_waits_use_the_active_image_and_issue_only_once() -> Result<()> {
        let (sample, input) = completion();
        let (validated, validation) = completion();
        let mut program = Loaded::new(
            image(7),
            Machine {
                inputs: [input].into(),
                validator: Validator([validation].into()),
                ..Default::default()
            },
        );
        let wakes = Arc::new(Wakes::default());
        let waker = Waker::from(Arc::clone(&wakes));
        let mut task = Context::from_waker(&waker);

        program.start(&[])?;
        let pending = ticket(program.issue(&mut task, dispatch)?);
        assert_eq!(program.machine().execution.pc(), 0);
        assert!(program.machine().sensor.inspect(|_| ()).is_none());
        assert_eq!(
            program.issue(&mut task, |_, _| panic!("must not fetch"))?,
            RoutePoll::Pending(pending)
        );

        assert!(sample.complete(Ok(35)));
        assert_eq!(wakes.0.load(Ordering::Relaxed), 1);
        assert_eq!(
            program.resume(pending, &mut task)?,
            RoutePoll::Pending(pending)
        );
        assert_eq!(
            program
                .machine()
                .sensor
                .inspect(|sensor| sensor.acquisitions),
            Some(1)
        );
        assert_eq!(program.machine().execution.pc(), 0);
        assert_eq!(
            program
                .machine()
                .sensor
                .inspect(|sensor| sensor.last_sample),
            Some(Some(35))
        );
        assert!(program.machine().delivered.is_empty());

        assert!(validated.complete(Ok(())));
        assert_eq!(wakes.0.load(Ordering::Relaxed), 2);
        assert_eq!(program.resume(pending, &mut task)?, RoutePoll::Complete(()));
        assert_eq!(program.machine().delivered, [42]);
        assert_eq!(program.machine().execution.pc(), 1);
        assert_eq!(program.issue(&mut task, dispatch)?, RoutePoll::Complete(()));
        assert!(program.machine().execution.is_halted());
        Ok(())
    }

    #[test]
    fn a_failed_acquisition_returns_the_lease_and_faults_the_instruction() -> Result<()> {
        let (sample, input) = completion();
        let mut program = Loaded::new(
            image(1),
            Machine {
                inputs: [input].into(),
                ..Default::default()
            },
        );
        let mut task = Context::from_waker(Waker::noop());
        program.start(&[])?;
        let pending = ticket(program.issue(&mut task, dispatch)?);

        assert!(sample.complete(Err(eyre!("capture failed"))));
        assert_eq!(
            program.resume(pending, &mut task).unwrap_err().to_string(),
            "capture failed"
        );
        assert_eq!(
            program
                .machine()
                .sensor
                .inspect(|sensor| sensor.acquisitions),
            Some(1)
        );
        assert_eq!(program.machine().execution.pc(), 0);
        assert!(
            program
                .issue(&mut task, |_, _| panic!("faulted instruction"))
                .is_err()
        );
        assert_eq!(program.resume(pending, &mut task)?, RoutePoll::Stale);
        Ok(())
    }

    #[test]
    fn replacing_a_parked_image_drops_the_lease_and_rejects_old_results() -> Result<()> {
        let (old_sample, old_input) = completion();
        let (sample, input) = completion();
        let (validated, validation) = completion();
        let mut program = Loaded::new(
            image(100),
            Machine {
                inputs: [old_input, input].into(),
                validator: Validator([validation].into()),
                ..Default::default()
            },
        );
        let mut task = Context::from_waker(Waker::noop());
        program.start(&[])?;
        let old_ticket = ticket(program.issue(&mut task, dispatch)?);

        program.replace_image(image(2))?;
        assert_eq!(
            program
                .machine()
                .sensor
                .inspect(|sensor| sensor.acquisitions),
            Some(1)
        );
        program.start(&[])?;
        let new_ticket = ticket(program.issue(&mut task, dispatch)?);
        assert_ne!(old_ticket, new_ticket);
        assert!(!old_sample.complete(Ok(99)));
        assert_eq!(program.resume(old_ticket, &mut task)?, RoutePoll::Stale);
        assert_eq!(program.machine().execution.pc(), 0);

        assert!(sample.complete(Ok(40)));
        assert_eq!(
            program.resume(new_ticket, &mut task)?,
            RoutePoll::Pending(new_ticket)
        );
        assert!(validated.complete(Ok(())));
        assert_eq!(
            program.resume(new_ticket, &mut task)?,
            RoutePoll::Complete(())
        );
        assert_eq!(program.machine().delivered, [42]);
        assert_eq!(
            program
                .machine()
                .sensor
                .inspect(|sensor| sensor.acquisitions),
            Some(2)
        );
        Ok(())
    }
}
