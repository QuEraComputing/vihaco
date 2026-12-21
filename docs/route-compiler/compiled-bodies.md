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
