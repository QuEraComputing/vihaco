// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! An owner-local backend for running concrete route futures in virtual time.
//!
//! Register model-defined roles with [`Simulator::task_set`]. At the earliest
//! tick, due timers fire first, then [`TaskOrder`] resolves ties among tasks.
//!
//! ```
//! use vihaco_stdlib::clock::GlobalTick;
//! use vihaco_stdlib::simulation::{Simulator, TaskAction, TaskOrder};
//!
//! let mut tasks = Simulator::default().task_set(TaskOrder::new([("update", "read")])?);
//! let read = tasks.add_ready("read", |value: &mut u64, _| Ok(*value));
//! let update = tasks.add_ready("update", |value: &mut u64, _| {
//!     *value += 1;
//!     Ok(*value)
//! });
//! let mut driver = tasks.build();
//! let mut value = 0;
//! read.ready_at(GlobalTick(10))?;
//! update.ready_at(GlobalTick(10))?;
//! for role in ["update", "read"] {
//!     assert_eq!(driver.next_tick(), Some(GlobalTick(10)));
//!     assert_eq!(driver.step_with_context(&mut value)?,
//!         TaskAction::Turn { role, at: GlobalTick(10), output: 1 });
//! }
//! assert_eq!(driver.next_tick(), None);
//! assert_eq!(driver.step_with_context(&mut value)?, TaskAction::Idle);
//! # Ok::<(), eyre::Report>(())
//! ```

mod clock;
mod lamport;
mod ordered;
mod stepwise;

use std::{
    pin::pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll, Wake, Waker},
};

use eyre::{Result, ensure, eyre};

use crate::clock::GlobalTick;

pub use clock::{SimClock, Timer, TimerId};
pub use lamport::{LamportClock, LamportTime, Stamped};
pub use ordered::{OrderedSimulation, Readiness, TaskAction, TaskOrder, TaskSet, TaskSimulation};
pub use stepwise::{Action, Candidate, Simulation, StepOutcome, Task, TaskId, TaskStatus, Timed};

#[derive(Default)]
struct Notification(AtomicBool);

impl Wake for Notification {
    fn wake(self: Arc<Self>) {
        self.0.store(true, Ordering::Release);
    }
}

/// Drives a future and virtual events on its calling thread.
#[derive(Default)]
pub struct Simulator {
    clock: SimClock,
}

impl Simulator {
    /// Drive futures and devices that share this clock.
    pub fn new(clock: SimClock) -> Self {
        Self { clock }
    }

    /// Get a clock handle for waits in the simulated program or device.
    pub fn clock(&self) -> SimClock {
        self.clock.clone()
    }

    /// Run a future whose only external wakeups come from virtual timers.
    ///
    /// # Errors
    /// Returns an error if the future parks without a scheduled event.
    pub fn run<F: Future>(&self, future: F) -> Result<F::Output> {
        self.run_with_events(future, || None, |_| Ok(()))
    }

    /// Run a future with virtual timers and an optional external event source.
    ///
    /// At quiescence, advance to the earliest timer or device deadline.
    /// For equal deadlines, timers become ready and the device delivers its
    /// event before the future is polled again. The caller handles ordering
    /// among device events at the same tick.
    ///
    /// After delivery the device must consume its event or return an error.
    /// Use only when wakeups are controlled by this simulation.
    ///
    /// # Errors
    /// Returns an error if there is no scheduled event, the device reports an
    /// event in the past, or event delivery fails.
    pub fn run_with_events<F: Future>(
        &self,
        future: F,
        mut next_event: impl FnMut() -> Option<GlobalTick>,
        mut deliver: impl FnMut(GlobalTick) -> Result<()>,
    ) -> Result<F::Output> {
        let notification = Arc::new(Notification::default());
        let waker = Waker::from(notification.clone());
        let mut cx = Context::from_waker(&waker);
        let mut future = pin!(future);

        loop {
            notification.0.store(false, Ordering::Release);
            if let Poll::Ready(output) = future.as_mut().poll(&mut cx) {
                return Ok(output);
            }
            if notification.0.load(Ordering::Acquire) {
                continue;
            }
            let device = next_event();
            let next = self
                .clock
                .next_deadline()
                .into_iter()
                .chain(device)
                .min()
                .ok_or_else(|| eyre!("simulation is parked with no scheduled event"))?;
            ensure!(next >= self.clock.now(), "device event is in the past");
            self.clock.advance_to(next);
            self.clock.fire_due();
            if device == Some(next) {
                deliver(next)?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn cancelling_a_timer_removes_its_waker_and_deadline() -> Result<()> {
        let simulator = Simulator::default();
        let clock = simulator.clock();
        let notification = Arc::new(Notification::default());
        let waker = Waker::from(notification.clone());
        {
            let mut timer = pin!(clock.sleep_until(GlobalTick(3)));
            assert!(
                timer
                    .as_mut()
                    .poll(&mut Context::from_waker(&waker))
                    .is_pending()
            );
            assert_eq!(clock.next_deadline(), Some(GlobalTick(3)));
        }
        assert_eq!(clock.next_deadline(), None);
        simulator.run(clock.sleep_until(GlobalTick(7)))?;
        assert!(!notification.0.load(Ordering::Acquire));
        assert_eq!(clock.now(), GlobalTick(7));
        Ok(())
    }

    #[test]
    fn receiving_an_older_message_still_advances_the_local_clock() -> Result<()> {
        let mut receiver = LamportClock::default();
        assert_eq!(receiver.observe(LamportTime(12))?, LamportTime(13));
        assert_eq!(receiver.observe(LamportTime(4))?, LamportTime(14));
        assert!(receiver.observe(LamportTime(u64::MAX)).is_err());
        assert_eq!(receiver.tick()?, LamportTime(15));
        Ok(())
    }

    #[test]
    fn delivers_device_work_before_repolling_an_equal_time_timer() -> Result<()> {
        let simulator = Simulator::default();
        let clock = simulator.clock();
        let delivered = Cell::new(false);
        let deadline = GlobalTick(5);

        let observed = simulator.run_with_events(
            async {
                clock.sleep_until(deadline).await;
                delivered.get()
            },
            || (!delivered.get()).then_some(deadline),
            |tick| {
                assert_eq!(tick, deadline);
                assert_eq!(clock.now(), deadline);
                delivered.set(true);
                Ok(())
            },
        )?;
        assert!(observed);
        Ok(())
    }
}
