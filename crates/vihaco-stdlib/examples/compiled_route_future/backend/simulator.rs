// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Timed policy and timer service for the simulated backend.

use std::{
    cell::{Cell, RefCell},
    pin::Pin,
    rc::Rc,
    task::{Context, Poll, Waker},
};

use vihaco_runtime::{
    eyre::{Result, eyre},
    route::{Admit, Deliver},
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

impl vihaco_runtime::route::RoutePolicy for Timing {}

impl Admit<Validation> for Timing {
    type Wait<'a> = Timer<'a>;
    fn admit(&self) -> Timer<'_> {
        self.clock.sleep(self.validation_delay)
    }
}

impl Deliver<OutputTransfer> for Timing {
    type Wait<'a> = Timer<'a>;
    fn deliver(&self) -> Timer<'_> {
        self.clock.sleep(self.transfer_delay)
    }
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

    fn sleep(&self, ticks: u64) -> Timer<'_> {
        self.sleep_until(self.now().saturating_add(ticks))
    }

    pub(super) fn sleep_until(&self, deadline: u64) -> Timer<'_> {
        Timer {
            clock: self,
            deadline,
            slot: None,
        }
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

pub(crate) struct Timer<'a> {
    deadline: u64,
    clock: &'a Clock,
    slot: Option<usize>,
}

impl Future for Timer<'_> {
    type Output = ();
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let timer = self.get_mut();
        let deadline = timer.deadline;
        if deadline <= timer.clock.now() {
            return Poll::Ready(());
        }
        let mut timers = timer.clock.timers.borrow_mut();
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
    }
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
    use vihaco_runtime::route::{AsyncCompiledRouteDeclaration, RouteDeclaration};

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
        let topology = declaration.compiled_topology();
        let publish = inspection.named_node("publish")?;
        let validate = inspection.named_node("validate")?;
        let transfer = inspection.named_edge("to_publish")?;

        assert_eq!(topology.nodes[publish.0].site.name, Some("publish"));
        assert_eq!(topology.edges[transfer.0].to, publish);
        assert_eq!(
            topology.controls,
            [ControlEdge {
                prerequisite: validate,
                dependent: publish
            }]
        );
        assert_eq!(
            inspection.control_edges()?,
            [ControlEdge {
                prerequisite: validate,
                dependent: publish,
            }]
        );
        assert_eq!(
            topology.edges[transfer.0].site.annotations[0].get::<OutputTransfer>(),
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
