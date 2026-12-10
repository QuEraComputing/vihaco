# Route compiler implementation notes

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
