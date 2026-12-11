// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Zero-sized declarations for operations and the paths that connect them.
//!
//! `Plan` composes nodes, sequences, and forks without a machine or a driver.
//! Execution constructors mark their nodes. A finished step must contain
//! exactly one execution node, with none inside fork/join paths. Payload
//! compatibility is checked against the machine and context when finishing.

use super::{
    annotations::{Annotated, Annotation, Named, Unannotated},
    control::{After, Key, Stage, Unkeyed},
    inspection::{Describe, Topology},
    payload::{Entry, Payload},
};
use std::marker::PhantomData;

/// Carries a type in a declaration without storing or owning a value of that type.
type TypeMarker<T> = PhantomData<fn() -> T>;

/// Describes a connection before it is attached to a path.
///
/// The type parameter `A` holds the annotation list projected onto that edge.
pub struct Edge<A, Names = ()>(TypeMarker<A>, Names);

/// Creates an unannotated connection descriptor.
pub fn edge() -> Edge<Unannotated> {
    Edge(PhantomData, ())
}

impl<A> Edge<A> {
    /// Attaches a metadata tag to the edge.
    pub fn annotate<T: Annotation>(self) -> Edge<Annotated<A, T>> {
        Edge(PhantomData, ())
    }
}

impl<A> Edge<A> {
    /// Names this handoff for topology inspection and backend policy.
    pub fn named(self, name: &'static str) -> Edge<Named<A>, &'static str> {
        Edge(PhantomData, name)
    }
}

impl<A> Edge<Named<A>, &'static str> {
    /// Attaches metadata while preserving the edge's name.
    pub fn annotate<T: Annotation>(self) -> Edge<Named<Annotated<A, T>>, &'static str> {
        Edge(PhantomData, self.1)
    }
}

/// A path and the metadata values used when registering it.
pub struct Plan<P, Names = ()>(TypeMarker<P>, Names);

/// Describes one operation occurrence of type `N` with annotations `A`.
///
/// Using the same node type twice in a path produces two occurrences in the
/// inspected topology.
pub struct Node<N, A, Execution, Origin = PreserveOrigin, S = Stage>(
    TypeMarker<(N, A, Execution, Origin, S)>,
);

/// The descriptor for a single unannotated operation.
pub type NodePlan<N, Execution = NoInstruction, Origin = PreserveOrigin> =
    Plan<Node<N, Unannotated, Execution, Origin>>;

/// Turns an operation type into a plan that can participate in the graph.
pub(super) fn node<N, Execution, Origin>() -> NodePlan<N, Execution, Origin> {
    Plan(PhantomData, ())
}

type StagedNode<N, A, Execution, Origin, Key, Dependencies, Names> =
    Plan<Node<N, A, Execution, Origin, Stage<Key, Dependencies>>, Names>;

impl<N, A, Execution, Origin, K, Dependencies, Names>
    StagedNode<N, A, Execution, Origin, K, Dependencies, Names>
{
    /// Attaches a metadata tag to the node.
    pub fn annotate<T: Annotation>(
        self,
    ) -> StagedNode<N, Annotated<A, T>, Execution, Origin, K, Dependencies, Names> {
        Plan(PhantomData, self.1)
    }
}

impl<N, A, Execution, Origin, K, Dependencies>
    StagedNode<N, A, Execution, Origin, K, Dependencies, ()>
{
    /// Names this operation occurrence in the topology.
    pub fn named(
        self,
        name: &'static str,
    ) -> StagedNode<N, Named<A>, Execution, Origin, K, Dependencies, &'static str> {
        Plan(PhantomData, name)
    }
}

impl<N, A, Execution, Origin, Dependencies, Names>
    StagedNode<N, A, Execution, Origin, Unkeyed, Dependencies, Names>
{
    /// Gives this operation occurrence a typed key within this route.
    ///
    /// Another operation can use `after::<Key>()` to depend on its successful
    /// completion. Resolve keys through [Topology::control_edges] at setup.
    pub fn stage<K: 'static>(
        self,
    ) -> StagedNode<N, A, Execution, Origin, Key<K>, Dependencies, Names> {
        Plan(PhantomData, self.1)
    }
}

