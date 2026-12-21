// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

#![cfg(feature = "derive")]

#[path = "support/routes.rs"]
mod support;

use std::{any::type_name, cell::Cell, mem::size_of_val};

use support::{CpuField, Issue, Machine, Message, RelayField, SinkField};
use vihaco_runtime::{BuildMessage, Execute, HandleEffect, NoMessage, eyre::Result, route::*};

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
        ))
        .then(apply_effect_at::<SinkField>());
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
    let join = topology.edges.last().unwrap().from;
    assert_eq!(topology.nodes[join].name, "join results");
    assert_eq!(topology.edges[topology.edges.len() - 3].from, left);
    assert_eq!(topology.edges[topology.edges.len() - 2].from, right);
}

#[test]
fn host_policy_resolves_names_to_local_indices_and_rejects_bad_targets() {
    let original = step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>())
        .then_via(
            edge().named("execute"),
            execute_instruction_at::<CpuField>().named("issue"),
        )
        .then(apply_effect_at::<SinkField>())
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

struct Issued;

struct MonitorRecorded;

#[route]
fn checked_waveform() -> impl RouteDeclaration<Issue, Machine, str> {
    step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>())
        .then(
            execute_instruction_at::<CpuField>()
                .stage::<AcquisitionIssued>()
                .named("issue"),
        )
        .then(fork_join(
            duplicate()
                .then(
                    handle_effect_at::<RelayField>()
                        .after::<RawWaveformRecorded>()
                        .after::<AcquisitionIssued>()
                        .named("deliver"),
                )
                .then(
                    apply_effect_at::<SinkField>()
                        .stage::<RawWaveformRecorded>()
                        .named("monitor"),
                ),
        ))
        .then(apply_effect_at::<SinkField>())
}

#[test]
fn static_route_accepts_a_later_branch_prerequisite() -> Result<()> {
    let topology = checked_waveform().registered_topology();
    let deliver = topology.named_node("deliver")?;
    let monitor = topology.named_node("monitor")?;
    let issued = topology.named_node("issue")?;
    assert!(monitor.0 > deliver.0);
    assert_eq!(
        topology.control_edges()?,
        [
            ControlEdge {
                prerequisite: monitor,
                dependent: deliver
            },
            ControlEdge {
                prerequisite: issued,
                dependent: deliver
            },
        ],
    );
    Ok(())
}

#[test]
fn typed_prerequisites_resolve_a_later_branch_without_changing_payload_flow() -> Result<()> {
    let declaration = step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>())
        .then(execute_instruction_at::<CpuField>().stage::<Issued>())
        .then(fork_join(
            duplicate()
                .then(
                    handle_effect_at::<RelayField>()
                        .after::<MonitorRecorded>()
                        .after::<Issued>()
                        .after::<MonitorRecorded>()
                        .named("deliver"),
                )
                .then(
                    apply_effect_at::<SinkField>()
                        .named("monitor")
                        .stage::<MonitorRecorded>()
                        .annotate::<First>(),
                ),
        ))
        .then(apply_effect_at::<SinkField>());

    let topology = declaration.registered_topology::<Machine, str>();
    let deliver = topology.named_node("deliver")?;
    let monitor = topology.stage_node::<MonitorRecorded>()?;
    let issued = topology.stage_node::<Issued>()?;
    assert_eq!(topology.named_node("monitor")?, monitor);
    assert_eq!(topology.nodes[monitor.0].metadata.get::<First>(), Some(&1));
    assert_eq!(
        topology.nodes[deliver.0].source_field,
        Some(type_name::<CpuField>())
    );
    assert!(
        topology
            .edges
            .iter()
            .any(|edge| edge.to == deliver.0
                && topology.nodes[edge.from].name == "duplicate payload")
    );

    let control = topology.control_edges()?;
    assert_eq!(
        control,
        [
            ControlEdge {
                prerequisite: monitor,
                dependent: deliver
            },
            ControlEdge {
                prerequisite: issued,
                dependent: deliver
            },
        ],
    );
    assert!(monitor.0 > deliver.0);

    let route = declaration.finish::<Machine, str>();
    assert_eq!(size_of_val(&route), 0);
    assert_eq!(route.topology().control_edges()?, control);
    Ok(())
}

#[test]
fn control_edges_reject_an_unknown_stage_key() {
    let topology = step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>())
        .then(execute_instruction_at::<CpuField>().after::<MonitorRecorded>())
        .then(apply_effect_at::<SinkField>())
        .registered_topology::<Machine, str>();
    let error = topology.control_edges().unwrap_err().to_string();
    assert!(error.contains("unknown route stage key"));
    assert!(error.contains("MonitorRecorded"));
}

#[test]
fn control_edges_reject_duplicate_keys_even_without_a_reference() {
    let topology = step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>().stage::<Issued>())
        .then(execute_instruction_at::<CpuField>().stage::<Issued>())
        .then(apply_effect_at::<SinkField>())
        .registered_topology::<Machine, str>();
    for error in [
        topology.stage_node::<Issued>().unwrap_err(),
        topology.control_edges().unwrap_err(),
    ] {
        assert!(error.to_string().contains("duplicate route stage key"));
    }
}

