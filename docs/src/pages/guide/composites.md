---
layout: ../../layouts/Guide.astro
title: Writing composites
slug: composites
description: "Declare devices and routes, then supply the policy that connects their execution."
---

# Writing composites

Once you have devices, a composite brings them together. Its declaration tells
vihaco where to send instructions. The steps you write decide how the devices
work with the rest of the machine.

## Declare the devices

```rust
use vihaco::composite;

#[composite]
struct Machine {
    #[device(0)]
    #[program]
    execution: vihaco_stdlib::ExecutionState,
    completed_runs: usize,
}
```

Give each device an explicit `u8` code that's unique within its parent.
Ordinary fields such as `completed_runs` hold application state and add no
instructions. You can mark one device `#[program]` to select invocation-state
access and connect operand storage.

To give a device another accepted source spelling, use an alias such as
`#[device(1, alias = "alu")]`. Field routes still use the Rust field name.
The device's code, name, and aliases each have their own job.

## Access direct or nested fields

`field!(Machine::execution)` names a field as a type. You can keep going
through a device field with a route such as
`field!(Machine::controller::calculator)`. Generated `Field<F>` implementations
give the final child type and let you borrow it with `get` or `get_mut`. Both
ordinary state and devices can be destinations, and each segment follows
the original field's Rust visibility. For a generic `Machine<B>`, use the same
declaration name in `field!(Machine::execution)` for every `B`.

Use `FieldPath<field!(Machine::state), field!(State::counter)>` to project
`counter` through an ordinary field `state` of type `State`. An ordinary
intermediate field only grants access to its state. It contributes no
instructions to the parent.

Two fields can hold the same component type. They are separate destinations,
and you can give them different step behavior. Nested composites contribute
their devices' full declared capabilities to the enclosing instruction set.

## Generated instruction sets and dispatch

You no longer need to manually define an instruction enum for the whole machine.
`#[composite]` lifts the subdevices' declared instructions into the parent and
flattens them into a combined instruction set, including routes through nested
composites. Each instruction retains its destination route, so two devices that
support the same dialect remain distinct destinations.

Use `<Machine as HasInstructionSet>::Runtime` for the combined executable
instruction type, where `Machine` is your composite type, and
`<Machine as HasInstructionSet>::Syntax` for its source form:

```rust
use vihaco::{HasInstructionSet, composite, field, instruction_pat};
use vihaco_stdlib::program::program::Halt;

#[composite]
struct Machine {
    #[device(0)]
    execution: vihaco_stdlib::ExecutionState,
}

type Instruction = <Machine as HasInstructionSet>::Runtime;
type SourceInstruction = <Machine as HasInstructionSet>::Syntax;

let halt: Instruction = Machine::instruction_at::<field!(Machine::execution)>().build(Halt);
assert!(matches!(&halt, instruction_pat!(Machine::execution::program::Halt(_))));
assert!(matches!(&halt, instruction_pat!(execution::program::Halt(_) in Instruction)));
```

`Machine::instruction_at` selects a direct or nested device. Pass a leaf value
to `build` to construct the runtime instruction. The compiler checks that the
device declares the leaf.

Use `instruction_pat!` in a `match` arm to name a routed instruction. Both forms
use the Rust field, dialect, and leaf names. The inner pattern can bind the leaf
or destructure its operands. Rust checks that a `match` without a wildcard covers
every routed variant.

- `instruction_pat!(Machine::execution::program::Halt(_))` starts with the
  composite declaration name in its defining module. To give the full
  declaration path, use
  `instruction_pat!(crate::machines::Machine, execution::program::Halt(_))`.
- `instruction_pat!(execution::program::Halt(_) in Instruction)` starts with
  the route and uses the enum path after `in`. The `Instruction` alias above
  works even if the library only re-exports `Machine` from a private module.
  If the library publishes its own alias, you can use its qualified path,
  such as `instruction_pat!(execution::program::Halt(_) in my_vm::Instruction)`.

In source, routes look like `field::nested_field::dialect::mnemonic`. Aliases
add accepted spellings for a device without creating new instruction identities.
A component's separate executable association doesn't narrow the capabilities
it contributes to its parent.

Supply a `Step<F, I, Context>` for every instruction on a direct component.
Vihaco checks step coverage for the selected context when you use `Dispatch<Context>`.

## Nested composites reuse their steps

When a device field contains a child composite, the parent passes the borrowed
instruction and execution context to that child's `Step`. This works for
instructions on private devices because the child owns their step implementations.

To run parent-specific behavior for a nested instruction, call the parent's
authored `Step` for the nested field path explicitly. The target path must be
visible to the parent.

You also choose message preparation and effect handling, and construct images
outside the dispatchable composite. A [Loadable](/guide/loadables) pairs an image
with its machine.

There are a few naming details to keep in mind as you split code into modules.
Declaration discovery needs named child types. Renaming a child import or type
alias across a module boundary requires matching reexports of its generated
inventory and field companion namespaces. Bare generic parameters and associated
child types can't supply an inferred inventory. Direct named imports are a good
starting point.

For standard device fields, use the defining crate, such as
`vihaco_stdlib::ExecutionState` or `vihaco_cpu::CPU`. A facade may reexport the
type without its companion namespaces. You can still use the facade's type name
in ordinary bounds and method calls.

Next, follow [one instruction through execution](/guide/execution).
