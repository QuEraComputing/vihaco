// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Project node occurrences and dependencies without executing a route.
//!
//! A path accepts an optional incoming edge and returns its last node ID. A
//! sequence connects its paths using those endpoints. A joined fork connects
//! its branch exits to a synthetic join. Indices and field names identify occurrences
//! for diagnostics within a projection.

use eyre::{Result, ensure, eyre};

use super::{
    annotations::{Annotations, Metadata},
    builder::{Branch, DeliverFork, ForkJoin, Node, PreserveOrigin, Route, Sequence},
    control::{ControlEdge, DescribeKey, DescribePrerequisites, Stage, Stages, check_acyclic},
};

impl<I, P, M, C: ?Sized> Route<I, P, M, C> {
    /// Projects the route's structure and annotations without creating a machine.
    ///
    /// Use [super::StepBuilder::registered_topology] to include authored names.
    /// Resolve typed prerequisites at setup with [Topology::control_edges].
    pub fn topology(&self) -> Topology
    where
        P: Inspect,
    {
        P::topology()
    }
}

/// Index into the nodes of the topology that supplied it.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct NodeId(pub usize);

/// Index into the edges of the topology that supplied it.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct EdgeId(pub usize);

/// Supplies the diagnostic name and optional machine field for an operation.
pub trait Label {
    /// The diagnostic name for an operation occurrence.
    const LABEL: &'static str;

    /// Returns the emitting field for a composite effect handler.
    fn source_field() -> Option<&'static str> {
        None
    }

    /// Returns the selected field marker’s type name when the operation targets a field.
    fn field() -> Option<&'static str> {
        None
    }
}

/// A diagnostic graph projected from a route's static path.
///
/// Node indices belong to this projection. Each occurrence has its own index,
/// even when multiple nodes use the same operation or field.
#[derive(Default)]
pub struct Topology {
    /// Nodes in traversal order, indexed by their occurrence IDs.
    pub nodes: Vec<Vertex>,

    /// Connections between occurrences in this projection.
    pub edges: Vec<Link>,

    pub(super) stages: Stages,
    pub(super) resolved_controls: Option<&'static [ControlEdge]>,
}

/// One operation occurrence or synthetic join in the projected graph.
pub struct Vertex {
    /// The optional name supplied by the route author.
    pub site_name: Option<&'static str>,

    /// The operation’s diagnostic label.
    pub name: &'static str,

    /// The field marker’s type name for a field-directed operation.
    pub field: Option<&'static str>,
    /// Emitting field for a composite effect handler.
    pub source_field: Option<&'static str>,

    /// Metadata attached to this operation occurrence.
    pub metadata: Metadata,
}

/// A directed payload dependency between two projected node occurrences.
pub struct Link {
    /// The optional name supplied by the route author.
    pub site_name: Option<&'static str>,

    /// The node occurrence producing the payload.
    pub from: usize,

    /// The node occurrence receiving the payload.
    pub to: usize,

    /// Metadata attached to this connection.
    pub metadata: Metadata,
}

impl Topology {
    pub(super) fn describe<P: Describe>(names: &mut impl Iterator<Item = &'static str>) -> Self {
        let mut topology = Self::default();
        P::describe(None, &mut topology, names);
        topology
    }

    /// Resolves a typed stage key within this topology.
    ///
    /// # Errors
    ///
    /// Returns an error if the key is absent or identifies several occurrences.
    pub fn stage_node<K: 'static>(&self) -> Result<NodeId> {
        self.stages.find::<K>()
    }

    /// Validates stage keys and resolves control edges for backend setup.
    ///
    /// [Self::edges] describes payload flow. A resolved control edge adds an
    /// ordering prerequisite and leaves that payload flow unchanged.
    ///
    /// # Errors
    ///
    /// Returns an error for duplicate or missing keys or a cycle involving
    /// control and payload edges.
    pub fn control_edges(&self) -> Result<Vec<ControlEdge>> {
        if let Some(controls) = self.resolved_controls {
            if !controls.is_empty() {
                check_acyclic(self.nodes.len(), &self.edges, controls)?;
            }
            return Ok(controls.to_vec());
        }
        self.stages.resolve(self.nodes.len(), &self.edges)
    }

    /// Resolves a node name to its occurrence in this topology.
    ///
    /// # Errors
    ///
    /// Returns an error if the name is absent or occurs more than once.
    pub fn named_node(&self, name: &str) -> Result<NodeId> {
        named_index(self.nodes.iter().map(|node| node.site_name), "node", name).map(NodeId)
    }

    /// Resolves an edge name to its occurrence in this topology.
    ///
    /// # Errors
    ///
    /// Returns an error if the name is absent or occurs more than once.
    pub fn named_edge(&self, name: &str) -> Result<EdgeId> {
        named_index(self.edges.iter().map(|edge| edge.site_name), "edge", name).map(EdgeId)
    }

    /// Adds a node and connects its incoming edge when it has a predecessor.
    fn vertex(
        &mut self,
        name: &'static str,
        field: Option<&'static str>,
        source_field: Option<&'static str>,
        metadata: Metadata,
        from: Incoming,
    ) -> usize {
        let id = self.nodes.len();
        self.nodes.push(Vertex {
            name,
            site_name: None,
            field,
            source_field,
            metadata,
        });
        if let Some((from, metadata, site_name)) = from {
            self.edges.push(Link {
                site_name,
                from,
                to: id,
                metadata,
            });
        }
        id
    }
}

