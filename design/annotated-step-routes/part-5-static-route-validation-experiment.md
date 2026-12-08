# Static route validation at the definition

The experiment checks a route during `cargo check`, even if nobody calls the route function. An author writes the existing route builder under `#[static_route]` and gives stages descriptive labels. The compiler rejects payload mismatches, missing or duplicate stage keys, and cycles in the combined payload and control graph. The declaration requires no separate graph constant or validation call.

This experiment builds on the [Part 5 compilation walkthrough](part-5-compilation-walkthrough.md). The implementation is on the [static route validation experiment branch](https://github.com/QuEraComputing/vihaco/tree/rob/static-route-validation-experiment).

## Declaring a route

The waveform fixture uses the regular builder. Delivery receives its payload from the first branch and waits for the monitor in the second branch. The reference to `RawWaveformRecorded` appears before the corresponding declaration.

```rust
use vihaco_runtime::{NoMessage, route::*};

// Issue, Machine, and the field markers come from the test machine.
#[static_route]
fn waveform() -> impl RouteDeclaration<Issue, Machine, str> {
    step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>())
        .then(
            execute_instruction_at::<CpuField>()
                .stage::<AcquisitionIssued>()
                .named("issue"),
        )
        .then(fork_join(
            duplicate()
                .then(
                    handle_effect_at::<RelayField>()
                        .after::<RawWaveformRecorded>()
                        .after::<AcquisitionIssued>()
                        .named("deliver"),
                )
                .then(
                    apply_effect_at::<SinkField>()
                        .stage::<RawWaveformRecorded>()
                        .named("monitor"),
                ),
        ))
}
```

`AcquisitionIssued` and `RawWaveformRecorded` are labels scoped to this route function. The author supplies no Rust type declarations for them. The strings passed to `.named()` remain available for topology inspection and host policy.

Change `.after::<RawWaveformRecorded>()` to `.after::<RawWaveformRecordd>()`. Rust points at the misspelled label while checking the unused definition.

```text
error: unknown route stage key `RawWaveformRecordd`
    |
    | .after::<RawWaveformRecordd>()
    |          ^^^^^^^^^^^^^^^^^^
```

A valid preparation hook and execution hook can still form an invalid graph. In this example execution needs the prepared message, and preparation waits for execution to succeed. The type checker reports a cycle.

```rust
#[static_route]
fn cyclic() -> impl RouteDeclaration<Issue, Machine, str> {
    step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>().after::<Issued>())
        .then(execute_instruction_at::<CpuField>().stage::<Issued>())
}
```

## How validation works

The attribute visits the function body with `syn` and records a declaration for each bare identifier in `.stage::<Label>()` and a reference for each bare identifier in `.after::<Label>()`. It stores the source span of each reference. After visiting the whole body, it reports unresolved spellings at their reference spans. This order permits references to later sibling branches and reports every undeclared spelling in one check.

The attribute replaces each label with a private generated type alias. Its aliases use structural keys of the form `KeyZero`, `KeyNext<KeyZero>`, and so on. The corresponding types can be compared through disjoint, recursive trait implementations on stable Rust. The generated key identifies an occurrence within the declaration. Its number carries no ordering semantics. The attribute also strengthens the function's opaque return bound from `RouteDeclaration` to `StaticRouteDeclaration`.

Each builder call contributes a node, sequence, or fork to the concrete return type. To type-check the body, Rust must prove the strengthened return bound. The existing `RouteDeclaration` bounds already check hook compatibility, message and effect types, instruction placement, and field origin. The additional proof walks the resolved path and builds a type-level list of keyed stages and their prerequisites.

- A sequence carries the preceding stage's prerequisites into the next path. A fork gives every branch its own view of the split's prerequisites. A joined fork combines the branch exits, while a terminal fork carries the split forward in the projection.
- A keyed stage records the prerequisites accumulated on its incoming payload path, then passes its own key downstream. This preserves ordering through unkeyed operations and synthetic joins without giving each operation a user-facing key.
- The proof checks key uniqueness, then follows each prerequisite with a type-level depth-first walk. A missing lookup rejects the route. Encountering a key already on the current walk's stack rejects a cycle, including one that mixes control dependencies and payload flow.

The spelling check has only the function's syntax. A label can appear in a discarded builder and still be absent from the returned graph, as in this example. The attribute sees `Prepared`, while the trait proof rejects the unresolved prerequisite on the returned path.

```rust
#[static_route]
fn discarded_stage() -> impl RouteDeclaration<Issue, Machine, str> {
    let _discarded = prepare_message_at::<CpuField, NoMessage>().stage::<Prepared>();

    step_graph::<Issue>()
        .begin(prepare_message_at::<CpuField, NoMessage>())
        .then(execute_instruction_at::<CpuField>().after::<Prepared>())
}
```

## Why the proof lives in the return bound

An early version put a const assertion inside a generic `finish()`. On Rust 1.99, an unused function containing an invalid route passed metadata checking and a full build. A concrete const item forced evaluation during metadata checking, but it made the author declare a second item alongside the route. The opaque return bound makes validation part of type-checking the definition itself.

Comparing arbitrary marker types for inequality in a blanket trait implementation was also unavailable. Stable Rust rejected a generic `L != R` const expression in a trait bound. Structural keys let the trait proof compare identities, while the attribute lets authors write ordinary names.

## Verification and remaining work

The route tests cover a valid forward sibling dependency and unused definitions with an unknown label, duplicate label, cycle through a join, and mismatched payload. The unknown-label diagnostic fixture pins the underline to each of two offending identifiers.

```sh
cargo check -p vihaco-runtime --all-targets
cargo test -p vihaco-runtime --test routes
```

The route stays an ordinary typed declaration after validation. The backend still needs an executable mapping from projected occurrence IDs to typed operations and storage for pending work. The experiment also scopes label discovery to the annotated function's visible builder calls. A future API for composing separately declared fragments would need to define how their key scopes interact. Host policy supplied at registration still uses the inspected topology and its named sites. [Backend execution contract](route-backend-contract.md) · [Binding backend policy to route annotations](part-5-annotation-binding-walkthrough.md)
