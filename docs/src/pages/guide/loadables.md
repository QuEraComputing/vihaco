---
layout: ../../layouts/Guide.astro
title: Images and Loadables
slug: loadables
description: "Own program data beside a mutable machine and manage invocation lifecycles."
---

# Images and Loadables

A Loadable keeps a program together with the machine that runs it. While the
machine changes its devices and invocation state, the program's code and
metadata stay stable.

## Module, image, and owner

There are three types involved in owning a program:

| Type | What it holds |
|---|---|
| `LocalModule<I, Info>` | Runtime code, functions, type definitions, symbols, constants, strings, entry selection, source symbols, and application metadata |
| `Image<I, Info>` | The module as owned program data |
| `Loadable<Image<I, Info>, M>` | The image paired with composite `M`, with methods to run and manage it |

For a machine with instruction set `I`, use `LocalModule<I>` and `Image<I>`.
Both default to `NoInfo`. If the header carries application metadata such as
`ExperimentInfo`, use `LocalModule<I, ExperimentInfo>` and
`Image<I, ExperimentInfo>`. Function signatures and struct fields use
`vihaco::TypeRef`. Each `TypeRef::Defined(TypeId(i))` selects entry `i` of the
section's `types` table. Resolve IDs against the module that issued them.

### Building types in Rust

This example declares two distinct array types that share an element type.
The two inline arrays share a third ID.

```rust
use vihaco::{ScalarType, TypeId, TypeRef};
use vihaco::module::{ModuleBuilder, NoInfo, ProgramDirective, TypeBody, TypeDirective};

let mut builder = ModuleBuilder::<TypeId>::new();
for name in ["Path", "Samples"] {
    builder.declare(ProgramDirective::Type(TypeDirective {
        name: name.into(),
        body: TypeBody::Array(ScalarType::F64.into()),
    }));
}
builder.emit_with(|cx| cx.type_id("Path"));
builder.emit_with(|cx| cx.type_id("Samples"));
for _ in 0..2 {
    builder.emit_with(|cx| cx.intern_array(TypeRef::Scalar(ScalarType::F64)));
}
let module = builder.finish(NoInfo)?;
assert_eq!(module.code, [TypeId(0), TypeId(1), TypeId(2), TypeId(2)]);
# Ok::<(), eyre::Report>(())
```

Use `TypeBody::Scalar` for a nominal scalar and `TypeBody::Struct` for
ordered fields. A `TypeExpr::named("Path")` may refer to a later declaration.
Use `.array()` on an expression for an inline array. The [SST reference](/guide/sst-reference#structs-and-arrays) shows the
equivalent declarations in source.

First build a valid module by parsing and lowering source or decoding a binary
program. Then wrap it in `Image::new(module)` and pair it with a machine using
`Loadable::new(image, machine)`. These constructors don't parse or validate the
program for you.

An Image has no program counter, frames, or operands; those live in the
machine's `ExecutionState`. `Loadable::new` resets that invocation state when
it pairs the objects, keeping the device state intact.

### Migrating the Rust API

| Earlier API | Replacement |
|---|---|
| Generic value and type arguments | `LocalModule<I, Info>`, `Image<I, Info>` and `ProgramMetadata<Info>` use concrete metadata. `Info` defaults to `NoInfo`. |
| `Type` and recursive arrays | Use `ScalarType` for primitives, `TypeExpr` before resolution and `TypeRef` in resolved records. |
| `StructDirective` and `module.structs` | Use `ProgramDirective::Type(TypeDirective { name, body })` and `module.types`. |
| `InternedStrings` and `into_strings()` | Implement `InternedTables` and delegate `finish_tables`. Manual loaders call `context.finish(&mut metadata)` after successful lowering. |
| `StructLookup` and `StructLayouts` | Implement `vihaco_cpu::field::TypeLookup` and `vihaco_module::raising::TypeNames` for custom contexts. |
| CPU array element operands and raw struct indices | Supply the whole array or struct's `TypeId`. Field slots and counts remain `u32`. |

Use [the SST migration table](/guide/sst-reference#migrating-from-sst-v2)
for source files and [VBC3 type encodings](/guide/bytecode-reference#type-encodings)
for persisted operands.

### Migrating constant pools

Use `Constant::Scalar(Scalar::U64(42))` for the former `Value::U64(42)`.
Replace `Value::String(i)` with `Constant::String(StringId(i))` and
`Value::FunctionRef(i)` with `Constant::Function(FunctionId(i))`. Assembly
checks each ID against its section's table. Use `Scalar::type_of` and
`Scalar::cast` with `ScalarType` for primitive conversions. Keep live heap
handles and uninitialized slots in execution state. Neither is a portable
constant.

## Execute and inspect

Use `execute(arguments)` to enter the image's selected main function, and
`resume()` to continue an invocation against the same image.

You can inspect the pair with `image()` and `machine()`, or configure the machine
through `machine_mut()`. If you change invocation state directly, keep it
consistent with the paired image.

For a custom runner, `parts_mut()` borrows the image immutably and the machine
mutably in one call. You can use the Loadable again once those borrows end.

When you need the objects back, `into_parts()` consumes the Loadable and returns
its image and machine without resetting either. An outer runtime can own
several Loadables with different instruction sets and provide application
methods for running them.

## Reset and replace

`reset()` abandons the invocation and keeps the image and device state. A
computation device can still have its heap, for example, and a recorder can still
have its history. Reset those devices too if that's what your application needs.

To install a program you've already constructed, call `replace_image(image)`.
An active invocation blocks replacement, including after an execution error that
leaves it resumable. Call `reset()` first if you want to abandon it.

On success, replacement resets invocation state and keeps the devices. If the
call rejects the replacement, it leaves the current image and execution state
alone.

Build the replacement before trying to install it. Construction happens outside
the Loadable, so a construction error won't roll back changes your custom loader
made to its own context or devices.

### Switching CPU type tables

Type IDs belong to one section. If two images both use ID zero for different
layouts, a CPU cannot distinguish them by ID alone. For a machine with one
CPU, install an independent image with
`loaded.replace_image_and_reset(image, |machine| &mut machine.cpu)?`.
The owner checks that execution has halted before resetting the CPU. On
success the old heap handles become stale. On failure the old image and
heap remain usable. An invocation-only `reset()` keeps the heap.

When using `Loadable::new`, ordinary `replace_image`, or a low-level runner,
use a fresh CPU or explicitly reset every CPU that will switch tables before
running the new image. Discard handles held outside the machine too. Fresh
heaps can issue identical keys. Sharing a heap between independent images
would require an additional identity scheme.

## Composition and independent programs

A nested composite shares the enclosing image and invocation. An independently
loaded program has its own image and machine. To own several independent
programs, put each Loadable in an ordinary Rust field in an outer runtime, and
select their source sections when constructing them.

You choose how one loaded machine calls another. That might be a method on the
outer application or on a suitable component. Sections in a file are a flat
list; putting two programs in one file doesn't connect their execution or
forward effects between them.

Next, [give your instructions a source spelling](/guide/parser).
