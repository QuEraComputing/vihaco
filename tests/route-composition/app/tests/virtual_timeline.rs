// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use std::{cell::Cell, convert::Infallible, pin::Pin, rc::Rc};
use vihaco_abi::{Type, Value};
use vihaco_module::module::{FunctionInfo, LocalModule, Signature};
use vihaco_runtime::{
    Apply, Execute, HasInstructionSet, HasProgram, NoMessage, component, composite, dialect,
    eyre::Result, field, route::*,
};
use vihaco_stdlib::{
    ExecutionState, InstructionAdmission, InstructionStream, IssueEvent,
    clock::GlobalTick,
    route_builder::{AsyncRoutes, BuildRoutes},
    simulation::{SimClock, Simulator, StepOutcome, Task, TaskId, TaskStatus, Timer},
};

#[dialect]
mod ops {
    #[instruction]
    pub struct Write(pub u32);
}

#[derive(Default)]
struct Register {
    computed: Cell<u32>,
    published: Cell<u32>,
    dropped: Cell<u32>,
}

struct Payload(u32, Rc<Register>);

impl Drop for Payload {
    fn drop(&mut self) {
        self.1.dropped.set(self.1.dropped.get() + 1);
    }
}

#[component]
#[instructions {ops}]
struct Writer(Rc<Register>);

impl Execute<ops::Write> for Writer {
    type Effect = Payload;
    type Message = NoMessage;
    type Error = Infallible;
    fn execute(&mut self, instruction: &ops::Write, _: NoMessage) -> Result<Payload, Infallible> {
        self.0.computed.set(self.0.computed.get() + 1);
        Ok(Payload(instruction.0, self.0.clone()))
    }
}

struct Publisher;

impl Apply<Payload> for Publisher {
    type Effect = ();
    type Error = Infallible;
    fn apply(&mut self, payload: Payload) -> Result<(), Infallible> {
        payload.1.published.set(payload.0);
        Ok(())
    }
}

#[composite]
struct Machine {
    #[device(0)]
    writer: Writer,
    publisher: Publisher,
    state: ExecutionState,
}

impl InstructionAdmission<()> for Machine {}
impl HasProgram for Machine {
    type Program = ExecutionState;
    fn program(&self) -> &ExecutionState {
        &self.state
    }
    fn program_mut(&mut self) -> &mut ExecutionState {
        &mut self.state
    }
}

struct Validation;

struct OutputTransfer;

impl Annotation for Validation {
    type Value = ();
    const VALUE: &'static () = &();
}

impl Annotation for OutputTransfer {
    type Value = ();
    const VALUE: &'static () = &();
}
type Source = field!(Machine::writer);
type Sink = field!(Machine::publisher);

#[route(compile)]
fn write() -> impl RouteDeclaration<ops::Write, Machine, ()> {
    step_graph::<ops::Write>()
        .begin(prepare_message_at::<Source, NoMessage>())
        .then(execute_instruction_at::<Source>().annotate::<Validation>())
        .then_via(
            edge().annotate::<OutputTransfer>(),
            apply_effect_at::<Sink>(),
        )
}

struct Timing {
    clock: SimClock,
    stage: u64,
    edge: u64,
}

impl RoutePolicy for Timing {}
impl Admit<Validation> for Timing {
    type Wait<'a> = Timer<'a>;
    fn admit(&self) -> Timer<'_> {
        self.clock
            .sleep_until(GlobalTick(self.clock.now().0 + self.stage))
    }
}

impl Deliver<OutputTransfer> for Timing {
    type Wait<'a> = Timer<'a>;
    fn deliver(&self) -> Timer<'_> {
        self.clock
            .sleep_until(GlobalTick(self.clock.now().0 + self.edge))
    }
}

