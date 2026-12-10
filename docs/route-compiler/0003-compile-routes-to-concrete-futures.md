---
status: accepted
---

# Lower executable routes to concrete Rust futures

Machine authors write the existing builder syntax. For
`#[route(compile)]`, the compiler reads the visible builder and
emits both a static topology descriptor and a typed executable body.
This gives backends inspectable dependencies and lets Rust store live
invocation state in an ordinary future. The route declares computation
and waits. The backend drives the resulting invocation after dispatch.

The compiler resolves labels, collects chains and forks, and lets Rust
check the original typed builder against the declaration. The emitter
uses the collected structure to write both outputs. Payload handoffs
become Rust bindings. Ordering becomes Rust control flow and structured
async joins. The descriptor holds occurrence IDs, field information,
names, payload edges, and control dependencies.

We took inspiration from DFIR's compilation of dataflow into Rust code.
The first route compiler prototype still retained mechanisms for interpreting
route structure at runtime. The next revision made generated Rust the
execution path and kept the descriptor for inspection. That removed the
need to walk or resolve the route graph per invocation. Occurrence IDs still
have value in the descriptor. The future holds its own progress across
`.await` points.

An early version also emitted a separate synchronous body. The prototype
now has one compiled execution contract, `Route::run_future`. A route with
immediate operations and immediate policy waits can complete on its first
poll. A synchronous driver can poll once when that is the contract it wants.

Bare `#[route]` requests static validation and inspection.
Executable lowering currently supports visible builder chains, ordinary
joined and terminal forks, and the demonstrated two-arm dependency.
The compiler does not yet lower arbitrary opaque builders or all shapes
the static validator accepts.

## PR 2 compiler passes

PR 2 implements the following pipeline. Each pass consumes the preceding representation and has an independently testable result. The resolved logical graph supplies both the inspection descriptor and the input to executable lowering.

| Pass | Input → output | Contract |
|---|---|---|
| Parse | Builder syntax → spanned declarations | Retain source locations for operations, fragment uses, and references so later diagnostics point to the authored route. |
| Expand and resolve | Declarations → logical graph | Assign each fragment use fresh occurrences. Resolve scoped names and prerequisites once. Preserve payload origin, branch structure, annotation order, and descriptor identities. The typed builder and rustc check operation types and closed unit outputs under PR 1's rules. |
| Lower control flow | Logical graph → executable operations and value uses | Express which operation produces each value, which consumes it, and which success conditions permit execution. Preserve error propagation, join order, and suspension boundaries. Reject unsupported shapes here. |
| Optimize ownership and waits | Executable operations → optimized operations | Track uses on each branch and values live across each wait. Move a single-use payload and preserve explicit duplication. Combine a single-use handle producer with its immediate wait only when annotations, prerequisites, and observable destruction order are preserved, including on error and cancellation. |
| Emit Rust | Logical graph and optimized operations → static descriptor and bound callable | Keep both logical nodes visible after combining a producer with its wait. Emit the body directly in the callable, capture only the inputs it uses, and let rustc type-check the borrows and lower the body to a concrete future. |

### Ownership and lifetimes

Inside the compiler, borrow syntax from the parsed declaration while it is available. Store occurrence IDs for graph edges and fragment references. Repeated fragment uses can share the definition while owning their distinct occurrence records. Move owned data into the next pass when its previous representation is finished. Use explicit lifetimes where they express how long borrowed syntax or a pass result is valid. Profile expansion and token emission before retaining a clone in a frequently traversed path.

In emitted Rust, binding may borrow the instruction, context, and policy. The runner lends the machine when it invokes the callable. Keep that machine borrow independent of the bound inputs and keep the callable independent of the temporary route descriptor. Introduce explicit lifetime parameters where an escaping borrow requires them. Exercise the interface with a short machine reborrow, a non-`Clone` payload crossing a wait, and an explicitly duplicated payload whose clone count can be observed.

[First compiler prototype](https://github.com/QuEraComputing/vihaco/commit/ee45049d) ·
[Interpreter removal](https://github.com/QuEraComputing/vihaco/commit/aa6eb7b7) ·
[Compiler walkthrough](compiled-route-guide.md#3-follow-the-compiler-passes) ·
[DFIR architecture](https://hydro.run/docs/dfir/architecture/)
