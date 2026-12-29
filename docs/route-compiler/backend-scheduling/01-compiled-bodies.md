# Compile synchronous and suspending bodies

**Implementation branch:** `work/route-compiler-futures`, after `work/route-compiler-validation`. The derive owns analysis and emission. The runtime owns the declaration and callable contracts. Neither needs stdlib fetch, program-counter or simulator types.

## Classify the expanded route

Use the resolved graph after fragment expansion and field resolution. Synchronous message preparation, execution, application and effect handling call ordinary Rust methods. Moves, tuple projection, forks, joins and success prerequisites preserve ordering; none alone requires suspension. An async recipe, build, execute, apply or handler, an explicit work wait, or a wait fused into its producer requires async execution. Inspect all arms. Preserve annotation sites independently of that classification so PR 3 can add policy-specific bounds. Keep occurrence IDs and logical topology intact when lowering fuses operations.

A synchronous handler can submit device work and finish before that work completes. Playback's `play` is an example. A consumer calling `await_work()`, such as `read_sample`, may park even if its producer submitted work synchronously. A first successful poll cannot establish a static guarantee.

## Emitted shape

For a route with no intrinsic wait, generate a synchronous function containing the checked, ordered operations. Binding captures the leaf, context and policy. Calling the bound function lends the machine and executes the body. The following abbreviated expansions use the playback operations.

```rust
// Body of the synchronous Play invocation
let message = prepare_message(machine, leaf, context)?;
let request = execute_instruction(machine, leaf, message)?;
handle_effect(machine, request, context)?;
Ok(())

// Body of the asynchronous ReadSample invocation
let message = prepare_message(machine, leaf, context)?;
let request = execute_instruction(machine, leaf, message)?;
let receive = handle_effect(machine, request, context)?;
let sample = receive.wait().await?;
apply_effect(machine, sample)?;
Ok(())
```

Expose `bind_async` on all compiled declarations. It returns an `AsyncFnOnce(&mut M) -> Result<()>`. Expose `bind_sync` on eligible declarations; it returns an ordinary `FnOnce(&mut M) -> Result<()>`. The public spelling after PR 3 is `route.bind_sync(i, ctx, policy)` or `route.bind_async(i, ctx, policy)`. On PR 2 use the existing immediate policy argument and test direct binding on unannotated routes. PR 3 owns the rules for annotated sync binding. A synchronous body can be reused inside an async callable, keeping execution lazy until the invocation is polled. Binding alone must never execute hooks or retire an instruction.

The attribute already strengthens an authored opaque declaration return type. Export enough of the generated body's capability through that bound for downstream callers to resolve its methods. A private marker known only inside the expansion is insufficient. Keep registration and binding independent of the factory's borrow. Update existing `.bind(...)` calls to `.bind_async(...)` or, where proved, `.bind_sync(...)`. Treat the rename as a public API change and migrate examples, guides and doctests on the branch that owns each caller.

## Acceptance

Test a synchronous declaration exported from another crate, a wait inside a nested fragment, a pending wait that resumes, and cancellation while it owns a payload. Pin a compile failure for attempting synchronous binding on an intrinsically suspending route. Compare effects, prerequisite order, errors and drops between both bindings on eligible routes. Verify that direct synchronous code compiles without a waker or single-poll adapter. Use the [body cost comparison](06-verification.md) before passing the stack to PR 3.
