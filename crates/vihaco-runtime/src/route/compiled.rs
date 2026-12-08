// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Const projection of the resolved route path.

use std::any::{Any, TypeId};

use super::{
    annotations::{Annotated, Annotation, Named, Unannotated},
    builder::{Branch, DeliverFork, ForkJoin, Node, PreserveOrigin, Sequence},
    control::{After, Key, Stage, Unkeyed},
    inspection::{EdgeId, Label, NodeId},
    static_graph::{KeyNext, KeyZero},
};

const MAX_NODES: usize = 32;
const MAX_EDGES: usize = 64;
const NO_KEY: usize = MAX_NODES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompiledEdge {
    pub from: NodeId,
    pub to: NodeId,
}

/// Tags carried by a compiled site without constructing an inspection graph.
#[derive(Clone, Copy)]
pub struct CompiledAnnotations(Option<&'static Tag>);

impl CompiledAnnotations {
    const EMPTY: Self = Self(None);

    /// Checks the explicitly assigned key without comparing Rust type IDs.
    pub const fn has_key(self, key: &str) -> bool {
        let mut current = self.0;
        while let Some(tag) = current {
            if let Some(candidate) = tag.static_key
                && same_key(candidate.as_bytes(), key.as_bytes())
            {
                return true;
            }
            current = tag.previous.0;
        }
        false
    }

    pub fn get<A: Annotation>(self) -> Option<&'static A::Value> {
        let tag = std::iter::successors(self.0, |tag| tag.previous.0)
            .find(|tag| tag.key == TypeId::of::<A>())?;
        (tag.value as &dyn Any).downcast_ref()
    }
}

const fn same_key(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut index = 0;
    while index < left.len() {
        if left[index] != right[index] {
            return false;
        }
        index += 1;
    }
    true
}

struct Tag {
    key: TypeId,
    static_key: Option<&'static str>,
    value: &'static (dyn Any + Sync),
    previous: CompiledAnnotations,
}

trait StaticAnnotations {
    const TAGS: CompiledAnnotations;
}

impl StaticAnnotations for Unannotated {
    const TAGS: CompiledAnnotations = CompiledAnnotations::EMPTY;
}

impl<A: StaticAnnotations> StaticAnnotations for Named<A> {
    const TAGS: CompiledAnnotations = A::TAGS;
}

impl<P: StaticAnnotations, A: Annotation> StaticAnnotations for Annotated<P, A> {
    const TAGS: CompiledAnnotations = CompiledAnnotations(Some(&Tag {
        key: TypeId::of::<A>(),
        static_key: A::STATIC_KEY,
        value: A::VALUE,
        previous: P::TAGS,
    }));
}

/// The compile-time graph. IDs use the same traversal as topology inspection.
#[derive(Clone, Copy)]
pub struct CompiledTopology {
    labels: [&'static str; MAX_NODES],
    edges: [CompiledEdge; MAX_EDGES],
    node_annotations: [CompiledAnnotations; MAX_NODES],
    edge_annotations: [CompiledAnnotations; MAX_EDGES],
    controls: [u32; MAX_NODES],
    node_count: usize,
    edge_count: usize,
}

impl CompiledTopology {
    pub const MAX_NODES: usize = MAX_NODES;
    pub const MAX_EDGES: usize = MAX_EDGES;

    pub const fn node_count(&self) -> usize {
        self.node_count
    }

    pub const fn edge_count(&self) -> usize {
        self.edge_count
    }

    pub fn nodes(&self) -> &[&'static str] {
        &self.labels[..self.node_count]
    }

    pub fn edges(&self) -> &[CompiledEdge] {
        &self.edges[..self.edge_count]
    }

    pub const fn node_annotations(&self, node: NodeId) -> CompiledAnnotations {
        self.node_annotations[node.0]
    }

    pub const fn edge_annotations(&self, edge: EdgeId) -> CompiledAnnotations {
        self.edge_annotations[edge.0]
    }

