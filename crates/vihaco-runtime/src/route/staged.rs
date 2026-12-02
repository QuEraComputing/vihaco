// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Bind a typed route and drive a single invocation one stage at a time.
//!
//! [BoundRoute] shares the validated graph across instructions. [Invocation]
//! holds the live state for one instruction. A scheduler uses
//! [RouteInvocation] to discover ready work and choose when it runs.

use std::{
    cell::RefCell,
    future::Future,
    marker::PhantomData,
    pin::Pin,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
    task::{Context, Poll},
};

use eyre::{Result, eyre};

use super::{EdgeId, NodeId, Route, RouteDeclaration, Topology, payload::Entry};

mod operations;
mod path;

static NEXT_INVOCATION: AtomicU64 = AtomicU64::new(0);

type RouteMarker<I, P, M, C> = PhantomData<fn() -> Route<I, P, M, C>>;

/// Reusable route metadata for staged execution.
///
/// [bind_route] pairs a typed path with its inspected topology, preserving
/// authored names and validating the combination of payload and control
/// dependencies. Cloning the binding shares that immutable graph.
/// [Self::begin] uses it to create fresh execution state for each instruction.
pub struct BoundRoute<I, P, M, C: ?Sized> {
    path: RouteMarker<I, P, M, C>,
    plan: Rc<BoundPlan>,
}

struct BoundPlan {
    topology: Topology,
    graph: Graph,
}

/// Validate stage keys and dependencies and bind the resulting graph to its typed path.
///
/// This runs at runtime and allocates the topology and dependency graph.
/// Bind a reused declaration during setup and share the resulting
/// [BoundRoute] across instruction turns.
///
/// # Errors
///
/// Rejects missing or duplicate stage keys and cycles.
pub fn bind_route<I, M, C: ?Sized, D>(declaration: D) -> Result<BoundRoute<I, D::Path, M, C>>
where
    D: RouteDeclaration<I, M, C>,
{
    let topology = declaration.registered_topology();
    let control = topology.control_edges()?;
    let mut graph = Graph {
        edges: vec![Vec::new(); topology.nodes.len()],
        targets: Vec::with_capacity(topology.edges.len()),
        incoming: vec![0; topology.nodes.len()],
    };
    for (index, edge) in topology.edges.iter().enumerate() {
        graph.targets.push(edge.to);
        graph.edges[edge.from].push(Dependency {
            target: edge.to,
            payload: Some(EdgeId(index)),
        });
        graph.incoming[edge.to] += 1;
    }
    for edge in control {
        let target = edge.dependent.0;
        graph.edges[edge.prerequisite.0].push(Dependency {
            target,
            payload: None,
        });
        graph.incoming[target] += 1;
    }
    let _route = declaration.finish();
    Ok(BoundRoute {
        path: PhantomData,
        plan: Rc::new(BoundPlan { topology, graph }),
    })
}

impl<I, P, M, C: ?Sized> Clone for BoundRoute<I, P, M, C> {
    fn clone(&self) -> Self {
        Self {
            path: PhantomData,
            plan: Rc::clone(&self.plan),
        }
    }
}

impl<I, P, M, C: ?Sized> BoundRoute<I, P, M, C> {
    /// The validated route's projected topology, including authored names.
    pub fn topology(&self) -> &Topology {
        &self.plan.topology
    }

    /// Create a local invocation that borrows its machine, instruction, and context.
    ///
    /// The backend starts the stages through the returned invocation, which
    /// shares the graph and can outlive this borrow of the binding. The local
    /// adapter pins its stage futures in boxes. A stage holding a machine
    /// borrow blocks other stages that need that borrow until it is released.
    /// Independent work-handle waits can make progress during that time.
    pub fn begin<'run>(
        &self,
        machine: &'run mut M,
        instruction: &'run I,
        context: &'run C,
    ) -> Invocation<'run, P::Output>
    where
        P: StagedPath<'run, M, I, C>,
    {
        let graph = &self.plan.graph;
        let mut builder = StageBuilder {
            machine: Rc::new(RefCell::new(machine)),
            instruction,
            context,
            stages: Vec::with_capacity(graph.edges.len()),
        };
        let output = P::build(&mut builder);
        assert_eq!(
            builder.stages.len(),
            graph.edges.len(),
            "typed stages must match the topology"
        );
        let id = NEXT_INVOCATION
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .expect("route invocation identities exhausted");
        Invocation {
            id: InvocationId(id),
            stages: builder.stages,
            plan: Rc::clone(&self.plan),
            remaining: graph.incoming.clone(),
            unfinished: graph.edges.len(),
            holder: None,
            handoffs: vec![Handoff::Immediate; graph.targets.len()],
            started: false,
            output: Some(output),
            complete: false,
        }
    }
}

