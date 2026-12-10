# Compiled route and simulator decisions

This record follows the prototype from the Part 4 route declarations to the
stepwise simulator. The decisions describe the prototype through commit
`85ea1928`. The [compiled route guide](compiled-route-guide.md) walks through
the code. The [simulator plan](simulator-plan.md) records the next experiments,
and the [glossary](CONTEXT.md) defines the shared terms. The
[feedback log](route-prototype-feedback.md) records the corrections and
constraints that shaped these decisions.

## Branch history

The first branch in this lineage, `rob/static-route-validation-experiment`,
starts at Part 4 commit `7bc110d6`. The parent originally came from
`work/annotated-step-routes-part-4`. Use the commit ID to identify that
snapshot because branch names can move. The compiler prototype branches from
the validation experiment on `rob/static-route-compiler-prototype`.

| Commit | Decision or milestone |
| --- | --- |
| [`7bc110d6`](https://github.com/QuEraComputing/vihaco/commit/7bc110d6) | Part 4 adds typed success dependencies between stage occurrences. |
| [`bfe32f26`](https://github.com/QuEraComputing/vihaco/commit/bfe32f26) | `#[static_route]` validates the route at its definition and introduces route-local stage labels. |
| [`ee45049d`](https://github.com/QuEraComputing/vihaco/commit/ee45049d) | The first compiler prototype derives a static descriptor and an async body from a visible builder chain. The compiled job example runs a loaded SST program. |
| [`aa6eb7b7`](https://github.com/QuEraComputing/vihaco/commit/aa6eb7b7) | Typed policy hooks replace runtime gate binding in the compiled path. Generated Rust replaces the prototype's route interpreter. |
| [`761171b3`](https://github.com/QuEraComputing/vihaco/commit/761171b3) | Concrete futures become the common compiled execution path. Playback adds borrowed route selection, independent streams, and a Tokio backend. |
| [`85ea1928`](https://github.com/QuEraComputing/vihaco/commit/85ea1928) | The shared simulator gains a stepwise driver with separately schedulable tasks, device events, and timers. Playback records both virtual ticks and Lamport timestamps. |

## Implementation PR stack

Extend the existing stack from `origin/work/annotated-step-routes-part-4`
at `7bc110d6`. GitHub lists Part 4 as [PR #227](https://github.com/QuEraComputing/vihaco/pull/227)
on top of [PR #226](https://github.com/QuEraComputing/vihaco/pull/226).
The five PRs below are numbered within this plan. Each targets the head
of its predecessor. The numbered entries under each PR are proposed
commits in landing order. The hashes above identify prototype references.

### PR 1 — Validate complete routes at their definition

Base: `work/annotated-step-routes-part-4`. [Validation decision](0002-validate-static-routes-at-definition.md) · [Closure rules](route-compilation-semantics.md)

1. **Validate the typed dependency graph.** Extend the Part 4 builder checks with route-local key uniqueness, prerequisite resolution, and cycle detection across payload and control edges. Pin the diagnostics with compile-fail fixtures.
2. **Add `#[route]`.** Resolve named stages and forward references in the attribute and require the validated declaration bound on the returned builder. Test an invalid route that is never called.
3. **Require closed instruction routes.** Constrain the complete declaration to unit output. Reject a linear effect with no consumer, a non-unit terminal arm, and an unconsumed join tuple. Accept typed joined arms when a downstream handler consumes their tuple. Update affected declarations and fixtures in this commit.
4. **Validate typed route fragments.** Let a named builder fragment appear wherever a path is accepted, including `.then(receive_reply())`. Check input and output compatibility at each use. Validate instruction count, field origins, and closure on the composed route. Give each use a fresh scope for its internal stage keys. Cover repeated uses and reject a caller's reference to a private stage key.

### PR 2 — Compile routes into concrete futures

Base: PR 1. [Compiler decision](0003-compile-routes-to-concrete-futures.md)

1. **Add `#[route(compile)]` and emit its static descriptor.** Collect the builder, preserving stage occurrences, payload edges, success dependencies, and annotation sites. Diagnose unsupported syntax at the declaration.
2. **Lower payload flow into Rust.** Generate bindings for sequences, splits, and joins and emit one concrete future returning `Result<()>` for each compiled route. Cover both immediately ready routes and a route that suspends on a work handle.
3. **Lower success dependencies.** Emit control flow for supported cross-arm prerequisites. Test that a failed prerequisite prevents its dependent from executing. Reject unsupported dependency or annotation execution shapes explicitly until their lowering exists.
4. **Compile fragment uses into the enclosing route.** Have the fragment declaration expose its structure to the compiler. Expand each occurrence before emitting the descriptor and future, preserving its stages, dependencies, and annotation sites. Compare a fragment used twice with the equivalent handwritten chains. Include an `await_work()` that suspends and resumes in the instruction future.

### PR 3 — Bind annotation waits through typed backend policy

Base: PR 2. [Annotation decision](0004-bind-route-waits-through-typed-policy.md)

1. **Define the backend policy hooks.** Add typed stage admission and edge delivery hooks with an immediate policy for ordinary execution.
2. **Emit policy calls at annotated sites.** Resolve annotation types during compilation. Test that an edge wait holds its payload, a stage wait delays its operation, and unannotated sites issue no policy calls.
3. **Exercise both policies on one loaded SST.** Run the same job route with immediate and delayed delivery, consume the final record inside the route, and compare outcomes. Inspect the release build for runtime policy lookup or allocation on the immediate path.

### PR 4 — Borrow instruction invocations and separate backend ownership

Base: PR 3. [Invocation decision](0005-borrow-route-invocations.md)

1. **Standardize `Machine::get_route_for` on composites.** Generate the accepted playback signature returning `impl AsyncFnOnce(&mut Self, &Backend) -> Result<()> + 'a` from a fetched instruction and program borrowed for `'a`. Use it in checked dispatch and test exactly-once retirement across suspension.
2. **Migrate callers and remove interpreted execution.** Drive synchronous and suspending routes through the compiled future interface. Migrate existing execution examples before deleting the interpreter and its executor-specific APIs.
3. **Run the two-stream playback SST on Tokio.** Give each stream its own thread. Demonstrate playback retirement on acceptance and a receive that consumes its reply inside the route. Keep the backend separate from machine components.

### PR 5 — Schedule tasks and device events independently

Base: PR 4. [Simulation decision](0006-stepwise-simulation.md) · [Simulator plan](simulator-plan.md)

1. **Add the simulator clock and timers.** Use virtual ticks for deadlines and Lamport stamps for causal tracing. Cover timer wakeup and cancellation.
2. **Add the stepwise scheduler.** Store independently schedulable tasks and expose one eligible task poll, timer firing, or device delivery per step. Test same-tick ordering and reevaluation after each action.
3. **Drive the playback SST under simulation.** Reuse the PR 4 routes with a simulation backend. Verify deterministic traces, reply delivery before receive retirement, and device work draining after stream halt.

The [routing RFC and supporting documents](https://github.com/QuEraComputing/vihaco/tree/fb01b9f4f3d2ee62793f171de6ce030f81a11eab/design/annotated-step-routes)
preserves the earlier experiments and proposals. The decision records explain
where the working prototype took a different direction.

## Open design work

- Generalize executable lowering beyond the supported fork and dependency
  shapes. The initial fragment design keeps stage keys local to each use.
- Validate how adapters expose device eligibility and per-stream timing bounds
  for more demanding discrete-event models. Scripted replay and schedule
  exploration remain follow-ups.
- Adapt the debugger to report instruction retirement and breakpoint stops
  separately from task polling. A breakpoint table keyed by stream and PC is
  the proposed way to leave borrowed program images available to in-flight
  routes.
