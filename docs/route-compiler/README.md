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

## Decision records

1. [Validate routes at their definition](0002-validate-static-routes-at-definition.md)
2. [Lower executable routes to concrete futures](0003-compile-routes-to-concrete-futures.md)
3. [Bind annotation waits through typed backend policy](0004-bind-route-waits-through-typed-policy.md)
4. [Borrow route invocations and keep machine and backend ownership separate](0005-borrow-route-invocations.md)
5. [Schedule tasks and device events independently](0006-stepwise-simulation.md)
6. [Require unit output for complete instruction routes](route-compilation-semantics.md)

The [routing RFC and supporting documents](https://github.com/QuEraComputing/vihaco/tree/fb01b9f4f3d2ee62793f171de6ce030f81a11eab/design/annotated-step-routes)
preserves the earlier experiments and proposals. The decision records explain
where the working prototype took a different direction.

## Open design work

- Enforce `Output = ()` at the compiled route definition and dispatch
  boundary, and update the examples to consume their final effects.
- Generalize executable lowering beyond the supported builder shapes, including
  the scope of stage keys when separately declared route fragments compose.
- Define a generated future-returning dispatch interface using the playback
  example's local route lookup as evidence.
- Validate how adapters expose device eligibility and per-stream timing bounds
  for more demanding discrete-event models. Scripted replay and schedule
  exploration remain follow-ups.
- Adapt the debugger to report instruction retirement and breakpoint stops
  separately from task polling. A breakpoint table keyed by stream and PC is
  the proposed way to leave borrowed program images available to in-flight
  routes.