/// A path supported by the local borrowed stage adapter.
///
/// Use this bound for an opaque [RouteDeclaration] that a backend will drive.
pub trait StagedPath<'run, M: 'run, I: 'run, C: ?Sized + 'run> {
    /// The terminal payload of the route.
    type Output: 'run;

    #[doc(hidden)]
    fn build(builder: &mut StageBuilder<'run, M, I, C>) -> Inlet<'run, Self::Output>;
}

impl<'run, M: 'run, I: 'run, C: ?Sized + 'run, P> StagedPath<'run, M, I, C> for P
where
    P: path::BuildPath<'run, M, I, C, Entry>,
{
    type Output = P::Output;

    fn build(builder: &mut StageBuilder<'run, M, I, C>) -> Inlet<'run, Self::Output> {
        P::build(builder, Box::new(|| Entry))
    }
}

type Machine<'run, M> = Rc<RefCell<&'run mut M>>;
type Inlet<'run, T> = Box<dyn FnOnce() -> T + 'run>;
type StageFuture<'run> = Pin<Box<dyn Future<Output = Result<()>> + 'run>>;

struct Graph {
    edges: Vec<Vec<Dependency>>,
    targets: Vec<usize>,
    incoming: Vec<usize>,
}

#[derive(Clone, Copy)]
struct Dependency {
    target: usize,
    payload: Option<EdgeId>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Handoff {
    Immediate,
    Held,
    Ready,
    Queued,
    Delivered,
}

#[doc(hidden)]
pub struct StageBuilder<'run, M, I, C: ?Sized> {
    machine: Machine<'run, M>,
    instruction: &'run I,
    context: &'run C,
    stages: Vec<Stage<'run>>,
}

impl<'run, M, I, C: ?Sized> StageBuilder<'run, M, I, C> {
    fn add<T: 'run>(
        &mut self,
        machine_access: bool,
        future: impl Future<Output = Result<T>> + 'run,
    ) -> Inlet<'run, T> {
        let output = Rc::new(RefCell::new(None));
        let destination = Rc::clone(&output);
        self.stages.push(Stage {
            machine_access,
            state: State::Waiting,
            future: Some(Box::pin(async move {
                *destination.borrow_mut() = Some(future.await?);
                Ok(())
            })),
        });
        Box::new(move || {
            output
                .borrow_mut()
                .take()
                .expect("stage payload has arrived")
        })
    }
}

struct Stage<'run> {
    machine_access: bool,
    state: State,
    future: Option<StageFuture<'run>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Waiting,
    Queued,
    Pending,
    Done,
}

/// Identity of one invocation, independent of its position in a program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InvocationId(u64);

/// Identifies a stage occurrence in a specific invocation.
///
/// Queue the full ticket for a ready start or a wake. The node index can
/// recur on the next instruction using the same route. The invocation ID lets
/// the adapter recognize a delayed event for old work as [StageTurn::Stale].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StageTicket {
    /// The invocation that owns the occurrence.
    pub invocation: InvocationId,
    /// The node in that invocation's bound topology.
    pub node: NodeId,
}

/// Identifies a payload retained on an edge for a backend's delivery policy.
///
/// The invocation owns the value. The backend queues the ticket and returns it
/// through [RouteInvocation::deliver_payload] when its policy allows the
/// consumer to receive the value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DeliveryTicket {
    /// The invocation retaining the payload.
    pub invocation: InvocationId,
    /// The edge whose delivery is waiting.
    pub edge: EdgeId,
}

/// Outcome of one backend-selected stage turn.
#[derive(Debug, PartialEq, Eq)]
pub enum StageTurn<T> {
    /// Await this stage's waker before polling again.
    Pending,
    /// A stage succeeded and may have released other stages.
    Advanced,
    /// Another stage currently holds the machine borrow. Wait for readiness again.
    Blocked,
    /// The notification refers to work that is no longer live.
    Stale,
    /// The whole route completed successfully and produced its terminal value.
    Complete(T),
}

/// The operations a scheduler uses to advance one pinned invocation.
///
/// The invocation tracks which stages have their inputs and satisfied
/// prerequisites. The scheduler takes ready tickets, chooses when to start
/// them, and supplies a task context whose waker can queue the ticket for
/// another poll. A wake requests a poll. Successful stage completion is
/// reported by [StageTurn].
///
/// The interface leaves future storage to the adapter. The local
/// [Invocation] implementation uses individually boxed futures.
pub trait RouteInvocation {
    /// The route's terminal value.
    type Output;

