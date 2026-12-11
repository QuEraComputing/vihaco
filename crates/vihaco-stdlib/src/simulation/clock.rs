// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Cancellable timers on a shared virtual timeline.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    task::{Poll, Waker},
};

use crate::clock::GlobalTick;

/// Owner-local handle to the simulator's virtual time and timers.
#[derive(Clone, Default)]
pub struct SimClock(Rc<ClockState>);

#[derive(Default)]
struct ClockState {
    now: Cell<u64>,
    timers: RefCell<Vec<Option<TimerEntry>>>,
}

struct TimerEntry {
    deadline: GlobalTick,
    waker: Option<Waker>,
}

/// Identifies a registered timer in the current scheduling decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimerId(usize);

impl SimClock {
    /// Current tick on the virtual timeline.
    pub fn now(&self) -> GlobalTick {
        GlobalTick(self.0.now.get())
    }

    /// Wait until the virtual deadline. Dropping the future cancels the timer.
    pub fn sleep_until(&self, deadline: GlobalTick) -> Timer<'_> {
        Timer {
            clock: self,
            deadline,
            slot: None,
        }
    }

    /// Earliest deadline among currently parked timers.
    pub fn next_deadline(&self) -> Option<GlobalTick> {
        let mut next = None;
        self.timers(|_, at| next = Some(next.map_or(at, |old: GlobalTick| old.min(at))));
        next
    }

    /// Reuse a vacant slot so cancellation and repeated short waits do not
    /// grow the timer table with the number of elapsed events.
    fn register(&self, deadline: GlobalTick, waker: &Waker) -> usize {
        let mut timers = self.0.timers.borrow_mut();
        let entry = Some(TimerEntry {
            deadline,
            waker: Some(waker.clone()),
        });
        let slot = timers
            .iter()
            .position(Option::is_none)
            .unwrap_or(timers.len());
        if slot == timers.len() {
            timers.push(entry);
        } else {
            timers[slot] = entry;
        }
        slot
    }

    pub(super) fn advance_to(&self, tick: GlobalTick) {
        assert!(tick >= self.now(), "simulated time cannot go backwards");
        self.0.now.set(tick.0);
    }

    pub(super) fn timers(&self, mut visit: impl FnMut(TimerId, GlobalTick)) {
        for (slot, timer) in self.0.timers.borrow().iter().enumerate() {
            if let Some(timer) = timer.as_ref().filter(|timer| timer.waker.is_some()) {
                visit(TimerId(slot), timer.deadline);
            }
        }
    }

    pub(super) fn fire(&self, TimerId(slot): TimerId) {
        let waker = self.0.timers.borrow_mut()[slot]
            .as_mut()
            .filter(|timer| timer.deadline <= self.now())
            .and_then(|timer| timer.waker.take());
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    pub(super) fn fire_due(&self) {
        let slots = self.0.timers.borrow().len();
        for slot in 0..slots {
            self.fire(TimerId(slot));
        }
    }
}

/// A registered virtual wait. Dropping it unregisters the wakeup.
pub struct Timer<'a> {
    clock: &'a SimClock,
    deadline: GlobalTick,
    slot: Option<usize>,
}

impl Future for Timer<'_> {
    type Output = ();
    fn poll(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> Poll<()> {
        let clock = self.clock;

        if let Some(slot) = self.slot {
            let mut timers = clock.0.timers.borrow_mut();
            let entry = timers[slot].as_mut().expect("registered timer");
            let Some(waker) = &mut entry.waker else {
                return Poll::Ready(());
            };
            if !waker.will_wake(cx.waker()) {
                *waker = cx.waker().clone();
            }
            return Poll::Pending;
        }
        if self.deadline <= self.clock.now() {
            return Poll::Ready(());
        }
        let slot = clock.register(self.deadline, cx.waker());
        self.slot = Some(slot);
        Poll::Pending
    }
}

impl Drop for Timer<'_> {
    fn drop(&mut self) {
        if let Some(slot) = self.slot {
            self.clock.0.timers.borrow_mut()[slot] = None;
        }
    }
}
