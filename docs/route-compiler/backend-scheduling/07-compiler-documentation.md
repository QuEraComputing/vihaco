# Documentation required for the route compiler and routing API

Every change to the compiler or routing contract ships with maintained documentation on its owning branch. Readers should be able to answer two questions independently: “What will happen when my backend runs this route?” and “Where do I change or debug the compiler that produces that behavior?”

## What to publish and who owns it

Give API users an entry point in the public guide under `docs/src/pages/guide/`, linked from the guide index. Put method signatures, capability bounds, borrowing rules, errors and short examples in rustdoc on the public traits and methods. Give contributors a linked compiler reference under `docs/route-compiler/`. Use module-level documentation and local comments for invariants that matter when editing the implementation. Cross-link these entry points so readers can move from a public method to its worked expansion and from a pass back to the behavior it must preserve.

| Implementation branch | Documentation delivered on that branch |
| --- | --- |
| `work/route-compiler-validation` | Introduce route vocabulary and document the existing declaration-time checks, typed builder witness, fragment scope and diagnostics. Show an invalid unused declaration and its correction. |
| `work/route-compiler-futures` | Publish the pass reference and worked expansion. Explain intrinsic suspension, value ownership, optimization, descriptor emission, binding and downstream visibility. Document the migration from `bind` to the new methods. |
| `work/route-compiler-policy` | Extend the same example with annotated stages and edges. Show exactly which bounds each binding needs and how two backend policies change the outcome. |
| `work/route-compiler-invocations` | Document provider and consumer APIs across crates, occurrence keys, registration and coverage errors, checked lookup, control versus sequential retirement, and migration from the existing mapping API. |
| `work/route-compiler-simulation` | Walk through an observable virtual timeline, showing which effects and PC values another stream can see during admission and delivery waits. |
| `work/route-compiler-stream-driver` | Complete the end-to-end guide through issue, first poll, wakeup, cancellation and retirement. Show pre-issue instruction admission separately from waits inside a route. |

## Compiler reference

Maintain an inventory of **every actual pass and decision** in execution order. Start at the [attribute expansion entry point](../../../crates/vihaco-runtime-derive/src/attr_route.rs) and follow both the validation-only and compiled paths. For each pass, name its owning module, function and representation types. Specify its inputs, the portion of the route it examines, the facts it computes, its output, and the invariants it assumes and establishes. For each decision record the predicate, alternatives, observable consequence, failure or fallback, and a source fixture that exercises it. Identify which facts the macro computes, which obligations generated Rust asks the type checker to prove, and which choices the backend makes at execution time.

Use the following coverage as a starting inventory. When a pass splits, moves or gains a decision, update the reference in the same PR.

| Area | Questions the reference must answer |
| --- | --- |
| Parsing and normalization | Which declarations, constructors, modifiers and fragments are accepted? How are source spans retained? Where are unsupported expressions diagnosed? |
| Resolution and validation | How does a fragment use become fresh occurrences? How are stage keys, device fields, payload edges, tuple projections, joins and success prerequisites resolved? Where are uniqueness, closure, payload compatibility and cycles checked? |
| Scheduling and ownership | Which nodes are eligible next and how are ties ordered? Which analyses inspect one use, an entire path or sibling arms? Where are values moved, borrowed, explicitly duplicated, retained across a wait, or dropped on error or cancellation? |
| Optimization | For each rewrite, what exact use counts, annotation boundaries and prerequisites permit or prevent it? Show both outcomes for handle/wait fusion and identify the logical occurrences preserved in the descriptor. |
| Binding eligibility and policy | Which operations intrinsically suspend? How do expanded sites produce `Admit<A>` and `Deliver<A>` bounds? Explain why repeated tags can share a bound but still require multiple hook calls, and why a timer with zero runtime delay cannot establish static readiness. |
| Emission | Trace the logical graph to topology metadata and the optimized flow to concrete Rust. Show the public opaque return bound, generated body capability, captures, lifetimes, hook calls, await points and error propagation. Explain how binding defers the machine borrow and how eligibility survives a crate boundary. |
| Dispatch and integration | Identify the seam between route expansion, composite inventory generation and stdlib execution. Explain how a field-qualified occurrence selects a callable, which runner owns PC checks, and where backend admission, observation and scheduling begin. |

## Worked route and public guide

Carry one named example from authored Rust through the resolved graph, ordered operations, derived capability bounds and abridged emitted Rust to an execution trace. Label nodes and edges consistently so readers can follow one payload across every representation. Mark abridged expansions and link their source fixture. Use a small companion case for mechanisms absent from the main example, such as a fragment used twice or a fork with a sibling prerequisite.

Start the public guide with a runnable route. Define leaf, occurrence, stage, edge, context, policy, binding, issue and retirement as they appear. Show the same annotated route under an immediate or tracing policy and a timed policy. Give the call sites for both binding modes, the diagnostic for an unavailable synchronous binding, and the change a caller would make to await it. Include a mixed route set built by independent providers. Explain what happens before and after the first suspension, who owns the invocation, when effects become visible, and what cancellation can leave behind. Keep compiler type names and expansion details in the linked reference wherever the ordinary caller does not need them.

## Review and maintenance

- Review the pass inventory against the expansion entry point and its callees. Reviewers should be able to trace a generated bound, wait, clone or PC update back to the responsible code and test. Record known limitations and unsupported shapes beside the decision that produces them.
- Link a successful fixture and a counterexample for each conditional rule. Use trybuild for user-visible diagnostics, runtime assertions for ordering and visibility, and the [paired measurements](06-verification.md) for performance claims. Distinguish API guarantees from observations for a particular compiler build.
- Register new guide pages with the [doctest crate](../../../crates/vihaco-doctests/src/lib.rs). Run the guide examples and rustdoc examples, check intra-doc links, and verify that the site builds and its navigation reaches the new pages. Exercise examples of exported capabilities from a downstream crate.
- A completed branch documents the behavior available on that branch. Label proposed later interfaces explicitly. Changes to pass order, proof rules, policy semantics, emitted functions or public signatures update the relevant guide, reference, examples and source comments together.
