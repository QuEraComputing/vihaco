# Recursively composed resumable routes

Build one concrete state machine per route by composing the states of its nodes
and combinators. Keep each async stage's Rust future inside that state. The
route owner pins the whole invocation before its first poll, using one box per
invocation or a reusable slot allocated at setup.

This is a proposed follow-up to Part 4. The current
[resumable interpreter](../crates/vihaco-runtime/src/route/resumable.rs) boxes
individual futures and continuation callbacks. The experiment implements
recursive composition for the
[acquisition example](../crates/vihaco-stdlib/examples/resumable_acquisition.rs)
and exercises a two-branch join. The existing zero-sized route declaration
continues to describe both execution and topology. Synchronous routes keep
the existing [inline execution path](../crates/vihaco-runtime/src/route/inline.rs).

## Invocation, owner, and scheduler

| Term | Responsibility |
| --- | --- |
| Route | Declares a typed path for one instruction, including the operations, sequencing, fork and join, and optional inspection metadata. |
| Invocation | Holds the state of one issued instruction. It remembers the active stage, pending futures, and any results the route still needs. |
| Route owner | Holds the invocation and its ticket. It supplies fresh borrows of the machine, originating instruction, and current program image each turn. |
| Scheduler | Gives the owner another turn when work is ready. A future can use the task's `Waker` to signal readiness. |

The [checked program bridge](../crates/vihaco-stdlib/src/execution_state/routed.rs)
fetches the instruction once. While the invocation is parked, it keeps the
originating program counter visible and retains the continuation PC. On a wake,
the owner validates the ticket, borrows the machine and active image, and polls
the same invocation. A poll can advance through several stages and then
complete, fault, or park again. The checked runner can fetch the next
instruction after successful completion if the program is still runnable.

```text
Pending stage wakes the task
  -> scheduler gives the owner a turn
  -> owner validates the ticket and borrows the machine and image
  -> invocation polls its active stage
  -> invocation advances, parks again, completes, or faults
```

The invocation's `poll` uses a standard Rust task context. Tokio, a simulator,
and a manual test loop can drive that interface. The invocation remembers
which stage to poll. The scheduler needs to arrange a turn for the owner.

On reset or image replacement, the owner invalidates the old run and drops its
pending invocation. A late result carrying an old ticket leaves the current
invocation alone. A fault closes the invocation and drops its unfinished
sibling work before the owner can poll it again. Dropping a future can request
cancellation from a backend that supports it. Effects already applied remain.

## Why the state is pinned

