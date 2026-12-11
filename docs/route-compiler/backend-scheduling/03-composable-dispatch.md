# Compose checked instruction dispatch across crates

**Implementation branch:** `work/route-compiler-invocations`, after per-policy binding. This revises the original PR 4 design that generated one `GetRouteFor` implementation from one `instruction_routes!` mapping.

## Provider and consumer API

The existing composite expansion exports a key per field-qualified instruction occurrence. Two ports can implement the same `Play` leaf and have distinct keys. The machine crate owns these keys and the exhaustive instruction match. Downstream crates own handler choices. A consumer may create multiple policies for the same inventory.

```rust
let routes = Machine::routes()
    .add_context::<Backend>()
    .at(left::ops::Play, left_play)
    .merge(right_routes::group())
    .finish();
```

A provider starts from the same empty builder and returns a partial group whose public type preserves the keys it has filled. Supply a public return-type alias for a single binding and exercise real multi-binding groups across a crate boundary. The scratch prototype needed a provider-local alias to make these signatures readable. Merging requires the same machine and context. Insertion and merge reject overlapping keys. Finishing requires all occurrences to be filled. Either merge order must work for disjoint groups. Choosing a context type does not borrow a context value; the actual backend is supplied at issue time.

Use `.at(key, factory)` for compiled routes, `.handle_sync(key, handler)` for ordinary synchronous Rust functions, and `.handle(key, handler)` for async functions. `.control(key, handler)` retains the checked control callback's access to the originating module. A caller attaching ordinary handlers needs no routing macro. Keep the established composite inventory as the code generation boundary. Put structural traits in runtime, the match in the existing derive, and fetched-instruction adapters in stdlib. The derive crate must build without a stdlib dependency.

## Binding and checked issue

Keep the selected hook policy explicit. One proposed spelling for a mixed stream is:

```rust
let run = routes.lookup_async(fetched, &timing);
// The backend can wait for instruction admission before lending the machine.
run(&mut machine, &backend).await?;
```

The synchronous spelling is `routes.lookup_sync(fetched, &trace)` followed by `run(&mut machine, &backend)?`. Reserve this convenience for a complete set where every entry can run synchronously with that policy. Use a uniform async callable for mixed sets. The generated exhaustive match invokes the concrete slot; a synchronous arm may execute in the outer future's first poll. Preserve general async binding with hook bounds for the selected policy. Do not probe a possibly suspending invocation to discover its mode.

A compiled lookup owns the fetch, can outlive the borrow of the route set, and defers the mutable machine borrow until issue. Preserve module type parameters, custom metadata, debugger overrides, and checked stale-fetch errors. For an ordinary sequential route, verify the originating PC and runnable state, leave the original PC visible during suspension, and advance on successful completion. Faults preserve the original PC. A control callback sees the sequential PC and can replace it with a branch target according to the existing control rules. Keep those two protocols distinct. Plain synchronous handlers should use the same checked sequential retirement as compiled synchronous routes.

Migrate existing mapped callers in this branch. Prefer a forwarding compatibility surface for existing users of the macro if it can preserve their dispatch cost and semantics. Any removal of the existing macro or lookup trait needs an explicit breaking-change decision. The downstream program-specialization experiment also consumes `GetRouteFor`; rebuilding that experiment is a migration check outside these six branch changes.

## Acceptance

Exercise providers and consumers in separate crates; cover duplicate, incomplete, wrong-context and wrong-leaf groups with compile failures. Compare both binding modes on success and error, same leaf on two fields, custom module types, stale fetch, checked control, and late backend borrowing. Test a set with an ordinary async handler that really suspends. Match the original macro through the actual public lookup in the [dispatch cost comparison](06-verification.md).
