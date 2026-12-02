# Part 5 design notes

The first backend integration and two release-build experiments give us a starting point for the next Part 5 API. This document records what they established, which costs remain, and which API decisions still need evidence. The [backend author contract](route-backend-contract.md) describes the semantics that the next implementation needs to preserve.

## Lessons from the first implementation

- **Fetch once and call the authored Step once.** The synchronous runner uses `Dispatch`. The backend-driven runner uses routed dispatch, including for Steps that finish inline. The authored `Step::step` still returns `Result<()>` and selects staged work through its context. Dispatch processes that request after the Step succeeds.
- **Separate the checked instruction turn from stage scheduling.** The session owns fetch, program-counter bookkeeping, completion, and faults. The backend decides when to issue an instruction and when to start or poll its stages. A successful Step that requests staged work hands off the instruction. The runner completes the instruction when the invocation succeeds.
- **Keep the storage choices behind that boundary.** The first `context.start(route)` built and validated the topology on every instruction. `start_bound()` reused a graph prepared during setup, but the handoff still allocated a boxed callback, and the local adapter allocated pinned stage futures and payload storage. That adapter helped establish the scheduling contract. A backend should be able to use typed, reusable storage under the same contract.
- **Keep logical dependencies in the route.** A stage becomes eligible when its payload is available and its control prerequisites have succeeded. A wake asks the scheduler to poll pending work. The backend chooses the order and timing of eligible turns, and the logical route defines join order and payload flow.

## What the experiments showed

### Staged acquisition with borrowed results

The prototype used the existing `step_graph`, `.then()`, `fork_join()`, `.stage::<K>()`, `.after::<K>()`, and `.finish()` syntax. Ordinary trait implementations lowered the finished, zero-sized route type to fixed dependency masks and typed invocation storage. Synchronous stages called their hooks directly. Work-handle waits used concrete pinned futures. The graph and dependency validation were evaluated at compile time for that interpreter.

The eleven-stage route acquired a borrowed sample, then forked into validation and formatting. Formatting could proceed while validation held the sample across a suspension. Publication used the formatted payload and waited for validation through a control edge. Both branches fed an ordered join. The ZST and handwritten versions used the same hooks and virtual scheduler and produced identical stage traces and results under both ready-stage orders.

| Ready-stage order | ZST route | Handwritten |
|---|---:|---:|
| Lowest index first | 71.37 ns/route | 67.37 ns/route |
| Highest index first | 71.30 ns/route | 70.34 ns/route |
| Allocations per route after scheduler setup | 0 | 0 |

The ARM64 release assembly bodies contained 404 and 396 instructions, respectively. The ZST version used a 672-byte stack frame versus 448 bytes handwritten. The experiment establishes that static lowering can remove graph binding and per-route allocation. Invocation footprint and codegen parity are still open for the staged path.

The prototype used an alias such as `type Validated = StaticKey<0>`. That preserved the typed builder calls and enabled compile-time validation of a missing prerequisite. Rust 1.99 could construct a `TypeId` in const code, but equality was unavailable there. The experiment therefore used route-local numeric key types.

### A long stream of synchronous Adds

The second experiment ran 262,144 wrapping `Add` instructions followed by one `Halt` in a standalone dispatch loop. Each timed sample covered 128 program executions. With the runner functions aligned to 64 bytes, the median ARM64 release results were:

| Execution path | ns/Add |
|---|---:|
| ZST staged | 0.235 |
| Handwritten staged, same scheduler | 0.877 |
| ZST inline | 0.234 |
| Handwritten inline | 0.231 |

ZST staged, ZST inline, and handwritten inline compiled to the same scalar instruction loop. The handwritten staged variant retained its readiness loop. The default build timed two identical instruction bodies differently, and equal function alignment brought the timings together. Look at the assembly alongside the timing numbers, and compare staged implementations against the same scheduling contract. The Add result covers a simple synchronous route in a standalone runner. The checked program runner and a backend that parks an instruction still need measurement.

## Decisions for the next API

| Decision | Question to resolve |
|---|---|
| **Typed handoff from Step** | How does the Step context carry a concrete route selection to dispatch while keeping `Step::step -> Result<()>`? Start by testing one route type per leaf. If an author can choose among several routes based on runtime inputs, evaluate a typed route set or enum. Verify that child dispatch can carry the request through a nested composite. |
| **Parking and pinning** | Who owns the invocation across executor polls, and when does it enter its pinned location? Decide which machine, instruction, and image borrows span the park and which can be refreshed on resumption. Establish what the shared API must expose so backends can choose caller-pinned storage, reuse a slot, or allocate when their policy calls for it. |
| **Exclusive borrows and concurrency** | A borrowed payload survived a work-handle wait in the experiment. Test an async hook that holds an exclusive field or machine borrow while parked. Define which siblings can proceed, how a lease returns on completion or cancellation if the backend uses one, and whether the first API needs finer-grained access. |
| **Scheduler events and delayed delivery** | Define the minimal operations for eligible starts, polling after a wake, faulting, and cancellation. Scope stage and delivery events to a live invocation so a reset or image replacement invalidates old events. Decide whether delaying an individual payload handoff belongs in the shared API or in an optional adapter. |
| **Control metadata and annotations** | Decide whether the static path uses route-local numeric key types, whether arbitrary marker keys resolve during setup, and whether to support both. Specify how compile-time dependency data relates to inspected names and annotations that backends use to configure policy. |
| **Performance through the real entry point** | Measure the typed path through checked fetch and authored Step selection on a long Add stream. Separately compare an acquisition that genuinely parks under the same backend policy as the handwritten baseline. Check timing, allocations, release assembly, and invocation size. |

The first integration target is one authored Step handing a typed invocation to a backend that returns pending and resumes it later. Exercise that path through checked fetch and instruction completion before widening it to multiple route choices. Then run the same machine and image under a second policy to test which parts belong in the reusable API. [Part 5 implementation plan](implementation-plan.md#5-integrate-loaded-programs-with-runtime-backends-and-host-timing)
