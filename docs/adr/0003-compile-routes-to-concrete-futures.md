---
status: accepted
---

# Lower executable routes to concrete Rust futures

Machine authors write the existing builder syntax. For
`#[static_route(compile)]`, the compiler reads the visible builder and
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

Bare `#[static_route]` remains useful for static validation and inspection.
Executable lowering currently supports visible builder chains, ordinary
joined and terminal forks, and the demonstrated two-arm dependency.
The compiler does not yet lower arbitrary opaque builders or all shapes
the static validator accepts.

[First compiler prototype](https://github.com/QuEraComputing/vihaco/commit/ee45049d) ·
[Interpreter removal](https://github.com/QuEraComputing/vihaco/commit/aa6eb7b7) ·
[Compiler walkthrough](../compiled-route-guide.md#3-follow-the-compiler-passes) ·
[DFIR architecture](https://hydro.run/docs/dfir/architecture/)
