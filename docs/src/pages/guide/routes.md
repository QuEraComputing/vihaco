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

struct CounterBus;
impl Annotation for CounterBus {
    type Value = ();
    const VALUE: &'static () = &();
}

#[derive(Default)]
struct Trace(std::cell::Cell<usize>);
impl RoutePolicy for Trace {}
impl Deliver<CounterBus> for Trace {
    type Wait<'a> = std::future::Ready<()>;
    fn deliver(&self) -> Self::Wait<'_> {
        self.0.set(self.0.get() + 1);
        std::future::ready(())
    }
}

#[route(compile)]
fn pulse_route() -> impl RouteDeclaration<ops::Pulse, Machine, ()> {
    step_graph::<ops::Pulse>()
        .begin(prepare_message_at::<field!(Machine::counter), NoMessage>())
        .then_via(
            edge().annotate::<CounterBus>(),
            execute_instruction_at::<field!(Machine::counter)>().stage::<Counted>(),
        )
}

# fn main() {
let topology = pulse_route().registered_topology();
assert_eq!(topology.nodes.len(), 2);
assert_eq!(topology.edges.len(), 1);
let mut machine = Machine { counter: Counter };
let trace = Trace::default();
let run = pulse_route().bind_sync(&ops::Pulse, &(), &trace);
assert_eq!(trace.0.get(), 0);
run(&mut machine).unwrap();
assert_eq!(trace.0.get(), 1);
# }
```

If the counter returned a payload, the next operation would need to consume it. A useful diagnostic in larger routes is an unknown stage reference. For example, if a fragment marks its execution `.stage::<Counted>()`, an outer `.after::<Counted>()` cannot name that private stage. When the outer consumer already receives the fragment's result, remove that redundant dependency. If another arm needs an explicit prerequisite, mark a stage in their shared scope. Rust checks even a route function that nobody calls.

Run `cargo run -p vihaco-stdlib --example static_graph_routes` to see a complete machine deliver a waveform to two sinks and join their receipts. The contributor reference traces the macro expansion and the type proof for declarations like these. [Declaration validation](https://github.com/QuEraComputing/vihaco/blob/work/route-compiler-validation/docs/route-compiler/validation.md)

## Binding the instruction

On a compiled declaration, `bind_sync(instruction, context, &())` captures the inputs. Calling the result with a mutable machine executes the route and returns its result directly. `bind_async` takes the same arguments and returns a callable whose invocation can be awaited. It also works for the pulse above. Binding can precede a scheduler's admission decision because the machine borrow starts at invocation.

A route using an async operation or `await_work()` exposes `bind_async`. Even a device that usually has a result ready can suspend on another invocation. An unavailable `SyncRouteBody` bound at a call to `bind_sync` means the caller should bind asynchronously and retain the future until completion.

Code using the former `.bind(i, c, &())` spelling should use `.bind_async(i, c, &())` to preserve its existing polling behavior. A caller that only accepts synchronous execution can use `bind_sync` and call the result directly.

## Adding simulated latency

The second argument to binding is the route context borrowed by its operations. The third selects how the backend interprets annotations. For the pulse, a simulation can implement `Deliver<CounterBus>` with a timer borrowing its clock. Even if its current latency is zero, its wait type can suspend. Use `pulse_route().bind_async(&instruction, &context, &simulation)`, invoke it with the machine and await the result. Between issuing the transfer and its deadline, another stream can observe that the counter has not yet executed. A stage annotation would require `Admit<Tag>` before the operation. A policy only needs the hooks used by this particular route.

Use an empty `impl RoutePolicy for MyBackend {}` to select typed hooks. The unit policy supplies immediate hooks for every annotation. The compiler checks the hook's concrete return type at synchronous binding. For a timed edge, rustc reports that the policy's delivery wait must equal `Ready<()>`. A typical correction is to drive the invocation asynchronously. The simulator example provides an allocation-free timer with wakeup and cancellation. [Compiled route simulation](https://github.com/QuEraComputing/vihaco/tree/work/route-compiler-policy/crates/vihaco-stdlib/examples/compiled_route_future)

## Attach routes from different crates

A composite exports one key for each field-qualified instruction occurrence. In the playback example, `machine_routes::port::playback::Play` names the playback port's instruction. Another port implementing the same instruction gets a different key. A provider calls `Machine::routes().add_context::<Backend>()` and attaches its compiled factory with `.at(key, factory)`. Ordinary Rust functions can use `.handle_sync(key, handler)` or `.handle(key, async_handler)`. Use `.control(key, handler)` for instructions that receive the originating module and can branch.

Return a partial group from each provider and combine the groups with `left_routes::group().merge(right_routes::group()).finish()`. If an insertion or merge fails, check for overlapping keys and mismatched context types. If `finish` requires `Full`, supply the missing occurrences. The cross-crate fixture shows provider return signatures and both merge orders. [Working provider and consumer](https://github.com/QuEraComputing/vihaco/tree/work/route-compiler-invocations/tests/route-composition)

Call `routes.lookup_async(fetched, ())` for the default policy or pass a borrowed timing policy. The callable owns the checked fetch and borrows the mutable machine and context when issued. An entirely synchronous set also supports `routes.lookup_sync(fetched, ())`. In both modes, a sequential route advances the PC once on success. A stale fetch fails before its handler executes. A control handler sees the sequential PC and may replace it. Existing `instruction_routes!` mappings continue to implement `GetRouteFor`. A machine can move to the builder one provider at a time by assembling partial groups alongside its existing mapping.

## Read the virtual timeline

Consider a writer issued at tick 10 and a reader scheduled for tick 12. A five-tick stage admission delay parks the writer before its compute operation. The reader sees the old register and a compute count of zero. A five-tick delivery delay lets compute finish at 10 and retains its output in the invocation. At 12 the reader sees one computation and the same old register. At 15 the pending invocation publishes and advances its PC. A zero-delay timing policy completes in its issuing turn.

Dropping the writer at tick 12 cancels its virtual timer and leaves its originating PC available for retry. During transfer, dropping the future also drops the retained payload. The device keeps work it already accepted. The test runs two independently scheduled tasks against one clock and exercises cancellation at each boundary. [Executable timeline](https://github.com/QuEraComputing/vihaco/blob/work/route-compiler-simulation/tests/route-composition/app/tests/virtual_timeline.rs)

## Drive one instruction

A backend can pass a local route set to the driver with `stream.step_by(&context, |fetch| routes.lookup_async(fetch, &timing), observe).await?`. The selector receives the checked instruction once. The observer receives `IssueEvent::Issued(pc)` after instruction admission succeeds. If the invocation's first poll parks, the observer also receives `Deferred(pc)`. The driver pins that invocation and resumes it with the executor's waker. A ready invocation retires in the issuing turn. The returned `Retirement` gives the originating PC and whether the machine halted.

For example, the playback requester can wait for a reply before issuing its receive. During that wait the observer receives neither event. A stage hook can then park an issued instruction, producing a deferral. Dropping the step while it waits cancels the pending future. A failed sequential route leaves its PC available for retry, and accepted device work follows that device's cancellation contract. Even a set with synchronous lookup can have an instruction admission that waits. Both the simulation and Tokio playback loops use the same async driver. [Playback backend](https://github.com/QuEraComputing/vihaco/blob/work/route-compiler-stream-driver/crates/vihaco-stdlib/examples/async_playback/backend.rs)