    pub(super) const fn verify_compiled_body(
        &self,
        nodes: usize,
        edges: &[(usize, usize)],
        controls: &[(usize, usize)],
    ) {
        assert!(
            self.node_count == nodes,
            "generated route stage count differs"
        );
        assert!(
            self.edge_count == edges.len(),
            "generated route edge count differs"
        );
        let mut index = 0;
        while index < edges.len() {
            let (from, to) = edges[index];
            assert!(
                self.edges[index].from.0 == from && self.edges[index].to.0 == to,
                "generated route handoff differs"
            );
            index += 1;
        }

        let mut expected = [0; MAX_NODES];
        index = 0;
        while index < controls.len() {
            let (from, to) = controls[index];
            expected[to] |= 1 << from;
            index += 1;
        }
        index = 0;
        while index < nodes {
            assert!(
                self.controls[index] == expected[index],
                "generated route control dependency differs"
            );
            index += 1;
        }
    }

    pub fn control_prerequisites(&self, node: NodeId) -> impl Iterator<Item = NodeId> {
        let mut mask = self.control_mask(node);
        std::iter::from_fn(move || {
            if mask == 0 {
                return None;
            }
            let prerequisite = NodeId(mask.trailing_zeros() as usize);
            mask &= mask - 1;
            Some(prerequisite)
        })
    }

    pub(super) fn control_mask(&self, node: NodeId) -> u32 {
        self.controls[node.0]
    }
}

const EMPTY_EDGE: CompiledEdge = CompiledEdge {
    from: NodeId(0),
    to: NodeId(0),
};

#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct Fragment {
    graph: CompiledTopology,
    keys: [usize; MAX_NODES],
    requests: [u32; MAX_NODES],
    exit: usize,
}

impl Fragment {
    const fn node(
        label: &'static str,
        key: usize,
        requests: u32,
        annotations: CompiledAnnotations,
    ) -> Self {
        let mut fragment = Self {
            graph: CompiledTopology {
                labels: [""; MAX_NODES],
                edges: [EMPTY_EDGE; MAX_EDGES],
                node_annotations: [CompiledAnnotations::EMPTY; MAX_NODES],
                edge_annotations: [CompiledAnnotations::EMPTY; MAX_EDGES],
                controls: [0; MAX_NODES],
                node_count: 1,
                edge_count: 0,
            },
            keys: [NO_KEY; MAX_NODES],
            requests: [0; MAX_NODES],
            exit: 0,
        };
        fragment.graph.labels[0] = label;
        fragment.graph.node_annotations[0] = annotations;
        fragment.keys[0] = key;
        fragment.requests[0] = requests;
        fragment
    }

    pub(super) const fn nodes(&self) -> usize {
        self.graph.node_count
    }

    pub(super) const fn edges(&self) -> usize {
        self.graph.edge_count
    }

    const fn edge(&mut self, from: usize, to: usize, annotations: CompiledAnnotations) {
        assert!(
            self.edges() < MAX_EDGES,
            "prototype supports at most 64 payload edges"
        );
        self.graph.edges[self.edges()] = CompiledEdge {
            from: NodeId(from),
            to: NodeId(to),
        };
        self.graph.edge_annotations[self.edges()] = annotations;
        self.graph.edge_count += 1;
    }

    const fn append(mut self, from: Option<(usize, CompiledAnnotations)>, tail: Self) -> Self {
        let offset = self.nodes();
        assert!(
            offset + tail.nodes() <= MAX_NODES,
            "prototype supports at most 32 nodes"
        );
        if let Some((from, annotations)) = from {
            self.edge(from, offset, annotations);
        }
        let mut index = 0;
        while index < tail.edges() {
            let edge = tail.graph.edges[index];
            self.edge(
                edge.from.0 + offset,
                edge.to.0 + offset,
                tail.graph.edge_annotations[index],
            );
            index += 1;
        }
        index = 0;
        while index < tail.nodes() {
            self.graph.labels[offset + index] = tail.graph.labels[index];
            self.graph.node_annotations[offset + index] = tail.graph.node_annotations[index];
            self.keys[offset + index] = tail.keys[index];
            self.requests[offset + index] = tail.requests[index];
            index += 1;
        }
        self.graph.node_count += tail.nodes();
        self.exit = tail.exit + offset;
        self
    }

    pub(super) const fn resolve(self) -> CompiledTopology {
        let mut graph = self.graph;
        let mut keyed_nodes = [NO_KEY; MAX_NODES];
        let mut index = 0;
        while index < self.nodes() {
            let key = self.keys[index];
            if key != NO_KEY {
                assert!(keyed_nodes[key] == NO_KEY, "duplicate structural key");
                keyed_nodes[key] = index;
            }
            index += 1;
        }
        index = 0;
        while index < self.nodes() {
            let mut requests = self.requests[index];
            while requests != 0 {
                let node = keyed_nodes[requests.trailing_zeros() as usize];
                assert!(node != NO_KEY, "unresolved structural key");
                graph.controls[index] |= 1 << node;
                requests &= requests - 1;
            }
            index += 1;
        }
        graph
    }
}