impl<N, A, Execution, Origin, K, Dependencies, Names>
    StagedNode<N, A, Execution, Origin, K, Dependencies, Names>
{
    /// Requires the stage identified by `Prerequisite` to complete successfully.
    ///
    /// All prerequisites must complete before this operation starts. Its payload
    /// still comes from the preceding operation on its path.
    pub fn after<Prerequisite: 'static>(
        self,
    ) -> StagedNode<N, A, Execution, Origin, K, After<Prerequisite, Dependencies>, Names> {
        Plan(PhantomData, self.1)
    }
}

/// Connects the output of path `L` to the input of path `R`.
///
/// `E` describes the edge's annotations.
pub struct Sequence<L, E, R>(TypeMarker<(L, E, R)>);

impl<L, Names> Plan<L, Names> {
    /// Connects the next path through an unannotated edge.
    pub fn then<R: PathPlan>(
        self,
        next: R,
    ) -> Connected<L, Unannotated, R::Path, Names, (), R::Names> {
        self.then_via(edge(), next)
    }

    /// Connects the next path through an explicitly configured edge.
    pub fn then_via<E, EdgeNames, R: PathPlan>(
        self,
        connection: Edge<E, EdgeNames>,
        next: R,
    ) -> Connected<L, E, R::Path, Names, EdgeNames, R::Names> {
        Plan(PhantomData, (self.1, connection.1, next.into_names()))
    }
}

type Connected<L, E, R, Left, Link, Right> = Plan<Sequence<L, E, R>, (Left, Link, Right)>;

/// A declaration that can be appended to an existing path.
pub trait PathPlan {
    type Path;
    type Names;

    fn into_names(self) -> Self::Names;
}

impl<P, Names> PathPlan for Plan<P, Names> {
    type Path = P;
    type Names = Names;

    fn into_names(self) -> Names {
        self.1
    }
}

/// Carries the edge from a split to the first node in one branch.
pub struct Branch<E, P>(TypeMarker<(E, P)>);

/// Accumulates one continuation per element of the split payload.
pub struct Fork<S, Branches, Names = ()>(TypeMarker<(S, Branches)>, Names);

/// Starts a fork whose input node supplies a tuple of branch payloads.
pub fn split_with<S, Names>(plan: Plan<S, Names>) -> Fork<S, (), Names> {
    Fork(PhantomData, plan.1)
}

/// Appends an arm to a type-only branch tuple.
pub trait AppendBranch<Next> {
    type Branches;
}

impl<Next> AppendBranch<Next> for () {
    type Branches = (Next,);
}

impl<A, Next> AppendBranch<Next> for (A,) {
    type Branches = (A, Next);
}

macro_rules! append_branch {
    ($(($branch:ident, $input:ident, $value:ident, $index:tt)),+) => {
        impl<$($branch,)+ Next> AppendBranch<Next> for ($($branch,)+) {
            type Branches = ($($branch,)+ Next);
        }
    };
}
for_each_branch_tuple!(append_branch);

type ExtendedFork<S, B, E, P, Names, EdgeNames, BranchNames> =
    Fork<S, <B as AppendBranch<Branch<E, P>>>::Branches, (Names, (EdgeNames, BranchNames))>;

impl<S, Branches, Names> Fork<S, Branches, Names> {
    /// Sends the next tuple element into this branch.
    pub fn then<P: PathPlan>(
        self,
        path: P,
    ) -> ExtendedFork<S, Branches, Unannotated, P::Path, Names, (), P::Names>
    where
        Branches: AppendBranch<Branch<Unannotated, P::Path>>,
    {
        self.then_via(edge(), path)
    }

    /// Sends the next tuple element into this branch through a configured edge.
    pub fn then_via<E, EdgeNames, P: PathPlan>(
        self,
        connection: Edge<E, EdgeNames>,
        path: P,
    ) -> ExtendedFork<S, Branches, E, P::Path, Names, EdgeNames, P::Names>
    where
        Branches: AppendBranch<Branch<E, P::Path>>,
    {
        Fork(PhantomData, (self.1, (connection.1, path.into_names())))
    }
}

