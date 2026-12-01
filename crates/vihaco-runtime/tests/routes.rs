// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

#![cfg(feature = "derive")]

#[path = "support/routes.rs"]
mod support;

use std::{any::type_name, mem::size_of_val};

use support::{CpuField, Issue, Machine, Message, RelayField, SinkField};
use vihaco_runtime::{NoMessage, route::*};

struct First;
struct Last;

impl Annotation for First {
    type Value = u32;
    const VALUE: &'static u32 = &1;
}

impl Annotation for Last {
    type Value = u32;
    const VALUE: &'static u32 = &2;
}

#[test]
fn repeated_nodes_and_branches_keep_occurrence_names_and_annotations() {
    let declaration = step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>())
        .then(
            execute_instruction_at::<CpuField>()
                .annotate::<First>()
                .named("issue"),
        )
        .then(fork_join(
            duplicate()
                .then_via(
                    edge()
                        .named("left_input")
                        .annotate::<First>()
                        .annotate::<Last>(),
                    apply_effect_at::<SinkField>().named("left"),
                )
                .then_via(
                    edge().annotate::<First>().named("right_input"),
                    apply_effect_at::<SinkField>().named("right"),
                ),
        ));
    let topology = declaration.registered_topology::<Machine, str>();
    let route = declaration.finish::<Machine, str>();
    assert_eq!(size_of_val(&route), 0);
    assert_eq!(route.topology().edges.len(), topology.edges.len());

    let issue = &topology.nodes[topology.named_node("issue").unwrap().0];
    assert_eq!(issue.metadata.get::<First>(), Some(&1));
    let left = topology.named_node("left").unwrap().0;
    let right = topology.named_node("right").unwrap().0;
    assert_ne!(left, right);
    assert_eq!(topology.nodes[left].name, topology.nodes[right].name);

    let incoming = &topology.edges[topology.named_edge("left_input").unwrap().0];
    assert_eq!(incoming.to, left);
    assert_eq!(incoming.metadata.get::<First>(), Some(&1));
    assert_eq!(incoming.metadata.get::<Last>(), Some(&2));
    assert_eq!(incoming.metadata.get_value::<u32>(), Some(&2));
    assert_eq!(incoming.metadata.get_value::<u16>(), None);
    assert_eq!(
        incoming.metadata.names().collect::<Vec<_>>(),
        [type_name::<First>(), type_name::<Last>()]
    );
    let right_incoming = &topology.edges[topology.named_edge("right_input").unwrap().0];
    assert_eq!(incoming.from, right_incoming.from);
    assert_eq!(right_incoming.to, right);
    assert_eq!(topology.nodes.last().unwrap().name, "join results");
    assert_eq!(topology.edges[topology.edges.len() - 2].from, left);
    assert_eq!(topology.edges.last().unwrap().from, right);
}

#[test]
fn host_policy_resolves_names_to_local_indices_and_rejects_bad_targets() {
    let original = step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>())
        .then_via(
            edge().named("execute"),
            execute_instruction_at::<CpuField>().named("issue"),
        )
        .registered_topology::<Machine, str>();
    let edited = step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>())
        .then(attribute_to::<CpuField>().named("extra"))
        .then_via(
            edge().named("execute"),
            execute_instruction_at::<CpuField>().named("issue"),
        )
        .then_via(
            edge().named("duplicate"),
            apply_effect_at::<SinkField>().named("sink"),
        )
        .then_via(
            edge().named("duplicate"),
            apply_effect_at::<SinkField>().named("sink"),
        )
        .registered_topology::<Machine, str>();

    assert_eq!(original.named_edge("execute").unwrap(), EdgeId(0));
    assert_eq!(edited.named_edge("execute").unwrap(), EdgeId(1));
    assert_eq!(original.named_node("issue").unwrap(), NodeId(1));
    assert_eq!(edited.named_node("issue").unwrap(), NodeId(2));
    assert_eq!(
        edited.named_edge("missing").unwrap_err().to_string(),
        "unknown route edge \"missing\""
    );
    assert_eq!(
        edited.named_node("missing").unwrap_err().to_string(),
        "unknown route node \"missing\""
    );
    assert_eq!(
        edited.named_edge("duplicate").unwrap_err().to_string(),
        "ambiguous route edge \"duplicate\""
    );
    assert_eq!(
        edited.named_node("sink").unwrap_err().to_string(),
        "ambiguous route node \"sink\""
    );
}

#[test]
fn waits_and_terminal_forks_preserve_origin_and_handlers_emit_from_destination() {
    let topology = step_graph::<Issue>()
        .begin(build_message_at::<CpuField, Message>())
        .then(execute_async_instruction_at::<CpuField>())
        .then(await_work())
        .then(async_handle_effect_at::<RelayField>().named("receive"))
        .then(
            duplicate()
                .then(handle_effect_at::<SinkField>().named("first"))
                .then(handle_effect_at::<SinkField>().named("second")),
        )
        .registered_topology::<Machine, str>();
    let receive = &topology.nodes[topology.named_node("receive").unwrap().0];
    assert_eq!(receive.source_field, Some(type_name::<CpuField>()));
    assert_eq!(receive.field, Some(type_name::<RelayField>()));
    for name in ["first", "second"] {
        let branch = &topology.nodes[topology.named_node(name).unwrap().0];
        assert_eq!(branch.source_field, Some(type_name::<RelayField>()));
    }
    assert!(
        topology
            .nodes
            .iter()
            .all(|node| node.name != "join results")
    );
}

#[test]
fn split_payloads_join_in_order_and_attribute_the_join_result() {
    let topology = step_graph::<Issue>()
        .begin(async_build_message_at::<CpuField>())
        .then(execute_instruction_at::<CpuField>())
        .then(fork_join(
            split_with(apply_effect_at::<RelayField>())
                .then(async_apply_effect_at::<RelayField>())
                .then(attribute_to::<RelayField>()),
        ))
        .then(attribute_to::<RelayField>().named("attribute_join"))
        .then(handle_effect_at::<SinkField>().named("consume"))
        .registered_topology::<Machine, str>();
    let attribution = &topology.nodes[topology.named_node("attribute_join").unwrap().0];
    assert_eq!(attribution.field, Some(type_name::<RelayField>()));
    let consumer = &topology.nodes[topology.named_node("consume").unwrap().0];
    assert_eq!(consumer.source_field, Some(type_name::<RelayField>()));
}

fn asynchronous_route() -> impl RouteDeclaration<Issue, Machine, str> {
    step_graph::<Issue>()
        .begin(async_prepare_message_at::<CpuField, Message>())
        .then(execute_async_instruction_at::<CpuField>().named("issue"))
}

#[test]
fn reusable_route_declarations_can_hide_their_path_type() {
    let declaration = asynchronous_route();
    assert_eq!(
        declaration
            .registered_topology()
            .named_node("issue")
            .unwrap(),
        NodeId(1)
    );
    assert_eq!(size_of_val(&declaration.finish()), 0);
}

#[test]
fn invalid_routes_do_not_finish() {
    trybuild::TestCases::new().compile_fail("tests/compile_fail/routes/*.rs");
}
