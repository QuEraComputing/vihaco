// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! The backend owns the clock, playback claims, mailboxes, and pending routes.

mod realtime;
pub(crate) use realtime::run as run_realtime;

use std::{
    collections::VecDeque,
    future::poll_fn,
    pin::pin,
    rc::Rc,
    sync::{Arc, Mutex, MutexGuard},
    task::{Poll, Waker},
    thread::ThreadId,
    time::Duration,
};

use tokio::{sync::Notify, time::Instant};
use vihaco_runtime::{
    HasProgram,
    eyre::{Result, ensure, eyre},
    instruction_pat,
    route::WorkHandle,
};
use vihaco_stdlib::{
    Image, Loadable,
    clock::GlobalTick,
    execution_state::fetch_instruction,
    route_builder::AsyncRoutes,
    simulation::{
        LamportClock, LamportTime, SimClock, Simulator, Stamped, StepOutcome, Task, Timed,
    },
};

use crate::{
    machine::{Instruction, Machine},
    port::{Reply, Sample, Stream},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    Started(Stream, ThreadId),
    Accepted { start: u64, end: u64 },
    Mark,
    Sample(u64),
    SampleRead(u64),
    ReplySent(u64),
    ReplyRead(u64),
    Issued(Stream, u32),
    Deferred(Stream, u32),
    Retired(Stream, u32),
    Halted(Stream),
    PlaybackFinished,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Trace {
    pub(crate) tick: u64,
    pub(crate) event: Event,
    pub(crate) lamport: Option<LamportTime>,
}

/// This mailbox has one receive instruction in flight at a time.
struct Inbox<T> {
    queue: VecDeque<Stamped<T>>,
    waiter: Option<Waker>,
}

impl<T> Default for Inbox<T> {
    fn default() -> Self {
        Self {
            queue: VecDeque::new(),
            waiter: None,
        }
    }
}

impl<T> Inbox<T> {
    fn park<R>(&mut self, waker: &Waker, progress: &Notify) -> Poll<R> {
        if self.waiter.replace(waker.clone()).is_none() {
            progress.notify_one();
        }
        Poll::Pending
    }

    fn send(&mut self, value: Stamped<T>) -> Option<Waker> {
        self.queue.push_back(value);
        self.waiter.take()
    }
}

pub(crate) struct Receive<T> {
    device: Arc<Device>,
    inbox: fn(&mut DeviceState) -> &mut Inbox<T>,
    receiver: fn(&mut DeviceState) -> &mut LamportClock,
    received: fn(&T) -> Event,
    clock: Rc<PlaybackClock>,
}

impl<T> Receive<T> {
    /// Each inbox has one consumer. Admission observes the word and leaves it queued.
    async fn wait_until_ready(&self) {
        poll_fn(|cx| {
            let mut device = self.device.state();
            let inbox = (self.inbox)(&mut device);
            if !inbox.queue.is_empty() {
                return Poll::Ready(());
            }
            inbox.park(cx.waker(), &self.device.progress)
        })
        .await
    }
}

impl<T> WorkHandle for Receive<T> {
    type Output = T;

    async fn wait(self) -> Result<T> {
        poll_fn(|cx| {
            let mut device = self.device.state();
            let inbox = (self.inbox)(&mut device);
            let Some(Stamped { value, time }) = inbox.queue.pop_front() else {
                return inbox.park(cx.waker(), &self.device.progress);
            };
            let observed = (self.receiver)(&mut device).observe(time)?;
            device.record_causal(&self.clock, (self.received)(&value), observed);
            Poll::Ready(Ok(value))
        })
        .await
    }
}

impl<T> Drop for Receive<T> {
    fn drop(&mut self) {
        let waiter = (self.inbox)(&mut self.device.state()).waiter.take();
        drop(waiter);
    }
}

pub(crate) struct After<T> {
    clock: Rc<PlaybackClock>,
    deadline: Duration,
    value: T,
}

impl<T> WorkHandle for After<T> {
    type Output = T;

    async fn wait(self) -> Result<T> {
        self.clock.sleep_until(self.deadline).await?;
        Ok(self.value)
    }
}

const SAMPLE_PERIOD: Duration = Duration::from_millis(10);

enum PlaybackClock {
    Simulated(SimClock),
    Realtime(Instant),
}

impl PlaybackClock {
    fn now(&self) -> Duration {
        match self {
            Self::Simulated(clock) => Duration::from_millis(clock.now().0),
            Self::Realtime(epoch) => epoch.elapsed(),
        }
    }

    async fn sleep_until(&self, deadline: Duration) -> Result<()> {
        match self {
            Self::Simulated(clock) => clock.sleep_until(GlobalTick(milliseconds(deadline))).await,
            Self::Realtime(epoch) => {
                let instant = epoch
                    .checked_add(deadline)
                    .ok_or_else(|| eyre!("wall-clock deadline overflow"))?;
                tokio::time::sleep_until(instant).await;
            }
        }
        Ok(())
    }
}

fn milliseconds(elapsed: Duration) -> u64 {
    u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
}

struct Claim {
    sample: u64,
    next: Duration,
    end: Duration,
    accepted_at: LamportTime,
}

#[derive(Default)]
struct Device {
    state: Mutex<DeviceState>,
    progress: Notify,
}

#[derive(Default)]
struct DeviceState {
    claims: VecDeque<Claim>,
    samples: Inbox<Sample>,
    replies: Inbox<Reply>,
    trace: Vec<Trace>,
    requester: LamportClock,
    worker: LamportClock,
    playback: LamportClock,
}

impl Device {
    fn state(&self) -> MutexGuard<'_, DeviceState> {
        // The state remains accessible for cancellation if a worker panics.
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }
}

