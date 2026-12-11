# Route compiler implementation notes

See the [validation reference](validation.md) for the current proof and the [backend scheduling design](backend-scheduling/README.md) for the proposed stack revisions.

## PR 1, step 1 — Validate the typed dependency graph

A function returning `impl StaticRouteDeclaration<I, M, C>` now checks its
concrete builder during type checking, including when nobody calls the function.
The check runs on the path after Part 4 resolves field origins. Part 4 continues
to check instruction placement, hook compatibility, and payload types.

Each keyed stage records the prerequisites it inherits through payload flow
and the prerequisites it requests through `.after()`. A fork passes the
split's prerequisites to each arm independently. A join brings each arm's
exit prerequisites into the continuation. Unkeyed nodes carry dependencies
through to the next keyed stage, and an explicit request on an unkeyed terminal
node still requires a matching key. The proof checks uniqueness before
following prerequisite chains to detect missing keys and cycles.

### Implementation decisions

The local Part 4 branch pointed to `363c14f1`. The plan and the local
remote-tracking ref both identified `7bc110d6`, so the implementation
branch starts at that commit in a separate worktree.

This step reuses the graph proof from the validation experiment at
`bfe32f26`. The tests exercise the return bound directly with local aliases
for `KeyZero` and `KeyNext`. This makes the graph proof independently
testable before the attribute supplies those keys. Rust reports an invalid
graph at the return bound and prints the inferred builder type in its notes.

### Verification

A passing declaration uses two prerequisites, including one supplied by a
later sibling. The test also checks the resulting control edges in the
inspected topology. Three trybuild fixtures pin the diagnostics for unused
declarations with a duplicate key, a missing key, and a mixed payload/control
cycle that passes through a join.

With rustc 1.99.0 on macOS, all 396 workspace tests passed. The doctests had
51 passes and one ignored example. Workspace formatting, Clippy with warnings
denied, the SPDX check, and a runtime build without default features passed.

The next planned commit adds `#[route]` and resolves named stage references.
Root output closure and scoped fragment composition follow it in PR 1.

## PR 1, step 2 — Check named route declarations

The `#[route]` attribute resolves bare stage labels across the function body,
including forward sibling references. It supplies structural key aliases and
requires the actual returned builder to satisfy the static declaration proof.
Nested items have their own label scope. The implementation uses the validation
experiment's visitor and the public spelling specified for the PR stack.

The waveform test now uses named labels. Two additional unused declarations
exercise source-spanned diagnostics for missing labels and a payload mismatch
in an otherwise well-formed route. All 15 route tests passed, including trybuild.

## PR 1, step 3 — Require closed instruction routes

A complete declaration's resolved path must produce unit. This applies to
annotated routes, ordinary builders at finish, and the inline execution
boundary. A joined tuple can carry typed values to a downstream handler.
Even a tuple containing only unit values needs a consumer.

The closure fixtures reject an unused linear effect, a terminal join tuple,
and a non-unit terminal arm whose sibling depends on its success. The
passing routes deliver joined values to a sink and enqueue work that is
still available after successful retirement. Earlier Part 4 tests now use
explicit consumers where they previously returned payloads to the test.

All 16 route tests passed with the checked-in diagnostic snapshots, and
all workspace targets passed cargo check.

## PR 1, step 4 — Compose typed fragments

An inline `#[route]` module can share parameterless `#[fragment]` builder
expressions among its routes. For example, `.then(receive_reply())` inserts
that fragment's stages at the call site. The integration test composes
nested fragments, uses the same one in two arms, checks both projected
control edges, and inspects the source field at both deliveries.
Compile-fail fixtures cover a private key, a second designated execution,
and an incompatible second use of a fragment.

The plan left fragment discovery open. Keeping declarations together in an
inline module gives the macro their syntax in a single invocation and
allows fragment definitions to appear after their uses. Each use resolves
its private labels before expanding nested fragments. The surrounding route
checks the resulting concrete builder, including its final output.

The type-level proof and expansion code carry comments explaining the data
at each step, including the distinction between the table of all stage keys,
the prerequisites at a particular payload exit, and the current DFS stack.

The completed PR passed 398 workspace tests, 51 doctests (two ignored),
Clippy, formatting, and SPDX checks. The runtime and derive crate docs
built with broken intra-doc links denied.

## PR 2, step 1 — Parse the native builder

