// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Role precedence applies only among runnable tasks at the earliest tick.
use super::{SimClock, Simulator, Task, TaskId, TaskStatus, TimerId};
use crate::clock::GlobalTick;
use eyre::{Result, ensure};
use std::{cell::Cell, pin::Pin, rc::Rc};

/// A partial order among roles eligible at the same virtual tick.
pub struct TaskOrder<R> {
    roles: Vec<R>,
    before: Vec<Vec<bool>>,
}

impl<R: Copy + Eq> TaskOrder<R> {
    /// Create a role order from predecessor/successor pairs. Cycles return an error.
    pub fn new(edges: impl IntoIterator<Item = (R, R)>) -> Result<Self> {
        let mut roles = Vec::new();
        let mut indices = Vec::new();
        for (first, second) in edges {
            let pair = [first, second].map(|role| {
                if let Some(i) = roles.iter().position(|r| *r == role) {
                    return i;
                }
                roles.push(role);
                roles.len() - 1
            });
            indices.push(pair);
        }
        let n = roles.len();
        let mut before = vec![vec![false; n]; n];
        for [i, j] in indices {
            before[i][j] = true;
        }
        for k in 0..n {
            let successors = before[k].clone();
            for row in &mut before {
                if row[k] {
                    for (reachable, via_k) in row.iter_mut().zip(&successors) {
                        *reachable |= *via_k;
                    }
                }
            }
        }
        ensure!(
            !(0..n).any(|i| before[i][i]),
            "task precedence contains a cycle"
        );
        Ok(Self { roles, before })
    }
    fn precedes(&self, a: R, b: R) -> bool {
        let index = |role| self.roles.iter().position(|r| *r == role);
        match (index(a), index(b)) {
            (Some(i), Some(j)) => self.before[i][j],
            _ => false,
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
/// One observable scheduling decision.
pub enum TaskAction<R, O = ()> {
    Timer {
        at: GlobalTick,
        id: TimerId,
    },
    Poll {
        at: GlobalTick,
        task: TaskId,
        role: R,
        status: TaskStatus,
    },
    Turn {
        at: GlobalTick,
        role: R,
        output: O,
    },
    /// Controlled tasks are registered and no timer or task can advance.
    Idle,
    /// All tasks in a future-only simulation have finished.
    Finished,
}

/// Owner-local permission to replace one registered task's next turn.
/// Dispatch consumes the deadline before executing the turn.
#[derive(Clone)]
pub struct Readiness {
    clock: SimClock,
    at: Rc<Cell<Option<GlobalTick>>>,
}
impl Readiness {
    /// Arm or replace the next turn. A deadline before the current tick returns an error.
    pub fn ready_at(&self, at: GlobalTick) -> Result<()> {
        ensure!(at >= self.clock.now(), "task deadline is in the past");
        self.at.set(Some(at));
        Ok(())
    }
    /// Withdraw the current deadline. The handle can arm the task again.
    pub fn park(&self) {
        self.at.set(None);
    }
}

type Turn<C, O> = Box<dyn FnMut(&mut C, GlobalTick) -> Result<O>>;
type BoxFuture<'a> = Pin<Box<dyn Future<Output = Result<()>> + 'a>>;

enum Slot<F, C, O> {
    Future(Task<F>),
    Controlled {
        at: Rc<Cell<Option<GlobalTick>>>,
        run: Turn<C, O>,
    },
}

#[derive(Clone, Copy)]
enum Due {
    Timer(TimerId),
    Task(usize),
    TiedTasks,
}

impl<F: Future<Output = Result<()>> + Unpin, C, O> Slot<F, C, O> {
    fn ready_at(&self, now: GlobalTick) -> Option<GlobalTick> {
        match self {
            Self::Future(task) => task.is_runnable().then_some(task.not_before.max(now)),
            Self::Controlled { at, .. } => at.get().map(|deadline| deadline.max(now)),
        }
    }
}

/// An ordered simulation built from heterogeneous owner-local futures and controlled tasks.
pub type TaskSimulation<'a, R, C, O> = OrderedSimulation<R, BoxFuture<'a>, C, O>;

/// Registration for a fixed set of tasks sharing a virtual clock.
pub struct TaskSet<'a, R, C, O> {
    clock: SimClock,
    order: TaskOrder<R>,
    tasks: Vec<(R, Slot<BoxFuture<'a>, C, O>)>,
}
impl<'a, R: Copy + Eq, C, O> TaskSet<'a, R, C, O> {
    /// Register a parked handler. Each dispatch consumes its deadline before calling it.
    pub fn add_ready(
        &mut self,
        role: R,
        run: impl FnMut(&mut C, GlobalTick) -> Result<O> + 'static,
    ) -> Readiness {
        let at = Rc::new(Cell::new(None));
        self.tasks.push((
            role,
            Slot::Controlled {
                at: at.clone(),
                run: Box::new(run),
            },
        ));
        Readiness {
            clock: self.clock.clone(),
            at,
        }
    }
    /// Register a future for an initial poll at the current tick.
    pub fn add_future(&mut self, role: R, future: impl Future<Output = Result<()>> + 'a) {
        self.tasks
            .push((role, Slot::Future(Task::new(Box::pin(future)))));
    }
    /// Finish registration and return the driver.
    pub fn build(self) -> TaskSimulation<'a, R, C, O> {
        OrderedSimulation::from_slots(self.clock, self.order, self.tasks)
    }
}

/// A virtual-time driver with model-defined precedence and round-robin selection among eligible minimal roles.
pub struct OrderedSimulation<R, F, C = (), O = ()> {
    clock: SimClock,
    tasks: Vec<(R, Slot<F, C, O>)>,
    before: Vec<Vec<bool>>,
    ready: Vec<usize>,
    cursor: usize,
}

impl<R: Copy + Eq, F, C, O> OrderedSimulation<R, F, C, O> {
    fn from_slots(clock: SimClock, order: TaskOrder<R>, tasks: Vec<(R, Slot<F, C, O>)>) -> Self {
        let before = tasks
            .iter()
            .map(|(a, _)| tasks.iter().map(|(b, _)| order.precedes(*a, *b)).collect())
            .collect();
        Self {
            clock,
            before,
            ready: Vec::with_capacity(tasks.len()),
            tasks,
            cursor: 0,
        }
    }
}

impl Simulator {
    /// Begin registering futures and controlled tasks on this simulator’s clock.
    pub fn task_set<'a, R, C, O>(&self, order: TaskOrder<R>) -> TaskSet<'a, R, C, O> {
        TaskSet {
            clock: self.clock(),
            order,
            tasks: Vec::new(),
        }
    }

    /// Build an ordered driver from a homogeneous collection of future tasks.
    pub fn stepwise_with_order<R: Copy + Eq, F: Future<Output = Result<()>> + Unpin>(
        &self,
        order: TaskOrder<R>,
        tasks: impl IntoIterator<Item = (R, Task<F>)>,
    ) -> OrderedSimulation<R, F> {
        OrderedSimulation::from_slots(
            self.clock(),
            order,
            tasks
                .into_iter()
                .map(|(r, t)| (r, Slot::Future(t)))
                .collect(),
        )
    }
}
impl<R: Copy, F: Future<Output = Result<()>> + Unpin> OrderedSimulation<R, F> {
    /// Execute one action with unit model state and output.
    pub fn step(&mut self) -> Result<TaskAction<R>> {
        self.step_with_context(&mut ())
    }
}

impl<R: Copy, F: Future<Output = Result<()>> + Unpin, C, O> OrderedSimulation<R, F, C, O> {
    /// Earliest tick at which a timer can fire or a task can take a turn.
    /// Repeated queries leave time, task readiness, and tie-breaking order intact.
    pub fn next_tick(&self) -> Option<GlobalTick> {
        self.next_due().map(|(at, _)| at)
    }

    fn next_due(&self) -> Option<(GlobalTick, Due)> {
        let now = self.clock.now();
        let mut next = None;
        self.clock.timers(|id, deadline| {
            let at = deadline.max(now);
            if next.is_none_or(|(best, _)| at < best) {
                next = Some((at, Due::Timer(id)));
            }
        });
        for (index, (_, slot)) in self.tasks.iter().enumerate() {
            let Some(at) = slot.ready_at(now) else {
                continue;
            };
            match next {
                None => next = Some((at, Due::Task(index))),
                Some((best, _)) if at < best => next = Some((at, Due::Task(index))),
                Some((best, Due::Task(_))) if at == best => next = Some((at, Due::TiedTasks)),
                _ => {}
            }
        }
        next
    }

    /// Advance virtual time and execute one action against the supplied model state.
    pub fn step_with_context(&mut self, world: &mut C) -> Result<TaskAction<R, O>> {
        let Some((at, due)) = self.next_due() else {
            if self
                .tasks
                .iter()
                .any(|(_, task)| matches!(task, Slot::Controlled { .. }))
            {
                return Ok(TaskAction::Idle);
            }
            ensure!(
                self.tasks
                    .iter()
                    .all(|(_, t)| matches!(t, Slot::Future(f) if f.finished)),
                "tasks parked without a wakeup"
            );
            return Ok(TaskAction::Finished);
        };
        let n = self.tasks.len();
        let i = match due {
            Due::Timer(id) => {
                self.clock.advance_to(at);
                self.clock.fire(id);
                return Ok(TaskAction::Timer { at, id });
            }
            Due::Task(index) => index,
            Due::TiedTasks => {
                let now = self.clock.now();
                self.ready.clear();
                self.ready.extend(
                    (0..n)
                        .map(|offset| (self.cursor + offset) % n)
                        .filter(|&i| self.tasks[i].1.ready_at(now) == Some(at)),
                );
                *self
                    .ready
                    .iter()
                    .find(|&&i| !self.ready.iter().any(|&j| self.before[j][i]))
                    .expect("a finite nonempty DAG has a minimal element")
            }
        };
        self.clock.advance_to(at);
        self.cursor = (i + 1) % n;
        let (role, task) = &mut self.tasks[i];
        match task {
            Slot::Future(future) => Ok(TaskAction::Poll {
                at,
                task: TaskId(i),
                role: *role,
                status: future.poll()?,
            }),
            Slot::Controlled { at: deadline, run } => {
                deadline.set(None);
                Ok(TaskAction::Turn {
                    at,
                    role: *role,
                    output: run(world, at)?,
                })
            }
        }
    }
}

#[cfg(test)]
mod tests;