impl DeviceState {
    fn record(&mut self, clock: &PlaybackClock, event: Event) {
        self.push_trace(clock, event, None);
    }

    fn record_causal(&mut self, clock: &PlaybackClock, event: Event, lamport: LamportTime) {
        self.push_trace(clock, event, Some(lamport));
    }

    fn push_trace(&mut self, clock: &PlaybackClock, event: Event, lamport: Option<LamportTime>) {
        self.trace.push(Trace {
            tick: milliseconds(clock.now()),
            event,
            lamport,
        });
    }

    fn next_playback(&self) -> Option<Duration> {
        self.claims.front().map(|claim| claim.next)
    }
}

pub(crate) struct Backend {
    clock: Rc<PlaybackClock>,
    device: Arc<Device>,
}

impl Backend {
    pub(crate) fn new() -> Self {
        Self::with_clock(
            PlaybackClock::Simulated(SimClock::default()),
            Arc::default(),
        )
    }

    fn with_clock(clock: PlaybackClock, device: Arc<Device>) -> Self {
        Self {
            clock: Rc::new(clock),
            device,
        }
    }

    pub(crate) fn trace(&self) -> Vec<Trace> {
        self.device.state().trace.clone()
    }

    pub(crate) fn record(&self, event: Event) {
        self.device.state().record(&self.clock, event);
    }

    pub(crate) fn accept(&self, duration: u64, sample: u64) -> Result<()> {
        ensure!(duration > 0, "playback duration must be positive");
        let duration = Duration::from_millis(duration);
        {
            let mut device = self.device.state();
            let now = self.clock.now();
            let start = device.claims.back().map_or(now, |claim| now.max(claim.end));
            let end = self.deadline(start, duration, "playback deadline overflow")?;
            let accepted_at = device.requester.tick()?;
            device.claims.push_back(Claim {
                sample,
                next: start + SAMPLE_PERIOD.min(duration),
                end,
                accepted_at,
            });
            device.record_causal(
                &self.clock,
                Event::Accepted {
                    start: milliseconds(start),
                    end: milliseconds(end),
                },
                accepted_at,
            );
        }
        self.device.progress.notify_one();
        Ok(())
    }

