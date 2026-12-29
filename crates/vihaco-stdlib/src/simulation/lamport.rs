// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use eyre::{Result, eyre};

/// A causal timestamp. Its numeric distance has no duration semantics.
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub struct LamportTime(pub u64);

/// An application message with its sender's logical timestamp.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Stamped<T> {
    pub time: LamportTime,
    pub value: T,
}

/// One participant's Lamport clock. Give each participant its own clock.
#[derive(Debug, Default)]
pub struct LamportClock {
    now: LamportTime,
}

impl LamportClock {
    /// Advance for a local event or a send.
    ///
    /// # Errors
    /// Returns an error if the logical counter would overflow.
    pub fn tick(&mut self) -> Result<LamportTime> {
        self.observe(self.now)
    }

    /// Merge a sender's timestamp and advance for the receive event.
    ///
    /// # Errors
    /// Returns an error if the logical counter would overflow.
    pub fn observe(&mut self, sent: LamportTime) -> Result<LamportTime> {
        self.now = LamportTime(
            self.now
                .0
                .max(sent.0)
                .checked_add(1)
                .ok_or_else(|| eyre!("Lamport clock overflow"))?,
        );
        Ok(self.now)
    }
}
