// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Type checking for dependencies in a concrete route declaration.
//!
//! The builder has already resolved the field and payload types. The remaining
//! question is whether every stage can run once its payload and prerequisites
//! arrive. First, `TracePath` projects the resolved path into dependency rows.
//! Then `KeyUniqueness` and `CheckRows` check those rows against the *whole*
//! declaration, so a reference can name a stage in a later sibling arm.
//!
//! For example, if payload flows from keyed A through an unkeyed wait to
//! keyed B, B's row depends on A. Giving A an explicit prerequisite on B
//! closes a cycle. The walk sees A → B → A even though the wait has no key.
//! All of these lists and walks are types evaluated by rustc during trait
//! selection. None contributes storage to an instruction invocation.

use std::marker::PhantomData;

use super::{
    RouteDeclaration,
    builder::{Branch, DeliverFork, ForkJoin, Node, PreserveOrigin, Sequence},
    control::{After, Key, Stage, Unkeyed},
};

/// The first route-local key accepted by [StaticRouteDeclaration].
///
/// Give keys descriptive names with type aliases. Use [KeyNext] for additional
/// distinct keys. Key order does not constrain stage order.
pub struct KeyZero;

/// A route-local key distinct from its predecessor.
pub struct KeyNext<Previous>(PhantomData<fn() -> Previous>);

/// A route declaration whose payload and control dependencies Rust has checked.
///
/// A route function with this return bound is checked at its definition,
/// even if the function is never called.
///
/// The `#[route]` attribute supplies this bound for a function returning
/// [RouteDeclaration]. Its labels name occurrences within that function or
/// fragment. A caller can reuse a fragment twice because each use introduces
/// fresh keys. Dependencies may cross sibling arms through keys in their
/// shared scope. Every requested key must occur in the returned path, and
/// payload flow together with explicit prerequisites must be acyclic.
pub trait StaticRouteDeclaration<I, M, C: ?Sized>:
    RouteDeclaration<I, M, C> + sealed::Valid<I, M, C>
{
}

impl<I, M, C: ?Sized, D> StaticRouteDeclaration<I, M, C> for D where
    D: RouteDeclaration<I, M, C> + sealed::Valid<I, M, C>
{
}

mod sealed {
    use super::{End, KeyUniqueness, Trace, TracePath, ValidateUniqueKeys};
    use crate::route::RouteDeclaration;

    // Keeping this bound private makes its blanket implementation the proof
    // for every public StaticRouteDeclaration. Both lists start empty at entry.
    pub trait Valid<I, M, C: ?Sized> {}

    impl<I, M, C: ?Sized, D> Valid<I, M, C> for D
    where
        D: RouteDeclaration<I, M, C>,
        D::Path: TracePath<End, End>,
        <D::Path as TracePath<End, End>>::Result: CheckTrace,
    {
    }

    trait CheckTrace {}
    impl<Rows: KeyUniqueness, Prerequisites> CheckTrace for Trace<Rows, Prerequisites> where
        Rows::Result: ValidateUniqueKeys<Rows>
    {
    }
}

// Cons and End encode lists in associated types. A row list is the key
// lookup table. A list of bare keys describes outstanding prerequisites.
struct End;

struct Cons<Head, Tail>(PhantomData<fn() -> (Head, Tail)>);

trait Append<Tail> {
    type Result;
}

impl<Tail> Append<Tail> for End {
    type Result = Tail;
}

impl<Head, Rest: Append<Tail>, Tail> Append<Tail> for Cons<Head, Rest> {
    type Result = Cons<Head, Rest::Result>;
}

/// Prepend this node's explicit `after` keys to its inherited payload dependencies.
trait WithPrerequisites<Incoming> {
    type Result;
}

impl<Incoming> WithPrerequisites<Incoming> for () {
    type Result = Incoming;
}

impl<K, Tail: WithPrerequisites<Incoming>, Incoming> WithPrerequisites<Incoming>
    for After<K, Tail>
{
    type Result = Cons<K, Tail::Result>;
}

// A payload path only needs to carry the nearest keyed stages and any explicit
// prerequisites it crosses. A keyed stage's row already records what can block
// that stage. Following the rows therefore detects cycles involving both sorts
// of edge, including cycles through unkeyed nodes and synthetic joins.
struct Row<K, Dependencies>(PhantomData<fn() -> (K, Dependencies)>);

// Rows accumulate across the entire declaration. Prerequisites describe only
// the payload exiting the current path and become the next path's Incoming.
struct Trace<Rows, Prerequisites>(PhantomData<fn() -> (Rows, Prerequisites)>);

// An unkeyed node can still request a missing key. Record its requests even
// at a terminal arm, where no later keyed node would inherit them.
trait RecordRequests<Rows> {
    type Result;
}

impl<Rows> RecordRequests<Rows> for () {
    type Result = Rows;
}

impl<K, Tail, Rows> RecordRequests<Rows> for After<K, Tail>
where
    Self: WithPrerequisites<End>,
{
    type Result = Cons<Row<Unkeyed, <Self as WithPrerequisites<End>>::Result>, Rows>;
}