/// Splits an input and returns all branch results in declaration order.
pub struct ForkJoin<S, Branches>(TypeMarker<(S, Branches)>);

/// Splits an input into terminal delivery branches.
pub struct DeliverFork<S, Branches>(TypeMarker<(S, Branches)>);

impl<S, Branches, Names> PathPlan for Fork<S, Branches, Names> {
    type Path = DeliverFork<S, Branches>;
    type Names = Names;

    fn into_names(self) -> Names {
        self.1
    }
}

/// Joins the results of a fork for use by the next route node.
pub fn fork_join<S, Branches, Names>(
    fork: Fork<S, Branches, Names>,
) -> Plan<ForkJoin<S, Branches>, Names> {
    Plan(PhantomData, fork.1)
}

/// Marks a path with no instruction execution.
pub struct NoInstruction;

/// Marks a path with exactly one instruction execution.
pub struct OneInstruction;

/// Counts instruction executions in a valid path.
///
/// The count is partial: two sequential execution sites have no combined
/// count, and fork splits and arms must each have zero. The complete builder
/// requires one, allowing a fragment to supply the designated execution.
pub trait InstructionCount {
    type Count;
}

impl<N, A, Execution, Origin, S> InstructionCount for Node<N, A, Execution, Origin, S> {
    type Count = Execution;
}

/// Combines the counts of two sequential paths. Two execution sites conflict.
pub trait CombineCount<R> {
    type Count;
}

impl<R> CombineCount<R> for NoInstruction {
    type Count = R;
}

impl CombineCount<NoInstruction> for OneInstruction {
    type Count = OneInstruction;
}

impl<L, E, R> InstructionCount for Sequence<L, E, R>
where
    L: InstructionCount,
    R: InstructionCount,
    L::Count: CombineCount<R::Count>,
{
    type Count = <L::Count as CombineCount<R::Count>>::Count;
}

impl<E, P: InstructionCount> InstructionCount for Branch<E, P> {
    type Count = P::Count;
}

impl<S: InstructionCount<Count = NoInstruction>, B: BranchPaths> InstructionCount
    for ForkJoin<S, B>
{
    type Count = NoInstruction;
}

impl<S: InstructionCount<Count = NoInstruction>, B: BranchPaths> InstructionCount
    for DeliverFork<S, B>
{
    type Count = NoInstruction;
}

/// A supported branch tuple with no designated instruction execution.
pub trait BranchPaths {}

macro_rules! branch_paths {
    ($(($branch:ident, $input:ident, $value:ident, $index:tt)),+) => {
        impl<$($branch: InstructionCount<Count = NoInstruction>,)+> BranchPaths for ($($branch,)+) {}
    };
}
for_each_branch_tuple!(branch_paths);

/// No single field is known to have produced the payload.
pub struct NoOrigin;

/// A payload produced by field `F`.
pub struct FieldOrigin<F>(TypeMarker<F>);

/// A node such as a wait preserves the provenance of the incoming payload.
pub struct PreserveOrigin;

/// A field operation attributes its output to the field that produced it.
pub struct EmitsFrom<F>(TypeMarker<F>);

/// A composite effect node needs the input's field to select its implementation.
pub struct BindOrigin;

pub trait ResolveOperation<N, Incoming> {
    type Operation;
    type Origin;
}

impl<N, Incoming> ResolveOperation<N, Incoming> for PreserveOrigin {
    type Operation = N;
    type Origin = Incoming;
}

impl<N, Incoming, F> ResolveOperation<N, Incoming> for EmitsFrom<F> {
    type Operation = N;
    type Origin = FieldOrigin<F>;
}

