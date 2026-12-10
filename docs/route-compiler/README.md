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
The six PRs below are numbered within this plan. Each targets the head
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

1. **Parse route declarations.** Add the `#[route(compile)]` entry point and a source-spanned representation of the native builder syntax. Report unsupported expressions at their source.
2. **Expand fragments and resolve the logical graph.** Give each fragment use its own stage occurrences and key scope. Resolve payload edges, success prerequisites, joins, and annotation sites. Reuse PR 1's typed validation. Compare a fragment used twice with equivalent handwritten chains, including a suspending wait.
3. **Lower the resolved graph to executable control flow.** Represent moves, calls, waits, forks, joins, and supported cross-arm prerequisites explicitly. Exercise a failed prerequisite and diagnose unsupported execution shapes at the declaration.
4. **Optimize ownership and suspension.** Analyze value uses across branches and waits. Move single-use owned values, borrow shared inputs where the operation permits, and lower eligible handle/wait pairs directly. Test with non-`Clone` payloads and observable drop order.
5. **Emit the descriptor and callable.** Emit the descriptor from the logical graph and the Rust body from the optimized control flow. Expose the callable through `route.bind(instruction, context, policy)`. Calling it with a machine borrow produces a concrete future returning `Result<()>`. Test immediately ready and suspending routes.
6. **Verify compiler and generated-code performance.** Check in paired release fixtures and a reproduction command. Compare generated execution with handwritten component calls, and measure macro expansion on representative route shapes before merge.