    /// The topology this invocation is driving.
    fn topology(&self) -> &Topology;

    /// Report eligible stage starts once.
    fn take_ready(self: Pin<&mut Self>, emit: &mut dyn FnMut(StageTicket));

    /// Retain a payload on this edge until the backend delivers its ticket.
    fn hold_payload(self: Pin<&mut Self>, edge: EdgeId) -> Result<()>;

    /// Report completed payloads on held edges once.
    fn take_handoffs(self: Pin<&mut Self>, emit: &mut dyn FnMut(DeliveryTicket));

    /// Release a retained payload to its consumer.
    fn deliver_payload(self: Pin<&mut Self>, ticket: DeliveryTicket) -> bool;

    /// Start an eligible stage.
    fn start_stage(
        self: Pin<&mut Self>,
        ticket: StageTicket,
        cx: &mut Context<'_>,
    ) -> Result<StageTurn<Self::Output>>;

    /// Poll a stage that has already started and returned pending.
    fn poll_stage(
        self: Pin<&mut Self>,
        ticket: StageTicket,
        cx: &mut Context<'_>,
    ) -> Result<StageTurn<Self::Output>>;

    /// Whether all stages completed successfully.
    fn is_complete(&self) -> bool;

    /// Close the invocation and release pending work.
    fn cancel(self: Pin<&mut Self>);
}

/// Live execution state for one instruction's staged route.
///
/// Created by [BoundRoute::begin], this local adapter owns the pending stage
/// futures, in-flight payloads and readiness state. It borrows the machine,
/// instruction and context for `'run`. `T` is the route's terminal value.
///
/// Drive it through [RouteInvocation]. It releases stages as dependencies
/// are satisfied, and the scheduler chooses when to start or poll them.
/// Cancelling or dropping it drops pending work and retains effects already
/// applied to the machine.
pub struct Invocation<'run, T> {
    id: InvocationId,
    stages: Vec<Stage<'run>>,
    plan: Rc<BoundPlan>,
    remaining: Vec<usize>,
    unfinished: usize,
    holder: Option<NodeId>,
    handoffs: Vec<Handoff>,
    started: bool,
    output: Option<Inlet<'run, T>>,
    complete: bool,
}

