# From a checked builder to a callable

The [pulse route](../src/pages/guide/routes.md) has two logical occurrences. Preparation produces a message, execution consumes that message, and the root returns unit. Its descriptor contains two nodes and one edge. The synchronous body resembles the following abbreviated expansion.

```text
move |machine| {
    let message = NoMessage::prepare(machine, instruction, context)?;
    Execute::execute(selected_counter(machine), instruction, message)?;
    Ok(())
}
```

Binding captures the instruction and context. Selecting the counter and calling it happen when the caller lends the machine. The async binding on this route invokes the same synchronous body inside an async closure. For a handle followed by a wait, the emitted body uses an async closure with a concrete await point. An error prevents subsequent steps. Dropping a pending invocation drops its owned handle or payload according to ordinary Rust ownership.

| Pass and source | Input, decision and output |
| --- | --- |
| [Attribute expansion](../../crates/vihaco-runtime-derive/src/attr_route.rs) | Select validation-only or compiled expansion. In the compiled path, retain the concrete builder witness and strengthen the opaque return type so Rust checks the machine, instruction, fields, payloads and graph. |
| [Syntax](../../crates/vihaco-runtime-derive/src/route_syntax.rs) | Parse the returned builder and referenced fragments. Retain spans for unsupported expressions and distinguish constructors, metadata and stage references. |
| [Graph resolution](../../crates/vihaco-runtime-derive/src/route_graph.rs) | Assign occurrence IDs in traversal order. Expand each fragment use with its own keys. Resolve named prerequisites after visiting the whole route, including later siblings. Track source fields along payload edges, tuple outlets through forks and operand order at joins. A joined tuple needs a new attribution to supply a single source field. |
| [Lowering](../../crates/vihaco-runtime-derive/src/route_flow.rs) | Schedule occurrences once both payload and success dependencies are available. Prefer earlier authored occurrences among eligible steps. Store the producing occurrence and optional tuple projection for each operand. The join reads operands in declaration order even when dependencies reverse the order of arm execution. |
| Ownership and wait fusion | Count consumers across the graph. Fold a wait into its immediately preceding producer only for a single whole-value use without a stage annotation, annotated handoff or success-dependency barrier. Projected tuple fields retain separate moves. Explicit duplication clones the value. Keep fused IDs in the step and keep the original topology for inspection. |
| Suspension classification | Scan every scheduled step including all fork arms and fused waits. Async recipes, async message construction, async execution/application/handling and work waits may suspend. Synchronous calls, attribution, duplication and joining can run directly. The match on operation kinds is exhaustive so adding a new operation requires a classification. |
| [Emission](../../crates/vihaco-runtime-derive/src/route_emit.rs) | Emit the descriptor from the logical graph and executable Rust from the optimized schedule. A synchronous marker implements both body traits. Its public opaque declaration exposes the associated body constraint to consumers in other crates. A suspending marker emits only the asynchronous body. Annotation sites remain visible in the descriptor on this unit-policy branch. |

A synchronous call can submit work without waiting for it. If the next step calls `await_work()`, the route gains a potential suspension point even when optimization places that wait inside its producer. The [fused-wait tests](../../crates/vihaco-runtime/tests/compiled_routes.rs) exercise wakeup, failure and cancellation. The [compile-fail case](../../crates/vihaco-runtime/tests/compile_fail/routes/bind-sync-suspending.rs) checks the unsupported binding. The [release comparison](../../crates/vihaco-stdlib/examples/route_cost/compare.sh) compares synchronous and suspending generated code with equivalent handwritten calls.

## Bind a policy to a concrete body

The marker is emitted alongside the route factory with its visibility. The opaque return type identifies the marker as its associated body. This lets downstream Rust evaluate the marker's implementations for a policy defined in the consumer crate. Binding requires no runtime type comparison.

The emitter visits the resolved nodes for admission tags and edges for delivery tags. It emits one predicate per distinct spelling and hook kind. The body still emits every occurrence. For the guide's tagged handoff the synchronous implementation requires `P: Deliver<CounterBus, Wait<'p> = Ready<()>>` for the invocation's policy borrow. The async implementation requires `P: Deliver<CounterBus>`. Changing the policy changes the available impl, while a route with an intrinsic wait has only the async implementation. An unannotated route imposes no policy trait bound.

A synchronous handoff calls the backend hook at the edge and extracts unit from its ready result. A synchronous admission calls its hook immediately before the operation. Async hooks await the same boundaries. For a transfer with a direct sibling prerequisite, initiate delivery when the split produces the payload; poll both waits and keep their successful outputs until both are available. The sync path calls the immediate transfer and then the prerequisite directly. Invalid concurrent delivery shapes retain the declaration-time diagnostic.

For async binding under unit, select a separate hook-free callable at bind time. This avoids retaining a policy reference and suspension states for known no-op hooks across intrinsic waits. Every custom policy uses the hooked body by default, including a tracing policy whose hooks all return Ready. Inspect the [policy conformance tests](../../crates/vihaco-runtime/tests/compiled_routes.rs) and [timed synchronous binding diagnostic](../../crates/vihaco-runtime/tests/compile_fail/routes/timed-delivery-sync.rs).

## From compiled body to checked instruction dispatch

The composite collector passes its resolved entries to `inventory::route_builder::emit`. For each entry the emitter uses its full field path for the public key, its provider's `LeafAt` projection for the payload type, and its ordinal for a slot. Generated `Insert` replaces exactly one empty slot. Generated `Merge` applies `Disjoint` at every position, and `Full` is implemented for a tuple of filled positions. These proofs use the Rust types of the provider groups, so their crate of origin and order of composition do not affect the result.

A complete tuple generates one exhaustive enum match per lookup mode. Each arm has a concrete action type. Async selection requires every arm to implement `Action` under the policy, and synchronous selection requires `SyncAction`. Compiled actions forward these obligations to the body emitted by the route compiler. Plain handlers determine eligibility from their registered kind. A copied handler and an owned ticket can outlive the set. Unit is a zero-sized policy handle and a stateful backend lends its policy by reference. Inputs borrowed at issue may have shorter lifetimes than the policy captured at lookup.

The runtime crate provides the structural traits, and the existing composite expansion emits the keys, slot proofs and match. The stdlib adapter owns the checked PC protocol. Sequential sync and async issue share `retire_sequential`. A control action instead calls `run_control`, which supplies the originating module and permits branch targets. The derive crate depends on neither the checked ticket type nor stdlib.

## From selection to retirement

`InstructionStream::prepare` obtains the checked fetch, calls the machine's admission classifier, and passes the fetch to the selector. `step_by` holds the concrete admission future and callable across the pre-issue wait. The first pending invocation poll observes a deferral exactly once. Subsequent polls resume the same pinned state. Legacy `step` and `step_with` supply the machine's existing `GetRouteFor` method as the selector.

The emitter returns the final fallible operation's result directly when it is the last scheduled step. The typed witness has already proved a unit terminal payload. Intermediate fallible operations propagate errors before binding their output, including before a fused handle is awaited. Infallible tuple, move and duplicate operations fall through to the explicit successful result. This applies to synchronous bodies and to both asynchronous policy paths.
