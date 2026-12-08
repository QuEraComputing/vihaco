// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Timed policy and timer service for the simulated backend.

use std::{
    cell::{Cell, RefCell},
    future::poll_fn,
    rc::Rc,
    task::{Poll, Waker},
};

use vihaco_runtime::{
    eyre::{Result, eyre},
    route::{Annotation, RoutePolicy},
};

use crate::route::{OutputTransfer, Validation};

/// This backend interprets two annotation types as simulated delays.
pub(crate) struct Timing {
    clock: Rc<Clock>,
    validation_delay: u64,
    transfer_delay: u64,
}

impl Timing {
    pub(crate) fn new(clock: Rc<Clock>, validation_delay: u64, transfer_delay: u64) -> Self {
        Self {
            clock,
            validation_delay,
            transfer_delay,
        }
    }
}

impl RoutePolicy for Timing {
    async fn admit<A: Annotation>(&self) {
        if const { matches::<A, Validation>() } {
            self.clock.sleep(self.validation_delay).await;
        }
    }

    async fn deliver<A: Annotation>(&self) {
        if const { matches::<A, OutputTransfer>() } {
            self.clock.sleep(self.transfer_delay).await;
        }
    }
}

// Resolve the typed policy call at monomorphization. Const TypeId equality
// is unavailable on stable Rust.
const fn matches<A: Annotation, B: Annotation>() -> bool {
    let (Some(a), Some(b)) = (A::STATIC_KEY, B::STATIC_KEY) else {
        return false;
    };
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut index = 0;
    while index < a.len() {
        if a[index] != b[index] {
            return false;
        }
        index += 1;
    }
    true
}

#[derive(Default)]
pub(crate) struct Clock {
    now: Cell<u64>,
    timers: RefCell<Vec<Option<TimerEntry>>>,
}

struct TimerEntry {
    deadline: u64,
    waker: Option<Waker>,
}

impl Clock {
    pub(super) fn now(&self) -> u64 {
        self.now.get()
    }

    async fn sleep(&self, ticks: u64) {
        self.sleep_until(self.now().saturating_add(ticks)).await;
    }

    pub(super) async fn sleep_until(&self, deadline: u64) {
        let mut timer = Timer {
            clock: self,
            slot: None,
        };
        poll_fn(|cx| {
            if deadline <= self.now() {
                return Poll::Ready(());
            }
            let mut timers = self.timers.borrow_mut();
            let entry = TimerEntry {
                deadline,
                waker: Some(cx.waker().clone()),
            };
            if let Some(slot) = timer.slot {
                timers[slot] = Some(entry);
            } else {
                let slot = timers
                    .iter()
                    .position(Option::is_none)
                    .unwrap_or(timers.len());
                if slot == timers.len() {
                    timers.push(Some(entry));
                } else {
                    timers[slot] = Some(entry);
                }
                timer.slot = Some(slot);
            }
            Poll::Pending
        })
        .await;
    }

    pub(super) fn advance(&self) -> Result<()> {
        let (next, slots) = {
            let timers = self.timers.borrow();
            let next = timers
                .iter()
                .flatten()
                .filter(|timer| timer.waker.is_some())
                .map(|timer| timer.deadline)
                .min()
                .ok_or_else(|| eyre!("parked route has no scheduled event"))?;
            (next, timers.len())
        };
        self.now.set(next);
        for slot in 0..slots {
            let waker = self.timers.borrow_mut()[slot]
                .as_mut()
                .filter(|timer| timer.deadline == next)
                .and_then(|timer| timer.waker.take());
            if let Some(waker) = waker {
                waker.wake();
            }
        }
        Ok(())
    }
}

struct Timer<'a> {
    clock: &'a Clock,
    slot: Option<usize>,
}

impl Drop for Timer<'_> {
    fn drop(&mut self) {
        if let Some(slot) = self.slot {
            self.clock.timers.borrow_mut()[slot] = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::route::run_job;
    use vihaco_runtime::route::RouteDeclaration;

    #[test]
    fn dropping_a_wait_releases_its_timer() {
        use std::{pin::pin, task::Context};

        let clock = Clock::default();
        {
            let mut future = pin!(clock.sleep(5));
            let mut cx = Context::from_waker(Waker::noop());
            assert!(future.as_mut().poll(&mut cx).is_pending());
        }
        assert!(clock.advance().is_err());
        assert_eq!(clock.now(), 0);
    }

    #[test]
    fn inspection_reads_the_emitted_dependencies_and_annotations() -> Result<()> {
        use vihaco_runtime::route::ControlEdge;

        let declaration = run_job();
        let inspection = declaration.registered_topology();
        let topology = declaration.finish().compiled_topology();
        let publish = inspection.named_node("publish")?;
        let validate = inspection.named_node("validate")?;
        let transfer = inspection.named_edge("to_publish")?;

        assert_eq!(topology.nodes()[publish.0].site_name, Some("publish"));
        assert_eq!(topology.edges()[transfer.0].to, publish);
        assert_eq!(
            topology.control_prerequisites(publish).collect::<Vec<_>>(),
            [validate]
        );
        assert_eq!(
            inspection.control_edges()?,
            [ControlEdge {
                prerequisite: validate,
                dependent: publish,
            }]
        );
        assert_eq!(
            topology.edge_annotations(transfer).get::<OutputTransfer>(),
            Some(&"output_transfer")
        );
        assert_eq!(
            inspection.edges[transfer.0]
                .metadata
                .get::<OutputTransfer>(),
            Some(&"output_transfer")
        );
        Ok(())
    }
}