The compile option selects a parser for a complete instruction builder,
including paths, fork constructors, stage modifiers and annotated edges.
The parser borrows the authored syntax and retains the spans of constructor
calls, fragment references, methods and metadata. The returned builder still
goes through PR 1's Rust type checks. A trybuild fixture pins the diagnostic
to an unsupported conditional in a path position.

This first commit implements parsing. Graph resolution, executable lowering,
the bound callable, and the paired release measurements follow in this PR.

## PR 2, step 2 — Resolve the logical graph

The compiler parses each module fragment definition once per compiled route.
It gives each use new occurrence indices and a private key table, then
resolves pending success edges after visiting the whole route. The graph
records incoming tuple fields at forks, ordered edges into joins, field
origins, and stage and edge annotations. A synthetic join clears the field
origin because its tuple can contain results from multiple fields.

The same traversal produces a typed builder witness for PR 1's checks. A
compiler test compares two fragment uses containing a handle producer and
wait against two explicitly written arms, including all nine nodes, tuple
projections, bus annotations, field origins and success dependencies. This
test covers the logical shape. Polling and cancellation belong to the
executable lowering and remain to be verified.

## PR 2, step 3 — Lower control flow

The compiler assigns a local to each occurrence and orders calls by payload
and success dependencies. Among eligible calls it prefers the earliest
authored occurrence. Each arm moves its own field of the split tuple. Join
operands keep declaration order even when a prerequisite reverses the
execution order of the arms.

The generated async body uses fallible hook calls and explicit awaits. Rust
checks it alongside the builder. A compiler test verifies the reversed call
order and both join operands. A compile-fail test points at a handler that
requests a single source field after a join. Runtime fault and cancellation
checks will exercise the bound callable in step 5.

## PR 2, step 4 — Move owned payloads and combine immediate waits

The optimization pass counts payload consumers and records dependency and
annotation boundaries before changing the executable program. An immediately
consumed handle moves directly into its wait. A tuple projection, another
operation in between, a tagged handoff or operation, or a success dependency
keeps the separate bindings. Nested immediate waits retain their logical IDs.
Only the explicit duplicate operation emits a payload clone.

Compiler tests cover the eligible case and four observable boundaries. The
logical graph retains four nodes in all five cases. Route tests still pass.

## PR 2, step 5 — Emit the descriptor and bound callable

`#[route(compile)]` now returns a declaration with `compiled_topology()`
and `bind(instruction, context, policy)`. The descriptor holds logical
nodes, payload edges with fork tuple indices, success edges and typed site
metadata. Binding returns an async closure that borrows the machine when
called. It can outlive a temporary declaration. The unit policy occupies the
policy argument until PR 3 introduces typed hooks.

Four integration tests drive the public callable directly. They verify
first-poll completion, prerequisite failure before publication, exactly one
explicit payload clone, producer failure before a wait, resume after a
pending poll, cancellation and destruction order, and two fragment uses
with independently owned non-Clone handles. The descriptor retains the
separate handle producer and wait after fusion. Workspace Clippy passed.

## PR 2, step 6 — Paired release comparison

Run `sh crates/vihaco-stdlib/examples/route_cost/compare.sh` on Apple
Silicon with Xcode command-line tools and Rust 1.99.0 installed. The script
uses the checked-in lockfile, identical release flags and default features,
and the same machine, scheduler, checked dispatch and device methods. One
compile-time environment switch selects the handwritten body. It retains
both traces, LLVM IR, disassemblies and the expanded Rust in the printed
temporary directory. The assembly comparison covers each whole function.

| rustc b940084d7, aarch64-apple-darwin | Compiled | Handwritten |
| --- | ---: | ---: |
| Invocation future | 64 bytes | 64 bytes |
| Issue function | 264 bytes | 264 bytes |
| Checked dispatch function | 2,656 bytes | 2,656 bytes |
| Success run, polls / allocations | 3 / 2 | 3 / 2 |
| Fault run, polls / allocations | 2 / 4 | 2 / 4 |

Both checked runs delivered the first value immediately. The successful
second instruction suspended once and delivered value 1, then the program
returned at PC 2. In the fault run the inbox retained only value 0 and the
PC stayed at 1. Counts include the checked runner and inbox. Both measured
functions had identical emitted assembly. The expanded callable contains a
direct nested execute/wait, borrows the instruction and context for prepare,
and moves the result into the inbox. It captures no policy in this fixture.