A Rust future may contain a reference into its own state. For example, a read
future can borrow a buffer stored in its parent async function. If the parent
pauses, its state holds both the buffer and the pending read. Moving that state
would move the buffer and leave the read pointing at the old address. The
caller must put a potentially `!Unpin` future in its final storage before its
first poll and keep it there until it is dropped. A `Pin<Box<_>>` can itself
move while the value it points to stays in place. Local pinned storage works
too. [Rust pinning documentation](https://doc.rust-lang.org/std/pin/)

Vihaco needs this guarantee when an instruction parks in `AsyncExecute`.
The acquisition stage owns the device lease and a copy of the fetched
instruction. Its inner `AsyncExecute` future can borrow the device from the
lease and the instruction from the same stage state across an `.await`.
Moving the parked stage could invalidate those references.

The compiler builds each stage future's internal state. Vihaco's route owner
chooses where that future lives between polls and must give it a stable
address before the first poll. The current interpreter pins each stage future
in its own box. The proposed interpreter stores the stage future inside the
pinned route invocation, which keeps it in place across turns. The owner can
then borrow the machine and image afresh on each poll and release those
borrows when the turn ends.

The current [lease](../crates/vihaco-runtime/src/route/lease.rs) holds an
owned reference to the storage shared with `AsyncSlot`. This lets it return
the component after the machine borrow ends. An owned slot handle would express
the same lifetime and could keep restoration inside `AsyncSlot`. On normal
completion the lease returns before the next stage uses the device. Failure or
dropping the parked future also returns the component.

Tokio's `join!` similarly stores concrete branch futures inline. Embassy
shows how a reusable pinned slot can hold a concrete future across
invocations. [Tokio join documentation](https://docs.rs/tokio/latest/tokio/macro.join.html) · [Embassy task storage](https://docs.embassy.dev/embassy-executor/git/wasm/raw/struct.TaskStorage.html)

## State composition

The prototype's `Invocation` is a route-level polling interface that takes
the current turn's borrows as input. `Turn` carries `&mut Machine`, the
originating instruction, `&Program`, and the task context. A factory
constructs the initial state for a node or a composite path.

```rust
trait Invocation<M, I, C: ?Sized> {
    type Output;

    fn poll(
        self: Pin<&mut Self>,
        turn: &mut Turn<'_, '_, M, I, C>,
    ) -> Poll<eyre::Result<Self::Output>>;
}

trait Start<M, I, C: ?Sized, Input> {
    type State: Invocation<M, I, C>;

    fn start(
        self,
        machine: &mut M,
        instruction: &I,
        context: &C,
        input: Input,
    ) -> eyre::Result<Self::State>;
}
```

The benchmark builds the acquisition route with typed factories. Preparation,
acquisition, and validation are operations in this example. The same sequence
combinator can compose other operations with compatible payloads.

```rust
let path = node(prepare)
    .then(node(acquire))
    .then(node(issue_validation))
    .then(node(await_work::<Machine, Instruction, Program, Validation>))
    .then(node(deliver));
```

Each `then` wraps the preceding path. The declaration `a.then(b).then(c)`
has the type shape `Then<Then<A, B>, C>`. At execution time a sequence stores
the active child and, while the left child is active, the right child's factory.
The same implementation handles a child that is itself a sequence.

```rust
pin_project! {
    #[project = SequenceProjection]
    enum Sequence<L, R, Factory> {
        Left {
            #[pin]
            active: L,
            next: Option<Factory>,
        },
        Right {
            #[pin]
            active: R,
        },
    }
}

impl<M, I, C: ?Sized, Input, L, R> Start<M, I, C, Input> for Then<L, R>
where
    L: Start<M, I, C, Input>,
    R: Start<M, I, C, <L::State as Invocation<M, I, C>>::Output>,
{
    type State = Sequence<L::State, R::State, R>;

    fn start(
        self,
        machine: &mut M,
        instruction: &I,
        context: &C,
        input: Input,
    ) -> eyre::Result<Self::State> {
        Ok(Sequence::Left {
            active: self.0.start(machine, instruction, context, input)?,
            next: Some(self.1),
        })
    }
}

impl<M, I, C: ?Sized, L, R, F> Invocation<M, I, C> for Sequence<L, R, F>
where
    L: Invocation<M, I, C>,
    R: Invocation<M, I, C>,
    F: Start<M, I, C, L::Output, State = R>,
{
    type Output = R::Output;

    fn poll(
        mut self: Pin<&mut Self>,
        turn: &mut Turn<'_, '_, M, I, C>,
    ) -> Poll<eyre::Result<Self::Output>> {
        loop {
            match self.as_mut().project() {
                SequenceProjection::Left { active, next } => {
                    let value = poll_ready!(active.poll(turn))?;
                    let next = next.take().expect("sequence starts its successor once");
                    let active =
                        next.start(turn.machine, turn.instruction, turn.context, value)?;
                    self.set(Sequence::Right { active });
                }
                SequenceProjection::Right { active } => return active.poll(turn),
            }
        }
    }
}
```

`pin_project!` supplies a safe projection from the pinned sequence to its
pinned active child. The successor factory is an ordinary mutable field.
`Pin::set` drops the completed child in place and installs the successor
before its first poll. [Pin projection documentation](https://docs.rs/pin-project-lite/latest/pin_project_lite/macro.pin_project.html)

A synchronous leaf runs its hook in the current turn. An async leaf or
`await_work()` holds a concrete future and polls it in place. A fork holds a
typed tuple of branch states. Each branch owns its result after completion or
its pending work while waiting. When all are ready, a join moves the results
out in declaration order. A terminal fork completes once its deliveries finish.

## Reusable pinned storage

The reusable slot has one pinned `Option<S>`, where `S` is the complete
concrete invocation type. In the experiment the owner pins the empty slot with
`Box::pin` once at setup. Each issue installs a new invocation in that
storage, each resume polls it in place, and completion or cancellation clears
it. The owner retains the ticket independently of the slot.

```rust
pin_project! {
    struct Reusable<F, S> {
        create: F,
        #[pin]
        state: Option<S>,
    }
}
```

Through the projection, `state.set(Some(invocation))` installs the state
before its first poll, `state.as_pin_mut()` reaches the active invocation
without moving it, and `state.set(None)` drops it in place. Each slot reserves
enough room for its concrete route state. One pinned box per invocation uses
the same interpreter and can accommodate different invocation sizes through
type erasure at the owner boundary.

## Prototype results

Median nanoseconds and allocation counts per acquisition instruction, using an
ARM64 release build with rustc 1.99.0.

| Implementation | Two waits | Both results ready at issue | Allocations with two waits | Allocations with both ready |
| --- | ---: | ---: | ---: | ---: |
| Part 4 boxed continuations | 159.8 ns | 61.6 ns | 9, 352 B | 3, 192 B |
| Flat typed state, one pinned box | 65.6 ns | 40.8 ns | 1, 96 B | 1, 96 B |
| Flat typed state, reusable slot | 57.6 ns | 33.5 ns | 0 | 0 |
| Recursive typed state, one pinned box | 74.4 ns | 46.4 ns | 1, 120 B | 1, 120 B |
| Recursive typed state, reusable slot | 67.0 ns | 39.9 ns | 0 | 0 |

The reusable slot reserves 120 bytes at setup for the recursive acquisition
path, compared with 96 bytes for the flat state. With two waits it took 58%
less time than the Part 4 interpreter and 16% more time than the flat slot in
the paired comparison.

The benchmark used 24 shuffled rounds of 409,600 acquisition instructions per
implementation and workload. Both typed versions shared the checked runner,
hooks, and release binary. The benchmark supplied readiness manually and
timed checked issue and resumption. Signal construction, program entry, slot
installation, and reserving the delivery log happened before timing.
Allocation counts came from separately instrumented release binaries.

Release tests covered two waits with fresh image borrows, acquisition failure,
and image replacement while parked in all storage modes. Separate prototype
tests covered out-of-order branch completion, declaration-order join results,
and cancellation of a waiting sibling after a fault. The timings cover the
linear acquisition route.

## Generalizing the prototype

The prototype gets concrete future types from the acquisition stage
factories. Existing async authoring hooks expose opaque `impl Future` types.
A library implementation needs to preserve those concrete types through the
builder, either by composing typed factories or by providing named future
types where the compiler needs them. Keep the same authored declaration for
inspection and execution, and retain the existing ticket, lease, fault, and
fresh-borrow contracts when replacing the boxed continuations.