fn named_index(
    names: impl Iterator<Item = Option<&'static str>>,
    kind: &str,
    name: &str,
) -> Result<usize> {
    let mut matches = names.enumerate().filter(|(_, site)| *site == Some(name));
    let (index, _) = matches
        .next()
        .ok_or_else(|| eyre!("unknown route {kind} {name:?}"))?;
    ensure!(matches.next().is_none(), "ambiguous route {kind} {name:?}");
    Ok(index)
}

/// Carries a predecessor and its edge properties into a path.
pub type Incoming = Option<(usize, Metadata, Option<&'static str>)>;

/// Projects the topology for a complete route.
pub trait Inspect {
    fn topology() -> Topology;
}

impl<P: Describe> Inspect for P {
    fn topology() -> Topology {
        Topology::describe::<P>(&mut std::iter::empty())
    }
}

/// Appends a path to the topology and returns its exit node's index.
pub trait Describe {
    fn describe(
        from: Incoming,
        topology: &mut Topology,
        names: &mut impl Iterator<Item = &'static str>,
    ) -> usize;
}

impl<N: Label, A: Annotations, Execution, K: DescribeKey, D: DescribePrerequisites> Describe
    for Node<N, A, Execution, PreserveOrigin, Stage<K, D>>
{
    fn describe(
        from: Incoming,
        topology: &mut Topology,
        names: &mut impl Iterator<Item = &'static str>,
    ) -> usize {
        let id = topology.vertex(N::LABEL, N::field(), N::source_field(), A::metadata(), from);
        topology.nodes[id].site_name = A::NAMED.then(|| names.next()).flatten();
        topology.stages.describe::<K, D>(NodeId(id));
        id
    }
}

impl<L: Describe, E: Annotations, R: Describe> Describe for Sequence<L, E, R> {
    fn describe(
        from: Incoming,
        topology: &mut Topology,
        names: &mut impl Iterator<Item = &'static str>,
    ) -> usize {
        let predecessor = L::describe(from, topology, names);
        let name = E::NAMED.then(|| names.next()).flatten();
        R::describe(Some((predecessor, E::metadata(), name)), topology, names)
    }
}

trait DescribeBranches {
    fn describe(
        split: usize,
        topology: &mut Topology,
        names: &mut impl Iterator<Item = &'static str>,
    ) -> Vec<usize>;
}

macro_rules! describe_branches {
    ($(($branch:ident, $edge:ident, $value:ident, $index:tt)),+) => {
        impl<$($branch: Describe, $edge: Annotations,)+> DescribeBranches
            for ($(Branch<$edge, $branch>,)+)
        {
            fn describe(split: usize, topology: &mut Topology, names: &mut impl Iterator<Item = &'static str>) -> Vec<usize> {
                vec![$({
                    let name = $edge::NAMED.then(|| names.next()).flatten();
                    $branch::describe(Some((split, $edge::metadata(), name)), topology, names)
                },)+]
            }
        }
    };
}
for_each_branch_tuple!(describe_branches);

impl<S: Describe, B: DescribeBranches> Describe for ForkJoin<S, B> {
    fn describe(
        from: Incoming,
        topology: &mut Topology,
        names: &mut impl Iterator<Item = &'static str>,
    ) -> usize {
        let split = S::describe(from, topology, names);
        let exits = B::describe(split, topology, names);
        let join = topology.vertex("join results", None, None, Metadata::default(), None);
        topology.edges.extend(exits.into_iter().map(|from| Link {
            from,
            to: join,
            metadata: Metadata::default(),
            site_name: None,
        }));
        join
    }
}

impl<S: Describe, B: DescribeBranches> Describe for DeliverFork<S, B> {
    fn describe(
        from: Incoming,
        topology: &mut Topology,
        names: &mut impl Iterator<Item = &'static str>,
    ) -> usize {
        let split = S::describe(from, topology, names);
        B::describe(split, topology, names);
        split
    }
}