The release macro profile times 11 complete expansions per shape and reports
the median. Token counts include token groups. Each fork segment contains
two uses of a two-operation fragment, two success edges, a join and a
consumer. Times below are one local run in microseconds.

| Shape | Repeats | Nodes | Payload / control edges | Tokens | Median µs |
| --- | ---: | ---: | ---: | ---: | ---: |
| Chain | 1 | 4 | 3 / 0 | 1,325 | 1,610 |
| Chain | 4 | 7 | 6 / 0 | 2,198 | 1,968 |
| Chain | 16 | 19 | 18 / 0 | 5,690 | 3,845 |
| Chain | 32 | 35 | 34 / 0 | 10,346 | 5,999 |
| Chain | 64 | 67 | 66 / 0 | 19,658 | 11,239 |
| Fork | 1 | 10 | 10 / 2 | 3,184 | 1,882 |
| Fork | 4 | 31 | 34 / 8 | 9,646 | 5,536 |
| Fork | 16 | 115 | 130 / 32 | 35,494 | 20,019 |
| Fork | 32 | 227 | 258 / 64 | 69,958 | 39,608 |
| Fork | 64 | 451 | 514 / 128 | 138,886 | 79,145 |

Output grew by a constant number of tokens per segment. At the two largest
fork sizes, doubling repeats doubled elapsed time. These measurements cover
macro expansion; rustc's subsequent type checking and optimization take
place outside the timed section.

## PR 3, step 1 — Define the backend policy hooks

`RoutePolicy` supplies typed `admit<A>()` and `deliver<A>()` waits.
The binder accepts a borrowed policy and preserves the independent machine
borrow. The existing unit argument now implements the immediate policy.
The four compiled-route invocation tests pass through the generic binder.

## PR 3, step 2 — Emit typed waits at annotated sites

Every stage tag generates an admission wait before its operation and each
payload-edge tag generates a delivery wait before consumption. Unannotated
sites generate no policy call. In the two-arm validation/publication case,
delivery and validation run under the same task waker. Publication starts
after both complete. Tests release the waits in both orders and assert the
policy calls, ownership of the pending payload, and device outcomes.

Concurrent annotated delivery currently supports a direct sibling
prerequisite. A longer prerequisite chain gets a source-spanned compile
error, since serializing those waits could change backend behavior.

## PR 3, step 3 — Run the loaded job under both policies

The job example loads one SST image and runs the same routes under immediate
and timed backends. It reuses the prototype's program, device, timer and
scheduler. The recorder consumes the joined receipts, stores the record, and
returns unit. Both runs produce records (1, 42) and (2, 28), retire two
publications and halt at PC 5. The immediate backend finishes at tick 0 and
the delayed backend at tick 30. Tests also exercise an earlier transfer, a
validation fault, timer cancellation and inspection of the transfer tag.

The checked runner gained a context-taking entry point so the machine's
existing Step can receive the backend and originating module. The job policy
compares monomorphized annotation type IDs and needs no string keys.

An annotated release fixture initially retained a policy reference, growing
the future from 64 to 72 bytes. Returning a zero-sized policy binding
recovered the layout but left four extra machine instructions. The final
binder selects the immediate or annotated callable through the policy type
before constructing the future. Stateful policies default to all typed waits.
The unit policy selects the plain body. Routes without tags emit one body.
The annotated paired build again has a 64-byte future, identical issue and
dispatch assembly (264 and 2,656 bytes), and identical allocations and polls.

## PR 4, step 1 — Checked fetch and retirement

A fetch borrows the instruction and its module without borrowing the machine.
Control operations see the sequential PC on entry and may replace it with a
branch target. An ordinary route keeps the original PC until it returns unit
successfully. Dropping a pending route leaves that PC available for inspection.
The debugger's displaced instruction uses the original module and PC checks.

The synchronous context-taking runner already has a fresh fetch, so it shares
the control retirement logic without repeating the entry check. A callable
issued later checks the machine again. Integration tests exercise an override,
stale issue, and cancellation before retirement followed by explicit retry.

Comments in the route compiler trace the compiled body back to the builder
witness rustc checks. They explain how join operands keep declaration order,
how fused waits retain their logical identities, and why policy selection
happens before the invocation future is constructed.

## PR 4, step 2 — Map the composite inventory

