# How a device tree becomes an instruction set

A machine can have two identical devices. If both understand `tone::Stop`,
the instruction type alone tells us what to do, but it leaves out which
device to stop. The parser needs to recognize that choice in a program, the
bytecode encoder needs to preserve it, and the dispatcher needs to act on it.

Vihaco makes that choice part of the machine's instruction set. During
macro expansion, each component or composite publishes an **instruction
inventory**. Each entry pairs one instruction with one route to a device
that accepts it. The generators share this flat description of the machine,
so only the declaration macros need to know how to assemble it from a tree.

## One operation, two destinations

In the [nested machine example](../../crates/vihaco/tests/bytecode_nested.rs),
`Bench` has two fields of type `Rack`. Each rack has a single `Port` called
`channel`.

```text
Bench
├── tx: Rack
│   └── channel: Port
└── rx: Rack
    └── channel: Port
```

The `tone` dialect declares `Play` and `Stop`. The `gate` dialect declares
`Open`. By listing `tone` followed by `gate`, the `Port` component puts
these three instructions in order. At this level the routes are empty.
The port itself is the destination.

A composite takes each child's entries in declaration order and prefixes
their routes with the child's field name. `Rack` adds `channel` to each
of the port's three entries. `Bench` uses the resulting inventory twice,
first under `tx` and then under `rx`.

| Slot in `Bench` | Device route | Instruction | Slot in `Rack` |
| ---: | --- | --- | ---: |
| 0 | `tx.channel` | `tone::Play` | 0 |
| 1 | `tx.channel` | `tone::Stop` | 1 |
| 2 | `tx.channel` | `gate::Open` | 2 |
| 3 | `rx.channel` | `tone::Play` | 0 |
| 4 | `rx.channel` | `tone::Stop` | 1 |
| 5 | `rx.channel` | `gate::Open` | 2 |

A **slot** is a position in one inventory. For `rx.channel`, stopping the
tone is slot 4 in `Bench` and slot 1 in `Rack`. Keeping both positions lets
the bench distinguish the two destinations while each rack uses exactly
the same implementation.

## How declarations share an inventory

When `#[composite]` expands on `Bench`, it sees the name `Rack` in the
field declarations. The definition of `Rack` might live in another crate.
To make its inventory available wherever the type is used, each component
or composite declaration generates a companion module alongside the type.
The companion supports two uses of the same inventory.

- **A parent builds a larger inventory.** The
  [collector](../../crates/vihaco-runtime-derive/src/inventory/collect.rs)
  asks each child's companion for its entries. The child calls back with
  its list, and the parent adds the route prefix and device code for that
  field. The bench can do this without opening up the definition of `Rack`.
- **A generator reads the inventory as a whole.** Once the declaration
  [publishes](../../crates/vihaco-runtime-derive/src/inventory/publish.rs)
  its own entries, a [`generate!` query](../../crates/vihaco-runtime-derive/src/inventory/query.rs)
  forwards the completed description to a procedural macro in one call.
  Reading the bench's inventory requires no further queries to either rack.

The macros handle routes and slots, while Rust resolves types. Each
declaration supplies a **provider**, a generated type that associates
each slot with its instruction type through `LeafAt`. For slot 4 the bench
provider refers to slot 1 of the rack provider, which ultimately resolves
to `tone::Stop`. A generator can therefore use
[`Entry::instruction_type()`](../../crates/vihaco-inventory/src/entry.rs)
to refer to the instruction type even when the rack's fields are private.

## What the generated code does with a route

For a composite, the [built-in generator](../../crates/vihaco-runtime-derive/src/inventory/generate.rs)
creates one enum variant per entry. Both `Stop` variants carry the same
runtime instruction type. The variant itself identifies the destination.

Follow `rx::rf::tone::stop` from the example program. Here `rf` is another
spelling of `channel`.

- The [SST parser](../../crates/vihaco-runtime-derive/src/inventory/sst.rs)
  selects the variant for slot 4. Lowering converts the payload from its
  source form to its runtime form and keeps the destination.
- The [bytecode encoder](../../crates/vihaco-runtime-derive/src/inventory/adapter.rs)
  represents the same choice as `[240, 8, 0, 1]`. The first two bytes
  identify `rx` and `channel`. The last two identify `tone` within `Port`
  and `Stop` within `tone`. Moving `rx` ahead of `tx` in the declaration would
  change its `Stop` slot from 4 to 1 while leaving these bytes unchanged.
- The [dispatcher](../../crates/vihaco-runtime-derive/src/inventory/dispatch.rs)
  matches the variant, borrows `rx`, and passes the instruction to the rack
  using the rack's slot 1. To execute that instruction,
  the rack needs the machine author's `Step` implementation for `channel`
  and `tone::Stop`.

The declarations build each route from the port up. At runtime, dispatch
follows the route from the bench down through generated match arms,
without searching the inventory.

## Where a new generator fits

Vihaco's own generator uses the same
[`Inventory`](../../crates/vihaco-inventory/src/inventory.rs) that a
downstream procedural macro receives through `generate!`. For a component,
the generator checks that the component implements `Execute` for each
listed instruction. For a composite, it derives the instruction set and
the code that uses it.

Suppose a debugger needs a catalog of instructions grouped by destination.
If the debugger provides a procedural macro called `catalog`, the machine
author can [request the inventory](../src/pages/guide/composites.md#generate-code-from-the-instruction-inventory)
with `vihaco::generate!(debugger::catalog for Bench);`. The macro receives
all six entries and can group them by route. It needs no knowledge of the
callbacks that assembled the list or the modules that define the racks.
