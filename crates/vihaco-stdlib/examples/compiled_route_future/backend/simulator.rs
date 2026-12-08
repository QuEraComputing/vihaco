// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Backend policy with statically assigned gate slots and runtime deadlines.

use std::{
    cell::{Cell, RefCell},
    marker::PhantomData,
    task::{Context, Poll, Waker},
};

use vihaco_runtime::{
    eyre::{Result, eyre},
    route::{Annotation, CompiledTopology, EdgeId, NodeId, RoutePolicy, StaticPath},
};

use super::device::Device;

pub(crate) trait TimingProfile {
    const STAGE: Option<&'static str>;
    const EDGE: Option<&'static str>;

    fn stage_delay(&self) -> u64;
    fn edge_delay(&self) -> u64;
}

impl TimingProfile for () {
    const STAGE: Option<&'static str> = None;
    const EDGE: Option<&'static str> = None;

    fn stage_delay(&self) -> u64 {
        0
    }

    fn edge_delay(&self) -> u64 {
        0
    }
}

/// A profile selects its annotation types statically. Delay values can come
/// from the host at runtime.
pub(crate) struct Timing<Stage, Edge> {
    stage_delay: u64,
    edge_delay: u64,
    selectors: PhantomData<fn() -> (Stage, Edge)>,
}

impl<S: Annotation, E: Annotation> Timing<S, E> {
    pub(crate) fn new(stage_delay: u64, edge_delay: u64) -> Self {
        Self {
            stage_delay,
            edge_delay,
            selectors: PhantomData,
        }
    }
}

impl<S: Annotation, E: Annotation> TimingProfile for Timing<S, E> {
    const STAGE: Option<&'static str> =
        Some(S::STATIC_KEY.expect("stage timing tag needs a static key"));
    const EDGE: Option<&'static str> =
        Some(E::STATIC_KEY.expect("edge timing tag needs a static key"));

    fn stage_delay(&self) -> u64 {
        self.stage_delay
    }

    fn edge_delay(&self) -> u64 {
        self.edge_delay
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct GatePlan {
    stage: Option<usize>,
    edge: Option<usize>,
}

impl GatePlan {
    const fn compile(
        graph: &CompiledTopology,
        stage_key: Option<&str>,
        edge_key: Option<&str>,
    ) -> Self {
        let mut plan = Self {
            stage: None,
            edge: None,
        };
        if let Some(key) = stage_key {
            let mut node = 0;
            while node < graph.node_count() {
                if graph.node_annotations(NodeId(node)).has_key(key) {
                    assert!(
                        plan.stage.is_none(),
                        "prototype supports one timed stage per route"
                    );
                    plan.stage = Some(node);
                }
                node += 1;
            }
        }
        if let Some(key) = edge_key {
            let mut edge = 0;
            while edge < graph.edge_count() {
                if graph.edge_annotations(EdgeId(edge)).has_key(key) {
                    assert!(
                        plan.edge.is_none(),
                        "prototype supports one timed edge per route"
                    );
                    plan.edge = Some(edge);
                }
                edge += 1;
            }
        }
        plan
    }

    pub(super) const fn count(&self) -> usize {
        self.stage.is_some() as usize + self.edge.is_some() as usize
    }
}

pub(super) struct GateBinding<Path, Profile>(PhantomData<fn() -> (Path, Profile)>);

impl<P: StaticPath, T: TimingProfile> GateBinding<P, T> {
    pub(super) const PLAN: GatePlan = GatePlan::compile(P::COMPILED, T::STAGE, T::EDGE);
}

#[derive(Default)]
struct Gate {
    deadline: Cell<Option<u64>>,
    waker: RefCell<Option<Waker>>,
}

impl Gate {
    fn poll(&self, now: u64, delay: u64, cx: &mut Context<'_>) -> Poll<()> {
        let deadline = self.deadline.get().unwrap_or(now + delay);
        self.deadline.set(Some(deadline));
        if now >= deadline {
            self.waker.take();
            Poll::Ready(())
        } else {
            self.waker.replace(Some(cx.waker().clone()));
            Poll::Pending
        }
    }

    fn scheduled(&self) -> Option<u64> {
        self.deadline
            .get()
            .filter(|_| self.waker.borrow().is_some())
    }

    fn tick(&self, now: u64) {
        if self.scheduled().is_some_and(|deadline| deadline <= now)
            && let Some(waker) = self.waker.take()
        {
            waker.wake();
        }
    }
}

pub(super) struct Policy<'a, Path, Profile, const N: usize> {
    now: &'a Cell<u64>,
    timing: &'a Profile,
    gates: [Gate; N],
    path: PhantomData<fn() -> Path>,
}

impl<'a, P: StaticPath, T: TimingProfile, const N: usize> Policy<'a, P, T, N> {
    const PLAN: GatePlan = GateBinding::<P, T>::PLAN;

    pub(super) fn new(now: &'a Cell<u64>, timing: &'a T) -> Self {
        Self {
            now,
            timing,
            gates: std::array::from_fn(|_| Gate::default()),
            path: PhantomData,
        }
    }

    pub(super) fn advance(&self, device: &Device) -> Result<()> {
        let now = self
            .gates
            .iter()
            .filter_map(Gate::scheduled)
            .chain(device.next_tick())
            .min()
            .ok_or_else(|| eyre!("parked route has no scheduled event"))?;
        self.now.set(now);
        device.tick(now);
        for gate in &self.gates {
            gate.tick(now);
        }
        Ok(())
    }
}

impl<P: StaticPath, T: TimingProfile, const N: usize> RoutePolicy for Policy<'_, P, T, N> {
    const ANNOTATED_SITES_ONLY: bool = true;

    fn poll_stage(&self, node: NodeId, cx: &mut Context<'_>) -> Poll<()> {
        if Self::PLAN.stage == Some(node.0) {
            return self.gates[0].poll(self.now.get(), self.timing.stage_delay(), cx);
        }
        Poll::Ready(())
    }

    fn poll_delivery(&self, edge: EdgeId, cx: &mut Context<'_>) -> Poll<()> {
        if Self::PLAN.edge == Some(edge.0) {
            let slot = Self::PLAN.stage.is_some() as usize;
            return self.gates[slot].poll(self.now.get(), self.timing.edge_delay(), cx);
        }
        Poll::Ready(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::route::{OutputTransfer, Validation, calibrate, run_job};
    use vihaco_runtime::route::{Route, RouteDeclaration};

    fn plan<T: TimingProfile, P: StaticPath, I, M, C: ?Sized>(_: Route<I, P, M, C>) -> GatePlan {
        GateBinding::<P, T>::PLAN
    }

    #[test]
    fn binds_only_annotated_occurrences() {
        type Profile = Timing<Validation, OutputTransfer>;
        assert_eq!(
            plan::<Profile, _, _, _, _>(run_job().finish()),
            GatePlan {
                stage: Some(5),
                edge: Some(3)
            },
        );
        assert_eq!(plan::<Profile, _, _, _, _>(calibrate().finish()).count(), 0);
        assert_eq!(plan::<(), _, _, _, _>(run_job().finish()).count(), 0);
    }
}
