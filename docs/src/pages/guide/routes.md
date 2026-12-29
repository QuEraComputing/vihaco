---
layout: ../../layouts/Guide.astro
title: Checked instruction routes
slug: routes
description: Define and inspect a typed route and diagnose invalid stage dependencies.
---

# Checked instruction routes

A route describes how a machine prepares a message for one instruction, executes it on a device and consumes the effect. Each use of an operation is an **occurrence**. A payload edge carries its result to the next consumer. A stage key lets another occurrence require its successful completion with `.after::<Key>()`. The route's context type specifies the data its handlers can borrow.

Here a counter accepts a pulse. Its execution returns unit, so the route can finish immediately after execution. Inspecting its topology requires no machine instance.

```rust
use vihaco::{NoMessage, field};
use vihaco::runtime::route::*;
# use vihaco::{component, composite, dialect, Execute, Step};
# #[dialect] pub mod ops { #[instruction] pub struct Pulse; }
# #[component] #[instructions { ops }] pub struct Counter;
# impl Execute<ops::Pulse> for Counter {
#     type Message = NoMessage;
#     type Effect = ();
#     type Error = std::convert::Infallible;
#     fn execute(&mut self, _: &ops::Pulse, _: NoMessage) -> Result<(), Self::Error> { Ok(()) }
# }
# #[composite] pub struct Machine { #[device(0)] pub counter: Counter }
# impl Step<field!(Machine::counter), ops::Pulse> for Machine {
#     fn step(&mut self, i: &ops::Pulse, _: &()) -> eyre::Result<()> {
#         Ok(self.counter.execute(i, NoMessage::new())?)
#     }
# }

#[route(compile)]
fn pulse_route() -> impl RouteDeclaration<ops::Pulse, Machine, ()> {
    step_graph::<ops::Pulse>()
        .begin(prepare_message_at::<field!(Machine::counter), NoMessage>())
        .then(execute_instruction_at::<field!(Machine::counter)>().stage::<Counted>())
}

# fn main() {
let topology = pulse_route().registered_topology();
assert_eq!(topology.nodes.len(), 2);
assert_eq!(topology.edges.len(), 1);
let mut machine = Machine { counter: Counter };
let run = pulse_route().bind_sync(&ops::Pulse, &(), &());
run(&mut machine).unwrap();
# }
```

If the counter returned a payload, the next operation would need to consume it. A useful diagnostic in larger routes is an unknown stage reference. For example, if a fragment marks its execution `.stage::<Counted>()`, an outer `.after::<Counted>()` cannot name that private stage. When the outer consumer already receives the fragment's result, remove that redundant dependency. If another arm needs an explicit prerequisite, mark a stage in their shared scope. Rust checks even a route function that nobody calls.

Run `cargo run -p vihaco-stdlib --example static_graph_routes` to see a complete machine deliver a waveform to two sinks and join their receipts. The contributor reference traces the macro expansion and the type proof for declarations like these. [Declaration validation](https://github.com/QuEraComputing/vihaco/blob/work/route-compiler-validation/docs/route-compiler/validation.md)

## Binding the instruction

On a compiled declaration, `bind_sync(instruction, context, &())` captures the inputs. Calling the result with a mutable machine executes the route and returns its result directly. `bind_async` takes the same arguments and returns a callable whose invocation can be awaited. It also works for the pulse above. Binding can precede a scheduler's admission decision because the machine borrow starts at invocation.

A route using an async operation or `await_work()` exposes `bind_async`. Even a device that usually has a result ready can suspend on another invocation. An unavailable `SyncRouteBody` bound at a call to `bind_sync` means the caller should bind asynchronously and retain the future until completion. The policy argument on this branch is unit. Policy-specific annotation waits are introduced on the policy branch.

Code using the former `.bind(i, c, &())` spelling should use `.bind_async(i, c, &())` to preserve its existing polling behavior. A caller that only accepts synchronous execution can use `bind_sync` and call the result directly.
