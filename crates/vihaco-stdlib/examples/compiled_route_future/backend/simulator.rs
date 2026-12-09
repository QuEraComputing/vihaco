// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Timed policy and timer service for the simulated backend.

use vihaco_stdlib::{clock::GlobalTick, simulation::SimClock};

use vihaco_runtime::route::{Annotation, RoutePolicy};

use crate::route::{OutputTransfer, Validation};

/// This backend interprets two annotation types as simulated delays.
pub(crate) struct Timing {
    clock: SimClock,
    validation_delay: u64,
    transfer_delay: u64,
}

impl Timing {
    pub(crate) fn new(clock: SimClock, validation_delay: u64, transfer_delay: u64) -> Self {
        Self {
            clock,
            validation_delay,
            transfer_delay,
        }
    }

    async fn sleep(&self, ticks: u64) {
        self.clock
            .sleep_until(GlobalTick(self.clock.now().0.saturating_add(ticks)))
            .await;
    }
}

impl RoutePolicy for Timing {
    async fn admit<A: Annotation>(&self) {
        if const { matches::<A, Validation>() } {
            self.sleep(self.validation_delay).await;
        }
    }

    async fn deliver<A: Annotation>(&self) {
        if const { matches::<A, OutputTransfer>() } {
            self.sleep(self.transfer_delay).await;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::route::run_job;
    use vihaco_runtime::{eyre::Result, route::RouteDeclaration};

    #[test]
    fn dropping_a_wait_releases_its_timer() {
        use std::{
            pin::pin,
            task::{Context, Waker},
        };

        let clock = SimClock::default();
        {
            let mut future = pin!(clock.sleep_until(GlobalTick(5)));
            let mut cx = Context::from_waker(Waker::noop());
            assert!(future.as_mut().poll(&mut cx).is_pending());
        }
        assert_eq!(clock.next_deadline(), None);
        assert_eq!(clock.now(), GlobalTick::ZERO);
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
