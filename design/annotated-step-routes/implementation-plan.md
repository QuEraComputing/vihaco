# Annotated step routes implementation plan

**Current scope is Phase 1 only.** Phases 2–8 are planned follow-up work.

Keep the existing `ProgramDriver`, `RunCommand`, and `ProgramStop` interfaces as they are. Implement the route engine, scheduling behavior, and device-work lifecycle behind internal interfaces. The public surface for this work is what machine authors use to declare, inspect, and compose routes. Simulation and Tokio exercise the scheduling behavior through concrete adapters.

Build on the prototype’s borrowed route startup and reuse the library’s `Apply`, `Execute`, `AsyncExecute`, component coverage checks, and checked fetch. [Foundational work](foundational-work.md) · [Checked fetch](../../crates/vihaco-stdlib/src/execution_state/runner.rs)

## 1. Finish field projections and authoring hooks (current scope)

- Generate `Field` projections for every named field in a typed composite. Keep instruction inventory, device codes, aliases, and bytecode lifting tied to `#[device]`. Support ordinary generic, associated-type, and conditionally present fields without requiring an inventory or companion module for their types.
- Enforce the authored field’s Rust visibility at every segment of a nested projection. The current cross-crate fixture reaches a private device in a child composite, and generated dispatch uses the same marker paths as `field!`. Make fields explicitly visible where the parent authors a leaf-level `Step`, and prototype delegation through the child’s authored dispatch for private descendants. Verify that the selected approach preserves the lifted instruction encoding and prevents callers from obtaining a borrow through generated names.
- Publish `HandleEffect`, `AsyncHandleEffect`, `AsyncApply`, `AsyncReusableMessageRecipe`, and `AsyncBuildMessage` in `vihaco-runtime`. Reuse the existing execution traits and component checks. Keep the current `Step` and generated dispatch signatures.
- Cover restricted visibility, nested paths across crates, plain-field projection, and the current sync-only, async-only, and dual-mode component cases in the existing macro test suites.

[Composite expansion](../../crates/vihaco-runtime-derive/src/attr_typed_composite.rs) · [Cross-crate fixture](../../crates/vihaco-runtime/tests/fixtures/dialects/consumer/src/lib.rs)

## 2. Promote route declaration and inspection

- Move the typed builder and topology projection into `vihaco-runtime`. Support sequencing, named and annotated nodes and edges, `split_with`, `duplicate`, ordered `fork_join`, and terminal forks. Keep finished routes zero-sized and enforce exactly one instruction execution node outside the branches at compile time.
- Carry field origin through sequences, waits, and forks. A composite handler’s destination becomes the next source. Add an explicit field-attribution operation after a join when the next hook requires a source, and expose that choice in inspection.
- Keep occurrence indices local to one topology. Use authored names as host policy keys across route edits, and resolve them to indices at registration. Reject missing or ambiguous targets during setup. Test repeated nodes, repeated branch shapes, annotation lookup, mismatched payload types, and invalid execution-node placement.

[Topology design](annotated-step-topologies.md) · [Prototype builder](../../crates/vihaco-runtime/examples/static_graph_routes/framework/graph/builder.rs)

## 3. Implement borrowed inline execution

- Start from the fetched `&Instruction` and a borrowed context. Run preparation, execution, and effect delivery under the current machine borrow. Use the same declarations for inspection and execution, and keep the inline path free of scheduler setup, instruction cloning, and heap-allocated continuations.
- Migrate `static_execution_state` and the synchronous waveform path to the library implementation. Verify branch validation against the current image, effect delivery before the next fetch, ordered join results, and prior effects surviving a later failure.
- Keep one machine-author startup pattern. Retain a separate inline interpreter internally where it preserves the fast path, and verify that the same synchronous operations have matching behavior in both interpreters.

[Inline prototype](../../crates/vihaco-runtime/examples/static_graph_routes/framework/synchronous.rs) · [CPU example](../../crates/vihaco-stdlib/examples/static_execution_state/machine.rs)

## 4. Implement suspension and route resumption

