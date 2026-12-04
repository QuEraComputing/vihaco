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

The [first Part 5 attempt](https://github.com/QuEraComputing/vihaco/tree/work/annotated-step-routes-part-5-attempt-1) preserves the runnable integration that informed these decisions. The source links below point to its snapshot commit so each proposed change has a stable reference.

| Decision | What to change or verify in the next attempt | First attempt |
|---|---|---|
| **Typed handoff from Step** | Replace the boxed `StartRoute` callback and the concrete local `Invocation` in `StepIssue` with a typed route selection. Keep one authored Step call, the `Result<()>` signature, and selection through the context. Start with one route type per leaf. Evaluate a typed route set or enum for runtime choices and carry the type through generated child dispatch. | [StepContext and StepIssue](https://github.com/QuEraComputing/vihaco/blob/bc9f183497ba5e093606a328cd791b03b169e950/crates/vihaco-runtime/src/step_context.rs#L10-L119) · [Generated leaf dispatch](https://github.com/QuEraComputing/vihaco/blob/bc9f183497ba5e093606a328cd791b03b169e950/crates/vihaco-runtime-derive/src/inventory.rs#L549-L596) |
| **Parking and pinning** | `issue()` creates an invocation inside its async turn and lends it pinned to `DriveRoute`. Define an ownership boundary where a backend can park the typed invocation in its chosen storage and resume it across executor polls. Settle which machine, instruction, and image borrows span the park. Preserve checked fetch, single retirement, origin-PC restoration on drop or fault, and reset semantics. | [DriveRoute](https://github.com/QuEraComputing/vihaco/blob/bc9f183497ba5e093606a328cd791b03b169e950/crates/vihaco-stdlib/src/execution_state/routed.rs#L19-L35) · [RoutedSession::issue and CheckedTurn](https://github.com/QuEraComputing/vihaco/blob/bc9f183497ba5e093606a328cd791b03b169e950/crates/vihaco-stdlib/src/execution_state/routed.rs#L188-L239) |
| **Live route storage** | `BoundRoute::begin` allocates a stage vector, and its builder boxes stage futures and payload callbacks and shares cells through `Rc`. Prototype fixed typed storage inferred from the ZST path, including payloads split across branches. Keep the local adapter available as a comparison for allocation and footprint. | [Invocation construction](https://github.com/QuEraComputing/vihaco/blob/bc9f183497ba5e093606a328cd791b03b169e950/crates/vihaco-runtime/src/route/staged.rs#L101-L145) · [StageBuilder::add](https://github.com/QuEraComputing/vihaco/blob/bc9f183497ba5e093606a328cd791b03b169e950/crates/vihaco-runtime/src/route/staged.rs#L174-L238) · [Fork payload storage](https://github.com/QuEraComputing/vihaco/blob/bc9f183497ba5e093606a328cd791b03b169e950/crates/vihaco-runtime/src/route/staged/path.rs#L119-L167) |
| **Exclusive borrows and concurrency** | The local adapter reserves one machine-wide borrow across a pending async hook. Decide what access guarantees the shared API should expose for a pending borrow, which independent siblings can progress, and whether the first backend needs leases or finer-grained field access. Verify release on completion, fault, and cancellation. | [Borrowed AsyncExecute](https://github.com/QuEraComputing/vihaco/blob/bc9f183497ba5e093606a328cd791b03b169e950/crates/vihaco-runtime/src/route/staged/operations.rs#L152-L172) · [Machine access gating](https://github.com/QuEraComputing/vihaco/blob/bc9f183497ba5e093606a328cd791b03b169e950/crates/vihaco-runtime/src/route/staged.rs#L442-L465) · [Borrow and fault test](https://github.com/QuEraComputing/vihaco/blob/bc9f183497ba5e093606a328cd791b03b169e950/crates/vihaco-runtime/tests/staged_routes.rs#L125) |
| **Scheduler events and delayed delivery** | Use the existing stage tickets and outcomes to identify the smallest reusable protocol for ready starts, polling after a wake, faulting, and cancellation. Scope notifications to a live invocation and test a wake that arrives after reset or image replacement. Decide whether held payloads belong in the shared trait or an optional adapter. Preserve independent release of control prerequisites and payload delivery. | [Tickets and RouteInvocation](https://github.com/QuEraComputing/vihaco/blob/bc9f183497ba5e093606a328cd791b03b169e950/crates/vihaco-runtime/src/route/staged.rs#L248-L339) · [Held payload and control dependency test](https://github.com/QuEraComputing/vihaco/blob/bc9f183497ba5e093606a328cd791b03b169e950/crates/vihaco-runtime/tests/staged_routes.rs#L47) |
| **Control metadata and annotations** | Take topology projection and dependency validation out of the instruction turn. Evaluate compile-time masks with route-local numeric key types and setup-time resolution for arbitrary marker keys. Relate executable stage IDs to inspected names and annotations that backends use to configure policy. | [StepContext::start](https://github.com/QuEraComputing/vihaco/blob/bc9f183497ba5e093606a328cd791b03b169e950/crates/vihaco-runtime/src/step_context.rs#L38-L60) · [bind_route](https://github.com/QuEraComputing/vihaco/blob/bc9f183497ba5e093606a328cd791b03b169e950/crates/vihaco-runtime/src/route/staged.rs#L47-L88) · [Control key resolution](https://github.com/QuEraComputing/vihaco/blob/bc9f183497ba5e093606a328cd791b03b169e950/crates/vihaco-runtime/src/route/control.rs#L107-L143) |
| **Performance through the real entry point** | Use the routed loaded-program fixture as the starting point for a typed Step handoff that genuinely parks and resumes. Compare a long Add stream through checked fetch and a suspending acquisition against handwritten versions under the same scheduling policy. Check timing, allocations, release assembly, and invocation size. | [Authored program Step](https://github.com/QuEraComputing/vihaco/blob/bc9f183497ba5e093606a328cd791b03b169e950/crates/vihaco-stdlib/tests/loaded_owners.rs#L101-L123) · [Routed loaded-program test](https://github.com/QuEraComputing/vihaco/blob/bc9f183497ba5e093606a328cd791b03b169e950/crates/vihaco-stdlib/tests/loaded_owners.rs#L461) |

The first integration target is one authored Step handing a typed invocation to a backend that returns pending and resumes it later. Exercise that path through checked fetch and instruction completion before widening it to multiple route choices. Then run the same machine and image under a second policy to test which parts belong in the reusable API. [Part 5 implementation plan](implementation-plan.md#5-integrate-loaded-programs-with-runtime-backends-and-host-timing)
