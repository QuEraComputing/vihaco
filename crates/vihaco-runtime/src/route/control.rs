// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Type-level stage keys and projected control dependencies.

use std::{
    any::{TypeId, type_name},
    collections::{HashMap, VecDeque},
    marker::PhantomData,
};

use eyre::{Result, ensure, eyre};

use super::inspection::{Link, NodeId};

pub struct Unkeyed;

pub struct Key<K>(PhantomData<fn() -> K>);

pub struct After<K, Tail>(PhantomData<fn() -> (K, Tail)>);

/// Records an operation's optional key and its list of success prerequisites.
/// Each call to `after` adds a head to the list. Inspection visits the tail
/// first to recover declaration order. The static proof uses the same list to
/// combine explicit prerequisites with dependencies inherited through payloads.
pub struct Stage<K = Unkeyed, A = ()>(PhantomData<fn() -> (K, A)>);

/// A prerequisite between stages within one instruction invocation.
///
/// The dependent stage becomes eligible after the prerequisite succeeds and
/// the dependent's other prerequisites and payload inputs are satisfied.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ControlEdge {
    /// Stage that must complete successfully.
    pub prerequisite: NodeId,
    /// Stage that waits for that completion.
    pub dependent: NodeId,
}

#[derive(Clone, Copy)]
pub(super) struct StageKey {
    id: TypeId,
    name: &'static str,
}

impl StageKey {
    fn of<K: 'static>() -> Self {
        Self {
            id: TypeId::of::<K>(),
            name: type_name::<K>(),
        }
    }
}

pub(super) trait DescribeKey {
    fn key() -> Option<StageKey>;
}

impl DescribeKey for Unkeyed {
    fn key() -> Option<StageKey> {
        None
    }
}

impl<K: 'static> DescribeKey for Key<K> {
    fn key() -> Option<StageKey> {
        Some(StageKey::of::<K>())
    }
}

pub(super) trait DescribePrerequisites {
    fn prerequisites(append: impl FnMut(StageKey));
}

impl DescribePrerequisites for () {
    fn prerequisites(_: impl FnMut(StageKey)) {}
}

impl<K: 'static, Tail: DescribePrerequisites> DescribePrerequisites for After<K, Tail> {
    fn prerequisites(mut append: impl FnMut(StageKey)) {
        Tail::prerequisites(&mut append);
        append(StageKey::of::<K>());
    }
}

#[derive(Default)]
pub(super) struct Stages {
    keys: Vec<(StageKey, NodeId)>,
    prerequisites: Vec<(StageKey, NodeId)>,
}

impl Stages {
    pub(super) fn describe<K: DescribeKey, A: DescribePrerequisites>(&mut self, node: NodeId) {
        if let Some(key) = K::key() {
            self.keys.push((key, node));
        }
        A::prerequisites(|key| self.prerequisites.push((key, node)));
    }

    pub(super) fn find<K: 'static>(&self) -> Result<NodeId> {
        let key = StageKey::of::<K>();
        let mut matches = self.keys.iter().filter(|(stage, _)| stage.id == key.id);
        let (_, node) = matches
            .next()
            .ok_or_else(|| eyre!("unknown route stage key {}", key.name))?;
        ensure!(
            matches.next().is_none(),
            "duplicate route stage key {}",
            key.name
        );
        Ok(*node)
    }

    pub(super) fn resolve(
        &self,
        node_count: usize,
        payload_edges: &[Link],
    ) -> Result<Vec<ControlEdge>> {
        let mut keys = HashMap::with_capacity(self.keys.len());
        for &(key, node) in &self.keys {
            ensure!(
                keys.insert(key.id, node).is_none(),
                "duplicate route stage key {}",
                key.name
            );
        }

        let mut edges = Vec::with_capacity(self.prerequisites.len());
        for &(key, dependent) in &self.prerequisites {
            let prerequisite = keys.get(&key.id).copied().ok_or_else(|| {
                eyre!(
                    "unknown route stage key {} required by node {}",
                    key.name,
                    dependent.0
                )
            })?;
            let edge = ControlEdge {
                prerequisite,
                dependent,
            };
            if !edges.contains(&edge) {
                edges.push(edge);
            }
        }
        if !edges.is_empty() {
            check_acyclic(node_count, payload_edges, &edges)?;
        }
        Ok(edges)
    }
}

fn check_acyclic(
    node_count: usize,
    payload_edges: &[Link],
    control_edges: &[ControlEdge],
) -> Result<()> {
    let mut successors = vec![Vec::new(); node_count];
    let mut remaining = vec![0; node_count];
    let control_pairs = control_edges
        .iter()
        .map(|edge| (edge.prerequisite.0, edge.dependent.0));
    for (from, to) in payload_edges
        .iter()
        .map(|edge| (edge.from, edge.to))
        .chain(control_pairs)
    {
        ensure!(
            from < node_count && to < node_count,
            "invalid route edge {from} → {to}"
        );
        successors[from].push(to);
        remaining[to] += 1;
    }

    let mut ready: VecDeque<usize> = remaining
        .iter()
        .enumerate()
        .filter_map(|(node, &count)| (count == 0).then_some(node))
        .collect();
    let mut visited = 0;
    while let Some(node) = ready.pop_front() {
        visited += 1;
        for &next in &successors[node] {
            remaining[next] -= 1;
            if remaining[next] == 0 {
                ready.push_back(next);
            }
        }
    }
    ensure!(
        visited == node_count,
        "cycle in route payload and control dependencies"
    );
    Ok(())
}
