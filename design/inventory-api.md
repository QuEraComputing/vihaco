# A shared instruction inventory for procedural macros

Implementation plan for [#259](https://github.com/QuEraComputing/vihaco/issues/259),
based on `design/indexed-sst-v3-bytecode`. For the implemented API, see
[the consumer guide](../docs/src/pages/guide/composites.md#generate-code-from-the-instruction-inventory)
and [the cross-crate example](../crates/vihaco-runtime/tests/fixtures/dialects/probe/src/lib.rs).

## Consumer experience

A machine author can ask a procedural macro to generate code from a component
or composite declared in another crate.

```rust,ignore
vihaco::with_inventory!(devices::Bench => tools::describe_instructions);
```

The consumer is an ordinary function-like procedural macro. It receives one
completed inventory. For example, this consumer generates a table of leaf
names and the sizes of their runtime instruction types.

```rust,ignore
use proc_macro::TokenStream;
use quote::quote;
use syn::parse_macro_input;
use vihaco_inventory::Inventory;

#[proc_macro]
pub fn describe_instructions(input: TokenStream) -> TokenStream {
    let inventory = parse_macro_input!(input as Inventory);
    let rows = inventory.entries().map(|entry| {
        let leaf = entry.leaf();
        let ty = entry.instruction_type();
        quote! { (stringify!(#leaf), ::core::mem::size_of::<#ty>()) }
    });
    quote! {
        const INSTRUCTIONS: &[(&str, usize)] = &[#(#rows),*];
    }.into()
}
```

These examples sketch the proposed API. The implementation must compile and
run an equivalent example in an independent fixture. The consumer depends on
`vihaco-inventory`, `syn` and `quote`. It needs no knowledge of companion names,
callback syntax or `macro_magic`.

**Built-in and downstream generators share one public API.** Every generator
that consumes a completed inventory must be implementable in a separate
proc-macro crate using that API. Prove this by building one real generator
in the independent fixture, with no access to collector internals.

## Publication and import

Before this change [the collector](../crates/vihaco-runtime-derive/src/inventory/collect.rs)
finished by calling `emit(collection)`. That function published the provider
and passed its private entries directly to `aggregate`. An external consumer
could not reproduce that call from the exported rows alone.

Split this sequence into three steps.

1. **Collect once.** The declaration macros validate the authored item, query
   children in declaration order, prepend field names, source spellings and
   device codes, and assign local slots. Keep pending requests, tokens for
   resuming collection and child queries private to the collector.
2. **Publish once.** Emit the companion, `HasInventory`, `LeafAt` associations
   and a versioned, complete inventory using `macro_magic`. Keep field wiring,
   provider identity checks and capabilities with the declaration. Publish
   empty inventories too. End collection here.
3. **Consume through `with_inventory!`.** The declaration requests a single
   import. The [built-in consumer](../crates/vihaco-runtime-derive/src/inventory/generate.rs)
   parses the same `Inventory` as a downstream procedural macro and passes
   it to the generators. A component runs coverage checks. A composite
   generates its instruction set, dispatch, SST, inspection and VBC3 support.
   Importing an inventory never queries its children again.

The compiler resolves external requests through the companion and checks
the provider against the target. The declaration already knows its own
export and uses its lexical macro name internally. This avoids ambiguous
glob imports, permits function-local declarations and keeps generic
parameters inside the generated impls. Both paths invoke the same export
and forward the same input to the consumer.

The export adapter expects `macro_magic` 0.6 to emit a macro and a re-export.
Check that shape when upgrading it. The private `__enumerate!` continuation
still collects children. Only completed inventories cross the public API.

## What an inventory must preserve

Use [the nested VBC3 fixture](../crates/vihaco/tests/bytecode_nested.rs) as
the first worked example. A `Bench` contains two `Rack` devices. Each rack has
a `channel` with source alias `rf` and three leaves in declaration order.

| Canonical route and leaf | Bench slot | Rack slot | VBC3 key |
| --- | ---: | ---: | --- |
| `tx::channel::tone::Play` | 0 | 0 | `[19, 8, 0, 0]` |
| `tx::channel::gate::Open` | 2 | 2 | `[19, 8, 1, 0]` |
| `rx::channel::tone::Play` | 3 | 0 | `[240, 8, 0, 0]` |
| `rx::channel::gate::Open` | 5 | 2 | `[240, 8, 1, 0]` |

For the last row, the parent projects instruction type 5 and delegates to
child slot 2. Encoding uses the device codes followed by the component's
dialect index and the dialect's opcode. Replacing any of these indices with
another would silently change dispatch or encoding. Keep both occurrences of
each leaf even when Rust resolves them to the same type.

### Public model

Add `vihaco-inventory` as an ordinary library used by procedural macros. Keep
it independent of the runtime crate. Implement `syn::parse::Parse` for
`Inventory` and document read-only accessors and projection helpers. Keep the
serialized layout private so it can evolve independently of the Rust API.

| Consumer needs | Information or helper to expose |
| --- | --- |
| Declaration | Component or composite, caller's target path, declaration name, generics and where clause, resolved framework root |
| Ordered entries | Local slot, immediate child slot where applicable, dialect and leaf identifiers |
| Routes | Structural field identifiers, canonical spellings, aliases and ordered device codes |
| Projections | Provider, runtime instruction, syntax instruction, dialect and mnemonic expressions |
| Generated items | Aggregate and phase names, variant names shared with `instruction_pat!`, phase members and field marker references |
| Nested dispatch and construction | First field and child provider projection for `DispatchLeaf` and `RouteMatches` |
| VBC3 | Originating dialect index, opcode and whether the leaf has zero operands |

Preserve the distinction between a declaration's generic signature and the
type supplied by the caller. A generator emitting an impl beside the declaration
needs its original bounds. An external consumer querying `devices::Cpu<u8>`
needs that concrete type. Strip generic arguments only for companion lookup.
Keep declaration-local bounds in their defining scope. Avoid copying private
type spellings into downstream code.

Have projection helpers emit Rust tokens. For example, a runtime leaf is
`<Provider as LeafAt<SLOT>>::Instruction` and its syntax form is
`<Leaf as InstructionSpec>::Syntax`. Resolve the provider through the target
or its checked companion. Rust retains responsibility for type identity and
visibility. Nested dispatch must continue to work without exposing private
route markers or borrowing a child's fields directly.

### Transport and name resolution

- Implement `with_inventory!` in `vihaco-runtime-derive` and re-export it from
  `vihaco-runtime` with derives enabled and from `vihaco`. Accept a named
  target and a qualified consumer path separated by `=>`.
- Reuse the companion lookup rules in
  [the composite macro](../crates/vihaco-runtime-derive/src/composite/mod.rs).
  Retain the existing requirement for matching companion re-exports when
  renaming a declaration. Check the companion against the target's
  `HasInventory::Provider` so an incorrect alias cannot supply unrelated rows.
- Resolve paths in the invoking crate. Preserve explicit framework overrides
  on generated calls, renamed dependencies and absolute paths. Carry the
  target, framework root and callback as opaque context where necessary.
  A producer's local name for Vihaco may mean something else to its consumer.
- Isolate `macro_magic` behind the import and export helpers. Start by
  evaluating 0.6 with the workspace's `syn` 2. Direct callback forwarding in
  the prototype lost the leading `::` and changed trybuild diagnostics.
  Test a local module shadowing a renamed dependency. Keep the current
  child enumerator until a replacement preserves paths and diagnostics.
- Reject unsupported protocol versions and malformed records with spanned
  errors. Document the public input syntax and supported paths. Keep internal
  token framing and continuation state out of consumer code.

## Implementation commits

Each numbered item is one commit, in dependency order. Keep each
commit buildable and include its tests. Commit 5 proves the downstream API
before the built-ins depend on it. Commit 9 switches the built-ins to the
published inventory once every generator accepts the public model.

### Phase 1 · Pin current behavior

#### 1. `test: pin nested inventory slots and VBC3 keys`

Extend `bytecode_nested` with type assertions for the parent and child slots
in the table above. Keep the existing byte assertions. Record expansion depth
and clean build time for this fixture so commit 9 has a baseline. Run the
existing inventory trybuild cases and isolated dependency fixtures, including
`uses_child_steps_for_private_cross_crate_destinations` for nested dispatch.

### Phase 2 · Extract the model

#### 2. `feat: add the vihaco-inventory library and projection helpers`

Register the new workspace crate and move the structural records, route
segments, naming rules and type projections into it. Share variant naming
with `instruction_pat!`. Test raw identifiers, underscores, source aliases,
generic target paths and runtime and syntax projections. Verify the library
builds independently of `vihaco-runtime`.

#### 3. `refactor: finish collection into an ordered Inventory`

Give the collector a finish step that assigns local slots while retaining
immediate child slots, route prefixes and originating dialect data. Build
provider associations from the same ordering. Keep the existing generation
path working during migration. Test empty, repeated and nested children,
including the slot mapping from commit 1.

### Phase 3 · Publish and query

#### 4. `feat: publish versioned component and composite inventories`

Use `macro_magic` to export the completed records beside the existing
companion provider. Keep the child enumerator available for recursive
collection. Add round-trip tests for empty and populated inventories and
spanned errors for malformed records and unsupported versions. Verify that
existing declarations still compile without a direct `macro_magic` dependency.

#### 5. `feat: expose with_inventory! to downstream procedural macros`

Implement target lookup, provider checks, caller context and callback
forwarding. Re-export the macro from both framework roots. Add an independent
proc-macro consumer and exercise it in the
[cross-crate fixtures](../crates/vihaco-runtime/tests/fixtures/dialects).
Check projected types, aliases and device codes for a private dialect and
nested private destinations. Query one machine twice with different consumers.
Cover absolute paths shadowed by local modules, renamed dependencies, explicit
roots, missing companions and incorrect aliases.

### Phase 4 · Migrate the built-ins

For commits 6–8, pass the completed `&Inventory` from commit 3 to each
migrated generator. Keep the invocation site stable so each diff isolates
changes to the generator's inputs. Each commit replaces the corresponding
emission code to avoid duplicate impls.

#### 6. `refactor: generate instruction sets and dispatch from Inventory`

Move component coverage, aggregate phases, constructors, route matching
and dispatch to public accessors. Check generic bounds, async-only and
dual-mode coverage, repeated destinations, private nested dispatch and
empty aggregates. Run `generated_instruction_sets` and `typed_declarations`,
including their compile-fail cases.

#### 7. `refactor: generate SST and inspection from Inventory`

Move parsing, printing, lowering, raising and inspection to the public API.
Keep SST enabled. Exercise `instruction_lowering` and `sst_print_round_trip`
to verify aliases, canonical output and context forwarding. Compile the
same inspection generator source in the independent consumer from commit 5.
Parse its output as a Rust impl in the fixture. This checks that the generator
can run independently and avoids emitting a duplicate impl.

#### 8. `refactor: derive VBC3 records from Inventory`

Move [the VBC3 adapter](../crates/vihaco-runtime-derive/src/inventory/adapter.rs)
to the public route and opcode accessors. Preserve the facade's
`with_bytecode!` gate and deferred payload bounds. Check the exact bytes from
commit 1, duplicate and oversized keys, zero-operand leaves and missing
payload diagnostics. Verify the runtime-only fixture still builds without
`vihaco-bytecode`.

#### 9. `refactor: invoke built-in generators through with_inventory!`

Emit one import per declaration and parse the published inventory once in
each built-in consumer. Remove the direct call from collection to generation
and any temporary adapters. Preserve conditional compilation and framework
overrides. Run the cross-crate and trybuild suites, then compare expansion
depth and clean build time with commit 1. Retain the child enumerator if
replacing it changes path resolution or diagnostics.

### Phase 5 · Document and verify

#### 10. `docs: explain how to consume a Vihaco instruction inventory`

Complete the rustdoc for `Inventory` and `with_inventory!`. Walk through the
tested consumer from commit 5, including companion re-exports, concrete
generic targets and the difference between slots and VBC3 keys. Run the
workspace checks below and review the completion criteria against the series.

## Completion criteria

- [x] Existing macro invocations, generated names, dispatch behavior, SST
      round trips and VBC3 bytes remain unchanged. Runtime-only users acquire
      no bytecode dependency.
- [x] Built-in consumers receive the published inventory through
      `with_inventory!`. They have no access to private collector state.
- [x] An independent consumer uses the documented API for both components
      and composites, including repeated leaves and associated-type projections.
- [x] Fixtures cover empty and generic declarations, aliases, private fields,
      renamed dependencies, explicit roots and incorrect companions. Review
      diagnostic changes individually and retain the existing trybuild snapshots.
- [x] Formatting, Clippy, workspace tests, doctests and SPDX checks pass.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo nextest run --workspace --all-targets
cargo test --workspace --doc
hawkeye check
```

### Expansion and build cost

On this machine a clean offline build of the `bytecode_nested` test took
8.69 s at commit 1 and 10.62 s at commit 9. These are single observations
with separate empty target directories, including dependency builds.
The command was `cargo test --offline -p vihaco --test bytecode_nested --no-run`.

Compiling that test with increasing `recursion_limit` values, macro expansion
first succeeded at 10 before the switch and 14 after it. The four extra
expansions are the query, export, forwarding macro and built-in consumer.
Including type checking, the minimum passing limit rose from 13 to 14.

## Follow-up work

Investigate a function-level `#[inventory_macro]` separately. Its goal is to
let users write `my_crate::generate_xyz!(Machine)` while using the same
`with_inventory!` protocol. Evaluate callback resolution under renames and
transitive re-exports before choosing a wrapper design. This plan requires
no wrapper or extra facade crate from downstream authors.

Opt-in SST generation and exporting machine metadata for external tools remain
separate issues. The publication described here serves Rust macro expansion.
