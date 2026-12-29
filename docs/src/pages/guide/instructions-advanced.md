---
layout: ../../layouts/Guide.astro
title: Binary formats
slug: instructions-advanced
description: "Store lowered modules as indexed VBC3 images and load them with your composite type."
---

# Binary formats

The experimental VBC3 format stores complete lowered modules. Regenerate
older binary artifacts from SST v3 or the compiler's module output. The
reader accepts only VBC3. See the [VBC3 bytecode reference](/guide/bytecode-reference)
for the file layout, complete hex dumps and [standard opcodes](/guide/bytecode-reference#standard-opcodes).

## Encode and decode one section

Use your composite type directly. The `vihaco` facade's `#[composite]`
generates the encoder and decoder from the same instruction inventory
that drives dispatch. This example stores a single instruction and
checks its exact bytes. A runnable program would also supply an entry
function and its label.

```rust
use vihaco::{
    bytecode,
    HasInstructionSet, composite, field, module::LocalModule,
};
use vihaco_stdlib::program::program;

#[composite]
#[vihaco(crate = ::vihaco)]
struct Controller {
    #[device(0)]
    execution: vihaco_stdlib::ExecutionState,
}

let execution = Controller::instruction_at::<field!(Controller::execution)>();
let module = LocalModule {
    code: vec![execution.build(program::Halt)],
    ..Default::default()
};
let bytes = bytecode::encode::<Controller>("main", &module)?;
let decoded = bytecode::decode::<Controller>(&bytes, "main")?;
assert_eq!(decoded, module);

// Optional inspection of the raw instruction at PC 0.
let directory = bytecode::Directory::open(&bytes)?;
assert_eq!(directory.select("main")?.record(0)?, [0, 0, 5]);
# Ok::<(), eyre::Report>(())
```

`encode` returns a complete VBC3 image as a `Vec<u8>`. `decode` reads the
named section using the default limits and returns an owned `LocalModule`.
A missing section name is an error.

For a parsed program, finish interning strings and types before writing
the module. The writer checks that each function's cached range still
matches its label and the next distinct function start. Loading binds
the declarations again. The owned module can outlive the image bytes.

## Read the instruction key

Each device contributes its explicit one-byte code, from outermost to
innermost. Next comes the zero-based position of the dialect in the
component's `#[instructions { ... }]` list. The last key byte counts
marked instruction declarations within that dialect, starting at zero.
Aliases add no bytes. The remaining bytes carry that instruction's operands.

For the controller above, `00 00 05` is the entire halt instruction.
`00 00 06 02 00 00 00` loads local 2 as an i32. Branch targets and
labels count instructions. A separate table of little-endian u32 end
offsets lets `record(pc)` locate a raw slice without parsing earlier
instructions. Use `load` for typed validation of the complete section.

## Extend a machine

Unit leaves work automatically. Implement `vihaco::bytecode::Payload` for
a custom runtime leaf with operands. Encode only its operands, and check
the entire supplied slice on decode. The generated code passes the section's
type definitions to both operations. The standard program, CPU and debug
dialects have built-in support.

To preserve an application header, implement `vihaco::bytecode::Extra`
for its metadata type. For example, if the module carries a `Calibration`,
use `bytecode::encode_with_extra::<Controller, Calibration>("main", &module)` and
`bytecode::decode_with_extra::<Controller, Calibration>(&bytes, "main")`. The same composite
can load ordinary sections using `decode::<Controller>()`, which requires
an empty application tail.

Payload codecs are required only when using bytecode. A composite with
a custom leaf that lacks a codec can still parse SST and run instructions.
Using `vihaco-runtime` alone keeps binary support out of the build.

## Choose the machine for each section

As with SST v3, the application chooses the machine for each named section.
To write several sections, create each with `Encoded::new` and pass them
to `assemble`. You can call `decode` for any one of them. To read several
sections efficiently, open the directory once and reuse it.
A directory entry stores the section name, metadata size, instruction count
and code size. You can inspect the directory without a machine, then call
`section.load::<Controller>()` for a section intended for `Controller`.

The reader rejects unknown instruction keys and malformed operands. Two
machines can give the same bytes different meanings, so a successful decode
alone cannot identify the intended machine. Keep the writer and reader in
sync and review `Machine::ROUTES` when changing declarations. Every device,
dialect and leaf index must fit one byte.

## Configure reader limits

Use `Directory::open_with_limits` to set independent limits. For example,
this reader accepts at most 64 MiB per image and 128 parameters per function.
Two functions with 128 parameters each both fit.

```rust
use vihaco::bytecode::{Directory, Limits, assemble};

let limits = Limits {
    max_image_bytes: 64 * 1024 * 1024,
    max_params_per_function: 128,
    ..Limits::default()
};
let bytes = assemble(vec![])?;
let directory = Directory::open_with_limits(&bytes, &limits)?;
assert!(directory.sections().is_empty());
# Ok::<(), eyre::Report>(())
```

`Directory::open` uses these inclusive defaults.

| Scope | Resource | Maximum |
| --- | --- | ---: |
| Image | File size | 1 GiB |
| Image | Sections | 100,000 |
| Section | Instructions, strings, symbols, functions, types, constants, source symbols | 1,000,000 each |
| Function | Parameters and results | 1,000 each |
| Function | Local slots, including parameters | 50,000 |
| Struct | Fields | 10,000 |

Opening the directory checks the image limits. Loading a section checks
its own counts. You can still inspect raw records and load other sections
if one section exceeds a limit. Writers check the VBC3 field widths and
module invariants, so an image may require higher reader limits.

These counts do not bound total memory usage. Custom codecs must manage
their own allocations. A valid image can still contain an instruction that
fails at execution, such as a load from an absent local. Apply your machine's
launch checks before running untrusted programs.

Next, inspect a [complete VBC3 image](/guide/bytecode-reference#a-complete-image)
or continue to [patterns for larger machines](/guide/patterns).
