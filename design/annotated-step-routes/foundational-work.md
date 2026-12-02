# Foundational work for annotated step routes

This document tracks the runtime changes that can land before the
[annotated step routes RFC](annotated-step-topologies.md). Each item should
be usable from authored execution code and verifiable on its own before
the route framework uses it.

## Composite field projections

`#[composite]` should generate a marker and a `Field<F>` implementation
for every named field. `field!(Composite::name)` selects the marker.
The implementation uses the declared field type as `Child` and projects
ordinary shared and mutable borrows. This lets a route address an effect
receiver or lets a message recipe borrow ordinary state. Each use still
checks the bounds of its operation, such as `Apply` for effect delivery.

Reserve `#[device]` for lifting a field's instruction inventory into the
composite's bytecode dispatch. Only fields declared as devices need an
instruction inventory and a device code. For example, a composite with
`#[device(1)] digitizer: Digitizer`, `compressor: Compressor`, and
`samples: Rc<[i16]>` exposes field projections for all three. Its dispatch
includes instructions from `digitizer` under device code `1`.

Generated access must respect the field's Rust visibility. Because
`Field<F>` exposes shared and mutable borrows, generated markers and
their re-exports must be usable only where the corresponding field is
accessible. Preserve restricted visibility such as `pub(crate)` and
`pub(in ...)`, resolving it from the field's declaration scope. Apply
the same rule at every segment of a nested `field!` path. Compile-time
coverage should verify that private fields are accessible in their
allowed scope and that callers outside that scope cannot project them,
even when the composite itself is public.

## Component and composite authoring hooks

| Responsibility | Component author supplies | Composite author customizes with |
| --- | --- | --- |
| Prepare instruction input | `ReusableMessageRecipe` on the message type, using the parent capabilities it needs | `BuildMessage` on the composite, for the destination field and instruction |
| Handle an incoming effect | `Apply` on the receiving component | `HandleEffect` on the composite, for the source field, destination field, and incoming effect |

The component author supplies reusable behavior for any composite that can
meet its requirements. A composite author can select those hooks directly.
When preparation or delivery depends on the particular machine, the
composite author implements `BuildMessage` or `HandleEffect`. That hook can
call the component author's recipe or `Apply` internally. The route chooses
one preparation hook per instruction and one handler per effect handoff.

### Composite effect handling

Introduce `HandleEffect` as a public runtime trait before exposing the
route API. Authored steps and routes use the same composite policy hook.

```rust,ignore
pub trait HandleEffect<Source, Destination, E, Context: ?Sized = ()>:
    Field<Source> + Field<Destination>
{
    type Effect;

    fn handle_effect(
        &mut self,
        effect: E,
        context: &Context,
    ) -> eyre::Result<Self::Effect>;
}
```

The composite implements the hook for a particular source, destination,
and incoming effect type. For example, a sensor can emit a completed
sample. The composite can validate it for the program field and return
`PushToStack<[Word; 1]>`, or transform the same sample for a display
field using a separate impl. Both fields resolve through `Field`.
The source and destination may be the same field.

Choose one handler for each effect handoff. A field-local node handles
delivery through `Apply` or `AsyncApply`. A composite node handles the
handoff through `HandleEffect` or `AsyncHandleEffect` and can delegate
to the receiving field inside that hook. This is the same choice a
route makes between a message recipe and a composite builder.

If a handler emits a new effect, that effect can have its own handoff.
Each link consumes the previous output and chooses its own handler.
For a composite hook, the receiving field becomes the source of the
next handoff. The same rule applies to the async hook.
Use `()` when the hook consumes the effect and ends the chain. An
error stops the chain and preserves prior mutations.

### Apply effects at the receiving field

`Apply` lets a receiving component validate an effect and emit a
typed result to the next handler.

```rust,ignore
pub trait Apply<E> {
    type Effect;
    type Error;

    fn apply(&mut self, effect: E) -> Result<Self::Effect, Self::Error>;
}
```

For infallible terminal handlers such as `PushToStack`, use
`Effect = ()` and `Error = Infallible`. A parcel-records receiver can
reject a duplicate label. A waveform clamp can return a clamped waveform
for the next field. The caller or route adapter propagates an application
error through the step's `eyre::Result`.

An authored `Step` and a route use the same field-local handler, including
handlers that fail or produce another effect. The route names the destination with
`apply_effect_at::<DestinationField>()`. The node projects that field
with `Field::get_mut`, calls `Apply`, and forwards its output. This keeps
each receiving field visible in the topology and limits the handler's
mutable borrow to that field. When handling depends on the composite,
the authored step uses `HandleEffect<SourceField, DestinationField, E, Context>`.
The `handle_effect_at::<DestinationField>()` node infers the source from
the upstream field operation and calls the composite hook. If that
hook delegates to `Apply`, the delegation stays inside the impl.
`BuildMessage` selects its hook using the instruction destination.

