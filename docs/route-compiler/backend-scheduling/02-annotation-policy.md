# Bind against the backend's interpretation of an annotation

**Implementation branch:** `work/route-compiler-policy`, after compiled body generation. This replaces the example policy's generic hook methods and runtime annotation-type comparisons with per-annotation implementations. The proposed signatures below describe the public contract.

## One route, two policies

```rust
#[route(compile)]
pub fn compute() -> impl RouteDeclaration<Compute, Machine, ()> {
    step_graph::<Compute>()
        .begin(prepare_message_at::<WorkerField, NoMessage>())
        .then(execute_instruction_at::<WorkerField>())
        .then_via(
            edge().annotate::<OutputTransfer>(),
            apply_effect_at::<PublisherField>(),
        )
}
```

The machine author defines `OutputTransfer: Annotation`. Its use on an edge identifies where the payload crosses to the publisher. A stage annotation identifies when an operation may start. The runtime supplies these contracts:

```rust
pub trait Admit<A: Annotation> {
    type Wait<'a>: Future<Output = ()> where Self: 'a;
    fn admit(&self) -> Self::Wait<'_>;
}

pub trait Deliver<A: Annotation> {
    type Wait<'a>: Future<Output = ()> where Self: 'a;
    fn deliver(&self) -> Self::Wait<'_>;
}
```

```rust
impl Deliver<OutputTransfer> for TracePolicy {
    type Wait<'a> = Ready<()>;
    fn deliver(&self) -> Ready<()> {
        self.record("output transfer");
        std::future::ready(())
    }
}

impl Deliver<OutputTransfer> for Simulation {
    type Wait<'a> = SimTimer<'a>;
    fn deliver(&self) -> SimTimer<'_> {
        self.clock.timer_after(self.output_latency)
    }
}
```

Here `SimTimer` represents the backend's named timer future. The interface permits borrowing the policy; it need not allocate or erase the future type. Provide immediate implementations for `()` for every annotation. A custom policy explicitly supplies each hook its routes use, including intentionally immediate ones. Avoid a blanket default for every custom policy that would overlap its timed implementations.

```rust
compute().bind_sync(&instruction, &context, &trace)(&mut machine)?;
compute().bind_async(&instruction, &context, &simulation)(&mut machine).await?;
```

For this route the async binding needs `P: Deliver<OutputTransfer>`. For synchronous binding the compiler also requires `P: Deliver<OutputTransfer, Wait<'p> = Ready<()>>` for the policy borrow. It executes the hook at its authored location and extracts the result with `into_inner()`. The async body awaits the same hook at the same location. No policy hook is called during binding. An annotation absent from the expanded graph adds no bound. The same tag used for stage admission and edge delivery imposes two separate bounds and can have different timing in each role.

## Compiler and migration contract

Generate policy-dependent bounds from the closed route's actual occurrences. Deduplicate trait bounds while retaining every executable hook. Model eligibility as a relation between the **body type and policy type**. A generic declaration method that promises to accept every policy cannot acquire stricter bounds only in its implementation. Express conditional availability through runtime traits implemented by the generated body for qualifying policies, and expose those capabilities through the factory's public opaque return bound. Prove this with separate provider and consumer crates before migrating the playback consumers. The derive emits paths to runtime contracts; backend timer types belong to the implementing crate.

Preserve admission immediately before the operation, delivery before consumption, and concurrent eligible delivery/prerequisite waits. A generic async consumer can always use the async binding when its hook bounds hold. Stable Rust does not automatically select overlapping blanket implementations based on whether a future equals `Ready`. Generate explicit body paths or use the uniform async binding and verify the optimized ready arms. Synchronous eligibility must remain a compile-time proof.

## Acceptance

Compile and run the same exported declaration under unit, tracing and timed policies. Verify one trace per occurrence, including repeated tags. A different named future that usually returns immediately still takes the async interface. A zero-latency simulator can complete on first poll. Pin failures for a missing hook, a timer at a required synchronous delivery, and an async node under the unit policy. Also prove an unannotated synchronous route binds synchronously under the same simulator. Follow with the [interleaving tests](04-virtual-timeline.md).
