# Assembly and static linking for vihaco

**Proposal for [#125](https://github.com/QuEraComputing/vihaco/issues/125).**
Two new crates split the build at the object file. `vihaco-as` assembles
each SST file independently. `vihaco-ld` links the resulting objects into
an ordinary [VBC3 image](../docs/src/pages/guide/bytecode-reference.md)
that the existing runtime can load directly.

## Two files, one program

Suppose `main.sst` calls a function supplied by a library. The caller knows
the function's name and how many arguments it passes. It doesn't need to
know which file defines the function.

```text
sst v3

.section main
.header
    .func @main() -> u64, locals 0
    .entry @main
.text
@main:
    execution::program::call 0, @answer
    execution::program::ret 1
```

`math.sst` defines `@answer` and uses a private helper.

```text
sst v3

.section main
.header
    .func @answer() -> u64, locals 0
    .func private @helper() -> u64, locals 0
.text
@answer:
    execution::program::call 0, @helper
    execution::program::ret 1
@helper:
    execution::program::const_u64 42
    execution::program::ret 1
```

With the target machine configured, the build would take three commands.

```sh
vihaco-as main.sst -o main.vo
vihaco-as math.sst -o math.vo
vihaco-ld main.vo math.vo -o program.vbc
```

The assembler can produce `main.vo` before `math.sst` exists. It records
`@answer` as an undefined function. This is an **implicit import**.
The linker searches the supplied objects for a public definition. Renaming
`math.vo` has no effect. Omitting it or making `@answer` private leaves an
unresolved reference in `main.vo` at PC 0 and fails the link.

## Crate boundaries

```text
main.sst ──► vihaco-as ──► main.vo ──┐
                                     ├──► vihaco-ld ──► program.vbc
math.sst ──► vihaco-as ──► math.vo ──┘
```

- **`vihaco-as`** uses `vihaco-syntax` to parse SST and lower instructions
  for the selected machine. It binds local labels, records unresolved
  function references and emits relocations. A missing branch label is
  an assembly error.
- **`vihaco-ld`** takes only `.vo` inputs. It checks target compatibility
  per section, resolves functions across objects, lays out code and tables,
  and applies relocations. A missing public function is a link error.

The existing `vihaco-bytecode` crate would own the shared object reader
and writer alongside the VBC3 codec. Neither new crate depends on the other.
For example, a compiler could emit `math.vo` directly and link it with
`main.vo` from `vihaco-as` without going through SST for the library.

## What moves during linking?

Lay out the two code streams in input order. The first two instructions
come from `main.vo`, so `math.vo` starts at PC 2.

| Call site | Target in the object | Target in the executable |
| --- | --- | --- |
| `main.vo` PC 0 | Undefined `@answer` | PC 2 |
| `math.vo` PC 0 | Local `@helper` at PC 2 | PC 4 |

The first call needs a definition. The second already has one, but its
address changes. Both need a **relocation**, a record telling the linker
which operand to update and what value belongs there.

The linked code returns 42. The numbers on the left are instruction PCs.

```text
0   call 0, 2     @main calls @answer
1   ret 1
2   call 0, 4     @answer calls @helper
3   ret 1
4   const_u64 42
5   ret 1
```

With functions in declaration order, `@answer` has function ID 1.
A `const_fn_ref @answer` would therefore need the value 1 where a direct
`call` needs 2. The [existing lowering code](../crates/vihaco-stdlib/src/program/lower.rs)
already distinguishes these lookups.

## Object and executable layouts

Give objects a distinct magic, provisionally `VBO3`, so the VBC3 loader
rejects an unlinked file even when all its placeholder values happen to be
valid PCs. Keep the [VBC3 layout](../docs/src/pages/guide/bytecode-reference.md#file-layout)
and add one length and one region per section.

```text
Object (.vo)                          Executable (.vbc)
───────────────────────────────       ───────────────────────────────
VBO3   56 42 4f 33                    VBC3   56 42 43 33
section_count:u32                     section_count:u32

Directory entry × section_count       Directory entry × section_count
  name:text                             name:text
  meta_bytes:u32                        meta_bytes:u32
  pcs:u32                               pcs:u32
  code_bytes:u32                        code_bytes:u32
  link_bytes:u32

Body × section_count                  Body × section_count
  metadata[meta_bytes]                  metadata[meta_bytes]
  linking[link_bytes]
  ends:u32[pcs]                         ends:u32[pcs]
  code[code_bytes]                      code[code_bytes]
```

Both formats put the entire directory before the bodies. Both use
little-endian integers, length-prefixed UTF-8 text and the same instruction
keys. In an object, the metadata tables, PCs and indices are local to that
object section. In the executable they cover the whole linked section.
The separate linking region leaves the application's metadata tail intact.

### Linking region

One possible encoding uses three fields. Each list starts with a `u32`
count, and list indices start at zero. Each binding starts with a one-byte
tag selecting one of the three forms below.

```text
linking    = target_abi:text
             bindings:list<binding>
             relocations:list<relocation>

binding    = global    function_id:u32
           | local     function_id:u32
           | undefined name:text

relocation = pc:u32 byte_in_record:u32 kind:u8 target:u32
```

The target ABI identifies the instruction set expected by this section.
Each defined binding points into the existing function table, which supplies
its name and signature. An undefined binding needs only a name. For example,
`main.vo` has binding 0 for its global function `@main` and binding 1 for
the undefined `@answer`. There is no dummy function body or label for it.

For a function relocation, `target` selects a binding. The kind tells
`vihaco-ld` whether to write the function's final PC or its final ID.
For a branch, string, type or constant relocation, `target` holds the
object-local PC or table index to remap. Standard metadata fields already
have known meanings, so the linker can remap those directly.

### Patching one call

With `execution` at device 0, the first record of `main.vo` is 11 bytes.
Its relocation is `(pc=0, byte_in_record=7, kind=function_pc, target=1)`.

```text
               key        argc          target PC
main.vo        00 00 04   00 00 00 00   00 00 00 00
program.vbc    00 00 04   00 00 00 00   02 00 00 00
```

The zero in the object is a placeholder. Only the relocation marks it
for replacement, so a genuine call to PC 0 remains representable.
`Lower` identifies the requested function. The instruction encoder knows
where its operand starts, even when a nested device adds another key byte.
The linker checks that the patch fits the selected operand and record.

Patching a fixed-width operand preserves the record length. The PC index
stores byte ends relative to each code region. For the example above,
`main.vo` contributes 18 bytes, so the linker adds 18 to every end from
`math.vo` while adding 2 to its local PCs.

```text
main.vo       [11, 18]
math.vo       [11, 18, 29, 36]
program.vbc   [11, 18, 29, 36, 47, 54]
```

After linking, the ordinary VBC3 symbol table still maps names to PCs.
The target ABI identifier, binding list and relocations stay in the objects.

## What can link together?

- **Sections.** Group inputs by section name. All contributions to one
  section must agree on the target machine's device routes, dialects,
  opcodes and operand layouts. A file containing `control` and `decoder`
  produces two independent links. Calls cannot cross that boundary.
- **Names.** Functions are public by default. `.func private` limits a
  definition to its object section. Labels are always local. Resolve local
  definitions first, then search public functions by name. Reject duplicate
  public definitions and missing branch labels. Two objects may each have
  their own private `@helper`.
- **Calls.** Check the argument count against the resolved function.
  A bare call carries no expected result type. Full stack type checking
  belongs to the [verifier](verifier.md). Start with scalar arguments and
  results across objects, keeping named types and constants local.
- **Ownership.** Exactly one input supplies the entry point for each
  executable section. That input owns the section's application settings.
  Library objects supply functions and their local data. Control must
  transfer explicitly between objects, with no fallthrough at a boundary.

## Link algorithm

`vihaco-ld main.vo math.vo -o program.vbc` uses command-line order for
layout. It can resolve a call in either direction because it collects
every definition before looking up the first undefined function.

```text
link(files, targets):
    groups = ordered map from section name to list of input sections
    for file in files:
        for part in read_and_check_object(file):
            groups[part.name].append(part)

    output = []
    for name, parts in groups:
        machine = targets[name]
        module = link_section(machine, parts)
        output.append(encode_section(machine, name, module))
    return assemble(output)
```

Sections appear in the order their names first occur. Each call to
`link_section` starts with empty tables. A failure in any section stops
the link before the writer publishes an image.

### Pass 1. Assign addresses and collect definitions

For one output section, give each input a base PC and each defined
function a final ID. The key `(part, id)` distinguishes function 0 in
`main.vo` from function 0 in `math.vo`. Undefined bindings take no space
in the output function table.

```text
link_section(machine, parts):
    check_target_abis(machine, parts)
    owner = require_exactly_one_part_with_entry(parts)
    next_pc = 0
    functions = []
    globals = {}

    for part in parts:
        base[part] = next_pc
        next_pc += part.instruction_count
        for id, fn in part.functions:
            pc = base[part] + part.label_pc(fn.name)
            def = { function_id: len(functions), start_pc: pc }
            functions.append(def)
            definitions[part, id] = def
            if fn.is_global:
                globals.insert_unique(fn.name, def)

    for part in parts:
        for i, binding in part.bindings:
            resolved[part, i] = match binding:
                local(id) or global(id) => definitions[part, id]
                undefined(name)         => globals.require(name)
```

The assembler has already bound local references. A duplicate public name
fails at `insert_unique`. A missing public definition fails at `require`.
Mutually recursive functions need no special ordering.

| Input | Base PC | Function | Local ID → final ID | Local PC → final PC |
| --- | ---: | --- | --- | --- |
| `main.vo` | 0 | `@main` | 0 → 0 | 0 → 0 |
| `math.vo` | 2 | `@answer` | 0 → 1 | 0 → 2 |
| `math.vo` | 2 | `@helper` | 1 → 2 | 2 → 4 |

### Pass 2. Merge tables, patch code and emit

Build the remaining ID maps before rewriting any references. Reserve
public names first so private labels, functions and named types can get
unique spellings where needed. Use the same spelling for a function and
its label. A string literal that happens to match a renamed label keeps
its original text.

```text
    names = assign_output_names(parts, globals)
    strings = intern_strings(parts, names)
    types = reserve_all_named_types(parts, names)
    intern_anonymous_arrays(parts, types)
    constants = assign_constant_ids(parts)
    sources = assign_source_symbol_indices(parts)

    maps = { base, definitions, names, strings, types, constants, sources }
    metadata, labels = rewrite_tables_and_labels(parts, maps)
    metadata.entry = definitions[owner, owner.entry].function_id
    metadata.extra = owner.extra
    metadata.validate_types()

    code = []
    for part in parts:
        for pc, record in part.records:
            bytes = copy(record)
            for r in part.relocations_at(pc):
                value = match r.kind:
                    function_pc => resolved[part, r.target].start_pc
                    function_id => resolved[part, r.target].function_id
                    branch_pc   => base[part] + r.target
                    string_id   => strings[part, r.target]
                    type_id     => types[part, r.target]
                    constant_id => constants[part, r.target]
                patch_checked_operand(machine, bytes, r, value)
            op = machine.parse(bytes, metadata.types)
            check_direct_call_arity(op, functions, metadata)
            code.append(op)

    return metadata.into_module(code, labels)
```

The patch step checks that the location and kind match a relocatable
operand. For a direct call, use the target PC to find the function in
`functions` and compare the encoded argument count with its signature in
`metadata`. The sketch assumes application settings are self-contained.
Settings that embed local IDs would also need a way to remap them.

Reserving named type IDs first lets a struct refer to a later definition.
Visit anonymous arrays in local table order and intern them by their
remapped element type. This preserves the [VBC3 type ordering rules](../docs/src/pages/guide/bytecode-reference.md#type-definitions).

[`into_module`](../crates/vihaco-module/src/program_metadata.rs) derives
function ranges from the final labels and checks the merged metadata.
The [VBC3 writer](../crates/vihaco-bytecode/src/index.rs) generates the
PC index from the encoded records and writes the directory once all
section sizes are known.

As a check, reverse the inputs to `math.vo main.vo`. Now `@answer` starts
at PC 0 and `@main` starts at PC 4. The entry is function ID 2, so the
program still starts in `@main` and returns 42.

The executable needs no relocation records or unresolved symbols. The
first version leaves weak definitions, dynamic loading and cross-object
type sharing for later.
