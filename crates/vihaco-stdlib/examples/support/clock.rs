// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Owner-local timers used by the example simulators.

use std::{
    cell::{Cell, RefCell},
    future::poll_fn,
    task::{Poll, Waker},
};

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
    pub(crate) fn now(&self) -> u64 {
        self.now.get()
    }

    pub(crate) async fn sleep_until(&self, deadline: u64) {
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

    pub(crate) fn next_deadline(&self) -> Option<u64> {
        self.timers
            .borrow()
            .iter()
            .flatten()
            .filter(|timer| timer.waker.is_some())
            .map(|timer| timer.deadline)
            .min()
    }

    pub(crate) fn advance_to(&self, tick: u64) {
        assert!(tick >= self.now(), "simulated time cannot go backwards");
        self.now.set(tick);
        let slots = self.timers.borrow().len();
        for slot in 0..slots {
            let waker = self.timers.borrow_mut()[slot]
                .as_mut()
                .filter(|timer| timer.deadline <= tick)
                .and_then(|timer| timer.waker.take());
            if let Some(waker) = waker {
                waker.wake();
            }
        }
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