pub trait StaticPath {
    #[doc(hidden)]
    const FRAGMENT: Fragment;

    /// Static scheduling information for this concrete route path.
    const COMPILED: &'static CompiledTopology = &Self::FRAGMENT.resolve();
}

trait KeyIndex {
    const INDEX: usize;
}

impl KeyIndex for KeyZero {
    const INDEX: usize = 0;
}

impl<K: KeyIndex> KeyIndex for KeyNext<K> {
    const INDEX: usize = K::INDEX + 1;
}

impl<K: KeyIndex> KeyIndex for Key<K> {
    const INDEX: usize = {
        assert!(
            K::INDEX < MAX_NODES,
            "prototype supports at most 32 stage keys"
        );
        K::INDEX
    };
}

impl KeyIndex for Unkeyed {
    const INDEX: usize = NO_KEY;
}

trait Requests {
    const MASK: u32;
}

impl Requests for () {
    const MASK: u32 = 0;
}

impl<K: KeyIndex, Tail: Requests> Requests for After<K, Tail> {
    const MASK: u32 = (1 << Key::<K>::INDEX) | Tail::MASK;
}

impl<N: Label, A: StaticAnnotations, E, K: KeyIndex, D: Requests> StaticPath
    for Node<N, A, E, PreserveOrigin, Stage<K, D>>
{
    const FRAGMENT: Fragment = Fragment::node(N::LABEL, K::INDEX, D::MASK, A::TAGS);
}

impl<L: StaticPath, E: StaticAnnotations, R: StaticPath> StaticPath for Sequence<L, E, R> {
    const FRAGMENT: Fragment = L::FRAGMENT.append(Some((L::FRAGMENT.exit, E::TAGS)), R::FRAGMENT);
}

trait StaticBranches {
    const FRAGMENTS: &'static [(Fragment, CompiledAnnotations)];
}

macro_rules! fragments {
    ($(($branch:ident, $edge:ident, $value:ident, $index:tt)),+) => {
        impl<$($branch: StaticPath, $edge: StaticAnnotations,)+> StaticBranches for ($(Branch<$edge, $branch>,)+) {
            const FRAGMENTS: &'static [(Fragment, CompiledAnnotations)] = &[$(($branch::FRAGMENT, $edge::TAGS),)+];
        }
    };
}
for_each_branch_tuple!(fragments);

const fn fork(
    mut split: Fragment,
    branches: &[(Fragment, CompiledAnnotations)],
    joined: bool,
) -> Fragment {
    let source = split.exit;
    let mut exits = [0; MAX_NODES];
    let mut index = 0;
    while index < branches.len() {
        let (branch, tags) = branches[index];
        split = split.append(Some((source, tags)), branch);
        exits[index] = split.exit;
        index += 1;
    }
    if joined {
        split = split.append(
            None,
            Fragment::node("join results", NO_KEY, 0, CompiledAnnotations::EMPTY),
        );
        let join = split.exit;
        index = 0;
        while index < branches.len() {
            split.edge(exits[index], join, CompiledAnnotations::EMPTY);
            index += 1;
        }
    } else {
        split.exit = source;
    }
    split
}

impl<S: StaticPath, B: StaticBranches> StaticPath for ForkJoin<S, B> {
    const FRAGMENT: Fragment = fork(S::FRAGMENT, B::FRAGMENTS, true);
}

impl<S: StaticPath, B: StaticBranches> StaticPath for DeliverFork<S, B> {
    const FRAGMENT: Fragment = fork(S::FRAGMENT, B::FRAGMENTS, false);
}

#[derive(Clone, Copy)]
pub(super) struct Cursor {
    pub node: NodeId,
    pub edge: EdgeId,
}

impl Cursor {
    pub(super) const fn after<P: StaticPath>(self) -> Self {
        Self {
            node: NodeId(self.node.0 + P::FRAGMENT.nodes()),
            edge: EdgeId(self.edge.0 + P::FRAGMENT.edges()),
        }
    }

    pub(super) const fn through_edge(self) -> Self {
        Self {
            node: self.node,
            edge: EdgeId(self.edge.0 + 1),
        }
    }
}
