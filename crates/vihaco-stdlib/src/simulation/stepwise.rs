// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use std::{
    pin::Pin,
    sync::{Arc, atomic::Ordering},
    task::{Context, Poll, Waker},
};

use eyre::{Result, ensure, eyre};

use super::{Notification, SimClock, Simulator, TimerId};
use crate::clock::GlobalTick;

/// A task's index in a stepwise simulation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskId(pub usize);

/// A task with its own wake notification.
pub struct Task<F> {
    future: F,
    notification: Arc<Notification>,
    waker: Waker,
    pub(super) not_before: GlobalTick,
    pub(super) finished: bool,
}

impl<F: Future<Output = Result<()>> + Unpin> Task<F> {
    /// Register a future. A pinned reference can keep the future in caller-owned storage.
    pub fn new(future: F) -> Self {
        let notification = Arc::new(Notification::default());
        notification.0.store(true, Ordering::Release);
        Self {
            future,
            waker: Waker::from(notification.clone()),
            notification,
            not_before: GlobalTick::ZERO,
            finished: false,
        }
    }

    /// Set the earliest tick when this task may next be polled.
    pub fn set_not_before(&mut self, at: GlobalTick) {
        self.not_before = at;
    }

    pub(super) fn is_runnable(&self) -> bool {
        !self.finished && self.notification.0.load(Ordering::Acquire)
    }

    pub(super) fn poll(&mut self) -> Result<TaskStatus> {
        self.notification.0.store(false, Ordering::Release);
        match Pin::new(&mut self.future).poll(&mut Context::from_waker(&self.waker)) {
            Poll::Ready(result) => {
                self.finished = true;
                result?;
                Ok(TaskStatus::Finished)
            }
            Poll::Pending if self.is_runnable() => Ok(TaskStatus::Runnable),
            Poll::Pending => Ok(TaskStatus::Parked),
        }
    }
}

/// A device event or scheduler action with a virtual timestamp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timed<T> {
    pub at: GlobalTick,
    pub event: T,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action<E> {
    Deliver(E),
    FireTimer(TimerId),
    PollTask(TaskId),
}