impl<T> Invocation<'_, T> {
    /// The bound topology, including authored names for backend policy.
    pub fn topology(&self) -> &Topology {
        &self.plan.topology
    }

    /// Enqueue currently eligible starts. Each eligible stage is emitted once
    /// until it starts or its borrow becomes blocked.
    pub fn take_ready(&mut self, mut emit: impl FnMut(StageTicket)) {
        if self.output.is_none() {
            return;
        }
        for (index, stage) in self.stages.iter_mut().enumerate() {
            if stage.state == State::Waiting
                && self.remaining[index] == 0
                && (self.holder.is_none() || !stage.machine_access)
            {
                stage.state = State::Queued;
                emit(StageTicket {
                    invocation: self.id,
                    node: NodeId(index),
                });
            }
        }
    }

    /// Have the backend decide when to deliver the payload on this edge.
    ///
    /// # Errors
    ///
    /// Rejects an unknown edge or a change after the invocation starts.
    pub fn hold_payload(&mut self, edge: EdgeId) -> Result<()> {
        eyre::ensure!(
            !self.started && self.output.is_some(),
            "handoffs must be configured before starting"
        );
        let handoff = self
            .handoffs
            .get_mut(edge.0)
            .ok_or_else(|| eyre!("unknown route edge {}", edge.0))?;
        *handoff = Handoff::Held;
        Ok(())
    }

    /// Emit each retained payload's ticket once, after its producer succeeds.
    pub fn take_handoffs(&mut self, mut emit: impl FnMut(DeliveryTicket)) {
        if self.output.is_none() {
            return;
        }
        for (index, handoff) in self.handoffs.iter_mut().enumerate() {
            if *handoff == Handoff::Ready {
                *handoff = Handoff::Queued;
                emit(DeliveryTicket {
                    invocation: self.id,
                    edge: EdgeId(index),
                });
            }
        }
    }

    /// Release a retained payload. Returns false for a stale or unknown ticket.
    pub fn deliver_payload(&mut self, ticket: DeliveryTicket) -> bool {
        if ticket.invocation != self.id || self.output.is_none() {
            return false;
        }
        let Some(handoff @ Handoff::Queued) = self.handoffs.get_mut(ticket.edge.0) else {
            return false;
        };
        *handoff = Handoff::Delivered;
        self.remaining[self.plan.graph.targets[ticket.edge.0]] -= 1;
        true
    }

    /// Start an occurrence obtained from [Self::take_ready].
    ///
    /// # Errors
    ///
    /// Propagates a stage failure after closing the invocation.
    pub fn start_stage(
        &mut self,
        ticket: StageTicket,
        cx: &mut Context<'_>,
    ) -> Result<StageTurn<T>> {
        if ticket.invocation != self.id {
            return Ok(StageTurn::Stale);
        }
        let node = ticket.node;
        let Some(stage) = self.stages.get_mut(node.0) else {
            return Err(eyre!("unknown route stage {}", node.0));
        };
        if self.output.is_none() || stage.state != State::Queued {
            return Ok(StageTurn::Stale);
        }
        if stage.machine_access && self.holder.is_some() {
            stage.state = State::Waiting;
            return Ok(StageTurn::Blocked);
        }
        if stage.machine_access {
            self.holder = Some(node);
        }
        self.started = true;
        self.poll(node, cx)
    }

    /// Poll a pending stage after its waker requests another turn.
    ///
    /// # Errors
    ///
    /// Propagates a stage failure after closing the invocation.
    pub fn poll_stage(
        &mut self,
        ticket: StageTicket,
        cx: &mut Context<'_>,
    ) -> Result<StageTurn<T>> {
        if ticket.invocation != self.id {
            return Ok(StageTurn::Stale);
        }
        let node = ticket.node;
        let Some(stage) = self.stages.get(node.0) else {
            return Err(eyre!("unknown route stage {}", node.0));
        };
        if self.output.is_none() || stage.state != State::Pending {
            return Ok(StageTurn::Stale);
        }
        self.poll(node, cx)
    }

    /// Whether this invocation reached successful completion.
    pub fn is_complete(&self) -> bool {
        self.complete
    }

    /// Close this invocation and drop pending stages in place.
    pub fn cancel(&mut self) {
        self.output = None;
        self.stages.iter_mut().for_each(|stage| {
            stage.future.take();
        });
        self.holder = None;
    }

    fn poll(&mut self, node: NodeId, cx: &mut Context<'_>) -> Result<StageTurn<T>> {
        let stage = &mut self.stages[node.0];
        match stage
            .future
            .as_mut()
            .expect("live stage has a future")
            .as_mut()
            .poll(cx)
        {
            Poll::Pending => {
                stage.state = State::Pending;
                Ok(StageTurn::Pending)
            }
            Poll::Ready(Err(error)) => {
                self.cancel();
                Err(error)
            }
            Poll::Ready(Ok(())) => {
                stage.future.take();
                stage.state = State::Done;
                if self.holder == Some(node) {
                    self.holder = None;
                }
                for dependency in &self.plan.graph.edges[node.0] {
                    if let Some(edge) = dependency.payload
                        && self.handoffs[edge.0] == Handoff::Held
                    {
                        self.handoffs[edge.0] = Handoff::Ready;
                    } else {
                        self.remaining[dependency.target] -= 1;
                    }
                }
                self.unfinished -= 1;
                if self.unfinished == 0 {
                    let output = self.output.take().expect("live invocation has an output")();
                    self.complete = true;
                    Ok(StageTurn::Complete(output))
                } else {
                    Ok(StageTurn::Advanced)
                }
            }
        }
    }
}

impl<T> RouteInvocation for Invocation<'_, T> {
    type Output = T;

    fn topology(&self) -> &Topology {
        Self::topology(self)
    }

    fn take_ready(self: Pin<&mut Self>, emit: &mut dyn FnMut(StageTicket)) {
        self.get_mut().take_ready(emit);
    }

    fn hold_payload(self: Pin<&mut Self>, edge: EdgeId) -> Result<()> {
        self.get_mut().hold_payload(edge)
    }

    fn take_handoffs(self: Pin<&mut Self>, emit: &mut dyn FnMut(DeliveryTicket)) {
        self.get_mut().take_handoffs(emit);
    }

    fn deliver_payload(self: Pin<&mut Self>, ticket: DeliveryTicket) -> bool {
        self.get_mut().deliver_payload(ticket)
    }

    fn start_stage(
        self: Pin<&mut Self>,
        ticket: StageTicket,
        cx: &mut Context<'_>,
    ) -> Result<StageTurn<T>> {
        self.get_mut().start_stage(ticket, cx)
    }

    fn poll_stage(
        self: Pin<&mut Self>,
        ticket: StageTicket,
        cx: &mut Context<'_>,
    ) -> Result<StageTurn<T>> {
        self.get_mut().poll_stage(ticket, cx)
    }

    fn is_complete(&self) -> bool {
        Self::is_complete(self)
    }

    fn cancel(self: Pin<&mut Self>) {
        self.get_mut().cancel();
    }
}