[Apply contract](../../crates/vihaco-runtime/src/apply.rs) · [Route effect application](../../crates/vihaco-runtime/examples/static_graph_routes/framework/operations.rs)

## Async preparation, execution, and effect handling

The runtime authoring API provides traits for suspending during message
preparation, instruction execution, and effect handling. Each stage is
independently selectable. A synchronous instruction can hand its result to
an async effect handler. The RFC branch also carries earlier prototypes
of these hooks in the route examples.
`async_prepare_message_at` calls the message type's reusable recipe.
`async_build_message_at` calls the composite's builder.
`async_apply_effect_at` calls `AsyncApply` at the receiving field.
`async_handle_effect_at` calls `AsyncHandleEffect` on the composite
using the inferred source and the named destination. The async hooks
return futures that may borrow from their inputs across suspension.
[Async effect node](../../crates/vihaco-runtime/examples/static_graph_routes/framework/async_execution.rs) · [Validation example](../../crates/vihaco-runtime/examples/static_graph_routes/machines/device_completion.rs)

### Component coverage

`#[component]` must check every instruction in the component's declared
dialects under the component's own generic bounds. Each instruction may
implement `Execute`, `AsyncExecute`, or both. An instruction with neither
implementation is an error at the component declaration. This check
applies to components used directly and to components used in a composite
with authored steps or routes.

Authors write ordinary `Execute` and `AsyncExecute` impls. The macro
checks the leaves and emits the existing dialect membership witness.
A blanket implementation derives `ExecutionCapability<I>` from that
membership and the generated instruction's dialect identity.

```rust,ignore
// Export these helpers under __private for downstream macro expansions.
pub struct ExecutionProbe<C, I>(pub std::marker::PhantomData<fn() -> (C, I)>);

pub trait CheckExecution {
    fn check_execution(self);
}

impl<C: Execute<I>, I> CheckExecution for &ExecutionProbe<C, I> {
    fn check_execution(self) {}
}

impl<C: AsyncExecute<I>, I> CheckExecution for &&ExecutionProbe<C, I> {
    fn check_execution(self) {}
}
```

Emit a probe call for each leaf in the resolved inventory. For
`Digitizer<T: Host>`, a single-leaf dialect expands to the following Rust.

```rust,ignore
impl<T: Host> Supports<acquisition::__VihacoDialect> for Digitizer<T> {}

const _: () = {
    fn check_component<T: Host>() {
        use vihaco_runtime::__private::{CheckExecution, ExecutionProbe};

        (&&ExecutionProbe::<Digitizer<T>, acquisition::Capture>(std::marker::PhantomData))
            .check_execution();
    }
};
```

The compiler checks the function body even when the function is unused.
Keep the component's original generic bounds and use its nominal type
in each probe call. A generic helper over an arbitrary `C` would have
too little information to resolve either method. Starting at `&&`
lets method lookup use the async impl or dereference once to use the sync
impl. When both are available, the async probe wins. This preference
only affects the check. Route or step authors still select which
execution method to call.

Generic code can then use `C: ExecutionCapability<I>` to require
availability in either mode. The blanket impl avoids overlapping
per-leaf impls over associated type projections from upstream dialects.
A call site that executes the instruction
directly still needs the bound for the method it calls.

The branch prototype checks these cases across crate boundaries. The
compile-fail cases cover a missing leaf and implementations requiring
bounds absent from the component declaration. Neither failing fixture
constructs a composite or a route. Generated dispatch requires the chosen
`Step` for each leaf. The step can call either execution mode.
[Declaration-time check](../../crates/vihaco-runtime-derive/src/inventory.rs) · [Cross-crate tests](../../crates/vihaco-runtime/tests/fixtures/dialects/consumer/src/lib.rs)

### Driver boundary

