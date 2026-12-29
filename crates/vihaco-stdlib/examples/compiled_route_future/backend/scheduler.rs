// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Backend executor for a single owner-local route future.

use std::{
    pin::pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll, Wake, Waker},
};

use vihaco_runtime::eyre::{Result, ensure};

#[derive(Default)]
struct Notification(AtomicBool);

impl Wake for Notification {
    fn wake(self: Arc<Self>) {
        self.0.store(true, Ordering::Release);
    }
}

pub(super) struct Scheduler {
    notification: Arc<Notification>,
    waker: Waker,
}

impl Default for Scheduler {
    fn default() -> Self {
        let notification = Arc::new(Notification::default());
        let waker = Waker::from(notification.clone());
        Self {
            notification,
            waker,
        }
    }
}

impl Scheduler {
    pub(super) fn drive<F: Future>(
        &self,
        future: F,
        mut advance_clock: impl FnMut() -> Result<()>,
    ) -> Result<F::Output> {
        let mut future = pin!(future);
        let mut cx = self.context();
        loop {
            if let Poll::Ready(output) = future.as_mut().poll(&mut cx) {
                return Ok(output);
            }
            if !self.take_wake() {
                advance_clock()?;
                ensure!(
                    self.take_wake(),
                    "scheduled event did not wake the invocation"
                );
            }
        }
    }

    pub(super) fn context(&self) -> Context<'_> {
        Context::from_waker(&self.waker)
    }

    pub(super) fn take_wake(&self) -> bool {
        self.notification.0.swap(false, Ordering::AcqRel)
    }
}
