---
layout: ../../layouts/Guide.astro
title: VBC3 bytecode reference
slug: bytecode-reference
description: "Implement a VBC3 reader or writer. Complete images, field layouts, validation rules, nested device keys and the standard instruction encodings."
---

# VBC3 bytecode reference

On a machine with `ExecutionState` at device zero, the instruction
`execution::program::halt` occupies three bytes. A complete image containing
just that instruction occupies 63. The other 60 bytes let a reader find the
section, recover its declarations and locate the instruction by program counter.

This chapter specifies the **experimental VBC3 format** for producers and
consumers of lowered modules. For the Rust API, start with
[Binary formats](/guide/instructions-advanced). For the source language,
see the [SST v3 reference](/guide/sst-reference).

## A complete image

Use the machine from [Your first machine](/guide/first-machine). Its
`execution` device has code `00` and lists `program` first. The sixth
marked instruction in that dialect is `halt`, so its zero-based opcode is
`05`. This file is enough to test a decoder. It has no entry function.

```text
sst v3
.section main
.text
    execution::program::halt
```

Here are all 63 bytes in file order. The line breaks group the dump for
reading. Every pair of hexadecimal digits represents one byte.

```text
56 42 43 33 01 00 00 00 04 00 00 00 6d 61 69 6e
1c 00 00 00 01 00 00 00 03 00 00 00 ff ff ff ff
00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
00 00 00 00 00 00 00 00 03 00 00 00 00 00 05
```

Offsets are decimal, start at zero and exclude the right endpoint.
For example, `[8,12)` covers bytes 8 through 11.

| File range | Field | Decoded value |
| --- | --- | --- |
| [0,4) | Signature | ASCII `VBC3` |
| [4,8) | Section count | 1 |
| [8,12) | Name length | 4 bytes |
| [12,16) | Name | `main` |
| [16,20) | Metadata size | 28 bytes |
| [20,24) | Instruction count | 1 |
| [24,28) | Code size | 3 bytes |
| [28,32) | Entry function | Absent, encoded as `ff ff ff ff` |
| [32,56) | Six metadata lists | Six zero counts |
| [56,60) | End of instruction 0 | 3 bytes from the start of code |
| [60,63) | Record 0 | `00 00 05` |