`instruction_routes!` queries the inventory emitted by the composite, checks
that every leaf has exactly one binding and emits an exhaustive match. An
ordinary arm lends its leaf and context to the compiled callable. A control
arm passes the leaf and the checked module to the selected synchronous
callback. The mapping uses the same variant-name encoder as the composite.

The plan left the spelling for custom module types open. The optional
`module = (Value, Type, Info);` clause follows the module's type parameter
order. The stdlib exports the macro and the facade re-exports it. A small
declarative entry point carries the stdlib path through both expansion passes
so callers may use the facade or rename the stdlib dependency.

Integration tests bind two counters of the same component type using
different field paths and a module with custom values, types and metadata.
A second test drives call and return through the control mapping and checks
the PC sequence 0, 2, 3, 1 and final stack. Compile-fail fixtures cover
missing and overlapping bindings.

## PR 4, step 3 — Retire interpreted execution

The synchronous CPU and waveform examples now bind compiled futures. Their
Step implementations poll once because the routes use synchronous hooks and
the immediate policy. A pending result is an error in these examples. The
loaded job example already drives suspending compiled routes under its scheduler.

The borrowed-instruction, terminal-fork and pending-handoff tests now exercise
compiled callables. The inline interpreter, its public execution trait and
the fixture for its executor-specific prerequisite restriction were removed.
The static topology and builder validation interfaces remain available.

## PR 4, step 4 — Issue playback instructions

The playback example loads requester and worker from the same SST file.
The synchronous prepare helper inspects the checked leaf for reply admission
and returns its bound callable before borrowing the machine for issue. The
issuing task polls the pinned invocation with its own waker and records its
first suspension and retirement. The requester leaves the reply in the inbox
until Recv issues. Recv consumes it, writes it to the operand stack and
retires in the same turn.

The example reuses the prototype's two dedicated Tokio stream threads and
its simple simulated replay for comparison. Independent simulation steps
and causal timestamps belong to PR 5. Tokio is a dev dependency. The job
and playback examples share their single-future scheduler.

The checked-issue tests include a taken branch, call and return through
the fetched module, halt, a debugger override, a stale fetch and a device
fault at the original PC. The two-stream tests verify deferred worker
instructions, same-turn reply consumption and playback completion after halt.

The Windows run exposed an assumption in the branch and fault tests. They edit
the embedded playback program using multiline SST fragments. The fixture now
checks out with LF on every platform so those edits select the intended program.

## PR 4, step 5 — Compare public playback dispatch with handwritten Rust

Run `sh crates/vihaco-stdlib/examples/async_playback/cost/compare.sh` on
Apple Silicon with rustc 1.99.0, target aarch64-apple-darwin. Each variant
loads the same two SST streams. The handwritten mapping invokes the five
port instructions, their handlers and waits directly. Both mappings use the
checked PC rules and standard program control callback. Two additional
builds pass the module separately at lookup.

| Release build | Fetch | Callable | Invocation | Issue | Stream |
| --- | ---: | ---: | ---: | ---: | ---: |
| Generated, checked module | 24 | 24 | 344 | 456 | 928 |
| Handwritten, checked module | 24 | 24 | 344 | 456 | 928 |
| Generated, separate module | 16 | 24 | 344 | 456 | 928 |
| Handwritten, separate module | 16 | 24 | 344 | 456 | 928 |

Sizes are bytes. The first paired build matched generated to handwritten
but retained the entire fetch inside sequential retirement, making the
module-carrying stream 16 bytes larger than the separate-module control.
Extracting the originating and sequential PCs before building that future
removed the excess storage. The stale-PC check still runs on the first poll.
Absolute sizes differ from the prototype's 912-byte reference on this build.

Stock playback, branch and call/return traces agree between variants. The
worker without a sample faults in both. Generated and handwritten replay
each allocate 13 times and poll issued invocations 14 times. Rust inlines
the dispatch poll into the stream poll on this target. Its linked code is
16,296 bytes for each implementation, and each executes 3,380 instructions
in that function over one replay. Timing includes its callees. A 24-pair
run with 20,000 replays per sample measured medians of 1,029 and 1,037 ns
for generated and handwritten, with a paired geometric mean ratio of 1.0002
and a 95% bootstrap interval of 0.9848 to 1.0174.
An independent run of the final script measured 988 and 983 ns, ratio
1.0098 (95% interval 0.9861 to 1.0433). Both intervals include parity.