- Add `await_work()` and the async stages. Snapshot only values that must cross a wait, and use a fresh borrow of the machine and current run’s image on resumption. For borrowed `AsyncExecute`, move the component into an owner-local lease and return it before the next stage, including on failure or future drop.
- Keep the continuation and its ticket with the owner. Give each in-flight instruction an identity scoped to its run. On a fork fault, close that invocation before a late sibling can run another effect handler, preserve prior effects, and request cancellation where supported. Reset and image replacement invalidate the run before stale results can resume it.
- Keep route execution and continuation ownership together in `vihaco-runtime`. Prototype the `vihaco-stdlib` bridge early using a narrow, concrete integration path around existing checked fetch. Prove resumed context and owner-local cancellation at that boundary before migrating the examples.
- Prove the lifecycle with the two-wait acquisition and validation example, lease return on failure and drop, out-of-order branch completion, a late sibling after fault, and an old result arriving while a restarted program is parked. Include a post-wait handler that resolves an operand against the run’s image.

[Borrowing and leases](foundational-work.md#borrowing-across-suspension) · [Program resumption design](route-drivers.md#checked-issue-resumption-and-retirement)

## 5. Integrate loaded programs and host timing

- Reuse `Loadable`, `ExecutionState`, and `execute_instruction_with_context`. Internally track entry, issue, and resumption as separate turns. Keep the originating PC visible while parked or faulted. Restore the continuation PC on resumption and authorize another fetch only after the instruction completes and the stream is runnable.
- Use `logical_routes` as the canonical timing example. Register topology once, bind host policy to named edges or nodes, and validate that a selected handoff can carry its payload across a wait. In Warehouse, issue once at tick 5, deliver at tick 17, then allow the next instruction to fetch. Compare immediate simulation, delayed simulation, and Tokio with the same route and SST image.
- Migrate the portable digitizers to the same integration. Check multiple machines on one simulation clock and on both shared and separate Tokio owner workers. Reuse the lifecycle for the checked debugger adapter and exercise the image-patching debugger’s breakpoint, single-step, and image replacement paths.

[Logical Warehouse](../../crates/vihaco-stdlib/examples/logical_routes.rs) · [Portable digitizers](../../crates/vihaco-stdlib/examples/program_drivers/portable/mod.rs)

## 6. Implement scheduled device work and drain gates

- Give accepted device work an owner and cancellation scope that can outlive the issuing instruction. Implement queued playback that retires at acceptance and blocking playback that retires after the final cycle. Advance one cycle per scheduled turn and apply its effects before scheduling the next advance.
- Extend the simulator to choose among eligible fetches, input deliveries, and device advances on one timeline. Reuse the existing clock queue where it fits and define the equal-tick ordering explicitly. Add a shared-resource scenario with two distinct machine types competing for the same channels to exercise admission, occupancy, and release.
- Let a barrier capture a drain point, retire, and gate subsequent fetches until that point is reached. Track retirement and fetch permission independently. Verify that gate release adds no retirement, that queued playback can drain after halt, and that reset cancels work in the correct scope. Report a failure after retirement as a device event.
- Use queued and blocking versions of the same playback scenario as the acceptance test. Assert the full order of acceptance, retirement, cycle effects, barrier retirement, gate release, and the next fetch.

[Scheduled device work proposal](scheduled-device-work.md) · [Existing simulation clock](../../crates/vihaco-stdlib/src/clock/queue.rs)

## 7. Migrate examples and documentation

Replace the cross-crate `#[path]` imports of the route framework with library imports. Keep the route-only waveform and capture examples, the loaded CPU and Warehouse examples, the portable digitizers, and the new playback scenario runnable. Update the guide and doctests with the supported authoring and inspection APIs. Use `loadable`, `heterogeneous`, and the standalone debugger as regression coverage for existing callers. [Framework guide](framework-guide.md) · [Stdlib examples](../../crates/vihaco-stdlib/examples)

## 8. Verify across feature modes

Run format, Clippy, nextest, doctests, and SPDX checks. Run the workspace with all targets to exercise examples and compile-fail fixtures, and check packages with and without their default features as CI does. Compare the inline CPU path against its baseline for instruction cloning, continuation allocation, and dispatch cost. Use exact virtual-time assertions in simulation and assert outcomes and ordering under Tokio. [CI feature checks](../../.github/workflows/ci.yml)

## Implementation dependencies

Settle private nested device dispatch and the cross-crate resumption boundary with small compile and execution fixtures before promoting the example framework. The route builder and inline execution can then land independently of the scheduled-device work.