trait TracePath<Incoming, Rows> {
    type Result;
}

impl<N, A, E, D, Incoming, Rows> TracePath<Incoming, Rows>
    for Node<N, A, E, PreserveOrigin, Stage<Unkeyed, D>>
where
    D: WithPrerequisites<Incoming> + RecordRequests<Rows>,
{
    type Result =
        Trace<<D as RecordRequests<Rows>>::Result, <D as WithPrerequisites<Incoming>>::Result>;
}

// Downstream nodes need only K: following K's row recovers everything that
// blocked this node. This also keeps unkeyed sequences out of the lookup table.
impl<N, A, E, K, D, Incoming, Rows> TracePath<Incoming, Rows>
    for Node<N, A, E, PreserveOrigin, Stage<Key<K>, D>>
where
    K: Compare<K>,
    D: WithPrerequisites<Incoming>,
{
    type Result = Trace<Cons<Row<Key<K>, D::Result>, Rows>, Cons<K, End>>;
}

trait FollowWith<R> {
    type Result;
}

impl<Rows, Prerequisites, R: TracePath<Prerequisites, Rows>> FollowWith<R>
    for Trace<Rows, Prerequisites>
{
    type Result = R::Result;
}

impl<L, E, R, Incoming, Rows> TracePath<Incoming, Rows> for Sequence<L, E, R>
where
    L: TracePath<Incoming, Rows>,
    L::Result: FollowWith<R>,
{
    type Result = <L::Result as FollowWith<R>>::Result;
}

// Convert the builder's fixed-arity tuples once so the graph walk below
// handles each supported fork arity with the same recursion.
trait IntoBranches {
    type List;
}

macro_rules! branch_list {
    () => { End };
    ($head:ident $(, $tail:ident)*) => { Cons<$head, branch_list!($($tail),*)> };
}

macro_rules! into_branches {
    ($(($branch:ident, $edge:ident, $value:ident, $index:tt)),+) => {
        impl<$($branch, $edge,)+> IntoBranches for ($(Branch<$edge, $branch>,)+) {
            type List = branch_list!($($branch),+);
        }
    };
}
for_each_branch_tuple!(into_branches);

// Every arm starts at Split. Carrying the preceding arm's Exit into the next
// arm would invent an ordering between siblings. Only the join inherits all
// exits; Rows must collect every arm so cross-arm lookups see the whole graph.
trait TraceBranches<Split, Rows, Joined> {
    type Result;
}

impl<Split, Rows, Joined> TraceBranches<Split, Rows, Joined> for End {
    type Result = Trace<Rows, Joined>;
}

trait ContinueBranches<Split, Joined, Tail> {
    type Result;
}

impl<Rows, Exit, Split, Joined: Append<Exit>, Tail> ContinueBranches<Split, Joined, Tail>
    for Trace<Rows, Exit>
where
    Tail: TraceBranches<Split, Rows, Joined::Result>,
{
    type Result = Tail::Result;
}

impl<Head, Tail, Split, Rows, Joined> TraceBranches<Split, Rows, Joined> for Cons<Head, Tail>
where
    Head: TracePath<Split, Rows>,
    Head::Result: ContinueBranches<Split, Joined, Tail>,
{
    type Result = <Head::Result as ContinueBranches<Split, Joined, Tail>>::Result;
}

trait TraceFork<Branches> {
    type Result;
}

impl<Rows, Split, B: IntoBranches> TraceFork<B> for Trace<Rows, Split>
where
    B::List: TraceBranches<Split, Rows, End>,
{
    type Result = <B::List as TraceBranches<Split, Rows, End>>::Result;
}

impl<S, B, Incoming, Rows> TracePath<Incoming, Rows> for ForkJoin<S, B>
where
    S: TracePath<Incoming, Rows>,
    S::Result: TraceFork<B>,
{
    type Result = <S::Result as TraceFork<B>>::Result;
}

// A delivery fork has no join vertex. Keep the rows from traversing its arms,
// then project its split as the endpoint, matching topology inspection.
trait ContinueFromSplit<Split> {
    type Result;
}

impl<Rows, Joined, Split> ContinueFromSplit<Split> for Trace<Rows, Joined> {
    type Result = Trace<Rows, Split>;
}

trait TraceDelivery<B> {
    type Result;
}

impl<Rows, Split, B> TraceDelivery<B> for Trace<Rows, Split>
where
    Self: TraceFork<B>,
    <Self as TraceFork<B>>::Result: ContinueFromSplit<Split>,
{
    type Result = <<Self as TraceFork<B>>::Result as ContinueFromSplit<Split>>::Result;
}

impl<S, B, Incoming, Rows> TracePath<Incoming, Rows> for DeliverFork<S, B>
where
    S: TracePath<Incoming, Rows>,
    S::Result: TraceDelivery<B>,
{
    type Result = <S::Result as TraceDelivery<B>>::Result;
}