## PR 5, step 1 — Virtual deadlines and causal stamps

The stdlib simulator owns a shared virtual clock. Each timer registers its
waker on first poll, releases its slot on cancellation, and becomes ready
at its virtual deadline. Each participant owns a separate logical clock
and can attach a Lamport timestamp to a message. Receiving advances beyond
both the local and sent timestamp. Overflow is reported before mutation.

The basic timer driver and clock implementation come from the prototype.
Tests exercise equal-time delivery, cancellation followed by another timer,
and observing an older message after receiving a newer stamp.

## PR 5, step 2 — Select one action per step

Each task has its own wake notification and earliest eligible poll tick.
The simulator collects device deliveries, timers and runnable tasks, finds
the earliest eligible tick, and offers only that tick's candidates to the
policy. Its default orders device events before timers, followed by tasks
in round-robin order. After one action, the caller can inspect or update
the world before the simulator collects candidates again.

Tests advance one equal-time timer at a time, impose a lower bound on a
runnable task, and select a task between same-tick device deliveries.

## PR 5, step 3 — Drive the two SST streams independently

The requester and worker now have individual task wakers. Device samples
and playback completion are separate eligible deliveries. The simulator
can drain the device after both streams halt. The requester stamps an
accepted claim, the device merges it when producing samples, and the
worker and requester merge stamps when consuming mailbox values. Stamps
are recorded at the actual receive, before the route handles the value.

The step-by-step receive test parks the requester before issue, sends
a reply, then observes issue, read and retirement in a single poll. The
following halt consumes a separate turn. Repeated simulated replays match
in timestamps and event order. The PR 4 release fixture's `--traces` mode
compared generated and handwritten stock playback, branch, call and fault
outcomes on the new scheduler. Dedicated-thread Tokio playback also passes.

## PR 6, step 1 — Drive one instruction per call

`InstructionStream` borrows a started machine and its module. Its synchronous
prepare helper checks the fetch and returns the originating PC and bound
callable. The stream then lends the machine and context to the invocation.
On success it returns a retirement record. A fault propagates directly to
the caller, who chooses whether to retry. A test covers an injected fault,
explicit retry, sequential advance, a taken branch, skipped code and halt.

## PR 6, step 2 — Machine-defined admission

Machines implement `InstructionAdmission<Context>` separately from their
inventory mapping. An empty implementation uses immediate admission.
The hook inspects the checked instruction synchronously and returns a wait
that can borrow the backend. Its return type excludes the machine and leaf
borrows, so neither stays borrowed while the stream waits for eligibility.
This adds no expansion logic to the mapping macro.

The controller exercises the immediate default. A second instruction set
waits for an external virtual deadline on one field, and its compiled route
suspends again after execution. A cancelled admission drops its timer with
the PC and counters untouched. A fresh step reaches both deadlines, updates
only the selected field once and returns one retirement.

## PR 6, step 3 — Adopt the driver in playback

Both Tokio and simulation now call the same stdlib step. The playback machine
recognizes a requester receive and borrows the reply channel's readiness future.
The route consumes the reply after admission. The backend observes issue and
first suspension through `step_with`, records the returned retirement, then
chooses when to schedule another instruction. Playback can still drain accepted
device work after the machine halts.

The checked-in SST, branch and call workloads reproduced the PR 5 simulated
traces, including their Lamport stamps. The stepped receive test exercises
issue and retirement in a single selected turn. The paired release replay
also checks the worker fault and compares generated and handwritten dispatch.
The driver extraction moved dispatch into the checked step's poll. The probe
now measures that symbol and counts invocation polls in a temporary instrumented
copy of the driver. The smaller PR 2 fixture still emits identical issue and
dispatch assembly on arm64, with a 64-byte future on both paths.

The first extraction exposed a small native code difference. The expansion
used `?` on the last fallible operation and then constructed a fresh
`Ok(())`. Closed routes already prove a unit result, so the emitter now
returns the terminal operation's result directly. Intermediate operations
and fused waits still propagate errors before the next stage. Playback's
admission also polls the borrowed reply inbox directly. Only the issued
receive needs an owning handle or a Lamport timestamp.

The proc-macro crate's normal dependencies remain syntax and token utilities.
The stdlib exports the inventory mapping macro and passes its own crate path
into the expansion. Machine admission is a stdlib trait implemented in
ordinary Rust.