    pub(crate) fn receive_sample(&self) -> Receive<Sample> {
        Receive {
            device: self.device.clone(),
            inbox: |device| &mut device.samples,
            receiver: |device| &mut device.worker,
            received: |sample| Event::SampleRead(sample.0),
            clock: self.clock.clone(),
        }
    }

    pub(crate) fn receive_reply(&self) -> Receive<Reply> {
        Receive {
            device: self.device.clone(),
            inbox: |device| &mut device.replies,
            receiver: |device| &mut device.requester,
            received: |reply| Event::ReplyRead(reply.0),
            clock: self.clock.clone(),
        }
    }

    pub(crate) fn send_reply(&self, value: u64) -> Result<()> {
        let waiter = {
            let mut device = self.device.state();
            let time = device.worker.tick()?;
            device.record_causal(&self.clock, Event::ReplySent(value), time);
            device.replies.send(Stamped {
                time,
                value: Reply(value),
            })
        };
        if let Some(waiter) = waiter {
            waiter.wake();
        }
        Ok(())
    }

    pub(crate) fn after<T>(&self, ticks: u64, value: T) -> Result<After<T>> {
        let deadline = self.deadline(
            self.clock.now(),
            Duration::from_millis(ticks),
            "operation deadline overflow",
        )?;
        Ok(After {
            clock: self.clock.clone(),
            deadline,
            value,
        })
    }

    fn deadline(&self, start: Duration, delay: Duration, message: &str) -> Result<Duration> {
        start
            .checked_add(delay)
            .filter(|&deadline| {
                deadline <= Duration::from_millis(u64::MAX)
                    && match self.clock.as_ref() {
                        PlaybackClock::Simulated(_) => true,
                        PlaybackClock::Realtime(epoch) => epoch.checked_add(deadline).is_some(),
                    }
            })
            .ok_or_else(|| eyre!("{message}"))
    }

    fn deliver_playback(&self, deadline: Duration) -> Result<()> {
        let waiter = {
            let device = &mut *self.device.state();
            let Some(claim) = device
                .claims
                .front_mut()
                .filter(|claim| claim.next == deadline)
            else {
                return Ok(());
            };
            let time = device.playback.observe(claim.accepted_at)?;
            if deadline == claim.end {
                device.claims.pop_front();
                device.record_causal(&self.clock, Event::PlaybackFinished, time);
                None
            } else {
                let sample = claim.sample;
                claim.next = deadline + SAMPLE_PERIOD.min(claim.end - deadline);
                device.record_causal(&self.clock, Event::Sample(sample), time);
                device.samples.send(Stamped {
                    time,
                    value: Sample(sample),
                })
            }
        };
        if let Some(waiter) = waiter {
            waiter.wake();
        }
        Ok(())
    }

    pub(crate) fn run(&self, [requester, worker]: [Image<Instruction>; 2]) -> Result<()> {
        let PlaybackClock::Simulated(clock) = self.clock.as_ref() else {
            return Err(eyre!("the simulated driver requires a simulated clock"));
        };
        let requester = pin!(self.run_stream(Stream::Requester, requester));
        let worker = pin!(self.run_stream(Stream::Worker, worker));
        let mut simulation =
            Simulator::new(clock.clone()).stepwise([Task::new(requester), Task::new(worker)]);
        loop {
            let playback_event = self.device.state().next_playback().map(|deadline| Timed {
                at: GlobalTick(milliseconds(deadline)),
                event: deadline,
            });
            if matches!(
                simulation.step(playback_event, |event| self.deliver_playback(event.event))?,
                StepOutcome::Finished
            ) {
                return Ok(());
            }
        }
    }