An async hook returns a future whose result carries its typed value or error.
The future may borrow the component, composite, instruction, or context
as allowed by its signature. The backend chooses whether to retain those
borrows in a pinned invocation or arrange a submission with owned inputs.
A transfer to another thread requires suitable bounds on the submitted
work. The authoring traits leave those capabilities to the execution
adapter.
[Backend suspension contract](route-backend-contract.md#borrow-store-and-poll-pending-work)

```rust,ignore
use std::future::Future;

pub trait AsyncReusableMessageRecipe<Parent, F, I, Context: ?Sized = ()>: Sized {
    type Error;

    fn prepare(parent: &mut Parent, instruction: &I, context: &Context)
        -> impl Future<Output = Result<Self, Self::Error>>;
}

pub trait AsyncBuildMessage<F, I, Context: ?Sized = ()>: Field<F> {
    type Message;
    type Error;

    fn build_message(
        &mut self,
        instruction: &I,
        context: &Context,
    ) -> impl Future<Output = Result<Self::Message, Self::Error>>;
}

pub trait AsyncExecute<I>: Component {
    type Message;
    type Effect;
    type Error;

    fn execute(
        &mut self,
        instruction: &I,
        message: Self::Message,
    ) -> impl Future<Output = Result<Self::Effect, Self::Error>>;
}

pub trait AsyncApply<E> {
    type Effect;
    type Error;

    fn apply(&mut self, effect: E)
        -> impl Future<Output = Result<Self::Effect, Self::Error>>;
}

pub trait AsyncHandleEffect<Source, Destination, E, Context: ?Sized = ()>:
    Field<Source> + Field<Destination>
{
    type Effect;

    fn handle_effect(
        &mut self,
        effect: E,
        context: &Context,
    ) -> impl Future<Output = eyre::Result<Self::Effect>>;
}
```

### Borrowing across suspension

An inline step borrows the fetched instruction and program image for its
entire execution. A backend can also keep the required inputs borrowed
while a stage is pending, provided their lifetime and exclusive access
are preserved. A pending hook that borrows the whole composite holds that
borrow until completion or drop.

The callback prototype uses another ownership model. It takes short
borrows during a turn and submits work that owns its inputs, so the
driver can borrow the machine again between turns. A stage can carry
an owned value or an identifier resolved against the same run's image
on resumption. Image replacement invalidates the old run and releases
its borrows before installing the new image. For adapters that submit
owned work, the prototype uses the following storage choices.

| Operation | What the prototype keeps in pending work |
| --- | --- |
| Issue a device request, then wait for its result | The work handle or a future owning a receiver. |
| Prepare a message or handle a composite effect | Inputs extracted during the turn's borrow of the composite. |
| Handle an effect at a receiving field | The effect and any inputs or handles extracted during the turn's field borrow. |
| Run a component method that borrows `&mut self` across suspension | An owned instruction and an exclusive lease of the component. |

`AsyncSlot` is the prototype's way to implement the exclusive lease case. The
adapter removes the component from the slot and places it in a lease
owned by the submitted future. The method borrows the leased component
inside that future. The field is busy while the lease is out. The lease
restores the component before the next route stage uses the field, or
when the pending future is dropped.

The slot supplies exclusive access to a single field and makes the
busy state explicit. Competing work for that field can wait in the
runtime or report that the field is busy. Work on another machine, or
on another available field when the runtime permits it, can proceed.
Moving a field into a slot is an adapter choice for borrowed async
methods. The prototype uses a thread-local slot. Backends can run
`Send` work elsewhere and deliver its result on the owner thread.

An operation that can wait using owned data or a work handle needs
no slot. For example, a digitizer can increment its issue counter
and return a sample handle synchronously. The route waits on the
handle and uses `AsyncApply` to wait for validation. The owned handler
future stores the accepted sample through a field-owned handle. The lease lets this adapter retain the
component's exclusive borrow while releasing its outer machine borrow.
[Device completion example](../../crates/vihaco-runtime/examples/static_graph_routes/machines/device_completion.rs) · [Component lease prototype](../../crates/vihaco-runtime/examples/static_graph_routes/framework/async_execution.rs)

For example, preparation can wait for a sample handle, execution can wait
for the sensor result, and effect handling can wait for validation before
emitting `PushToStack<[Word; 1]>`. The destination applies the stack effect only
after that last future succeeds. A failed stage stops the sequence and
preserves earlier mutations. Dropping a pending future releases its
owned resources and restores a leased field with its mutations intact.
The driver validates the invocation before using a ready result. This
keeps a completion from an earlier invocation from applying an effect
after reset or image replacement.
[Driver ownership and delivery](route-drivers.md#ownership-of-parked-routes)

The preparation contract depends on where preparation is defined and
whether it can suspend. The component author implements a recipe on the message type. The
composite author implements a builder for machine-specific preparation. Both can supply the message for `Execute`
or `AsyncExecute`. `BuildMessage` still defaults to the synchronous
execution message. An explicit message type lets it also feed the async
execution node. The execution node checks message compatibility.
The prototype adapters normalize stage failures to `eyre::Report`.
[BuildMessage contract](../../crates/vihaco-runtime/src/build_message.rs)
