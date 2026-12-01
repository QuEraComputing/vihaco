// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use std::{
    sync::atomic::{AtomicU64, Ordering},
    task::{Context, Poll},
};

use eyre::{Result, ensure, eyre};

use super::{
    Route,
    resumable::{Continuation, Progress, ResumablePath, Turn},
};

static NEXT_OWNER: AtomicU64 = AtomicU64::new(0);

/// Identity of a pending instruction within one owner's run.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct RouteTicket {
    owner: u64,
    run: u64,
    instruction: u64,
}

/// Result of issuing or polling a route.
#[derive(Debug, PartialEq, Eq)]
pub enum RoutePoll<T = ()> {
    /// The route delivered its terminal result.
    Complete(T),
    /// Work is pending for this instruction. Poll again when woken.
    Pending(RouteTicket),
    /// The selected ticket has completed, been cancelled, or belongs to another owner.
    Stale,
}

/// Owns at most one pending route and its continuation for a program stream.
///
/// Poll it on the machine's owner. Each turn supplies fresh borrows of the
/// same machine and run's image. The task waker signals readiness; the ticket
/// selects the instruction to resume even if a wake arrives after cancellation.
pub struct RouteOwner<M, Root, C: ?Sized, T = ()> {
    owner: u64,
    run: u64,
    next_instruction: u64,
    pending: Option<(RouteTicket, Continuation<M, Root, C, T>)>,
}

impl<M, Root, C: ?Sized, T> Default for RouteOwner<M, Root, C, T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<M, Root, C: ?Sized, T> RouteOwner<M, Root, C, T> {
    /// Creates an idle owner.
    pub fn new() -> Self {
        let owner = NEXT_OWNER
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |next| {
                next.checked_add(1)
            })
            .expect("route owner identities exhausted");
        Self {
            owner,
            run: 0,
            next_instruction: 0,
            pending: None,
        }
    }

    /// Invalidates the run and drops its pending work, returning any leased device.
    ///
    /// Call before resetting the machine or installing a replacement image.
    pub fn reset(&mut self) {
        self.run = self
            .run
            .checked_add(1)
            .expect("route run identities exhausted");
        self.next_instruction = 0;
        self.pending = None;
    }

    /// Returns the instruction's ticket while the route is parked.
    pub fn pending_ticket(&self) -> Option<RouteTicket> {
        self.pending.as_ref().map(|(ticket, _)| *ticket)
    }
}

impl<M: 'static, Root: 'static, C: ?Sized + 'static, T: 'static> RouteOwner<M, Root, C, T> {
    /// Starts the same declaration used for topology inspection.
    ///
    /// `select` projects the instruction leaf from the fetched instruction.
    /// The owner uses it again with the originating instruction on each resume.
    ///
    /// # Errors
    ///
    /// Returns an error if another instruction is parked, the leaf is absent,
    /// or a route operation fails.
    pub fn start<I: 'static, P: ResumablePath<M, I, C, Output = T>>(
        &mut self,
        _: &Route<I, P, M, C>,
        machine: &mut M,
        instruction: &Root,
        context: &C,
        select: for<'a> fn(&'a Root) -> Option<&'a I>,
        task: &mut Context<'_>,
    ) -> Result<RoutePoll<T>> {
        ensure!(self.pending.is_none(), "instruction already parked");
        let ticket = RouteTicket {
            owner: self.owner,
            run: self.run,
            instruction: self.next_instruction,
        };
        self.next_instruction = self
            .next_instruction
            .checked_add(1)
            .ok_or_else(|| eyre!("route instruction identities exhausted"))?;
        let leaf = select(instruction).ok_or_else(|| eyre!("route instruction leaf is absent"))?;
        match P::begin(&mut Turn {
            machine,
            instruction: leaf,
            context,
            task,
        })? {
            Progress::Ready(value) => Ok(RoutePoll::Complete(value)),
            Progress::Waiting(mut pending) => {
                self.pending = Some((
                    ticket,
                    Box::new(move |turn| {
                        let leaf = select(turn.instruction)
                            .ok_or_else(|| eyre!("parked route instruction leaf is absent"))?;
                        pending(&mut Turn {
                            machine: turn.machine,
                            instruction: leaf,
                            context: turn.context,
                            task: turn.task,
                        })
                    }),
                ));
                Ok(RoutePoll::Pending(ticket))
            }
        }
    }

    /// Polls the selected route with fresh borrows of its originating inputs.
    ///
    /// Pass the instruction at the originating position and the context from
    /// the same run supplied to [`Self::start`]. An old ticket leaves the active
    /// instruction untouched.
    ///
    /// # Errors
    ///
    /// Returns route errors after dropping pending sibling work and restoring leases.
    pub fn resume(
        &mut self,
        ticket: RouteTicket,
        machine: &mut M,
        instruction: &Root,
        context: &C,
        task: &mut Context<'_>,
    ) -> Result<RoutePoll<T>> {
        if self.pending_ticket() != Some(ticket) {
            return Ok(RoutePoll::Stale);
        }
        let (_, mut pending) = self.pending.take().expect("validated pending ticket");
        match pending(&mut Turn {
            machine,
            instruction,
            context,
            task,
        }) {
            Poll::Ready(result) => result.map(RoutePoll::Complete),
            Poll::Pending => {
                self.pending = Some((ticket, pending));
                Ok(RoutePoll::Pending(ticket))
            }
        }
    }
}