fn timeline(stage: u64, edge: u64, cancel: bool) -> Result<()> {
    let simulator = Simulator::default();
    let clock = simulator.clock();
    let timing = Timing {
        clock: clock.clone(),
        stage,
        edge,
    };
    let register = Rc::new(Register::default());
    let mut machine = Machine {
        writer: Writer(register.clone()),
        publisher: Publisher,
        state: ExecutionState::new(),
    };
    let program: LocalModule<<Machine as HasInstructionSet>::Runtime, Value, Type> = LocalModule {
        code: vec![Machine::instruction_at::<Source>().build(ops::Write(7))],
        main_function: Some(0),
        functions: vec![FunctionInfo {
            name: 0,
            signature: Signature {
                params: vec![],
                ret: vec![],
            },
            local_count: 0,
            start_address: 0,
            end_address: 1,
            file: 0,
        }],
        strings: vec!["main".into()],
        ..Default::default()
    };
    machine.state.start(&program, &[])?;
    let routes = Machine::routes()
        .add_context::<()>()
        .at(machine_routes::writer::ops::Write, write)
        .finish();
    let mut observations = Vec::new();
    let snapshot = Cell::new(None);
    {
        type Stream<'a> = Pin<Box<dyn Future<Output = Result<()>> + 'a>>;
        let writer: Stream<'_> = Box::pin(async {
            let mut stream = InstructionStream::new(&mut machine, &program);
            let result = stream
                .step_async(
                    &(),
                    |fetch| routes.lookup_async(fetch, &timing),
                    |event| observations.push((clock.now(), event)),
                )
                .await?;
            assert_eq!(result.pc, 0);
            Ok(())
        });
        let reader: Stream<'_> = Box::pin(async {
            snapshot.set(Some((
                clock.now().0,
                register.computed.get(),
                register.published.get(),
            )));
            Ok(())
        });
        let mut writer = Task::new(writer);
        writer.set_not_before(GlobalTick(10));
        let mut reader = Task::new(reader);
        reader.set_not_before(GlobalTick(12));
        let mut simulation = simulator.stepwise([writer, reader]);
        let mut deferred = 0;
        loop {
            match simulation.step([], |_: vihaco_stdlib::simulation::Timed<()>| Ok(()))? {
                StepOutcome::Polled {
                    at,
                    task: TaskId(0),
                    status: TaskStatus::Parked,
                } => {
                    assert_eq!(at, GlobalTick(10));
                    deferred += 1;
                }
                StepOutcome::Polled {
                    task: TaskId(1), ..
                } if cancel => break,
                StepOutcome::Finished => break,
                _ => {}
            }
        }
        assert_eq!(deferred, usize::from(stage + edge > 0));
    }
    let mut expected = vec![(GlobalTick(10), IssueEvent::Issued(0))];
    if stage + edge > 0 {
        expected.push((GlobalTick(10), IssueEvent::Deferred(0)));
    }
    assert_eq!(observations, expected);
    let delayed = stage + edge > 0;
    assert_eq!(
        snapshot.get(),
        Some((12, u32::from(stage == 0), if delayed { 0 } else { 7 }))
    );
    assert_eq!(clock.now().0, if cancel || !delayed { 12 } else { 15 });
    assert_eq!(clock.next_deadline(), None);
    assert_eq!(machine.state.pc(), u32::from(!cancel));
    assert_eq!(register.published.get(), if cancel { 0 } else { 7 });
    assert_eq!(register.dropped.get(), u32::from(!cancel || stage == 0));
    Ok(())
}

#[test]
fn reader_interleaves_with_stage_and_transfer() -> Result<()> {
    for (stage, edge) in [(5, 0), (0, 5), (0, 0)] {
        timeline(stage, edge, false)?;
    }
    Ok(())
}

#[test]
fn cancellation_drops_the_timer_and_any_in_flight_payload() -> Result<()> {
    timeline(5, 0, true)?;
    timeline(0, 5, true)
}

#[test]
fn synchronous_policies_publish_in_the_issuing_turn() -> Result<()> {
    use std::future::{Ready, ready};
    struct Trace(Cell<u32>);
    impl RoutePolicy for Trace {}
    impl Admit<Validation> for Trace {
        type Wait<'a> = Ready<()>;
        fn admit(&self) -> Ready<()> {
            assert_eq!(self.0.replace(1), 0);
            ready(())
        }
    }
    impl Deliver<OutputTransfer> for Trace {
        type Wait<'a> = Ready<()>;
        fn deliver(&self) -> Ready<()> {
            assert_eq!(self.0.replace(2), 1);
            ready(())
        }
    }
    let register = Rc::new(Register::default());
    let mut machine = Machine {
        writer: Writer(register.clone()),
        publisher: Publisher,
        state: ExecutionState::new(),
    };
    write().bind_sync(&ops::Write(3), &(), &())(&mut machine)?;
    assert_eq!(register.published.get(), 3);
    let trace = Trace(Cell::new(0));
    write().bind_sync(&ops::Write(5), &(), &trace)(&mut machine)?;
    assert_eq!(
        (
            trace.0.get(),
            register.published.get(),
            register.dropped.get()
        ),
        (2, 5, 2)
    );
    Ok(())
}
