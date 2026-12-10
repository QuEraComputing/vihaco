---
status: accepted
---

# Validate routes and require unit output at their definition

Part 4 introduced typed prerequisites on route stages. The first branch from
that baseline keeps native Rust builder syntax and uses `#[static_route]`
to check a declaration even when no executable instruction ever uses it.
An invalid route can fail at `cargo check` before a backend enters the picture.

The attribute resolves route-local labels used in `.stage::<Label>()` and
`.after::<Label>()`, including references to later sibling stages. A label
selects a prerequisite occurrence. A string supplied by `.named(...)` is
available for inspection and diagnostics. Payload flow still comes from
the builder chain, independently of the prerequisite labels.

The macro strengthens the opaque return bound so Rust checks the actual
returned builder. This catches duplicate keys, missing prerequisites, and
cycles across payload and control edges. The builder's existing type checks
still verify message and effect payloads and which field executes an
instruction. A const assertion placed in generic `finish()` had allowed
invalid unused declarations through checking. A separate const item would
have added a second declaration for the author to keep in sync.

Closure is part of definition-time validation. A complete instruction
route must have `Output = ()`, and every terminal payload output must be
`()`. Joined arms can pass typed values to the join. The unit check must
apply even when the route is unused. The prototype already checks unjoined
arms. Enforcing unit output at the route definition and dispatch boundary
remains implementation work.
[Route compilation semantics](route-compilation-semantics.md)

The compiler prototype began on this validation branch. The idea of rebasing
Part 4 and bypassing its predecessor's inline executor was an initial
direction. The branch that landed preserves Part 4 in its ancestry and later
removes the interpreted execution path from the prototype.

[Validation experiment](https://github.com/QuEraComputing/vihaco/commit/bfe32f26) ·
[Definition-time validation design](https://github.com/QuEraComputing/vihaco/blob/1ba09f27/design/annotated-step-routes/part-5-static-route-validation-experiment.md) ·
[Validation tests](../../crates/vihaco-runtime/tests/routes.rs)