On rustc 1.99.0 for Apple Silicon, generated and handwritten checked step
polls each occupied 10,276 native bytes and executed 2,323 instructions in
the stock replay. Both runs used 16 allocations and 10 invocation polls.
The fetched value, callable, invocation, issue future and stream future
occupied 24, 24, 344, 464 and 936 bytes respectively on both paths.
The full workspace passed 437 tests, with one skipped, and passed doctests,
Clippy, rustfmt and the license check.
## PR 2 revision — Bind synchronous routes directly

The compiler classifies the optimized operations, including waits folded into a producer. Eligible factories expose synchronous binding through their opaque declaration, and all factories support asynchronous binding. The first implementation accepts the immediate unit policy. See the [compiler pass reference](compiled-bodies.md) and the [route guide](../src/pages/guide/routes.md).

On aarch64-apple-darwin with rustc 1.99.0, the paired release fixture emitted identical assembly for synchronous issue (136 bytes), suspending issue (264 bytes) and checked dispatch (2,656 bytes). Fault traces, allocations, polls and the 64-byte suspending future matched their handwritten counterparts.

## PR 3 revision — Bind typed backend hooks

Stage and edge annotations independently require Admit and Deliver implementations. Returning Ready enables direct synchronous binding, including observable tracing hooks. The named body marker carries each policy-dependent implementation across the opaque factory boundary. The simulator exposes its real timer future and removes its runtime annotation type comparisons.

The first release comparison found that awaiting immediate hooks increased the suspending future from 64 to 72 bytes. Keeping the existing empty RoutePolicy implementation for a custom backend and performing unit-policy selection at binding recovered the handwritten layout and assembly. The unit-policy optimization skips only the unit implementation's known no-op hooks.

## PR 4 revision — Compose checked instruction handlers

The composite publishes field-qualified occurrence keys. Downstream providers attach functions with the typed builder and merge disjoint groups. A complete set selects its checked invocation in one exhaustive match. The existing mapping macro remains available. Checked ordinary handlers share PC retirement with compiled routes, and checked control handlers retain the typed originating module. The derive crate has no stdlib dependency. The four unpublished fixture crates exercise a machine, two providers and a consumer, including provider-local multi-binding return types.

Binding now distinguishes the policy borrow retained at lookup from the shorter instruction and context borrows at issue. Carrying a reference to unit added eight bytes to the callable. The API accepts unit by value or a backend policy by reference. This restored the 24-byte callable, 344-byte invocation, 456-byte issue future, and 928-byte stream on Apple Silicon with rustc 1.99. Playback produces the same traces, 13 allocations and 14 polls. The time spent in the stream poll including callees had a builder/macro ratio of 0.995 (24 paired samples, bootstrap 95% interval 0.973–1.017). The builder outlines more code into callees, so instruction counts limited to the stream-poll symbol have different coverage.

The release `dispatch_cost` fixture separately measures pre-fetched checked issue and validates both device totals and the final PC after each batch. Median ns per instruction for repeated / alternating / shuffled instructions were 3.97 / 3.92 / 3.97 for the async macro, 3.89 / 3.78 / 3.85 for the async builder, and 0.76 / 0.76 / 1.22 for direct synchronous builder lookup. These are local measurements. Run `cargo run --release -p route-test-app --bin dispatch_cost` and `sh crates/vihaco-stdlib/examples/async_playback/cost/compare.sh` to repeat them.

The additional occurrence key names cause rustc to qualify some instruction and field types in existing diagnostic snapshots. Their error conditions remain the same.

## PR 5 revision — Test annotation timing across streams

The existing stepwise simulator runs a checked writer at tick 10 and an independent reader at 12. The same compiled graph reaches different observable states depending on whether the backend delays stage admission or edge delivery. Tests check the intermediate register and compute count, the final PC, timer cancellation, and exactly-once destruction of a retained payload. Unit, tracing and zero-delay timed policies exercise immediate completion. A named `simulation::Timer` exposes the existing clock's allocation-free future as a hook associated type. Timer registration still happens on first poll.

## PR 6 revision — Drive composed invocations

Both playback backends use `InstructionStream::step_by` with a selector for the composed route set. The driver calls the selector once while preparing a checked fetch, then waits for instruction admission, reports issue, and polls the pinned invocation to retirement. The established `step` and `step_with` methods delegate to the same driver with the legacy mapping selector. Passing a selector also supports machines that obtain their bindings from a separate provider. The checked step stays asynchronous because instruction admission can park even for a fully synchronous set.