#[test]
fn control_edges_reject_a_cycle_through_a_payload_edge() {
    let topology = step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>().after::<Issued>())
        .then(execute_instruction_at::<CpuField>().stage::<Issued>())
        .then(apply_effect_at::<SinkField>())
        .registered_topology::<Machine, str>();
    assert!(
        topology
            .control_edges()
            .unwrap_err()
            .to_string()
            .contains("cycle in route payload and control dependencies")
    );
}

fn asynchronous_route() -> impl RouteDeclaration<Issue, Machine, str> {
    step_graph::<Issue>()
        .begin(async_prepare_message_at::<CpuField, Message>())
        .then(execute_async_instruction_at::<CpuField>().named("issue"))
        .then(await_work().named("completion"))
        .then(apply_effect_at::<SinkField>())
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
    assert_eq!(
        declaration
            .registered_topology()
            .named_node("completion")
            .unwrap(),
        NodeId(2)
    );
    assert_eq!(size_of_val(&declaration.finish()), 0);
}

#[test]
fn work_handle_can_borrow_its_input() -> Result<()> {
    struct BorrowedWork<'a>(&'a str);

    impl<'a> WorkHandle for BorrowedWork<'a> {
        type Output = &'a str;

        async fn wait(self) -> Result<Self::Output> {
            Ok(self.0)
        }
    }

    fn completing_future<H: WorkHandle>(work: H) -> impl Future<Output = Result<H::Output>> {
        work.wait()
    }

    let input = String::from("completed");
    let mut work = std::pin::pin!(completing_future(BorrowedWork(&input)));
    let mut task = std::task::Context::from_waker(std::task::Waker::noop());
    let std::task::Poll::Ready(result) = work.as_mut().poll(&mut task) else {
        panic!("the borrowed result is ready");
    };
    assert_eq!(result?, "completed");
    Ok(())
}

#[test]
fn async_route_preparation_accepts_a_borrowed_message() {
    struct Capture<'a>(&'a str);
    struct Input<'a>(&'a str);

    impl<'a> vihaco_runtime::AsyncReusableMessageRecipe<Machine, CpuField, Capture<'a>, str>
        for Input<'a>
    {
        type Error = std::convert::Infallible;

        async fn prepare(
            _: &mut Machine,
            instruction: &Capture<'a>,
            _: &str,
        ) -> Result<Self, Self::Error> {
            Ok(Self(instruction.0))
        }
    }

    impl<'a> vihaco_runtime::AsyncExecute<Capture<'a>> for support::Cpu {
        type Message = Input<'a>;
        type Effect = &'a str;
        type Error = std::convert::Infallible;

        async fn execute(
            &mut self,
            _: &Capture<'a>,
            message: Self::Message,
        ) -> Result<Self::Effect, Self::Error> {
            Ok(message.0)
        }
    }

    fn assert_route<'a>(_: &Capture<'a>) {
        let route = step_graph::<Capture<'a>>()
            .begin(async_prepare_message_at::<CpuField, Input<'a>>())
            .then(execute_async_instruction_at::<CpuField>())
            .then(apply_effect_at::<SinkField>())
            .finish::<Machine, str>();
        assert_eq!(size_of_val(&route), 0);
    }

    let input = String::from("capture");
    assert_route(&Capture(&input));
}

#[test]
fn invalid_routes_do_not_finish() {
    trybuild::TestCases::new().compile_fail("tests/compile_fail/routes/*.rs");
}

struct BorrowedInstruction(u32);

struct InstructionMessage(*const BorrowedInstruction);

struct BorrowedEffect(u32);

impl BuildMessage<CpuField, BorrowedInstruction, str, InstructionMessage> for Machine {
    fn build_message(
        &mut self,
        instruction: &BorrowedInstruction,
        context: &str,
    ) -> Result<InstructionMessage> {
        assert_eq!(context, "borrowed context");
        Ok(InstructionMessage(std::ptr::from_ref(instruction)))
    }
}

impl Execute<BorrowedInstruction> for support::Cpu {
    type Message = InstructionMessage;
    type Effect = BorrowedEffect;
    type Error = std::convert::Infallible;

    fn execute(
        &mut self,
        instruction: &BorrowedInstruction,
        message: InstructionMessage,
    ) -> Result<BorrowedEffect, Self::Error> {
        assert_eq!(message.0, std::ptr::from_ref(instruction));
        Ok(BorrowedEffect(instruction.0))
    }
}

impl HandleEffect<CpuField, RelayField, BorrowedEffect, str> for Machine {
    type Effect = u32;

    fn handle_effect(&mut self, effect: BorrowedEffect, context: &str) -> Result<u32> {
        assert_eq!(context, "borrowed context");
        assert_eq!(effect.0, 7);
        Ok(effect.0)
    }
}

