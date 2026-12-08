// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Static descriptors emitted by the route compiler.

use std::any::{Any, TypeId, type_name};

use super::{
    Annotation, ControlEdge, EdgeId, NodeId, Topology,
    annotations::{Metadata, MetadataEntry},
    control::StageKey,
    inspection::{Link, Vertex},
};

/// The immutable descriptor of a compiled route.
pub struct CompiledTopology {
    nodes: &'static [CompiledNode],
    edges: &'static [CompiledEdge],
    controls: &'static [ControlEdge],
}

impl CompiledTopology {
    #[doc(hidden)]
    pub const fn new(
        nodes: &'static [CompiledNode],
        edges: &'static [CompiledEdge],
        controls: &'static [ControlEdge],
    ) -> Self {
        Self {
            nodes,
            edges,
            controls,
        }
    }

    pub const fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub const fn edge_count(&self) -> usize {
        self.edges.len()
    }

    pub fn nodes(&self) -> &[CompiledNode] {
        self.nodes
    }

    pub fn edges(&self) -> &[CompiledEdge] {
        self.edges
    }

    pub const fn node_annotations(&self, node: NodeId) -> CompiledAnnotations {
        self.nodes[node.0].annotations
    }

    pub const fn edge_annotations(&self, edge: EdgeId) -> CompiledAnnotations {
        self.edges[edge.0].annotations
    }

    pub fn control_prerequisites(&self, node: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.controls
            .iter()
            .filter(move |edge| edge.dependent == node)
            .map(|edge| edge.prerequisite)
    }

    pub(super) fn inspection(&self, include_names: bool) -> Topology {
        let mut topology = Topology {
            nodes: self
                .nodes
                .iter()
                .map(|node| Vertex {
                    site_name: node.site_name.filter(|_| include_names),
                    name: node.name,
                    field: node.field.map(|name| name()),
                    source_field: node.source_field.map(|name| name()),
                    metadata: node.annotations.metadata(),
                })
                .collect(),
            edges: self
                .edges
                .iter()
                .map(|edge| Link {
                    site_name: edge.site_name.filter(|_| include_names),
                    from: edge.from.0,
                    to: edge.to.0,
                    metadata: edge.annotations.metadata(),
                })
                .collect(),
            ..Topology::default()
        };
        for (index, node) in self.nodes.iter().enumerate() {
            if let Some(key) = node.key {
                topology.stages.add_key(key, NodeId(index));
            }
        }
        topology.resolved_controls = Some(self.controls);
        topology
    }
}

/// A stage occurrence in a compiled route.
pub struct CompiledNode {
    pub name: &'static str,
    pub site_name: Option<&'static str>,
    pub field: Option<fn() -> &'static str>,
    pub source_field: Option<fn() -> &'static str>,
    pub annotations: CompiledAnnotations,
    key: Option<StageKey>,
}

impl CompiledNode {
    #[doc(hidden)]
    pub const fn new(
        name: &'static str,
        site_name: Option<&'static str>,
        field: Option<fn() -> &'static str>,
        source_field: Option<fn() -> &'static str>,
        annotations: CompiledAnnotations,
    ) -> Self {
        Self {
            name,
            site_name,
            field,
            source_field,
            annotations,
            key: None,
        }
    }

    #[doc(hidden)]
    pub const fn with_key<K: 'static>(mut self) -> Self {
        self.key = Some(StageKey::of::<K>());
        self
    }
}

/// A directed payload handoff in a compiled route.
pub struct CompiledEdge {
    pub from: NodeId,
    pub to: NodeId,
    pub site_name: Option<&'static str>,
    pub annotations: CompiledAnnotations,
}

/// Tags carried by a compiled site.
#[derive(Clone, Copy)]
pub struct CompiledAnnotations(&'static [CompiledTag]);

impl CompiledAnnotations {
    #[doc(hidden)]
    pub const fn new(tags: &'static [CompiledTag]) -> Self {
        Self(tags)
    }

    pub fn get<A: Annotation>(self) -> Option<&'static A::Value> {
        let tag = self
            .0
            .iter()
            .rev()
            .find(|tag| tag.id == TypeId::of::<A>())?;
        (tag.value as &dyn Any).downcast_ref()
    }

    fn metadata(self) -> Metadata {
        Metadata(
            self.0
                .iter()
                .map(|tag| MetadataEntry {
                    tag: tag.id,
                    name: (tag.name)(),
                    value: tag.value,
                })
                .collect(),
        )
    }
}

#[doc(hidden)]
pub struct CompiledTag {
    id: TypeId,
    name: fn() -> &'static str,
    value: &'static (dyn Any + Sync),
}

impl CompiledTag {
    pub const fn of<A: Annotation>() -> Self {
        Self {
            id: TypeId::of::<A>(),
            name: type_name::<A>,
            value: A::VALUE,
        }
    }
}

/// Static scheduling information for a concrete route path.
pub trait StaticPath {
    const COMPILED: &'static CompiledTopology;
}