Change just byte 62 to `06`. All the offsets still fit. A reader can
still extract the three bytes at PC 0. Decoding for this machine must fail
because `06` selects `load_i32`, which needs four bytes for a local slot.
This is the distinction between [finding a record](#the-pc-index) and
[validating it](#validation-and-errors).

| To implement | Start with |
| --- | --- |
| A container reader | [File layout](#file-layout) and [the PC index](#the-pc-index) |
| A compiler backend | [Writing an image](#writing-an-image), [metadata](#section-metadata), [types](#type-encodings) and [constants](#constants) |
| A disassembler | [Instruction keys](#instruction-keys) and [standard opcodes](#standard-opcodes) |
| A conformance test | [A program that returns 42](#a-program-that-returns-42) and [negative examples](#negative-examples) |

## Notation and values

The rules below describe bytes in increasing file order. `field:T` means
one value of type `T`. Juxtaposition means concatenation. `T[n]` means
exactly `n` repetitions, with no count of its own. `bytes[n]` is a slice
of exactly `n` bytes. Quoted hex pairs are literal bytes. A vertical bar
separates alternatives. `EOF` consumes nothing and requires the input
to end there.

```text
text    = byte_count:u32 bytes[byte_count]
list<T> = count:u32 T[count]
```

| Type | Bytes | Representation |
| --- | ---: | --- |
| `u8` | 1 | Unsigned integer |
| `u32`, `u64` | 4, 8 | Unsigned, little-endian |
| `i32`, `i64` | 4, 8 | Two's complement, little-endian |
| `f32`, `f64` | 4, 8 | IEEE 754 binary32 or binary64 bits, little-endian |
| `bool` | 1 | `00` for false, `01` for true. Other values are invalid. |
| `text` | 4 + length | Valid UTF-8, byte length first, no terminator |
| `list<T>` | 4 + contents | Element count first, then elements in order |

All integer widths are fixed. There are no alignment gaps, implicit padding
bytes or variable-length integers. Floating-point encodings preserve signed
zero and NaN payloads. For a bit-exact round trip, compare the bits of
floating-point values. NaN compares unequal to itself.

Lengths count UTF-8 bytes. For example, `é` encoded as U+00E9 is
`02 00 00 00 c3 a9`. Use exact string equality without Unicode
normalization or case folding. Empty strings and embedded zero bytes are
allowed in literal data. [Names](#strings-and-names) have additional rules.

Indices are zero-based. Only the entry function and the optional name of a
type definition use `ff ff ff ff` for absence. Elsewhere interpret the
value according to its field. For instance, `ff` is a valid device code.

## File layout

```text
image = "56 42 43 33" n:u32 entry[n] bodies EOF
entry = name:text meta_bytes:u32 pcs:u32 code_bytes:u32

bodies  = body(0) ... body(n - 1)
body(i) = metadata:bytes[entry[i].meta_bytes]
          ends:u32[entry[i].pcs]
          code:bytes[entry[i].code_bytes]
```

The signature is the four ASCII bytes `VBC3`. A reader must reject any
other signature. There is no additional version field. The smallest file
has zero sections and consists of `56 42 43 33 00 00 00 00`.

Read **all** directory entries before the first body. Entry `i` describes
body `i`. Preserve their order. Each section name must be nonempty, unique
in the image, and free of whitespace and the semicolon character (`U+003B`).
Names have no special path semantics. No section name, including `main`,
is mandatory. Here and in [program names](#strings-and-names), whitespace
means the Unicode `White_Space` property.

Each entry costs 16 bytes plus the UTF-8 length of its name. The directory
contains sizes, so a reader can compute all boundaries without understanding
any instruction set. Starting at the first byte after the directory, use
these equations for each entry in order.

```text
metadata_start = cursor
index_start    = metadata_start + meta_bytes
code_start     = index_start + 4 * pcs
cursor         = code_start + code_bytes
```

Check every sum and product before slicing or allocating. Use checked
arithmetic wide enough for the input, including the product `4 * pcs`.
A directory field must fit a `u32` even when the total file size exceeds
that range. The last cursor must equal the input length. Reject a short
body, overflow, gaps implied by inconsistent lengths and trailing bytes.

### Two sections in one image

Suppose `main` contains the halt above and `aux` has empty standard
metadata and no instructions. The 8-byte header is followed by directory
entries of 20 and 19 bytes, so the first body begins at offset 47.

| Section | Metadata | Index | Code | Next offset |
| --- | --- | --- | --- | ---: |
| `main` | [47,75) | [75,79) | [79,82) | 82 |
| `aux` | [82,110) | [110,110) | [110,110) | 110 |

The index value in `main` is still 3. Adding `aux` moved the code in the
file without changing any instruction or index word. Each section owns
its own tables and address space. No standard field refers into a sibling.

### Writing an image

The directory precedes the bytes whose sizes it describes. A writer
can buffer the bodies or reserve the directory and fill in its sizes
after writing the bodies.

1. Choose the section order, unique names and machine for each section.
   Lower the instructions and finish interning strings and types before
   serializing the tables. Check the [module invariants](#section-metadata).
2. Write the metadata including any application tail. Record the byte
   count as `meta_bytes`.
3. Start an empty code buffer and an empty list of ends. For each
   instruction append its key and operands to the buffer, then append
   the buffer's new length to the list. The list length is `pcs`.
   The final buffer length is `code_bytes`.
4. Write the signature, section count and all directory entries.
   For each body write the metadata, the end words without a count
   prefix, then the code. Reject overflow instead of truncating a field.

Two writers can encode equivalent programs differently. To reproduce
the same bytes, preserve section order, all table and label orders,
floating-point bit patterns, machine routes and application data.
SST formatting and comments are discarded during parsing.

## The PC index

A program counter (PC) counts instructions within one section. Its index
word stores the **exclusive end in bytes** relative to the beginning of
that section's code. There is no initial zero word or per-record length.

For `0 ≤ pc < pcs`, the raw record is the following half-open slice.

```text
start = 0 if pc == 0 else ends[pc - 1]
end   = ends[pc]
record = code[start .. end]
```

Every slice must be within the code region and at least three bytes long.
Ends therefore increase strictly. The last end must equal `code_bytes`.
An empty section has `pcs = 0`, `code_bytes = 0` and no index words.
Its metadata still contains the required fields.

Consider a `load_i32 2` followed by `halt` at device zero.

```text
index    07 00 00 00  0a 00 00 00
code     00 00 06 02 00 00 00  00 00 05
```

PC 1 starts at code byte 7. A branch to it carries `01 00 00 00`.
Changing the first end to 6 yields slices of length 6 and 4. Both pass the
minimum length check, but the first record is missing a byte of its operand.
A decoder must never read past a record boundary to complete a value.

## Section metadata

Decode exactly `meta_bytes` bytes according to the following grammar.
The order is fixed. Every list has its own count even when it is empty.

```text
metadata = entry_function:u32
           strings:list<text>
           symbols:list<symbol>
           functions:list<function>
           types:list<definition>
           constants:list<constant>
           source_symbols:list<source_symbol>
           extra:bytes[remaining]

symbol        = pc:u32 name:text
function      = name:u32 file:u32 locals:u32
                params:list<parameter> results:list<ref>
parameter     = name:u32 type:ref
source_symbol = index:u32 name:text
```

The minimum metadata size is 28 bytes. It consists of the entry word
and six list counts. The application owns any remaining bytes after the
last source symbol. See [Application extensions](#application-extensions).

| Field | Meaning of its numbers |
| --- | --- |
| `entry_function` | Function index, or `ff ff ff ff` if absent |
| `strings` | Position is a string ID |
| `symbols` | Address is a PC, including the end position |
| `functions` | Position is a function ID. Name, file and parameter names are string IDs. |
| `types` | Position is a type ID. Type names and field names use string IDs. |
| `constants` | Position is a constant index. The tag determines the value's interpretation. |
| `source_symbols` | Each record carries its own source index. Indices may be sparse. |

A reference into a table must be smaller than its count. Some references
point forward, so a streaming implementation may have to defer checks.
Preserve table order. Reordering requires updating every affected reference,
including those embedded in code and application data.

### Strings and names

The string table must contain distinct strings. A section name, symbol name
or source symbol name is encoded inline. Other name fields in the grammar
refer to the string table. A function and its matching label therefore store
the same spelling in two places.

A program name must be nonempty, with no whitespace and none of the
following ASCII characters. Store the name without the leading SST `@`
or a label's trailing colon.

```text
: @ , ; ( ) { } [ ] " ' `
```

Apply this rule to labels, function names, parameter names, named types and
field names. File names, source symbol names and string literals are ordinary
text. A source symbol index must be unique within its section. It can differ
from its list position and has no effect on PCs.

To reproduce the standard SST loader's string indices, intern each distinct
string on first use in these passes.

1. Function names in declaration order.
2. Parameter names by function and then by position.
3. File names by function. The closest preceding `.file` applies, or the
   empty string if there is none.
4. String constants in `.const` order.
5. Type names and their field names in declaration order.
6. String literals interned while lowering instructions in PC order.

An independent producer may supply a different consistent ordering. The
reader validates the stored indices. It does not reconstruct an SST header.

### Symbols and function ranges

Symbol names must be unique. A symbol may point anywhere from PC 0 through
`pcs` inclusive. A symbol at `pcs` marks the end and has no record.
Several distinct names may share a PC. Labels occupy no bytes in code.

Function names must be unique among functions. Each needs a symbol with the
same name. The file ID must resolve, even for an empty file name. The local
slot count includes parameters and must be at least the parameter count.
Each parameter and result carries a valid [type reference](#type-encodings).
An entry, when present, must identify a function. The reader never infers
one from the name `main`.

Function start and end PCs are derived. Resolve the name to its symbol's PC,
then find the next **strictly greater function start** or use `pcs` if
none exists. Other labels have no effect. Functions at the same PC get
the same range. The writer rejects cached ranges that disagree.

For a section of eight instructions, suppose the function table is in
this order and there is also an ordinary label at PC 2.

| Function ID | Name | Symbol PC | Derived range |
| ---: | --- | ---: | --- |
| 0 | `finish` | 5 | [5,8) |
| 1 | `start` | 0 | [0,5) |

An entry of 1 selects `start`. A `const_fn_ref @finish` operand is the
function ID `00 00 00 00`. A `call 0, @finish` operand pair is
`00 00 00 00 05 00 00 00`, the argument count followed by the target PC.
Sorting the function table by address would change the first reference.

## Type encodings

The byte at the current position can mean a type reference, a definition
kind, a constant tag or an opcode. The enclosing record determines which
table to use. In particular, `09` introduces a type reference and `0a`
introduces an array definition. They cannot substitute for one another.

### Type references

A `ref` is a one-byte tag followed by the payload shown below. A scalar
or built-in reference occupies one byte. A reference to a defined type
occupies five.

| Tag | Type | Following bytes |
| --- | --- | --- |
| `00` | `bool` | None |
| `01` | `i32` | None |
| `02` | `u32` | None |
| `03` | `f32` | None |
| `04` | `i64` | None |
| `05` | `u64` | None |
| `06` | `f64` | None |
| `07` | `str` | None |
| `08` | `fn` | None |
| `09` | Defined type | `type_id:u32` |

Reject other tags. `07` describes a string-valued slot. A particular
string ID appears only where a value is encoded. A `09` reference must
resolve in the section's type table.

### Type definitions

```text
definition = name:u32 kind
kind       = scalar_tag
           | "0a" element:ref
           | "0b" fields:list<field>
field      = name:u32 type:ref
scalar_tag = one byte in 00 through 06
```

A definition's name is a string ID or `ff ff ff ff` for an anonymous
array. Only scalar, array and struct kinds are valid. String and function
references can occur in fields and elements. They have no standalone
definition kind. A scalar definition stores its scalar tag alone after
its name.

* Named definitions come first. Their names are unique. Their references
  can use any valid type ID, including a later ID. Recursion is allowed.
* Anonymous definitions come last and must be arrays. A defined element
  type must precede its anonymous array. Two anonymous arrays cannot have
  equal element references. Named arrays may share an element type.
* Field positions are zero-based in declaration order. Each field name must
  be unique within its struct. A field name is a string ID, while a field
  operand in an instruction is a position.

The SST loader assigns named IDs in declaration order. It interns inline
arrays from the innermost dimension out, first in type bodies, then in
function signatures and finally while lowering code. For example, consider
`.type @Node struct(children: array @Node)`.
Suppose the strings are `["Node", "children"]`. The named struct has
type ID 0 and its inline array has ID 1. The following is the complete
`types` list, including its count.

```text
02 00 00 00
00 00 00 00 0b 01 00 00 00 01 00 00 00 09 01 00 00 00
ff ff ff ff 0a 09 00 00 00 00
```

The field points forward to type 1. The anonymous array points back to
type 0. A validator can check both edges by index without recursively
expanding either definition. Changing the last four bytes to `01 00 00 00`
would give the anonymous array a forbidden self-reference.

## Constants

A `constant` begins with a one-byte tag and contains exactly one value.
The following bytes are the value itself. There is no separate record size.

| Tag | Payload | Example or constraint |
| --- | --- | --- |
| `00` | `bool` | `00 01` is true |
| `01` | `i32` | `01 ff ff ff ff` is −1 |
| `02` | `u32` | `02 2a 00 00 00` is 42 |
| `03` | `f32` | `03 00 00 80 3f` is 1.0 |
| `04` | `i64` | One signed 64-bit integer |
| `05` | `u64` | One unsigned 64-bit integer |
| `06` | `f64` | Eight bytes of binary64 bits |
| `07` | `string:u32` | Must index `strings` |
| `08` | `function:u32` | Must index `functions` |

Reject unknown tags, invalid booleans and out-of-range references. A
constant cannot contain a live heap handle. A `.const` entry contributes
to this list. An instruction such as `const_u64 42` carries its own
immediate and does not implicitly add an entry to the list.

## Instruction keys

The PC index delimits the complete record. To interpret the bytes inside
that slice, the reader needs the same machine declaration as the producer.

```text
record = devices:u8[depth] dialect:u8 opcode:u8 operands
```

The record carries no depth field. Follow the machine tree to determine
where the path ends.

1. Start at the root composite. Read one byte and select its child with
   that explicit `#[device(...)]` code. Repeat while the child is a
   composite. Sibling codes must be unique. At least one device byte is
   required.
2. At the component, read the zero-based position of the dialect in its
   `#[instructions { ... }]` list.
3. Read the zero-based position of the marked instruction in that dialect.
   Numbering restarts at zero in every dialect. Unmarked items consume no
   opcode.
4. Decode the remaining bytes using that leaf's operand layout. The
   decoder must consume the entire slice. An operand-free leaf requires
   zero remaining bytes.

Each device code and each ordinal lies in 0 through 255. The full path
and the two ordinals must uniquely identify a leaf. A route through two
composites has four key bytes. Device names, aliases, dialect names,
mnemonics, Rust enum discriminants and dispatch slots contribute no bytes.
A record carries no runtime message, effect or source comment.

### Nested devices

Suppose the root contains two racks, `tx` at decimal 19 and `rx` at
decimal 240. Each rack has a `channel` component at 8 with alias `rf`.
The component declares `#[instructions { tone, gate }]`. Dialect `tone`
lists `play(u32)` then `stop`. Dialect `gate` lists only `open`.

| Source | Key | Operands |
| --- | --- | --- |
| `tx::rf::gate::open` | `13 08 01 00` | None |
| `rx::channel::gate::open` | `f0 08 01 00` | None |
| `rx::rf::tone::stop` | `f0 08 00 01` | None |
| `tx::rf::tone::play 17` | `13 08 00 00` | `11 00 00 00` |

Changing `rf` to `channel` leaves the bytes unchanged. Swapping `tone`
and `gate` in the component declaration changes the third byte of every
key in this table. Moving the two racks in the Rust struct while keeping
their explicit device codes preserves these keys.

### Operand rules

The [opcode tables](#standard-opcodes) give operand order and exact widths.
For example, `00 00 15 ff ff ff ff` is `const_i32 -1` on the first
machine. A lowered 32-bit immediate stored in a 64-bit runtime word must
have zero high bits. The writer rejects a value that cannot fit its wire
width. A signed 32-bit literal uses its low 32 bits as a two's-complement
pattern. Floating-point immediates use raw bits.

* `pc`, `true_pc` and `false_pc` are absolute instruction positions in
  this section. `cond_br` stores the nonzero target first. `call` stores
  the argument count before the callee's start PC. `call_indirect` gets
  its function reference from the operand stack.
* `local` is a local slot. `keep` is the number of operands to retain
  on return. `string` and `function` are table indices. The standard
  program decoder checks their widths. Execution and lowering can impose
  further checks on these numbers.
* `array` identifies the **whole array type**. `struct` identifies a
  struct definition. These are bare `u32` type IDs, without the `09`
  tag used in a metadata reference. The CPU codec checks the definition
  kind and requires `field` to be in range. `count` is the initial element
  count for `array_new`.
* `struct_new` stores just the type ID. The decoder derives the field
  count from the definition. The writer rejects a stale cached count.

With `Node` from [Type definitions](#type-definitions) and a CPU at device
9, dialect 0, `09 00 6d 00 00 00 00 00 00 00 00` selects `get_field`
on type 0, slot 0. `09 00 01 01 00 00 00` selects `array_get` on
type 1. Replacing its last word with zero would select the struct and
the CPU decoder would reject the record.

## A program that returns 42

The [first machine](/guide/first-machine) puts `execution` at device 0
and `calculator` at device 1. Its application-defined `arithmetic`
dialect has a single instruction, `add`, with no immediate. The program
pushes 20 and 22, adds them and returns one value.

```text
sst v3

.section main
.header
    .file "first-machine.sst"
    .func @main() -> u64, locals 0
    .entry @main
.text
@main:
    execution::program::const_u64 20
    execution::program::const_u64 22
    calculator::arithmetic::add
    execution::program::ret 1
```

The string table is `["main", "first-machine.sst"]`. The sole symbol
binds `main` to PC 0. Function 0 has name ID 0, file ID 1, zero locals,
zero parameters and one `u64` result. Its derived range is `[0,4)`.

| File range | Contents |
| --- | --- |
| [0,28) | Header and directory. Metadata size 90, four PCs, code size 32. |
| [28,32) | Entry function ID 0 |
| [32,65) | Two strings, including the count and lengths |
| [65,81) | One symbol, with its name stored inline |
| [81,106) | One function. The final byte `05` is the result type. |
| [106,118) | Empty type, constant and source symbol lists |
| [118,134) | Four exclusive ends, 11, 22, 25 and 32 |
| [134,166) | Four instruction records |

The entire image follows. The first index word begins at offset 118,
which illustrates why readers must support unaligned integers.

```text
56 42 43 33 01 00 00 00 04 00 00 00 6d 61 69 6e
5a 00 00 00 04 00 00 00 20 00 00 00 00 00 00 00
02 00 00 00 04 00 00 00 6d 61 69 6e 11 00 00 00
66 69 72 73 74 2d 6d 61 63 68 69 6e 65 2e 73 73
74 01 00 00 00 00 00 00 00 04 00 00 00 6d 61 69
6e 01 00 00 00 00 00 00 00 01 00 00 00 00 00 00
00 00 00 00 00 01 00 00 00 05 00 00 00 00 00 00
00 00 00 00 00 00 0b 00 00 00 16 00 00 00 19 00
00 00 20 00 00 00 00 00 18 14 00 00 00 00 00 00
00 00 00 18 16 00 00 00 00 00 00 00 01 00 00 00
00 02 01 00 00 00
```

| PC | Code range | Key | Operand |
| ---: | --- | --- | --- |
| 0 | [0,11) | `00 00 18` | `u64` value 20 |
| 1 | [11,22) | `00 00 18` | `u64` value 22 |
| 2 | [22,25) | `01 00 00` | None |
| 3 | [25,32) | `00 00 02` | `u32` count 1 |

A reader seeking PC 2 reads index words 1 and 2, then takes bytes
`[156,159)` of the file. The instruction has no encoded arguments because
the machine supplies the two operands at execution time.

### Inspect the bytes in Rust

This reader needs no machine declaration. The example runs against the
166-byte image above.

```rust
use vihaco::bytecode::Directory;

fn inspect(bytes: &[u8]) -> eyre::Result<()> {
    let directory = Directory::open(bytes)?;
    let main = directory.select("main")?;
    assert_eq!(main.count(), 4);
    assert_eq!(main.record(2)?, [1, 0, 0]);
    assert_eq!(main.record(3)?, [0, 0, 2, 1, 0, 0, 0]);
    Ok(())
}
# let page = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/src/pages/guide/bytecode-reference.md"));
# let dump = page.lines().skip_while(|line| *line != "## A program that returns 42")
#     .skip_while(|line| !line.starts_with("56 42 43 33"))
#     .take_while(|line| !line.starts_with('`'));
# let bytes = dump.flat_map(str::split_whitespace).map(|b| u8::from_str_radix(b, 16))
#     .collect::<Result<Vec<_>, _>>()?;
# inspect(&bytes)?;
# Ok::<(), eyre::Report>(())
```

## Validation and errors

An image can have a well-formed directory and a malformed section.
Applications choose a machine and metadata codec for each section. To
validate an entire image, load **every** section with its intended pair.
A successful load of `main` says nothing about the contents of `aux`.

| Operation | Checks performed |
| --- | --- |
| `Directory::open` | Image limits, signature, directory fields, names, unique sections, region bounds and exact end of input |
| `select(name)` | The requested section exists |
| `record(pc)` | PC in range, adjacent boundaries form a slice of at least three bytes inside code |
| `load::<M>()` | Section limits, final end, standard metadata, empty application tail, type references, every record and the resulting module |
| `load_with_extra::<M, E>()` | Same checks, with `E` responsible for the application tail |

`decode::<M>(bytes, name)` opens, selects and loads in sequence.
For a standalone decoder, follow this order after locating the body.

1. Check the instruction count and final end. For zero instructions
   use zero as the final end.
2. Read all six metadata lists after the entry word. Enforce bounds
   inside the metadata slice, including nested lists and UTF-8 lengths.
   Pass the remainder to the chosen application decoder.
3. Check the type table and signature references before using types to
   decode instructions.
4. Visit each PC in order. Check its range, resolve the complete key and
   decode the exact operand slice. Reject unknown routes, incomplete
   operands and surplus bytes. A disassembler can still display the raw
   bytes of an unknown record.
5. Bind symbols and functions, derive function ranges and check the
   remaining metadata references, including the entry and constants.

### Negative examples

Apply each edit independently to the [63-byte image](#a-complete-image).
Offsets are decimal. Replacement bytes are hexadecimal.

| Edit | First operation that fails | Reason |
| --- | --- | --- |
| Replace byte 3 with `34` | `open` | Unknown signature |
| Replace byte 12 with `ff` | `open` | Invalid UTF-8 section name |
| Append `00` | `open` | Trailing byte beyond the last body |
| Replace byte 56 with `02` | `record(0)` or `load` | Record too short and final end disagrees with code size |
| Replace bytes [28,32) with `00 00 00 00` | `load` | Entry 0 in an empty function table |
| Replace byte 60 with `ff` | `load` | No such device on this machine |
| Replace byte 62 with `06` | `load` | Missing `local:u32` for `load_i32` |

A decoded module can still fail to run. For example, the program codec
accepts `00 00 06 ff ff ff ff` as a `load_i32` with slot 4,294,967,295.
It has no frame against which to check the slot. Similarly, the codec
does not verify branch targets, call destinations or arities, stack
effects, or the bounds of string and function **instruction** immediates.
Metadata references and the CPU's type-dependent operands have the
checks specified above. Apply any additional program checks before launch.

## Reader limits

The Rust reader uses the following inclusive defaults. Use
`Directory::open_with_limits(bytes, &limits)` to supply a different
policy. See [Configure reader limits](/guide/instructions-advanced#configure-reader-limits)
for a complete example.

| Scope | `Limits` field | Maximum |
| --- | --- | ---: |
| Image | `max_image_bytes` | 1,073,741,824 |
| Image | `max_sections` | 100,000 |
| Section | `max_instructions` | 1,000,000 |
| Section | `max_strings` | 1,000,000 |
| Section | `max_symbols` | 1,000,000 |
| Section | `max_functions` | 1,000,000 |
| Section | `max_types` | 1,000,000 |
| Section | `max_constants` | 1,000,000 |
| Section | `max_source_symbols` | 1,000,000 |
| Function | `max_params_per_function` | 1,000 |
| Function | `max_results_per_function` | 1,000 |
| Function | `max_locals_per_function` | 50,000 |
| Struct | `max_fields_per_struct` | 10,000 |

Image limits apply on open. Other limits apply when loading the selected
section. Each count is independent. For example, 1,000 parameters in each
of two functions fit the default. Each function must also reserve at least
1,000 local slots for them.

These limits are reader policy. Writers check field widths and module
invariants and can produce images above the default limits. Counts alone
cannot bound total memory use. Check available input before reserving
storage, handle allocation failure, and apply separate limits inside
application codecs.

## Application extensions

### Metadata tail

An application can append bytes after `source_symbols` inside the metadata
region. Include those bytes in `meta_bytes`. The tail has no standard tag
or length word. Its end is the start of the PC index. The default `NoInfo`
codec writes zero bytes and rejects any nonempty tail.

Suppose a section carries a sample rate as one little-endian `u32`.
For 48,000 Hz the tail is `80 bb 00 00`. Adding it to the first example
changes `meta_bytes` from 28 to 32 and moves the index and code four
bytes later. The index word remains 3.

```rust
use vihaco::bytecode::Extra;

struct Rate(u32);

impl Extra for Rate {
    fn encode(&self, out: &mut Vec<u8>) -> eyre::Result<()> {
        out.extend(self.0.to_le_bytes());
        Ok(())
    }

    fn decode(bytes: &[u8]) -> eyre::Result<Self> {
        Ok(Self(u32::from_le_bytes(bytes.try_into()?)))
    }
}

let mut tail = Vec::new();
Rate(48_000).encode(&mut tail)?;
assert_eq!(tail, [0x80, 0xbb, 0, 0]);
assert_eq!(Rate::decode(&tail)?.0, 48_000);
assert!(Rate::decode(&[0; 5]).is_err());
# Ok::<(), eyre::Report>(())
```

For a `Bench` composite and a module with this metadata, use
`encode_with_extra::<Bench, Rate>("wave", &module)` and
`decode_with_extra::<Bench, Rate>(&bytes, "wave")`. If several versions
of the tail must coexist, include an application version in the tail.

### Custom instructions and compatibility

The generated composite writes the key. For a custom leaf with operands,
implement `vihaco::bytecode::Payload`. Its encoder appends only the operand
bytes. Its decoder receives the entire remaining record. Both receive the
section's type definitions. Specify the operand order, widths, valid values
and exact consumption rule for each custom leaf. Unit leaves need no
custom codec.

The signature identifies the container. There is no machine identifier
or embedded list of routes. For instance, `01 00 00` means `add` on
the first machine. On a machine with the standard debug dialect first
at device 1 it means `breakpoint`. Both interpretations consume exactly
three bytes.

Agree on the machine and application schema outside the image. Compare
`Machine::ROUTES` and operand layouts when changing a machine. Inserting
an instruction shifts subsequent opcodes in its dialect. Reordering
dialects changes their ordinals. Changing an operand width may invalidate
old records even if every key stays the same. Keep the matching decoder
or regenerate the image from the source module when those contracts change.
An image stores a program. Resuming execution also requires runtime state
such as frames, operands, live heap objects and the current PC.

## Standard opcodes

Read the last byte of the [instruction key](#instruction-keys) in the
table for the selected dialect. Opcode values are hexadecimal. Operands
appear in file order. A dash means no operands. The size column counts
**operand bytes only**. Add the number of device bytes plus two to get
the record size. No operand has a separate type tag.

Jump to [program](#program), CPU [arrays](#cpu-arrays-and-heap),
[arithmetic](#cpu-arithmetic), [bit operations](#cpu-bit-operations),
[comparisons](#cpu-comparisons), [structs](#cpu-structs) or
[debug](#debug). All five CPU tables share one opcode sequence.

### Program

| Opcode | Mnemonic | Operands | Bytes |
| --- | --- | --- | ---: |
| `00` | `br` | `pc:u32` | 4 |
| `01` | `cond_br` | `true_pc:u32` `false_pc:u32` | 8 |
| `02` | `ret` | `keep:u32` | 4 |
| `03` | `call_indirect` | — | 0 |
| `04` | `call` | `argc:u32` `pc:u32` | 8 |
| `05` | `halt` | — | 0 |
| `06` | `load_i32` | `local:u32` | 4 |
| `07` | `load_i64` | `local:u32` | 4 |
| `08` | `load_u32` | `local:u32` | 4 |
| `09` | `load_u64` | `local:u32` | 4 |
| `0a` | `load_f32` | `local:u32` | 4 |
| `0b` | `load_f64` | `local:u32` | 4 |
| `0c` | `load_bool` | `local:u32` | 4 |
| `0d` | `store_i32` | `local:u32` | 4 |
| `0e` | `store_i64` | `local:u32` | 4 |
| `0f` | `store_u32` | `local:u32` | 4 |
| `10` | `store_u64` | `local:u32` | 4 |
| `11` | `store_f32` | `local:u32` | 4 |
| `12` | `store_f64` | `local:u32` | 4 |
| `13` | `store_bool` | `local:u32` | 4 |
| `14` | `dup` | — | 0 |
| `15` | `const_i32` | `value:i32` | 4 |
| `16` | `const_i64` | `value:i64` | 8 |
| `17` | `const_u32` | `value:u32` | 4 |
| `18` | `const_u64` | `value:u64` | 8 |
| `19` | `const_f32` | `value:f32` | 4 |
| `1a` | `const_f64` | `value:f64` | 8 |
| `1b` | `const_bool` | `value:bool` | 1 |
| `1c` | `const_string` | `string:u32` | 4 |
| `1d` | `const_fn_ref` | `function:u32` | 4 |

### CPU arrays and heap

| Opcode | Mnemonic | Operands | Bytes |
| --- | --- | --- | ---: |
| `00` | `array_new` | `array:u32` `count:u32` | 8 |
| `01` | `array_get` | `array:u32` | 4 |
| `02` | `array_set` | `array:u32` | 4 |
| `03` | `heap_dealloc` | — | 0 |
| `04` | `array_reserve` | `array:u32` | 4 |
| `05` | `array_push` | `array:u32` | 4 |
| `06` | `array_len` | — | 0 |

### CPU arithmetic

| Opcode | Mnemonic | Operands | Bytes |
| --- | --- | --- | ---: |
| `07` | `add_i32` | — | 0 |
| `08` | `add_f32` | — | 0 |
| `09` | `add_i64` | — | 0 |
| `0a` | `add_u32` | — | 0 |
| `0b` | `add_u64` | — | 0 |
| `0c` | `add_f64` | — | 0 |
| `0d` | `sub_i32` | — | 0 |
| `0e` | `sub_i64` | — | 0 |
| `0f` | `sub_u32` | — | 0 |
| `10` | `sub_u64` | — | 0 |
| `11` | `sub_f32` | — | 0 |
| `12` | `sub_f64` | — | 0 |
| `13` | `mul_i32` | — | 0 |
| `14` | `mul_i64` | — | 0 |
| `15` | `mul_u32` | — | 0 |
| `16` | `mul_u64` | — | 0 |
| `17` | `mul_f32` | — | 0 |
| `18` | `mul_f64` | — | 0 |
| `19` | `div_i32` | — | 0 |
| `1a` | `div_i64` | — | 0 |
| `1b` | `div_u32` | — | 0 |
| `1c` | `div_u64` | — | 0 |
| `1d` | `div_f32` | — | 0 |
| `1e` | `div_f64` | — | 0 |
| `1f` | `rem_i32` | — | 0 |
| `20` | `rem_i64` | — | 0 |
| `21` | `rem_u32` | — | 0 |
| `22` | `rem_u64` | — | 0 |
| `23` | `rem_f32` | — | 0 |
| `24` | `rem_f64` | — | 0 |
| `25` | `neg_i32` | — | 0 |
| `26` | `neg_i64` | — | 0 |
| `27` | `neg_f32` | — | 0 |
| `28` | `neg_f64` | — | 0 |

### CPU bit operations

| Opcode | Mnemonic | Operands | Bytes |
| --- | --- | --- | ---: |
| `29` | `shl_i32` | — | 0 |
| `2a` | `shl_i64` | — | 0 |
| `2b` | `shl_u32` | — | 0 |
| `2c` | `shl_u64` | — | 0 |
| `2d` | `shr_i32` | — | 0 |
| `2e` | `shr_i64` | — | 0 |
| `2f` | `shr_u32` | — | 0 |
| `30` | `shr_u64` | — | 0 |
| `31` | `rol_i32` | — | 0 |
| `32` | `rol_i64` | — | 0 |
| `33` | `rol_u32` | — | 0 |
| `34` | `rol_u64` | — | 0 |
| `35` | `ror_i32` | — | 0 |
| `36` | `ror_i64` | — | 0 |
| `37` | `ror_u32` | — | 0 |
| `38` | `ror_u64` | — | 0 |
| `39` | `bitand_i32` | — | 0 |
| `3a` | `bitand_i64` | — | 0 |
| `3b` | `bitand_u32` | — | 0 |
| `3c` | `bitand_u64` | — | 0 |
| `3d` | `bitor_i32` | — | 0 |
| `3e` | `bitor_i64` | — | 0 |
| `3f` | `bitor_u32` | — | 0 |
| `40` | `bitor_u64` | — | 0 |
| `41` | `bitxor_i32` | — | 0 |
| `42` | `bitxor_i64` | — | 0 |
| `43` | `bitxor_u32` | — | 0 |
| `44` | `bitxor_u64` | — | 0 |
| `45` | `not` | — | 0 |
| `46` | `and` | — | 0 |
| `47` | `or` | — | 0 |
| `48` | `xor` | — | 0 |

### CPU comparisons

| Opcode | Mnemonic | Operands | Bytes |
| --- | --- | --- | ---: |
| `49` | `eq_i32` | — | 0 |
| `4a` | `eq_i64` | — | 0 |
| `4b` | `eq_u32` | — | 0 |
| `4c` | `eq_u64` | — | 0 |
| `4d` | `eq_f32` | — | 0 |
| `4e` | `eq_f64` | — | 0 |
| `4f` | `ne_i32` | — | 0 |
| `50` | `ne_i64` | — | 0 |
| `51` | `ne_u32` | — | 0 |
| `52` | `ne_u64` | — | 0 |
| `53` | `ne_f32` | — | 0 |
| `54` | `ne_f64` | — | 0 |
| `55` | `lt_i32` | — | 0 |
| `56` | `lt_i64` | — | 0 |
| `57` | `lt_u32` | — | 0 |
| `58` | `lt_u64` | — | 0 |
| `59` | `lt_f32` | — | 0 |
| `5a` | `lt_f64` | — | 0 |
| `5b` | `gt_i32` | — | 0 |
| `5c` | `gt_i64` | — | 0 |
| `5d` | `gt_u32` | — | 0 |
| `5e` | `gt_u64` | — | 0 |
| `5f` | `gt_f32` | — | 0 |
| `60` | `gt_f64` | — | 0 |
| `61` | `le_i32` | — | 0 |
| `62` | `le_i64` | — | 0 |
| `63` | `le_u32` | — | 0 |
| `64` | `le_u64` | — | 0 |
| `65` | `le_f32` | — | 0 |
| `66` | `le_f64` | — | 0 |
| `67` | `ge_i32` | — | 0 |
| `68` | `ge_i64` | — | 0 |
| `69` | `ge_u32` | — | 0 |
| `6a` | `ge_u64` | — | 0 |
| `6b` | `ge_f32` | — | 0 |
| `6c` | `ge_f64` | — | 0 |

### CPU structs

| Opcode | Mnemonic | Operands | Bytes |
| --- | --- | --- | ---: |
| `6d` | `get_field` | `struct:u32` `field:u32` | 8 |
| `6e` | `set_field` | `struct:u32` `field:u32` | 8 |
| `6f` | `struct_new` | `struct:u32` | 4 |

### Debug

| Opcode | Mnemonic | Operands | Bytes |
| --- | --- | --- | ---: |
| `00` | `breakpoint` | — | 0 |

Next, see [patterns for larger machines](/guide/patterns).