fn complete(future: impl Future<Output = Result<()>>) -> Result<()> {
    use std::{
        pin::pin,
        task::{Context, Poll, Waker},
    };
    match pin!(future)
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(result) => result,
        Poll::Pending => panic!("test route's synchronous hooks suspended"),
    }
}

#[route(compile)]
fn borrowed() -> impl RouteDeclaration<BorrowedInstruction, Machine, str> {
    step_graph::<BorrowedInstruction>()
        .begin(build_message_at::<CpuField, InstructionMessage>())
        .then(execute_instruction_at::<CpuField>())
        .then(handle_effect_at::<RelayField>())
        .then(apply_effect_at::<SinkField>())
}

#[test]
fn compiled_route_passes_the_original_instruction_and_context_to_hooks() -> Result<()> {
    let mut machine = Machine {
        cpu: support::Cpu,
        relay: support::Relay,
        sink: support::Sink,
    };
    let instruction = BorrowedInstruction(7);
    let context = String::from("borrowed context");
    complete(borrowed().bind_async(&instruction, &context, &())(
        &mut machine,
    ))
}

impl HandleEffect<RelayField, SinkField, u16, Cell<u8>> for Machine {
    type Effect = ();

    fn handle_effect(&mut self, _: u16, deliveries: &Cell<u8>) -> Result<()> {
        deliveries.set(deliveries.get() + 1);
        Ok(())
    }
}

impl HandleEffect<RelayField, SinkField, u8, Cell<u8>> for Machine {
    type Effect = ();

    fn handle_effect(&mut self, _: u8, deliveries: &Cell<u8>) -> Result<()> {
        deliveries.set(deliveries.get() + 1);
        Ok(())
    }
}

#[route(compile)]
fn terminal_fork() -> impl RouteDeclaration<Issue, Machine, Cell<u8>> {
    step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>())
        .then(execute_instruction_at::<CpuField>())
        .then(
            split_with(apply_effect_at::<RelayField>())
                .then(handle_effect_at::<SinkField>())
                .then(handle_effect_at::<SinkField>()),
        )
}

#[test]
fn compiled_terminal_fork_runs_without_a_join() -> Result<()> {
    let mut machine = Machine {
        cpu: support::Cpu,
        relay: support::Relay,
        sink: support::Sink,
    };
    let deliveries = Cell::new(0);
    complete(terminal_fork().bind_async(&Issue, &deliveries, &())(
        &mut machine,
    ))?;
    assert_eq!(deliveries.get(), 2);
    Ok(())
}

type Delivered = ();

#[route]
mod fragment_routes {
    use super::*;

    #[fragment]
    fn issue() {
        prepare_message_at::<CpuField, NoMessage>().then(execute_instruction_at::<CpuField>())
    }

    #[fragment]
    fn receive_reply() {
        attribute_to::<CpuField>()
            .stage::<Start>()
            .then(handle_effect_at::<RelayField>().after::<Start>())
    }

    #[fragment]
    fn deliver() {
        receive_reply().then(handle_effect_at::<SinkField>())
    }

    #[route(compile)]
    pub(super) fn broadcast() -> impl RouteDeclaration<Issue, Machine, str> {
        step_graph::<Issue>()
            .begin(issue())
            .then(fork_join(duplicate().then(deliver()).then(deliver())))
            .then(apply_effect_at::<SinkField>())
    }
}

#[test]
fn repeated_fragment_uses_have_private_prerequisites_and_field_origins() -> Result<()> {
    let topology = fragment_routes::broadcast().registered_topology();
    assert_eq!(
        topology.control_edges()?,
        [
            ControlEdge {
                prerequisite: NodeId(3),
                dependent: NodeId(4)
            },
            ControlEdge {
                prerequisite: NodeId(6),
                dependent: NodeId(7)
            },
        ]
    );
    for sink in [5, 8] {
        assert_eq!(
            topology.nodes[sink].source_field,
            Some(type_name::<RelayField>())
        );
    }
    Ok(())
}

impl HandleEffect<CpuField, SinkField, u32, Cell<Option<u32>>> for Machine {
    type Effect = Delivered;

    fn handle_effect(&mut self, value: u32, inbox: &Cell<Option<u32>>) -> Result<Delivered> {
        inbox.set(Some(value));
        Ok(())
    }
}

#[test]
fn an_instruction_can_retire_after_handoff_to_pending_work() -> Result<()> {
    let mut machine = Machine {
        cpu: support::Cpu,
        relay: support::Relay,
        sink: support::Sink,
    };
    let inbox = Cell::new(None);
    #[route(compile)]
    fn handoff() -> impl RouteDeclaration<Issue, Machine, Cell<Option<u32>>> {
        step_graph::<Issue>()
            .begin(prepare_message_at::<CpuField, NoMessage>())
            .then(execute_instruction_at::<CpuField>())
            .then(handle_effect_at::<SinkField>())
    }
    complete(handoff().bind_async(&Issue, &inbox, &())(&mut machine))?;
    assert_eq!(inbox.take(), Some(0));
    Ok(())
}