    async fn run_stream(&self, stream: Stream, image: Image<Instruction>) -> Result<()> {
        let mut loaded = Loadable::new(image, Machine::new(stream));
        loaded.start(&[])?;
        let (image, machine) = loaded.parts_mut();
        loop {
            let pc = machine.program().pc();
            let (needs_reply, run) = prepare(&image.module, machine, stream)?;
            if needs_reply {
                self.receive_reply().wait_until_ready().await;
            }
            self.issue(stream, pc, machine, run).await?;
            if machine.program().is_halted() {
                self.record(Event::Halted(stream));
                return Ok(());
            }
            yield_turn().await;
        }
    }

    pub(crate) async fn issue(
        &self,
        stream: Stream,
        pc: u32,
        machine: &mut Machine,
        run: impl AsyncFnOnce(&mut Machine, &Backend) -> Result<()>,
    ) -> Result<()> {
        self.record(Event::Issued(stream, pc));
        let mut invocation = pin!(run(machine, self));
        let mut first_poll = true;
        poll_fn(|cx| {
            let result = invocation.as_mut().poll(cx);
            if first_poll && result.is_pending() {
                self.record(Event::Deferred(stream, pc));
            }
            first_poll = false;
            result
        })
        .await?;
        self.record(Event::Retired(stream, pc));
        Ok(())
    }
}

/// The callable borrows only the program. Keeping the fetch temporary inside
/// this synchronous helper ends its lifetime before the admission await.
fn prepare<'a>(
    program: &'a crate::machine::Program,
    machine: &Machine,
    stream: Stream,
) -> Result<(
    bool,
    impl AsyncFnOnce(&mut Machine, &Backend) -> Result<()> + use<'a>,
)> {
    let fetched = fetch_instruction(program, machine, None)?;
    let needs_reply = stream == Stream::Requester
        && matches!(
            fetched.instruction(),
            instruction_pat!(port::playback::Recv(_) in Instruction)
        );
    Ok((
        needs_reply,
        crate::bindings::complete().lookup_async(fetched, ()),
    ))
}

async fn yield_turn() {
    let mut yielded = false;
    poll_fn(|cx| {
        if yielded {
            Poll::Ready(())
        } else {
            yielded = true;
            cx.waker().wake_by_ref();
            Poll::Pending
        }
    })
    .await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use vihaco_stdlib::simulation::TaskStatus;

    #[test]
    fn eligible_receive_and_halt_each_retire_in_their_issue_turn() -> Result<()> {
        use Event::{Halted, Issued, ReplyRead, ReplySent, Retired};
        let source = crate::PLAYBACK
            .replace("    port::playback::play 30, 42\n", "")
            .replace("    port::playback::mark\n", "");
        let [image, _] = crate::program::load(&source)?;
        let simulator = Simulator::default();
        let backend =
            Backend::with_clock(PlaybackClock::Simulated(simulator.clock()), Arc::default());
        let stream = Stream::Requester;
        let task = pin!(backend.run_stream(stream, image));
        let mut simulation = simulator.stepwise([Task::new(task)]);
        let mut step = || simulation.step(None::<Timed<()>>, |_| Ok(()));

        assert!(matches!(
            step()?,
            StepOutcome::Polled {
                status: TaskStatus::Parked,
                ..
            }
        ));
        assert!(backend.trace().is_empty());
        backend.send_reply(42)?;
        assert!(matches!(
            step()?,
            StepOutcome::Polled {
                status: TaskStatus::Runnable,
                ..
            }
        ));
        let events = || {
            backend
                .trace()
                .into_iter()
                .map(|entry| entry.event)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            events(),
            [
                ReplySent(42),
                Issued(stream, 0),
                ReplyRead(42),
                Retired(stream, 0)
            ]
        );

        assert!(matches!(
            step()?,
            StepOutcome::Polled {
                status: TaskStatus::Finished,
                ..
            }
        ));
        assert_eq!(
            &events()[4..],
            [Issued(stream, 1), Retired(stream, 1), Halted(stream)]
        );
        Ok(())
    }
}
