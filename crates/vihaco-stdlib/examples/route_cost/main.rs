// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Paired release fixture for the compiled callable. Setting ROUTE_COST_HAND
//! selects the handwritten body at compile time in this same checked machine.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    future::{Future, poll_fn},
    hint::black_box,
    sync::atomic::{AtomicUsize, Ordering},
    task::{Context, Poll, Waker},
};
use vihaco_abi::{Type, Value};
use vihaco_module::module::{FunctionInfo, LocalModule, Signature};
use vihaco_runtime::{
    Apply, Execute, HasInstructionSet, NoMessage, ReusableMessageRecipe, Step, component,
    composite, dialect,
    eyre::{Result, ensure},
    field,
    route::*,
};
use vihaco_stdlib::{ExecutionState, Image, Loadable, program::program};

struct CountAlloc;
static ALLOCS: AtomicUsize = AtomicUsize::new(0);

// SAFETY: every request and release uses System with the caller's original
// layout. The counter allocates no storage and does not touch the pointer.
unsafe impl GlobalAlloc for CountAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}
#[global_allocator]
static ALLOCATOR: CountAlloc = CountAlloc;

#[dialect]
#[vihaco(crate = ::vihaco_runtime)]
mod ops {
    #[instruction]
    pub struct Send(pub u32);
}

#[component]
#[vihaco(crate = ::vihaco_runtime)]
#[instructions {ops}]
#[derive(Default)]
struct Device;

struct Reply(u32);

impl WorkHandle for Reply {
    type Output = u32;
    async fn wait(self) -> Result<u32> {
        let mut pending = self.0 == 1;
        poll_fn(|cx| {
            if std::mem::take(&mut pending) {
                cx.waker().wake_by_ref();
                Poll::Pending
            } else {
                Poll::Ready(())
            }
        })
        .await;
        ensure!(self.0 != 2, "device fault");
        Ok(self.0)
    }
}

impl Execute<ops::Send> for Device {
    type Message = NoMessage;
    type Effect = Reply;
    type Error = std::convert::Infallible;
    fn execute(&mut self, i: &ops::Send, _: NoMessage) -> Result<Reply, Self::Error> {
        Ok(Reply(i.0))
    }
}

#[derive(Default)]
struct Inbox(Vec<u32>);

impl Apply<Reply> for Inbox {
    type Effect = ();
    type Error = eyre::Report;

    fn apply(&mut self, reply: Reply) -> Result<()> {
        ensure!(reply.0 != 2, "device fault");
        self.0.push(reply.0);
        Ok(())
    }
}

impl Apply<u32> for Inbox {
    type Effect = ();
    type Error = std::convert::Infallible;
    fn apply(&mut self, v: u32) -> Result<(), Self::Error> {
        self.0.push(v);
        Ok(())
    }
}

#[composite]
#[vihaco(crate = ::vihaco_runtime)]
#[derive(Default)]
struct Machine {
    #[device(0)]
    #[program]
    state: vihaco_stdlib::ExecutionState,
    #[device(1)]
    device: Device,
    inbox: Inbox,
}
type Instruction = <Machine as HasInstructionSet>::Runtime;
type Program = LocalModule<Instruction, Value, Type>;
type StateField = field!(Machine::state);
type DeviceField = field!(Machine::device);
type InboxField = field!(Machine::inbox);

struct Handoff;

impl Annotation for Handoff {
    type Value = ();
    const VALUE: &'static () = &();
}

#[route(compile)]
#[vihaco(crate = ::vihaco_runtime)]
fn send() -> impl RouteDeclaration<ops::Send, Machine, Program> {
    step_graph::<ops::Send>()
        .begin(prepare_message_at::<DeviceField, NoMessage>())
        .then(execute_instruction_at::<DeviceField>())
        .then(await_work())
        .then_via(
            edge().annotate::<Handoff>(),
            apply_effect_at::<InboxField>().annotate::<Handoff>(),
        )
}

#[route(compile)]
#[vihaco(crate = ::vihaco_runtime)]
fn accept() -> impl RouteDeclaration<ops::Send, Machine, Program> {
    step_graph::<ops::Send>()
        .begin(prepare_message_at::<DeviceField, NoMessage>())
        .then(execute_instruction_at::<DeviceField>())
        .then(apply_effect_at::<InboxField>())
}

#[inline(never)]
#[unsafe(no_mangle)]
fn measured_sync(m: &mut Machine, i: &ops::Send, c: &Program) -> Result<()> {
    if option_env!("ROUTE_COST_HAND").is_some() {
        let message = <NoMessage as ReusableMessageRecipe<_, DeviceField, _, _>>::prepare(m, i, c)?;
        m.inbox.apply(m.device.execute(i, message)?)
    } else {
        accept().bind_sync(i, c, &())(m)
    }
}

