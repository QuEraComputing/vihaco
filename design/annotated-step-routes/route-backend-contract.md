# Route execution contract for backend authors

Part 5 gives a configured backend control when a loaded machine calls
`execute()`. The machine author supplies the same instruction routes and hooks
to each backend. Vihaco's checked execution session should bind routes to
instructions, keep track of each invocation, and expose eligible work. The
backend chooses when to run that work, how to wait for readiness, and where
pending work lives.

Part 4 provides route declarations, topology inspection, and synchronous inline
execution. The Part 4 control dependency implementation adds graph validation
to that surface. Part 5 still needs a typed bridge from a projected occurrence
to the operation that runs there, as well as the checked session that owns
invocation state.

## Read the route type

A declaration starts with `step_graph::<I>()` and finishes as a zero-sized
`Route<I, P, M, C>`. `I` is the instruction leaf, `P` is the resolved path,
`M` is the machine, and `C` is the context type the hooks borrow. The declaration
can preserve authored names for registration. The finished value carries the
path in its type. It can be reused across invocations.

The resolved path is composed of the following pieces.

| Type-level piece | What it describes |
| --- | --- |
| `Node<Operation, Annotations, Execution, Origin, Stage>` | One operation and its metadata. The operation type selects the hook and any field markers. The execution marker counts instruction execution nodes. During finishing, origin information resolves the source of composite effect handlers into the operation type. `Stage` carries an optional typed key and the prerequisite keys. |
| `Sequence<L, E, R>` | The next path receives the preceding path's output. `E` holds edge metadata. |
| `Branch<E, P>` | The edge and path for one element of a split payload. |
| `ForkJoin<S, B>` | The split feeds each branch. The join assembles the branch outputs in declaration order after all branches succeed. |
| `DeliverFork<S, B>` | The split feeds terminal branches whose outputs are unit. The route completes after every delivery succeeds. |

The builder checks that the route executes exactly one instruction outside the
fork branches. The path's payload constraints connect the output of each
operation to the input of the next, and bind each field-directed operation to
the relevant machine capability. A composite effect handler uses the incoming
field origin, the destination, and the payload type. Control dependencies
leave the payload and its field origin alone.

A **route operation** is a kind of work, such as preparing a message, executing
a fetched instruction, awaiting a work handle, or applying an effect. A
**stage** is one occurrence of an operation in the route. Two occurrences of
the same operation type are two stages. The topology also contains synthetic
join nodes. The execution session may handle a join as internal bookkeeping
once its branch results are available.

The following are the operation contracts an execution adapter uses.

| Operation | Input and result |
| --- | --- |
| Prepare or build message | Uses the fetched instruction and the declared context. Produces a prepared message for the selected execution node. |
| Execute instruction | Uses the fetched instruction and the prepared message. Calls the component's `Execute` or `AsyncExecute` hook and produces its typed effect. |
| Apply or handle effect | Uses the incoming effect. Calls the receiving field's `Apply` or `AsyncApply`, or the composite's `HandleEffect` or `AsyncHandleEffect`. Produces the next payload or unit. |
| Wait for work | `await_work()` consumes a `WorkHandle` and uses the output of `wait()` as the next payload. The work handle can come from a synchronous operation. |
| Split, join, or attribute | Distributes the split tuple, assembles a joined tuple, or changes field attribution with `attribute_to`. `duplicate()` is the split that clones the incoming payload once. |

