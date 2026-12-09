// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Backend-owned mock device transport.

use std::{cell::Cell, rc::Rc};

use vihaco_stdlib::{clock::GlobalTick, simulation::SimClock};

pub(crate) struct Device {
    clock: SimClock,
    delay: u64,
    busy: Cell<bool>,
}

impl Device {
    pub(super) fn new(clock: SimClock, delay: u64) -> Self {
        Self {
            clock,
            delay,
            busy: Cell::new(false),
        }
    }

    pub(crate) fn submit(device: &Rc<Self>, sample: i64) -> JobTicket {
        assert!(
            !device.busy.replace(true),
            "only one device job can be in flight"
        );
        JobTicket {
            device: device.clone(),
            sample,
            deadline: device.clock.now().0.saturating_add(device.delay),
        }
    }
}

pub(crate) struct JobTicket {
    device: Rc<Device>,
    sample: i64,
    deadline: u64,
}

impl JobTicket {
    pub(crate) async fn receive(self) -> i64 {
        self.device
            .clock
            .sleep_until(GlobalTick(self.deadline))
            .await;
        self.sample
    }
}

impl Drop for JobTicket {
    fn drop(&mut self) {
        self.device.busy.set(false);
    }
}