static POLLS: AtomicUsize = AtomicUsize::new(0);
static FUTURE_SIZE: AtomicUsize = AtomicUsize::new(0);

#[inline(always)]
fn drive(f: impl Future<Output = Result<()>>) -> Result<()> {
    FUTURE_SIZE.store(std::mem::size_of_val(&f), Ordering::Relaxed);
    let mut f = std::pin::pin!(f);
    loop {
        POLLS.fetch_add(1, Ordering::Relaxed);
        // The fixture has one task. Every Pending return schedules its next
        // turn immediately; both bodies run under this same poll loop.
        if let Poll::Ready(result) = f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            return result;
        }
    }
}

#[inline(never)]
#[unsafe(no_mangle)]
fn measured_issue(m: &mut Machine, i: &ops::Send, c: &Program) -> Result<()> {
    if option_env!("ROUTE_COST_HAND").is_some() {
        let bound = async move |m: &mut Machine| -> Result<()> {
            let msg = <NoMessage as ReusableMessageRecipe<_, DeviceField, _, _>>::prepare(m, i, c)?;
            let value = WorkHandle::wait(m.device.execute(i, msg)?).await?;
            m.inbox.apply(value)?;
            Ok(())
        };
        drive(bound(m))
    } else {
        drive(send().bind_async(i, c, &())(m))
    }
}

impl Step<DeviceField, ops::Send, Program> for Machine {
    #[inline]
    fn step(&mut self, i: &ops::Send, c: &Program) -> Result<()> {
        measured_issue(self, i, c)
    }
}

impl<I> Step<StateField, I, Program> for Machine
where
    ExecutionState: Execute<I, Effect = (), Error = eyre::Report>,
    <ExecutionState as Execute<I>>::Message: ReusableMessageRecipe<Machine, StateField, I, Program>,
{
    fn step(&mut self, i: &I, c: &Program) -> Result<()> {
        let msg = <<ExecutionState as Execute<I>>::Message as ReusableMessageRecipe<
            _,
            StateField,
            _,
            _,
        >>::prepare(self, i, c)?;
        self.state.execute(i, msg)
    }
}

#[inline(never)]
#[unsafe(no_mangle)]
fn measured_dispatch(loaded: &mut Loadable<Image<Instruction>, Machine>) -> Result<()> {
    loaded.execute(&[])
}

fn main() -> Result<()> {
    let mut synchronous = Machine::default();
    let module = Program::default();
    measured_sync(&mut synchronous, black_box(&ops::Send(1)), &module)?;
    ensure!(measured_sync(&mut synchronous, black_box(&ops::Send(2)), &module).is_err());
    ensure!(synchronous.inbox.0 == [1]);
    for last in [1, 2] {
        let program = Program {
            code: vec![
                Instruction::V_device__ops__Send(ops::Send(0)),
                Instruction::V_device__ops__Send(ops::Send(black_box(last))),
                Instruction::V_state__program__Return(program::Return(0)),
            ],
            functions: vec![FunctionInfo {
                name: 0,
                signature: Signature {
                    params: vec![],
                    ret: vec![],
                },
                local_count: 0,
                start_address: 0,
                end_address: 3,
                file: 0,
            }],
            strings: vec!["main".into()],
            main_function: Some(0),
            ..Default::default()
        };
        let mut loaded = Loadable::new(Image::new(program), Machine::default());
        POLLS.store(0, Ordering::Relaxed);
        let start = ALLOCS.load(Ordering::Relaxed);
        let result = measured_dispatch(black_box(&mut loaded));
        let allocs = ALLOCS.load(Ordering::Relaxed) - start;
        let m = loaded.machine();
        ensure!(result.is_err() == (last == 2), "fault outcome");
        ensure!(
            m.inbox.0.as_slice() == if last == 2 { &[0][..] } else { &[0, 1][..] },
            "delivery order"
        );
        ensure!(
            m.state.pc() == if last == 2 { 1 } else { 2 },
            "retirement PC"
        );
        println!(
            "trace={:?} pc={} fault={:?} polls={} allocs={} future_bytes={}",
            m.inbox.0,
            m.state.pc(),
            result.err().map(|e| e.to_string()),
            POLLS.load(Ordering::Relaxed),
            allocs,
            FUTURE_SIZE.load(Ordering::Relaxed)
        );
    }
    Ok(())
}