The [pass contracts and ownership rules](0003-compile-routes-to-concrete-futures.md#pr-2-compiler-passes) define the inputs, outputs, and invariants for these commits.

#### Zero-cost acceptance criteria

- **PR 2 must lower an immediately consumed work handle directly into its wait.** When `await_work()` is the handle's only consumer and no annotation or dependency intervenes, emit `WorkHandle::wait(produce_handle(...)?).await?` as one expression. Keep both logical stages in the descriptor. Cover a producer error, a wait that suspends and resumes, and cancellation while pending. Preserve the order of policy calls and prerequisites wherever those boundaries occur.
- Record compiler expansion time and emitted token count for a straight chain and for growing routes with repeated fragments, forks, and joins. Record route occurrence and edge counts alongside the measurements. Investigate repeated subtree cloning, repeated traversal, or superlinear growth observed in the profile.
- Inspect expanded Rust for payload clones and captures across waits. Compare release future layouts and optimized assembly or LLVM IR with the handwritten fixtures. An implicit payload clone, allocation, or retained borrow that adds runtime storage or work requires a fix before merge.
- Build both variants with the same pinned Rust toolchain, target, release flags, and features. Use identical inputs, checked dispatch, scheduler, and device handlers. Record the build configuration so a reviewer can reproduce the comparison.
- Check behavior first. Compare deterministic traces, retirement order, and fault outcomes. Count polls and allocations over the same invocation. An extra allocation or poll introduced by route compilation fails the check.
- Compare the concrete future sizes and inspect the optimized invocation and dispatch code. Fail on additional future storage or runtime work attributable to the abstraction, including graph traversal, indirect route lookup, and extra suspension-state dispatch. Report native code size for the corresponding functions and account for differences in the emitted instructions. Address layout and symbol names may vary between builds.

The playback prototype currently fails the storage check on
`aarch64-apple-darwin` with rustc 1.99.0. The generated stream future was
1,096 bytes versus 960 handwritten. Its nested instruction-issue future
was 608 versus 472 bytes. Returning the underlying future directly from
two forwarding layers recovered 88 bytes, leaving a 48-byte gap in each
future. On the longest suspended path (`ProcessSample`), the dispatch
closure added 32 bytes around the route future. The generated route body
retained another 16 bytes in policy and context references. A scratch
build that passed the emitted callable directly to the checked runner
matched both handwritten layouts and all 26 simulator events. Its
measured dispatch symbol was still 520 bytes larger. Lowering the four
immediately consumed handles directly into their waits closed that gap
in a second scratch build. PR 4 must demonstrate both results through
the public API.
Use a paired build for each comparison because absolute sizes can change
with the toolchain.

### PR 3 — Bind annotation waits through typed backend policy

Base: PR 2. [Annotation decision](0004-bind-route-waits-through-typed-policy.md)

1. **Define the backend policy hooks.** Add typed stage admission and edge delivery hooks with an immediate policy for ordinary execution.
2. **Emit policy calls at annotated sites.** Resolve annotation types during compilation. Test that an edge wait holds its payload, a stage wait delays its operation, and unannotated sites issue no policy calls.
3. **Exercise both policies on one loaded SST.** Run the same job route with immediate and delayed delivery, consume the final record inside the route, and compare outcomes. Inspect the release build for runtime policy lookup or allocation on the immediate path.

### PR 4 — Borrow instruction invocations and separate backend ownership

Base: PR 3. [Invocation decision](0005-borrow-route-invocations.md)

1. **Add module-carrying checked lookup to `vihaco-stdlib`.** Introduce `GetRouteFor<Context, V = Value, Ty = Type, Info = NoInfo>` with a single checked-fetch argument. Extract `run_control` to pass the originating module to the selected control operation. Preserve debugger overrides and checked PC rules. [API and rationale](0005-borrow-route-invocations.md#checked-instruction-lookup-and-retirement)
2. **Generate the lookup implementation with `instruction_routes!`.** Resolve a standalone mapping against the composite inventory. Bind field-qualified ordinary leaves directly to PR 2's callables and explicitly mapped control families to `run_control`. Cover a repeated component field type and a nondefault module type. [Mapping syntax](0005-borrow-route-invocations.md#how-the-composite-identifies-control-instructions)
3. **Migrate callers and remove interpreted execution.** Drive synchronous and suspending routes through the compiled future interface. Migrate existing execution examples before deleting the interpreter and its executor-specific APIs.
4. **Issue eligible instructions eagerly in the playback backend.** Prepare the callable and admission requirement in a synchronous helper before any wait. Poll the selected route once in the issuing stream's current turn with its task waker. Retire on success or retain the pinned invocation across suspension. Gate the requester's receive on inbox readiness before issue. Exercise the same two-stream SST under Tokio with one thread per stream.
5. **Extend the release comparison to the playback machine.** Include all five playback instructions and execution-state dispatch. Compare the stream and instruction-issue futures against handwritten Rust using PR 2's acceptance criteria. Run the deterministic trace comparison again in PR 5 and after extracting the driver in PR 6.

Before merge, exercise sequential retirement across suspension, a taken
branch, call/return using the fetched module, halt at the originating PC,
a debugger instruction override, a fault, and a stale fetch rejected
before execution. Drive them through the same backend issue path and check
the resulting PC and run state. Pin missing and overlapping route bindings
with compile-fail fixtures.

#### PR 4 exit criterion — demonstrate closure of the 48-byte gap

Before merge, run the checked-in paired release comparison through the
generated `Machine::get_route_for` and checked runner. Exercise
`ProcessSample` across both waits. Include the reproduction command,
toolchain and target, both pairs of future sizes, and the trace comparison
in the PR. The check must fail if either generated future exceeds its
handwritten counterpart or if the deterministic traces differ. The earlier prototype recovered 48 bytes in each future. For the final
API, compare the module-carrying fetch against a separate-module control
as well as handwritten playback. Use the synchronous fetch-and-bind helper
in both implementations. Record fetch, callable, invocation, issue, and
stream sizes. Require zero excess stream storage on the paired build. The
912-byte stream measurement is a reference result for the helper.
[Benchmark rationale](0005-borrow-route-invocations.md#why-the-driver-prepares-the-invocation-synchronously)

#### PR 4 exit criterion — demonstrate closure of the dispatch code and execution gaps

Replay the stock playback SST through all four eligible waits (one in
`ReadSample`, two in `ProcessSample`, and one in `Recv`). Before merge,
show that the generated dispatch poll function occupies no more native
code bytes and executes no more instructions over the replay than its
handwritten counterpart on the pinned target. Verify the same trace and
fault outcomes. Time dispatch separately in paired release runs and
report the sampling method and uncertainty. A reproducible dispatch
slowdown attributable to route compilation must be resolved before merge.

The prototype measured 11,956 bytes and 1,730 executed instructions with
separate handle bindings, versus 11,436 bytes and 1,667 instructions
handwritten. Direct lowering measured 11,432 bytes and 1,665 instructions.
Median time in dispatch per replay was 373 ns with separate bindings,
341 ns handwritten, and 337 ns with direct lowering. Use the paired
handwritten build as the baseline for each run.

### PR 5 — Schedule tasks and device events independently

Base: PR 4. [Simulation decision](0006-stepwise-simulation.md) · [Simulator plan](simulator-plan.md)

1. **Add the simulator clock and timers.** Use virtual ticks for deadlines and Lamport stamps for causal tracing. Cover timer wakeup and cancellation.
2. **Add the stepwise scheduler.** Store independently schedulable tasks and expose one eligible task poll, timer firing, or device delivery per step. Test same-tick ordering and reevaluation after each action.
3. **Drive the playback SST under simulation.** Reuse the PR 4 routes with a simulation backend. Verify deterministic traces and device work draining after stream halt. Step one task poll at a time to prove that receive waits for eligibility, reads and retires in its issue turn, and leaves the next instruction for a separate turn.

### PR 6 — Provide a reusable instruction stream driver

Base: PR 5. Extract the loop shared by playback's simulated and Tokio
backends into `vihaco-stdlib`. [Prototype driver](../../crates/vihaco-stdlib/examples/async_playback/backend.rs)

1. **Drive one instruction per call.** Introduce `InstructionStream::step` over a started machine and its borrowed program. Extract PR 4's synchronous fetch-and-bind helper. Inspect the fetched instruction for admission and return the requirement and `M::get_route_for(fetched)` callable before awaiting. This keeps the fetch temporary out of the suspended stream frame. Report the originating PC and halt status on retirement. Test sequential execution, a taken branch, halt, and a fault.
2. **Support machine-defined admission.** Let a machine declare an instruction's readiness requirement against its typed context. Default to immediate admission. Run the same driver against two different instruction sets, one with immediate admission and one with an external prerequisite. Test cancellation during admission and exactly-once retirement after suspension.
3. **Adopt the driver in both playback backends.** Keep device delivery, tracing, and scheduling turns under backend control. Run the same SST through simulation and Tokio. Preserve the PR 5 trace ordering, including same-turn receive retirement and playback draining after halt.

#### Proposed API for any instruction stream

After startup, the same scheduling loop can drive any machine that
provides checked route lookup and admission.

```rust
let mut stream = InstructionStream::new(machine, program);
loop {
    let retired = stream.step(context).await?;
    if retired.halted {
        break;
    }
    yield_turn().await;
}
```

The proposed driver calls a machine-defined admission hook with the
borrowed instruction and context before issue. The machine determines
which resource must be ready. The backend implements that resource's
readiness and wakeup semantics. For example, the playback machine can
require an available reply for its receive instruction. The generic
driver and scheduling loop need only await admission. The route consumes
the input after issue.

`step` is called on a runnable stream. Its future covers one checked
fetch, admission, and invocation. Waiting for admission leaves the
instruction at its originating PC. Once admitted, the driver calls
`get_route_for`'s callable with the machine and backend and polls it in
that turn. An immediate instruction returns a retirement record in the
same poll. A pending route stays in the step future and uses the task's
waker. The checked runner commits the PC, including any branch target.
The caller chooses when to fetch again.

Dropping a step while admission is pending releases its wait. Dropping
an issued step can leave already published device effects behind. The
driver must never automatically retry that instruction. The prototype's
issue and first-suspension trace points should remain observable when the
loop moves into the library. The debugger interface remains open below.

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
