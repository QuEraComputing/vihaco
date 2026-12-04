# Annotated step routes implementation plan

Phases 1–3 establish route authoring, topology inspection, and borrowed inline execution. Phase 4 defines suspension and control dependencies for authors. Phase 5 integrates that contract with loaded programs and runtime backends.

A logical machine declares instruction behavior, dependencies between route stages, and where work may suspend. Its configured backend controls execution policy. The same machine definition and program image should work with a simulator, a blocking driver, or an async scheduler. Keep the existing `ProgramDriver`, `RunCommand`, and `ProgramStop` interfaces while prototyping that boundary.

Build on the prototype’s borrowed route startup and reuse the library’s `Apply`, `Execute`, `AsyncExecute`, component coverage checks, and checked fetch. [Foundational work](foundational-work.md) · [Checked fetch](../../crates/vihaco-stdlib/src/execution_state/runner.rs)

## 1. Finish field projections and authoring hooks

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

- Use `Route::run_inline()` to select the synchronous interpreter. Start from the fetched `&Instruction` and a borrowed context. Run preparation, execution, and effect delivery under the current machine borrow. Use the same declarations for inspection and execution, and keep the inline path free of scheduler setup, instruction cloning, and heap-allocated continuations.
- Migrate `static_execution_state` and the synchronous waveform path to the library implementation. Verify branch validation against the current image, effect delivery before the next fetch, ordered join results, and prior effects surviving a later failure.
- Keep one machine-author startup pattern. Retain a separate inline interpreter internally where it preserves the fast path, and verify that the same synchronous operations have matching behavior in both interpreters.

[Inline prototype](../../crates/vihaco-runtime/examples/static_graph_routes/framework/synchronous.rs) · [CPU example](../../crates/vihaco-stdlib/examples/static_execution_state/machine.rs)

## 4. Define suspension and control dependencies

- Expose async stages and `await_work()` through the same typed route builder used for inline execution and topology inspection. The declaration identifies where work may park, which payload continues on readiness, and the field that supplies or handles it.
- Define the observable behavior across backends. A join delivers results in declaration order once all branches complete. A failed invocation preserves prior effects and prevents unfinished siblings from applying later effects. Dropping pending work lets a hook request cancellation when its device supports it.
- Use `AsyncExecute` and the async message and effect hooks as the author-facing device contracts. A work handle supplies a Rust future for its completion. Keep the route's type checks independent of a particular device wrapper, instruction copy, allocation strategy, and branch polling order. Cover these contracts with route declaration, payload, and topology tests.
- Add `.stage::<Key>()` to identify an operation occurrence and `.after::<Key>()` to require its successful completion before another operation can start. Allow several prerequisites on one operation. Keep payload types, routing, and field origin governed by the existing payload edges.
- Project control edges separately in the topology. Resolve keys within a route and validate the combined graph before execution. Cover missing and duplicate keys, forward references across sibling branches, several prerequisites, and cycles that use both payload and control edges.

