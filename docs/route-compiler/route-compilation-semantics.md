# Route compilation semantics

Every complete instruction route has `Output = ()`. Its compiled future
resolves to `Result<()>`. The prototype already checks the outputs of
unjoined branches. Enforcing unit output at the route definition and
dispatch boundary remains implementation work.

## A closed instruction route

A route describes the full execution of one instruction. Each non-unit
payload has an explicit consumer in the route, and every terminal payload
output is `()`. A terminal output is one with no outgoing payload edge.
An instruction that produces a value delivers it to its destination, such
as the operand stack, a device, or a reply channel, before returning
`Ok(())`. Errors propagate through `Result`.

- An execution can return `()` directly when it has no effect to deliver.
  An execution that emits an effect must route that value to an operation
  that accepts it. A handler that emits another effect creates the same
  obligation for its output. An `Apply` or `HandleEffect` implementation
  with `Effect = ()` can end the chain.
- A delivery fork without a join requires `()` from each arm independently.
  Treating the fork itself as unit is valid only after checking all its arms.
- An arm that feeds a join can return a typed value because the join consumes
  that output. The join produces a tuple in arm declaration order. The tuple
  needs a consumer even if its type is `((), ())`.
- A success dependency introduced by `.after::<Key>()` changes when a node
  can run. It carries no payload and cannot satisfy the effect-handling
  requirement. Node and edge annotations likewise carry scheduling policy.

For example, a job can emit an output to two arms. One produces
`Published` and the other produces `Validated`. A join combines the values
into `(Published, Validated)`, and a recorder consumes the tuple and returns
`()`. Ending the route at the join leaves that tuple unhandled. Ending one
arm of a delivery fork with `Published` also leaves an effect unhandled,
even if the other arm returns `()`.

The guarantee concerns delivery to typed consumers. Rust checks that a
handler accepts the whole effect type. The handler author is responsible
for what happens to each value, including the behavior of enum variants,
and for reporting failures. An explicit handler can implement intentional
discard as part of the route's semantics.

Closure concerns one instruction invocation. A playback handler can hand
off an effect to the backend, return `()` once the backend accepts the
work, and let the scheduled work continue. When an instruction needs a
completion value before it can retire, its route must explicitly wait for
that value and route it to a consumer.

## What runs at compile time

| Check | Where it happens | Prototype status |
| --- | --- | --- |
| Route-local stage labels | The attribute rewrites bare `.stage` and `.after` names to key types and reports undeclared bare names. Rust's static graph trait bounds check key uniqueness, target existence, and acyclicity over payload and success dependencies. | Implemented by `#[static_route]` and `#[static_route(compile)]`. |
| Instruction execution and hook selection | Rust checks exactly one designated instruction execution, outside the forks. Builder traits resolve the message type, field capabilities, and the source field for composite effect handling. A joined tuple has no single source field. | Implemented by the typed builder. |
| Payload handoff | Rust checks each operation against the preceding output type, including fork input arity, branch payloads, and the downstream input after a join. The compiled body passes the actual values through Rust bindings. | Implemented by the typed builder and checked again in the generated code. |
| Terminal fork arms | Rust's `TerminalPayload` bound requires `Output = ()` per arm. The generated body for an unjoined fork also binds each result with `let () = …`. | Implemented. |
| Root instruction output | Rust must require `FuturePath<M, I, C, Output = ()>` for a compiled instruction route at its definition and at the dispatch boundary. | Enforcement pending. The prototype checks that the declared output agrees with the builder and generated body, and currently permits other output types. |
| Executable lowering | The macro collects the visible builder syntax and emits the descriptor and async body. It reports unsupported lowering shapes at the definition. Rust checks the resulting code and lowers it to a concrete future. | Implemented for the prototype's supported subset. For example, the compiled cross-arm `.after` support is narrower than static validation. |

The macro can identify where an output goes, including whether an arm feeds
a join. Rust checks whether the output is unit through type equality.
This covers associated types, aliases, and generic bounds without teaching
the macro to resolve types. The definition check applies even if a route
function is never called. Generated dispatch accepts only closed
instruction routes.

Keep typed intermediate outputs in the builder so route fragments can feed
a downstream stage. Apply the unit requirement to the completed instruction
route. The backend receives a concrete future with `Output = Result<()>`
and the compiled dependency information. It needs no runtime closure check.

## What the prototype still permits

The compiled playback `Recv` route returns a `Reply`, and its dispatch
wrapper discards the value with `.map(|_| ())`. The compiled job route
returns a `Record` after recording it. Both fit the prototype's typed
output contract. To adopt the unit contract, `Recv` can push the reply
onto the receiving stream's operand stack, and the job recorder can
return `()` once it has stored the record.
[Playback routes](../../crates/vihaco-stdlib/examples/async_playback/route.rs) ·
[Job routes](../../crates/vihaco-stdlib/examples/compiled_route_future/route.rs)

The existing [non-unit terminal branch fixture](../../crates/vihaco-runtime/tests/compile_fail/routes/non-unit-terminal-branch.rs)
covers the local branch rule. When enforcing closure at the root, add
compile-fail cases for a linear route ending in an effect and a route ending
in an unconsumed join tuple. Include a terminal effect whose producer is
referenced by another stage's `.after`. Keep passing cases for an execution
with unit output (including a type alias for `()`), non-unit joined arms
whose tuple feeds a unit-returning handler, and a unit-returning handler
that schedules work which continues beyond retirement.