struct Same;

struct Different;

// Comparing zero and successor shapes gives disjoint trait implementations
// on stable Rust. Equality of two successors reduces to their predecessors.
trait Compare<Rhs> {
    type Result;
}

impl Compare<KeyZero> for KeyZero {
    type Result = Same;
}

impl<N> Compare<KeyNext<N>> for KeyZero {
    type Result = Different;
}

impl<N> Compare<KeyZero> for KeyNext<N> {
    type Result = Different;
}

impl<L: Compare<R>, R> Compare<KeyNext<R>> for KeyNext<L> {
    type Result = L::Result;
}

struct Missing;

struct Found<Dependencies>(PhantomData<fn() -> Dependencies>);

// Used for both the full key table and the current DFS stack. Unkeyed rows
// validate requests but can never be the target of a reference.
trait Lookup<K> {
    type Result;
}

impl<K> Lookup<K> for End {
    type Result = Missing;
}

impl<K, D, Tail: Lookup<K>> Lookup<K> for Cons<Row<Unkeyed, D>, Tail> {
    type Result = Tail::Result;
}

impl<K: Compare<Other>, Other, D, Tail> Lookup<K> for Cons<Row<Key<Other>, D>, Tail>
where
    K::Result: Resolve<K, D, Tail>,
{
    type Result = <K::Result as Resolve<K, D, Tail>>::Result;
}

trait Resolve<K, D, Tail> {
    type Result;
}

impl<K, D, Tail> Resolve<K, D, Tail> for Same {
    type Result = Found<D>;
}

impl<K, D, Tail: Lookup<K>> Resolve<K, D, Tail> for Different {
    type Result = Tail::Result;
}

// Check duplicate declarations before the DFS. A repeated key would otherwise
// make two distinct operations look like the same vertex in a cycle.
struct Unique;

struct Duplicate;

trait KeyUniqueness {
    type Result;
}

impl KeyUniqueness for End {
    type Result = Unique;
}

impl<D, Tail: KeyUniqueness> KeyUniqueness for Cons<Row<Unkeyed, D>, Tail> {
    type Result = Tail::Result;
}

impl<K, D, Tail: KeyUniqueness + Lookup<K>> KeyUniqueness for Cons<Row<Key<K>, D>, Tail>
where
    <Tail as Lookup<K>>::Result: CombineUniqueness<<Tail as KeyUniqueness>::Result>,
{
    type Result =
        <<Tail as Lookup<K>>::Result as CombineUniqueness<<Tail as KeyUniqueness>::Result>>::Result;
}

trait CombineUniqueness<Tail> {
    type Result;
}

impl<Tail> CombineUniqueness<Tail> for Missing {
    type Result = Tail;
}

impl<D, Tail> CombineUniqueness<Tail> for Found<D> {
    type Result = Duplicate;
}

#[diagnostic::on_unimplemented(message = "duplicate route stage key")]
trait ValidateUniqueKeys<Rows> {}
impl<Rows: CheckRows<Rows>> ValidateUniqueKeys<Rows> for Unique {}

// Start an independent walk for each row. All stays fixed as the row cursor
// advances, allowing forward references. Put a keyed root on its own stack
// so a direct self-dependency takes the same diagnostic path as a longer cycle.
trait CheckRows<All> {}

impl<All> CheckRows<All> for End {}

impl<D: CheckDependencies<All, End>, Tail: CheckRows<All>, All> CheckRows<All>
    for Cons<Row<Unkeyed, D>, Tail>
{
}

impl<K, D, Tail: CheckRows<All>, All> CheckRows<All> for Cons<Row<Key<K>, D>, Tail> where
    D: CheckDependencies<All, Cons<Row<Key<K>, End>, End>>
{
}

// Stack contains only ancestors of this dependency. Sibling dependencies
// share the incoming stack, so both may legitimately depend on the same key.
trait CheckDependencies<All, Stack> {}

impl<All, Stack> CheckDependencies<All, Stack> for End {}

impl<K, Tail: CheckDependencies<All, Stack>, All, Stack: Lookup<K>> CheckDependencies<All, Stack>
    for Cons<K, Tail>
where
    Stack::Result: VisitAcyclicDependency<K, All, Stack>,
{
}

// Only a dependency absent from the current DFS stack can be visited. Requiring
// this proof before recursing keeps even a cyclic path's trait search finite.
#[diagnostic::on_unimplemented(message = "cycle in route payload and control dependencies")]
trait VisitAcyclicDependency<K, All, Stack> {}

impl<K, All: Lookup<K>, Stack> VisitAcyclicDependency<K, All, Stack> for Missing where
    All::Result: KnownStageKey<All, Cons<Row<Key<K>, End>, Stack>>
{
}

#[diagnostic::on_unimplemented(message = "unknown route stage key")]
trait KnownStageKey<All, Stack> {}

impl<D: CheckDependencies<All, Stack>, All, Stack> KnownStageKey<All, Stack> for Found<D> {}