/// One action at the next eligible simulation tick.
pub type Candidate<E> = Timed<Action<E>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskStatus {
    Parked,
    Runnable,
    Finished,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepOutcome<E> {
    Delivered(Timed<E>),
    TimerFired(Timed<TimerId>),
    Polled {
        at: GlobalTick,
        task: TaskId,
        status: TaskStatus,
    },
    Finished,
}

/// A simulation that returns control after each task poll, timer or device event.
///
/// Use for tasks whose wakeups are controlled by this simulation.
pub struct Simulation<F, E> {
    clock: SimClock,
    tasks: Vec<Task<F>>,
    next_task: usize,
    candidates: Vec<Candidate<E>>,
}

impl Simulator {
    /// Start a stepwise driver using this simulator's clock.
    pub fn stepwise<F, E>(&self, tasks: impl IntoIterator<Item = Task<F>>) -> Simulation<F, E>
    where
        F: Future<Output = Result<()>> + Unpin,
    {
        Simulation {
            clock: self.clock(),
            tasks: tasks.into_iter().collect(),
            next_task: 0,
            candidates: Vec::new(),
        }
    }
}

impl<F: Future<Output = Result<()>> + Unpin, E: Copy> Simulation<F, E> {
    /// Access a registered task to update its timing bound between steps.
    pub fn task_mut(&mut self, id: TaskId) -> Option<&mut Task<F>> {
        self.tasks.get_mut(id.0)
    }

    /// Execute one action. The default policy prefers device events, then
    /// timers, then runnable tasks in round-robin order at each tick.
    ///
    /// # Errors
    /// Reports a parked simulation without events, a device event in the past,
    /// or an error from the selected task or device.
    pub fn step(
        &mut self,
        events: impl IntoIterator<Item = Timed<E>>,
        deliver: impl FnOnce(Timed<E>) -> Result<()>,
    ) -> Result<StepOutcome<E>> {
        self.step_with(events, |_| 0, deliver)
    }

    /// Execute one action selected by index from the eligible candidates at
    /// the earliest tick. Supply the currently eligible device events again
    /// after each decision. Their order breaks device ties under `step`.
    ///
    /// # Errors
    /// Also reports an out-of-range policy choice.
    pub fn step_with(
        &mut self,
        events: impl IntoIterator<Item = Timed<E>>,
        choose: impl FnOnce(&[Candidate<E>]) -> usize,
        deliver: impl FnOnce(Timed<E>) -> Result<()>,
    ) -> Result<StepOutcome<E>> {
        let now = self.clock.now();
        let candidates = &mut self.candidates;
        candidates.clear();
        for Timed { at, event } in events {
            ensure!(at >= now, "device event is in the past");
            candidates.push(Timed {
                at,
                event: Action::Deliver(event),
            });
        }
        self.clock.timers(|id, at| {
            candidates.push(Timed {
                at: at.max(now),
                event: Action::FireTimer(id),
            })
        });
        let task_count = self.tasks.len();
        for offset in 0..task_count {
            let index = (self.next_task + offset) % task_count;
            let task = &self.tasks[index];
            if task.is_runnable() {
                candidates.push(Timed {
                    at: task.not_before.max(now),
                    event: Action::PollTask(TaskId(index)),
                });
            }
        }

        let Some(earliest) = candidates.iter().map(|candidate| candidate.at).min() else {
            ensure!(
                self.tasks.iter().all(|task| task.finished),
                "simulation is parked with no scheduled event"
            );
            return Ok(StepOutcome::Finished);
        };
        candidates.retain(|candidate| candidate.at == earliest);
        let &Timed { at, event } = candidates
            .get(choose(candidates))
            .ok_or_else(|| eyre!("simulation policy selected an ineligible action"))?;

        self.clock.advance_to(at);
        match event {
            Action::Deliver(event) => {
                let event = Timed { at, event };
                deliver(event)?;
                Ok(StepOutcome::Delivered(event))
            }
            Action::FireTimer(event) => {
                self.clock.fire(event);
                Ok(StepOutcome::TimerFired(Timed { at, event }))
            }
            Action::PollTask(task) => {
                self.next_task = (task.0 + 1) % task_count;
                let status = self.tasks[task.0].poll()?;
                Ok(StepOutcome::Polled { at, task, status })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, pin::pin};

    use super::*;

    #[test]
    fn policy_can_poll_between_equal_time_events() -> Result<()> {
        let simulator = Simulator::default();
        let clock = simulator.clock();
        let observed = Cell::new(None);
        let delivered = Cell::new(0);
        let at = GlobalTick(5);
        let first = Timed { at, event: 1 };
        let second = Timed { at, event: 2 };
        let task = pin!(async {
            clock.sleep_until(at).await;
            observed.set(Some(delivered.get()));
            Ok(())
        });
        let deliver = |event: Timed<u8>| {
            delivered.set(event.event);
            Ok(())
        };
        let mut simulation = simulator.stepwise([Task::new(task)]);

        assert!(matches!(
            simulation.step([first, second], deliver)?,
            StepOutcome::Polled {
                status: TaskStatus::Parked,
                ..
            }
        ));
        assert_eq!(
            simulation.step([first, second], deliver)?,
            StepOutcome::Delivered(first)
        );
        assert_eq!(clock.next_deadline(), Some(at));
        assert!(matches!(
            simulation.step_with(
                [second],
                |choices| {
                    choices
                        .iter()
                        .position(|choice| matches!(choice.event, Action::FireTimer(_)))
                        .unwrap()
                },
                deliver
            )?,
            StepOutcome::TimerFired(_)
        ));
        assert!(matches!(
            simulation.step_with(
                [second],
                |choices| {
                    choices
                        .iter()
                        .position(|choice| matches!(choice.event, Action::PollTask(_)))
                        .unwrap()
                },
                deliver
            )?,
            StepOutcome::Polled {
                status: TaskStatus::Finished,
                ..
            }
        ));
        assert_eq!(observed.get(), Some(1));
        assert_eq!(
            simulation.step([second], deliver)?,
            StepOutcome::Delivered(second)
        );
        assert_eq!(simulation.step([], deliver)?, StepOutcome::Finished);
        Ok(())
    }

    #[test]
    fn a_runnable_task_respects_its_bound() -> Result<()> {
        let simulator = Simulator::default();
        let clock = simulator.clock();
        let poll_at = GlobalTick(20);
        let task = pin!(async {
            assert_eq!(clock.now(), poll_at);
            Ok(())
        });
        let mut simulation = simulator.stepwise([Task::new(task)]);
        simulation
            .task_mut(TaskId(0))
            .unwrap()
            .set_not_before(poll_at);
        let device = Timed {
            at: GlobalTick(15),
            event: (),
        };
        assert_eq!(
            simulation.step([device], |_| Ok(()))?,
            StepOutcome::Delivered(device)
        );
        assert_eq!(
            simulation.step([], |_| unreachable!())?,
            StepOutcome::Polled {
                at: poll_at,
                task: TaskId(0),
                status: TaskStatus::Finished
            }
        );
        Ok(())
    }

    #[test]
    fn equal_time_timers_fire_in_separate_steps() -> Result<()> {
        let simulator = Simulator::default();
        let clock = simulator.clock();
        let deadline = GlobalTick(5);
        async fn sleep(clock: &SimClock, deadline: GlobalTick) -> Result<()> {
            clock.sleep_until(deadline).await;
            Ok(())
        }
        let first = pin!(sleep(&clock, deadline));
        let second = pin!(sleep(&clock, deadline));
        let mut simulation: Simulation<_, ()> =
            simulator.stepwise([Task::new(first), Task::new(second)]);
        let no_device = |_| unreachable!();

        for _ in 0..2 {
            assert!(matches!(
                simulation.step([], no_device)?,
                StepOutcome::Polled {
                    status: TaskStatus::Parked,
                    ..
                }
            ));
        }
        assert!(matches!(
            simulation.step([], no_device)?,
            StepOutcome::TimerFired(_)
        ));
        assert_eq!(clock.next_deadline(), Some(deadline));
        assert!(matches!(
            simulation.step([], no_device)?,
            StepOutcome::TimerFired(_)
        ));
        assert_eq!(clock.next_deadline(), None);
        Ok(())
    }
}
