// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use std::{
    cell::{OnceCell, RefCell},
    rc::Rc,
};

use crate::route::{
    builder::{Branch, DeliverFork, ForkJoin, Node, PreserveOrigin, Sequence},
    payload::{JoinedPayload, Payload, TerminalPayload},
};

use super::{Inlet, StageBuilder, operations::Operation};

pub(super) trait BuildPath<'run, M: 'run, I: 'run, C: ?Sized + 'run, T: 'run>:
    Payload<M, I, C, T, Output: 'run>
{
    fn build(
        builder: &mut StageBuilder<'run, M, I, C>,
        input: Inlet<'run, T>,
    ) -> Inlet<'run, Self::Output>;
}

impl<'run, M: 'run, I: 'run, C: ?Sized + 'run, T: 'run, N, A, E, S> BuildPath<'run, M, I, C, T>
    for Node<N, A, E, PreserveOrigin, S>
where
    N: Operation<'run, M, I, C, T>,
{
    fn build(
        builder: &mut StageBuilder<'run, M, I, C>,
        input: Inlet<'run, T>,
    ) -> Inlet<'run, Self::Output> {
        builder.add(
            N::MACHINE_ACCESS,
            N::run(
                Rc::clone(&builder.machine),
                builder.instruction,
                builder.context,
                input,
            ),
        )
    }
}

impl<'run, M: 'run, I: 'run, C: ?Sized + 'run, T: 'run, L, E, R> BuildPath<'run, M, I, C, T>
    for Sequence<L, E, R>
where
    L: BuildPath<'run, M, I, C, T>,
    R: BuildPath<'run, M, I, C, L::Output>,
{
    fn build(
        builder: &mut StageBuilder<'run, M, I, C>,
        input: Inlet<'run, T>,
    ) -> Inlet<'run, Self::Output> {
        let left = L::build(builder, input);
        R::build(builder, left)
    }
}

impl<'run, M: 'run, I: 'run, C: ?Sized + 'run, T: 'run, E, P> BuildPath<'run, M, I, C, T>
    for Branch<E, P>
where
    P: BuildPath<'run, M, I, C, T>,
{
    fn build(
        builder: &mut StageBuilder<'run, M, I, C>,
        input: Inlet<'run, T>,
    ) -> Inlet<'run, Self::Output> {
        P::build(builder, input)
    }
}

impl<'run, M: 'run, I: 'run, C: ?Sized + 'run, T: 'run, S, B> BuildPath<'run, M, I, C, T>
    for ForkJoin<S, B>
where
    S: BuildPath<'run, M, I, C, T>,
    B: BuildBranches<'run, M, I, C, S::Output>,
{
    fn build(
        builder: &mut StageBuilder<'run, M, I, C>,
        input: Inlet<'run, T>,
    ) -> Inlet<'run, Self::Output> {
        let split = S::build(builder, input);
        let results = B::build(builder, split);
        // The traversal emits the synthetic join after all branches, just as inspection does.
        builder.add(false, async move { Ok(results()) })
    }
}

impl<'run, M: 'run, I: 'run, C: ?Sized + 'run, T: 'run, S, B> BuildPath<'run, M, I, C, T>
    for DeliverFork<S, B>
where
    S: BuildPath<'run, M, I, C, T>,
    B: BuildBranches<'run, M, I, C, S::Output> + TerminalPayload<M, I, C, S::Output>,
{
    fn build(
        builder: &mut StageBuilder<'run, M, I, C>,
        input: Inlet<'run, T>,
    ) -> Inlet<'run, Self::Output> {
        let split = S::build(builder, input);
        let results = B::build(builder, split);
        Box::new(move || {
            results();
        })
    }
}

trait BuildBranches<'run, M: 'run, I: 'run, C: ?Sized + 'run, T: 'run>:
    JoinedPayload<M, I, C, T, Output: 'run>
{
    fn build(
        builder: &mut StageBuilder<'run, M, I, C>,
        input: Inlet<'run, T>,
    ) -> Inlet<'run, Self::Output>;
}

struct Split<'run, T> {
    input: RefCell<Option<Inlet<'run, T>>>,
    parts: OnceCell<T>,
}

impl<'run, T> Split<'run, T> {
    fn new(init: impl FnOnce() -> T + 'run) -> Self {
        Self {
            input: RefCell::new(Some(Box::new(init))),
            parts: OnceCell::new(),
        }
    }

    fn parts(&self) -> &T {
        self.parts.get_or_init(|| {
            self.input
                .borrow_mut()
                .take()
                .expect("split initializes once")()
        })
    }
}

macro_rules! build_branches {
    ($(($branch:ident, $input:ident, $value:ident, $index:tt)),+) => {
        impl<'run, M: 'run, I: 'run, Context: ?Sized + 'run, $($input: 'run, $branch),+>
            BuildBranches<'run, M, I, Context, ($($input,)+)> for ($($branch,)+)
        where
            $($branch: BuildPath<'run, M, I, Context, $input>,)+
        {
            fn build(
                builder: &mut StageBuilder<'run, M, I, Context>,
                input: Inlet<'run, ($($input,)+)>,
            ) -> Inlet<'run, Self::Output> {
                let split = Rc::new(Split::new(move || {
                    let ($($value,)+) = input();
                    ($(RefCell::new(Some($value)),)+)
                }));
                $(let $value = {
                    let split = Rc::clone(&split);
                    $branch::build(builder, Box::new(move || {
                        split.parts().$index.borrow_mut().take().expect("branch receives its input once")
                    }))
                };)+
                Box::new(move || ($($value(),)+))
            }
        }
    };
}
for_each_branch_tuple!(build_branches);