/// Resolves each composite node's source from the topology before execution.
///
/// `Path` replaces operations needing a source with field-qualified ones.
/// `Origin` feeds the next operation. A join has no single originating
/// field, so a composite handler after it needs an explicit attribution.
/// `Exit` distinguishes a path that can feed a successor from a delivery
/// fork whose arms have already consumed the payload.
pub trait ResolveOrigins<Incoming> {
    type Path;
    type Origin;
    type Exit;
}

pub struct SingleExit;

pub struct TerminalDelivery;

impl<N, A, Execution, Flow, S, Incoming> ResolveOrigins<Incoming> for Node<N, A, Execution, Flow, S>
where
    Flow: ResolveOperation<N, Incoming>,
{
    type Path = Node<Flow::Operation, A, Execution, PreserveOrigin, S>;
    type Origin = Flow::Origin;
    type Exit = SingleExit;
}

impl<L, E, R, Incoming> ResolveOrigins<Incoming> for Sequence<L, E, R>
where
    L: ResolveOrigins<Incoming, Exit = SingleExit>,
    R: ResolveOrigins<L::Origin>,
{
    type Path = Sequence<L::Path, E, R::Path>;
    type Origin = R::Origin;
    type Exit = R::Exit;
}

impl<E, P: ResolveOrigins<Incoming>, Incoming> ResolveOrigins<Incoming> for Branch<E, P> {
    type Path = Branch<E, P::Path>;
    type Origin = P::Origin;
    type Exit = P::Exit;
}

impl<S, B, Incoming> ResolveOrigins<Incoming> for ForkJoin<S, B>
where
    S: ResolveOrigins<Incoming, Exit = SingleExit>,
    B: ResolveJoinedBranches<S::Origin>,
{
    type Path = ForkJoin<S::Path, B::Paths>;
    type Origin = NoOrigin;
    type Exit = SingleExit;
}

impl<S, B, Incoming> ResolveOrigins<Incoming> for DeliverFork<S, B>
where
    S: ResolveOrigins<Incoming, Exit = SingleExit>,
    B: ResolveBranches<S::Origin>,
{
    type Path = DeliverFork<S::Path, B::Paths>;
    type Origin = NoOrigin;
    type Exit = TerminalDelivery;
}

pub trait ResolveBranches<Origin> {
    type Paths;
}

pub trait ResolveJoinedBranches<Origin> {
    type Paths;
}

macro_rules! resolve_branches {
    ($(($branch:ident, $input:ident, $value:ident, $index:tt)),+) => {
        impl<Origin, $($branch: ResolveOrigins<Origin>,)+> ResolveBranches<Origin> for ($($branch,)+) {
            type Paths = ($($branch::Path,)+);
        }

        impl<Origin, $($branch: ResolveOrigins<Origin, Exit = SingleExit>,)+> ResolveJoinedBranches<Origin>
            for ($($branch,)+)
        {
            type Paths = ($($branch::Path,)+);
        }
    };
}
for_each_branch_tuple!(resolve_branches);

/// Carries the selected instruction type `I` until `begin` supplies an entry path.
pub struct Start<I>(PhantomData<fn() -> I>);

/// Accumulates the path `P` for instruction `I`.
pub struct StepBuilder<I, P, Names>(TypeMarker<(I, P)>, Names);

/// Names the builder result after appending path `R` to `L` through edge `E`.
pub type ExtendedStep<I, L, E, R, Left, Link, Right> =
    StepBuilder<I, Sequence<L, E, R>, (Left, Link, Right)>;

/// Starts describing a step for instruction type `I`.
pub fn step_graph<I>() -> Start<I> {
    Start(PhantomData)
}

impl<I> Start<I> {
    /// Installs the entry path.
    pub fn begin<P, Names>(self, plan: Plan<P, Names>) -> StepBuilder<I, P, Names> {
        StepBuilder(PhantomData, plan.1)
    }
}

impl<I, P, Names> StepBuilder<I, P, Names> {
    /// Connects the next path through an unannotated edge.
    pub fn then<R: PathPlan>(
        self,
        next: R,
    ) -> ExtendedStep<I, P, Unannotated, R::Path, Names, (), R::Names> {
        self.then_via(edge(), next)
    }

