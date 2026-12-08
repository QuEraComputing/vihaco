// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Backend-owned mock device transport.

use std::{
    cell::{Cell, RefCell},
    future::poll_fn,
    rc::Rc,
    task::{Poll, Waker},
};

struct Work {
    sample: i64,
    deadline: u64,
    waker: Option<Waker>,
}

pub(crate) struct Device {
    now: Rc<Cell<u64>>,
    delay: u64,
    work: RefCell<Option<Work>>,
}

impl Device {
    pub(crate) fn new(now: Rc<Cell<u64>>, delay: u64) -> Self {
        Self {
            now,
            delay,
            work: RefCell::new(None),
        }
    }

    pub(crate) fn submit(device: &Rc<Self>, sample: i64) -> JobTicket {
        let mut work = device.work.borrow_mut();
        assert!(work.is_none(), "only one device job can be in flight");
        *work = Some(Work {
            sample,
            deadline: device.now.get() + device.delay,
            waker: None,
        });
        JobTicket(device.clone())
    }

    pub(super) fn next_tick(&self) -> Option<u64> {
        self.work
            .borrow()
            .as_ref()
            .filter(|work| work.waker.is_some())
            .map(|work| work.deadline)
    }

    pub(super) fn tick(&self, now: u64) {
        let waker = self
            .work
            .borrow_mut()
            .as_mut()
            .filter(|work| work.deadline <= now)
            .and_then(|work| work.waker.take());
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

pub(crate) struct JobTicket(Rc<Device>);

impl JobTicket {
    pub(crate) async fn receive(self) -> i64 {
        poll_fn(|cx| {
            let mut work = self.0.work.borrow_mut();
            let work = work.as_mut().expect("live work for ticket");
            if self.0.now.get() >= work.deadline {
                Poll::Ready(work.sample)
            } else {
                work.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        })
        .await
    }
}

impl Drop for JobTicket {
    fn drop(&mut self) {
        self.0.work.take();
    }
}