These are types for Vihaco's interpreter to traverse. The scheduling backend
uses occurrences identified in the topology. A topology label or field type
name is for inspection. It does not identify a callable Rust operation or
recover its payload or future type. Part 5 must associate the projected
occurrence IDs with typed execution through the same resolved path, so the
backend can submit a stage without reconstructing its Rust types. A typed
dispatch table or a generated match could perform this lookup. Either design
must use the same traversal as the topology and keep heterogeneous payloads
and future types behind the checked session.
[Authoring and topology](annotated-step-topologies.md#declaring-and-inspecting-a-route)

## Register the graph and schedule occurrences

Project a declaration with `registered_topology()` to retain authored names.
A finished route also exposes `topology()`. A `NodeId` identifies one
occurrence in that projection. Use IDs from the same registered topology when
instantiating and scheduling invocations of the route.

A **payload edge** connects the value producer to its consumer. A **control
dependency** requires one stage's successful completion before another may
start. The author gives its prerequisite a typed identity with
`.stage::<Key>()` and uses `.after::<Key>()` on the dependent stage. Several
prerequisites require all of them. Typed keys are local to the route and are
independent of authored labels. The key types are `'static` markers so setup
can compare Rust type identities.

During setup, call `topology.control_edges()?` to validate the stage keys and
resolve them to node IDs. The result identifies each prerequisite and
dependent. Missing or duplicate keys and cycles across both edge kinds are
setup errors. `topology.stage_node::<Key>()` can look up an individual key.
`finish()` checks the type-level path. The setup validation checks the
projected dependency graph.

```rust,ignore
let topology = declaration.registered_topology();
let control_edges = topology.control_edges()?;
let route = declaration.finish();
```

Part 5 will bind these setup artifacts to the executable stages. A scheduling
item can refer to that binding through the invocation and occurrence IDs. The
topology and resolved edges can be shared across invocations, while each
invocation keeps its own readiness and payload state.

For each invocation, the checked session tracks payload availability, stage
completion, and pending operations. It exposes a stage as eligible to start
once its input and every control prerequisite are satisfied. A ready item
needs an invocation identity and the occurrence ID within that invocation.
The backend chooses when to run eligible work and may defer it for timing,
fairness, or resource availability. Taking a turn also requires the borrows
or device access the selected operation needs.

For example, a waveform route can clamp and record a sample in independent
branches. The DAC stage needs the clamp's payload and the monitor's successful
completion. If clamping finishes first, its payload waits for the DAC. When
the monitor succeeds, the DAC becomes eligible even if unrelated sibling work
is still pending. The join's tuple positions follow declaration order,
regardless of which eligible stages the backend runs first.
[Waveform control dependency](annotated-step-topologies.md#route-control-dependencies)

For a stage driven by a Rust future, a wake asks the backend for another
poll of that stage. A successful poll result supplies the value and releases
dependent stages. If several notifications arrive while a stage is queued
or being polled, the scheduling adapter must preserve a poll requested during
the turn and prevent concurrent polls or a second start. An event that
carries a result from a separate device driver can advance the stage after
the checked session verifies that the event still belongs to its invocation.

## Inline and staged execution

`Route::run_inline()` selects the existing synchronous interpreter for a
path that implements `InlinePath`. It runs under a single machine borrow,
uses the fetched instruction by reference, and returns after the route
completes or faults. The inline interpreter runs sibling branches in
declaration order. That order is specific to this interpreter, while joined
result order is part of the route contract.

The current inline implementation accepts synchronous paths without typed
stage keys or control dependencies. A route with control dependencies needs
an interpreter that can honor them even if every hook returns synchronously.
An async operation or `await_work()` introduces a potential suspension point.
It can return ready on its first poll. A staged backend can run both synchronous
and suspending operations in one invocation, and can give a synchronous
handoff a delivery policy of its own.

Part 5 should preserve the inline fast path and define how the checked session
drives routes through individually eligible stages. The initial set of
control dependencies supported by an inline interpreter is an open decision.

## Borrow, store, and poll pending work

An async hook may return a future that borrows its component, the fetched
instruction, or context. Preparation and composite effect hooks can borrow the
composite. The authoring traits impose no blanket `'static` requirement on
the future, message, or effect. An associated payload type can carry a lifetime
encoded in that type. A hook's ability to borrow while pending does not imply
that its associated output lends a reference to the receiver of that call.

The backend and checked session must uphold the following rules.

1. **Keep borrows valid through completion or drop.** A pending exclusive
   borrow of a field can coexist with statically disjoint access. It prevents
   a fresh mutable borrow of the whole machine. A composite-level hook can
   retain the whole machine borrow. Independent graph branches may still
   contend for the same machine, field, or external device.
2. **Pin the future before polling it through `Pin<&mut _>`.** A future
   that is `!Unpin` stays at the same address from
   pinning through drop. A pinned box, a reusable slot, or inline storage
   inside an already pinned invocation are choices for the adapter. Pinning
   keeps the future in place. The adapter also ensures the lifetime,
   address stability where needed, and exclusivity of its borrowed inputs.
3. **Provide the current task context on every poll.** Each pending operation
   has a readiness source. Supply a waker that lets that source request a poll
   for the right live stage. If a driver temporarily lends the machine or
   image for a turn, release that turn's borrows only after the operations
   using them have finished or dropped.
4. **Apply transfer requirements where work crosses threads.** Use
   owner-local execution when a future, its inputs, or a lease is tied to the
   owner. A backend that moves work to other threads needs an explicit
   capability for the actual submission, including the future and any values
   it transfers. A generic `AsyncExecute` or `WorkHandle` bound alone
   provides no `Send` guarantee for its opaque future.

One adapter may keep a machine or disjoint fields borrowed for the lifetime
of a pinned invocation. Another can submit an owned device request and await
its reply, or lease a device into an outer future and restore it on completion
or drop. If the adapter ends each turn with the whole machine available, pending
work must use ownership or a borrowing arrangement compatible with that
contract. The next stage can then receive fresh borrows from the same run.
The existing lease and storage experiments illustrate choices for that adapter.
[Borrowing examples](foundational-work.md#borrowing-across-suspension)

## Finish, fault, and reset the invocation

- Keep the originating instruction in flight while any required stage is
  pending. The checked session retains the continuation PC and keeps the
  originating PC visible while parked or faulted. Successful retirement
  authorizes a separate fetch when the stream is otherwise runnable.
- On fault, retain effects already applied and close the invocation before
  any sibling completion can advance its route. Drop or cancel its pending
  work where the operation supports cancellation. A backend that owns device
  work outside the invocation follows that device's separate lifecycle.
- On reset or image replacement, invalidate the old run and release pending
  borrows before replacing the storage they refer to. Late wakes or results
  must never advance a new invocation or deliver effects to a replacement
  image. A PC or route-local node ID alone cannot identify a live invocation.

A stream drain barrier has a different scope. Its instruction can retire
after emitting a drain effect that asks the backend to gate the next fetch.
The backend releases the gate when the captured device work drains.
[Checked issue and retirement](route-drivers.md#checked-issue-resumption-and-retirement) · [Drain gates](scheduled-device-work.md#drain-gates-and-a-prototype-test)

## What Part 5 needs to settle

The first integration and the ZST experiments identify the typed Step handoff,
invocation ownership across polls, and storage costs to evaluate in this phase.
[Part 5 design notes and experiments](part-5-design-notes.md)

- Dispatch each fetched instruction leaf to its authored Step. Define how
  the Step selects a route and how the session hands a typed invocation to
  the backend. Prepare dependency metadata before the instruction runs.
  Define the backend entry point used by the loaded machine's `execute()`,
  keeping existing command-driven adapters usable.
- Choose the typed execution bridge from a projected occurrence to its
  operation, including input and result storage. Expose the ready, pending,
  completed, and faulted outcomes a backend needs to schedule turns. Settle
  the concrete types for invocation identity, stage readiness, and wake or
  result delivery.
- Prove the same route and image under two runtime policies. Exercise an
  acquisition followed by validation, a later-declared prerequisite, and
  sibling progress while an unrelated stage is pending. Check cancellation
  on fault, a stale notification after restart, and a handler that resolves an
  operand against the active image after a wait.
- Choose the first supported ownership and storage adapters, and verify that
  each preserves the borrowing and cancellation rules. Compare storage costs
  separately from scheduling policy.
  [Part 5 plan](implementation-plan.md#5-integrate-loaded-programs-with-runtime-backends-and-host-timing)