    /// Connects the next path through an explicitly configured edge.
    pub fn then_via<E, EdgeNames, R: PathPlan>(
        self,
        connection: Edge<E, EdgeNames>,
        next: R,
    ) -> ExtendedStep<I, P, E, R::Path, Names, EdgeNames, R::Names> {
        StepBuilder(PhantomData, (self.1, connection.1, next.into_names()))
    }
}

/// Supplies names in the order in which the topology visits their occurrences.
pub trait CollectNames {
    fn collect(&self, names: &mut Vec<&'static str>);
}

impl CollectNames for () {
    fn collect(&self, _: &mut Vec<&'static str>) {}
}

impl CollectNames for &'static str {
    fn collect(&self, names: &mut Vec<&'static str>) {
        names.push(self);
    }
}

impl<L: CollectNames, R: CollectNames> CollectNames for (L, R) {
    fn collect(&self, names: &mut Vec<&'static str>) {
        self.0.collect(names);
        self.1.collect(names);
    }
}

impl<L: CollectNames, E: CollectNames, R: CollectNames> CollectNames for (L, E, R) {
    fn collect(&self, names: &mut Vec<&'static str>) {
        self.0.collect(names);
        self.1.collect(names);
        self.2.collect(names);
    }
}

/// A checked declaration that can be returned from a machine's route function.
///
/// Returning this trait hides the concrete path and lets a caller inspect or finish
/// the same declaration.
pub trait RouteDeclaration<I, M, C: ?Sized> {
    /// Resolved route path, including delivery of every terminal effect.
    type Path: Describe + Payload<M, I, C, Entry, Output = ()>;

    /// Finishes the declaration as a zero-sized route.
    ///
    /// Use [Topology::control_edges] on its topology to validate stage keys
    /// and resolve prerequisites before running it through a backend.
    fn finish(self) -> Route<I, Self::Path, M, C>;

    /// Projects the declaration with its authored names for host registration.
    fn registered_topology(&self) -> Topology;
}

// Check execution count on the authored path, then check payload handoffs
// on the field-resolved path. Only the complete route starts with Entry
// and owes a unit result; intermediate fragment and join outputs stay typed.
impl<I, P, Names, M, C: ?Sized> RouteDeclaration<I, M, C> for StepBuilder<I, P, Names>
where
    P: InstructionCount<Count = OneInstruction> + ResolveOrigins<NoOrigin>,
    P::Path: Payload<M, I, C, Entry, Output = ()> + Describe,
    Names: CollectNames,
{
    type Path = P::Path;

    fn finish(self) -> Route<I, Self::Path, M, C> {
        Route(PhantomData, PhantomData)
    }

    fn registered_topology(&self) -> Topology {
        let mut names = Vec::new();
        self.1.collect(&mut names);
        Topology::describe::<P::Path>(&mut names.into_iter())
    }
}

impl<I, P, Names> StepBuilder<I, P, Names> {
    /// Checks the path against a machine and context and produces a zero-sized route.
    ///
    /// During backend setup, use [Topology::control_edges] to validate its stage
    /// keys and dependencies.
    pub fn finish<M, C: ?Sized>(self) -> Route<I, <Self as RouteDeclaration<I, M, C>>::Path, M, C>
    where
        Self: RouteDeclaration<I, M, C>,
    {
        <Self as RouteDeclaration<I, M, C>>::finish(self)
    }

    /// Projects the checked path with its authored names.
    ///
    /// Register host policies by resolving names through
    /// [Topology::named_node] and [Topology::named_edge].
    pub fn registered_topology<M, C: ?Sized>(&self) -> Topology
    where
        Self: RouteDeclaration<I, M, C>,
    {
        <Self as RouteDeclaration<I, M, C>>::registered_topology(self)
    }
}

/// A checked, zero-sized declaration for one instruction step.
///
/// The type records the instruction, resolved path, machine, and context.
pub struct Route<I, P, M, C: ?Sized>(TypeMarker<(I, P, M)>, PhantomData<fn(&C)>);