The cross-crate virtual timeline now runs the writer through the stream API. It checks that a timing hook which parks reports a single deferral, while zero delay produces only issue. A separate custom-module test distinguishes instruction admission at tick 3 from post-issue waiting until tick 7. The playback tests cover the Tokio and simulated backends, including halt, faults, overrides and cancellation. Workspace verification exercised 447 tests, the guide doctests, and the separately invoked release expansion profile.

On Apple Silicon with rustc 1.99.0 the builder and the legacy mapping had identical fetch (24 bytes), callable (24), invocation (344), checked step (464), and stream (936) layouts. Both ran stock playback with 16 allocations and 10 polls. The builder's stream poll included the checked step, while the macro called it out of line. The disassembler therefore counts different work inside those symbols (1,571 and 870 instructions respectively). Timing brackets the same stream operation including callees. A 24-pair run measured a builder/macro ratio of 0.988 with a 95% bootstrap interval of 0.964–1.013. Repeating on the same binaries yielded 0.995 (0.968–1.024). The harness compares inclusive timings for this pair and retains symbol-local budgets for the matched macro and handwritten variants.

The documentation CI job found a stale link to the former binding method introduced when combining the original invocation branch with the new compiler. The fix on the invocation branch links both current methods and was carried forward through the stack. The release harness, disassembly procedure and raw-sample filenames are described in the [playback comparison](../../crates/vihaco-stdlib/examples/async_playback/cost/README.md).

A clean end-to-end rerun of the five-variant harness passed. Its builder/macro timing ratio was 0.982 (95% interval 0.949–1.023). In a separate direct comparison against the handwritten playback implementation, the builder was slower on this machine, ratio 1.054 (1.024–1.088). The legacy mapping also measured slower than handwritten in the five-variant run, ratio 1.059 (1.020–1.116). The builder/macro comparison isolates the requested API change. Handwritten playback includes handwritten route bodies, and these inclusive timings do not localize the remaining difference to selection.

## Review of the route compiler stack

- **Validation and futures (PRs 1–2).** Fragment validation, operation lowering and node descriptor emission have separate entry points. The async declaration is named `AsyncCompiledRouteDeclaration`. Message, execution and effect-handling primitives keep their existing names.
- **Policy (PR 3).** The declaration’s sync extension requires a synchronous body for the chosen policy. The compiler builds delivery indices after wait fusion so control prerequisites continue to address the correct schedule position. Operation emission owns the payload expression and the enclosing schedule owns hook timing.
- **Invocation composition (PR 4).** The builder replaces the mapping macro and lookup trait. This intentionally breaks callers of the old interface. Attach compiled factories with `.at`, functions with `.handle_sync` or `.handle_async`, and module-aware control handlers with `.control_sync`. Downstream crates can merge partial providers. The handwritten exhaustive match is the maintained performance baseline. The older macro measurements above describe the earlier implementation.
- **Simulation (PR 5).** Timer registration has a named operation so polling, waking and cancellation can be reviewed independently. The virtual timeline tests exercise checked builder dispatch.
- **Stream driver (PR 6).** `step_async` takes the selector explicitly. Instruction admission and the selected invocation share the same retirement and error paths. The old stream conveniences that depended on the removed lookup trait have been retired.

The revised two-leaf fixture timed pre-fetched issue with identical compiled factories. On Apple Silicon with rustc 1.99.0, median nanoseconds per instruction for repeated, alternating and shuffled inputs were 3.40 / 3.39 / 3.58 for a handwritten async match, 4.06 / 4.03 / 4.48 for the async builder, and 0.95 / 0.85 / 1.37 for the sync builder. Each median uses 36 samples. These timings include invocation and retirement. They do not isolate enum selection. Before stream-driver extraction, the paired playback benchmark measured a builder/handwritten time ratio of 1.024 (bootstrap 95% interval 1.001–1.047). Both variants used 13 allocations and 14 polls.

In checked stream playback, the builder and handwritten variants matched on the stock, branch, call and fault traces. Both used 16 allocations, 10 invocation polls, a 24-byte callable and a 344-byte invocation. A 24-pair timing run measured a builder/handwritten ratio of 1.043 with a bootstrap 95% interval of 0.996–1.101. Other workspace builds were running during the measurements.