[Route control dependencies](annotated-step-topologies.md#route-control-dependencies)

## 5. Integrate loaded programs with runtime backends and host timing

The backend contract describes the typed route, how the checked session
exposes eligible stages, and what suspending work requires from its owner.
[Backend author contract](route-backend-contract.md) · [Part 5 design notes and experiments](part-5-design-notes.md)

- Have the loaded machine's `execute()` entry point hand control to its configured backend. The backend decides when to issue or resume, how to use its scheduler or drivers, and how to represent the run to callers. Vihaco supplies a reusable checked execution session so each backend can share fetch, parking, resumption, and cancellation logic.
- Reuse `Loadable`, `ExecutionState`, and checked fetch. Keep the originating PC visible while parked or faulted. Supply each stage with the originating instruction and current run's image. Where the adapter releases its machine and image borrows between turns, take fresh borrows before advancing the route. Allow the next fetch only when the instruction completes and the stream is runnable. Scope pending instruction identities to a run so results from before reset or image replacement cannot resume the new invocation.
- Keep future storage, pinning, task wakers, branch polling order, and device access across suspension at the backend boundary. Compare boxed, reusable heap, and caller-pinned typed storage behind the same session. For a backend that leases a device to service borrowed `AsyncExecute`, verify that the lease returns on completion, fault, and cancellation.
- Bind the validated topology to typed operation execution and payload storage. Expose eligible stage occurrences through the checked session. Resolve typed prerequisite keys to route-local IDs before execution and scope readiness and wake events to their invocation. Verify that a dependent waits for its payload and every control prerequisite, can run before an unrelated sibling completes, and stays ineligible if a prerequisite faults. Exercise a dependency from a later-declared branch. Decide which dependency shapes the inline interpreter supports and preserve the existing fast path for routes without added control edges.
- Exercise the boundary with the two-wait acquisition and validation fixture. Resolve an operand against the active image after a wait. Cover out-of-order branch completion, sibling cancellation on fault, and a stale wake while a restarted program is parked. Run the same fixture under two runtime policies with one logical machine definition.
- Use `logical_routes` as the canonical timing example. Register topology once, bind host policy to named edges or nodes, and validate that a selected handoff can carry its payload across a wait. In Warehouse, issue once at tick 5, deliver at tick 17, then allow the next instruction to fetch. Compare immediate simulation, delayed simulation, and Tokio with the same route and SST image.
- Migrate the portable digitizers to the same integration. Check multiple machines on one simulation clock and on both shared and separate Tokio owner workers. Reuse the lifecycle for the checked debugger adapter and exercise the image-patching debugger’s breakpoint, single-step, and image replacement paths.

[Program resumption design](route-drivers.md#checked-issue-resumption-and-retirement) · [Scheduling ready stages](route-drivers.md#scheduling-ready-route-stages) · [Borrowing and leases](foundational-work.md#borrowing-across-suspension) · [Logical Warehouse](../../crates/vihaco-stdlib/examples/logical_routes.rs) · [Portable digitizers](../../crates/vihaco-stdlib/examples/program_drivers/portable/mod.rs)

## 6. Implement scheduled device work and drain gates

- Give accepted device work an owner and cancellation scope that can outlive the issuing instruction. Implement queued playback that retires at acceptance and blocking playback that retires after the final cycle. Advance one cycle per scheduled turn and apply its effects before scheduling the next advance.
- Extend the simulator to choose among eligible fetches, input deliveries, and device advances on one timeline. Reuse the existing clock queue where it fits and define the equal-tick ordering explicitly. Add a shared-resource scenario with two distinct machine types competing for the same channels to exercise admission, occupancy, and release.
- Let a barrier instruction capture a drain point and emit a drain effect. The backend installs a fetch gate for the stream, and the barrier can retire before the drain point is reached. Track retirement and fetch permission independently. Verify that gate release adds no retirement, that queued playback can drain after halt, and that reset cancels work in the correct scope. Report a failure after retirement as a device event.
- Use queued and blocking versions of the same playback scenario as the acceptance test. Assert the full order of acceptance, retirement, cycle effects, barrier retirement, gate release, and the next fetch.

[Scheduled device work proposal](scheduled-device-work.md) · [Existing simulation clock](../../crates/vihaco-stdlib/src/clock/queue.rs)

## 7. Migrate examples and documentation

Replace the cross-crate `#[path]` imports of the route framework with library imports. Keep the route-only waveform and capture examples, the loaded CPU and Warehouse examples, the portable digitizers, and the new playback scenario runnable. Update the guide and doctests with the supported authoring and inspection APIs. Use `loadable`, `heterogeneous`, and the standalone debugger as regression coverage for existing callers. [Framework guide](framework-guide.md) · [Stdlib examples](../../crates/vihaco-stdlib/examples)

## 8. Verify across feature modes

Run format, Clippy, nextest, doctests, and SPDX checks. Run the workspace with all targets to exercise examples and compile-fail fixtures, and check packages with and without their default features as CI does. Compare the inline CPU path against its baseline for instruction cloning, continuation allocation, and dispatch cost. Use exact virtual-time assertions in simulation and assert outcomes and ordering under Tokio. [CI feature checks](../../.github/workflows/ci.yml)

## Implementation dependencies

Settle private nested device dispatch with compile fixtures. Review the route builder, inline interpreter, and the suspension and control-dependency contracts independently of the runtime backend. Prove the checked session across runtime policies before migrating the loaded program examples or implementing scheduled device work.
