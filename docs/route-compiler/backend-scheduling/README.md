# Backend scheduling and synchronous route binding

**Status.** Implemented across the six-PR route compiler stack. A synchronous device operation can belong to an invocation that suspends. Eligibility for synchronous execution depends on the entire route and on how the selected backend policy implements each annotated site. Route authors declare the graph once. Backend authors supply its timing semantics.

## Implementation order

| Stack branch | Responsibility | Review document |
| --- | --- | --- |
| 1. `work/route-compiler-validation` | Reuse the existing typed proof, fragment scopes, closure checks and resolved occurrences. No implementation change planned here. | [Compiler inputs](01-compiled-bodies.md) |
| 2. `work/route-compiler-futures` | Emit direct and asynchronous callable bodies, classify operations, export capabilities and measure body costs. | [Compiled bodies](01-compiled-bodies.md) |
| 3. `work/route-compiler-policy` | Make binding depend on typed admission and delivery hooks for the exact annotations a route uses. Migrate the policy example and prove the public API across crates. | [Backend policy API](02-annotation-policy.md) |
| 4. `work/route-compiler-invocations` | Compose handlers across crates using the existing composite inventory. Add checked synchronous and mixed lookup, migrate callers and compare dispatch costs. | [Builder and checked dispatch](03-composable-dispatch.md) |
| 5. `work/route-compiler-simulation` | Prove that admission, transfer, cancellation and observable machine state follow the virtual timeline. | [Simulation semantics](04-virtual-timeline.md) |
| 6. `work/route-compiler-stream-driver` | Integrate composed dispatch with instruction admission, issue observation and both playback drivers. | [Stream integration](05-stream-driver.md) |

Implement each change at its owning branch and carry it forward in this order. PR 2 must build before PR 3 introduces backend traits. PR 3 must exercise both binding methods without depending on the PR 4 builder. PR 4 owns checked retirement and a working playback loop before PR 6 extracts the shared driver. The design documents record the proposed interfaces. The [public routing guide](../../src/pages/guide/routes.md), [compiler reference](../compiled-bodies.md) and [implementation notes](../implementation-notes.md) describe the shipped branch APIs and verification.

## Documentation required on each branch

Each owning PR ships the corresponding routing API guide, rustdoc and compiler reference updates alongside its implementation. The [compiler documentation requirements](07-compiler-documentation.md) define coverage for every pass, analysis and code generation decision, a worked route from source to execution, and review criteria for both API users and vihaco contributors. PR 1 documents the existing validation baseline even though this revision requires no changes to its proof.

## Decisions and evidence

- Use `bind_sync` and `bind_async`. Both take an explicit policy and defer machine access until invocation. Exposing the policy on both calls prevents a timed backend from accidentally selecting immediate semantics.
- Use the concrete hook return type as the guarantee. A `Ready<()>` admission or delivery can execute directly. A timer whose current delay happens to be zero still has the ability to suspend.
- Keep the instruction inventory on the machine. Allow independent crates to bind different occurrences and consumers to choose different contexts. The policy and the route context play separate roles.
- [Measurements and verification](06-verification.md) distinguish compiler-body cost, fetched-instruction dispatch and whole-stream cost. The scratch results motivate these changes; each owning branch needs reproducible evidence through its public API.

The stack starts at Part 4 commit `7bc110d6`. The historical plan identifies the same branch boundaries and the original zero-cost criteria. [Original stack plan](https://github.com/QuEraComputing/vihaco/blob/62cd9285/docs/route-compiler/README.md)
