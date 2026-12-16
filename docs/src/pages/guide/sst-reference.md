---
layout: ../../layouts/Guide.astro
title: Emitting SST from a compiler
slug: sst-reference
description: "The SST file structure, line rules, header directives, and instruction syntax a compiler must produce, and the checker, formatter, and disassembler."
---

# Emitting SST from a compiler

> **SST's future:** SST may become unsupported or be superseded by a bytecode
> format plus a disassembler. It is not a promised long-term compiler target.
> The [binary format](/guide/instructions-advanced) is also currently unstable;
> this warning does not imply a stable replacement is already available.

A compiler targeting SST needs both a target machine's instruction vocabulary
and the header directives expected by its loader. SST provides section framing
and the standard program directives; the target supplies instruction, type, and
value grammars and any application directives. Keep the compiler and loader on
the same vihaco revision and agree on application-specific directives and
lowering rules.

## Build a module from Rust

A Rust compiler backend can target the machine's typed instruction set.
`Machine::module_builder()` collects declarations and code for one section.
Use `instruction_at` to select a device, `label` to mark an instruction
address, and `emit_with` to resolve operands after all labels and declarations
are known. Branches and direct calls use instruction addresses. Function
references use function-table indices.

```rust
# use vihaco::composite;
# #[composite]
# struct Machine {
#     #[device(0)]
#     #[program]
#     execution: vihaco_stdlib::ExecutionState,
# }
use vihaco::{HasInstructionSet, ScalarType, field};
use vihaco::module::{FunctionDirective, NoInfo, ProgramDirective};
use vihaco_sst::{Emitter, FormatOptions};
use vihaco_stdlib::program::program;

# fn main() -> eyre::Result<()> {
let execution = Machine::instruction_at::<field!(Machine::execution)>();
let mut builder = Machine::module_builder();
builder.declare(ProgramDirective::Function(FunctionDirective {
    name: "main".into(),
    params: vec![],
    ret: vec![ScalarType::U64.into()],
    locals: 0,
}));
builder.declare(ProgramDirective::Entry("main".into()));

builder.label("main")?;
builder.emit(execution.build(program::ConstU64(42)));
builder.emit_with(|context| {
    let done = context.label_address("done")?;
    Ok(execution.build(program::Branch(done)))
});
builder.label("done")?;
builder.emit(execution.build(program::Return(1)));

let module = builder.finish(NoInfo)?;
let sst = Emitter::new()
    .section::<Machine>("main", &module)
    .finish(FormatOptions::without_generated_comments())?;
assert!(sst.contains("execution::program::br @done"));
# Ok(())
# }
```

Pass the finished module to `Image::new` for execution or use `Emitter` to
write it to SST as above. `Emitter` uses the same writer and checks as
[`Disassembler`](#disassembling-programs). Use `section_with` to emit
application-specific header directives from the module's extra metadata.

## File and section structure

SST is a line-based, assembly-style file. Emit `sst v3` first, then an optional
`.global` block, then one or more named sections. Each block directive sits on
its own line and opens a block that runs until the next block directive or the
end of the file; there are no closing markers. This is a complete program for a
machine with an `execution` device using the standard program dialect:

```text
sst v3

.section main
.header
    .file "output.sst"
    .func @main() -> u64, locals 0
    .entry @main
.text
@main:
    execution::program::const_u64 42
    execution::program::ret 1
```

The block directives are:

| Directive | Meaning |
|---|---|
| `sst v3` | Format version. Must be the first non-blank line. |
| `.global` | Optional global context in a consumer-defined grammar. Must come before any `.section`; omit it for loaders using `NoContext`. |
| `.section <name>` | Starts a new section. Names are required, unique within the file, and contain no whitespace. |
| `.header` | The current section's header: one directive per line, such as `.func @main() -> u64, locals 0`. |
| `.text` | The current section's code: a flat instruction stream with `@name:` symbol definitions. |

Sections are a flat list; there is no nesting and no implicit root. Each may
contain at most one `.header` and one `.text`, in either order. An omitted block
yields empty text to the consumer; a runnable program still needs the content
its loader requires. Every other line belongs to the enclosing block and is
passed to the target's grammar unchanged; only these five directives are
reserved, so header directives such as `.func` are block content.

A section is an independently loadable unit. Its name exists only so a loader
can select it with `file.section(name)`. Execution relies on instruction
addresses, which are local to the section. Names for addresses within a
section come from its symbol definitions, described below.

### Lines and comments

SST reads like assembly: every statement (a directive in `.header`, a symbol
definition or instruction in `.text`) ends at the end of its line. There is no
statement terminator. A statement continues onto the next line only while a
`(`, `[`, or `{` is open, as in Python; there is no `\` continuation. Two
statements on one line, or an operand moved to the next line outside brackets,
is an error. Indentation and spacing carry no meaning, and `\r\n` is a newline.
A bracket left open at the end of a block is reported where it was opened, as
``unclosed `[` opened at line N``, and the lines after it are checked normally.

A comment runs from `;` to the end of the line. Comments may end any line,
including block directive lines, and may stand on their own line anywhere in
the file, even before `sst v3` or between `.section` and its first block. Inside a
bracket-continued statement they may also end each continued line. A `;`
inside a string literal is part of the string, so string literals cannot span
lines (write `\n`). The `.global` block is consumer-defined and decides its own
comment rules.

A comment on its own line that starts with `;;` (but not `;;;`) is
*generated*: tools such as the [formatter](#formatting-sst-files) write it
directly above the item it explains and replace it every time they run, so do
not write such lines by hand. Every other comment is yours, including a
trailing comment that starts with `;;` or contains it, such as
`call 0, @helper  ; see ;; notes`, and `;;;` headings. Parsers treat both kinds
as ordinary comments.

## Target instruction and function syntax

The target composite's `<Machine as HasInstructionSet>::Syntax` determines which
instructions the loader accepts. Emit the device route, dialect, and mnemonic,
followed by the operands specified by that instruction's pattern. For example,
`calculator::arithmetic::add` routes to the `calculator` device. A nested device
adds route segments; device aliases may provide additional accepted spellings.
Numeric `#[device(code)]` values are not the source spelling.

## Symbols

`.text` is not structured code. It is one flat instruction stream, written in
address order, plus symbol definitions:

```text
.text
@main:
    execution::program::call 0, @helper
    execution::program::br @done
    execution::program::const_u64 999
@done: execution::program::ret 1
@helper:
    execution::program::const_u64 21
    execution::program::ret 1
```

- `@name:` defines a symbol: it binds `name` to the address of the next
  instruction and occupies no instruction slot. Several symbols may share an
  address, and a symbol may follow the last instruction.
- `@name` in an operand refers to a symbol. Lowering looks it up in the
  section's symbol table, so forward references work. Each instruction decides
  what it needs from the entry: `br` and `call` take the symbol's address,
  while a function-reference constant takes the function's table index.
- Symbol names are unique within a section. There is no per-function scope; a
  compiler that reuses local label names should qualify them, for example
  `@main.done`.
- Each instruction and each symbol definition goes on its own line, except
  that one symbol definition may be followed by one instruction on its line,
  as in `@done: execution::program::ret 1`, like `label: mov` in assembly.

A function is a symbol that has a `.func` directive with the same name in the
header. Its signature and locals come only from that directive. Its executable
range runs from its symbol to the next function symbol, or to the end of the
section; other symbols inside it, such as `@done`, do not end it. Nothing stops
execution from running past the end of one function into the next.

Each parsed instruction lowers to exactly one runtime instruction. Expand any
compiler pseudo-instructions before emitting SST. Symbolic operands and their
punctuation are dialect-specific; see the
[parser pattern reference](/guide/parser-patterns).

## The header

The standard header is a list of flat directives, one per line, that name
things by symbol. The loader builds every table and index from them; no index
or string table is written by hand:

```text
.header
    .file "loadable.sst"                  ; the file of the .func lines that follow
    .func @helper(x: u64) -> u64, locals 1
    .func @main() -> (u64, bool), locals 0
    .entry @main
    .const u64 42                         ; constants[0]
    .const str "hello"                    ; a string constant, by its text
    .const fn @helper                     ; a function reference, by name
    .source_symbol 12 "user"
    experiment.description "an example"   ; an application directive
```

| Directive | Meaning |
|---|---|
| `.file "path"` | The source file of the `.func` directives that follow, until the next `.file`. A `.func` before any `.file` belongs to the empty file `""`. |
| `.func @name(param: type, ...) -> ret, locals N` | Declares a function. The return is omitted (no results), one type (`-> u64`), or a parenthesized list (`-> (u64, bool)`). `locals N` is the total number of reserved local slots, including parameters, and must be at least the parameter count; the loader does not infer extra locals. The function table is in `.func` order, and each name must match a `@name:` symbol in `.text` and be unique. |
| `.type @name definition` | Declares a scalar, struct or array with its own identity. |
| `.entry @name` | Selects the entry function, by name. Optional; at most one. |
| `.const <value>` | Appends to the constant pool; the pool is in `.const` order. `.const str "text"` is a string constant and `.const fn @name` a reference to a declared function. Heap references and undefined values cannot be constants. Other constants use `Scalar` literals such as `u64 42`, `i64 -1`, `bool true`, `f64 -0.5`, or `f64_bits` followed by a decimal `u64` (and `f32_bits` with a `u32`) to preserve exact floating-point bits, including NaNs. A table index such as `str 3` or `fn 0` is rejected. |
| `.source_symbol <index> "<name>"` | A source-level symbol. Indices are unique; agree with the consumer on their meaning. |

Directives may appear in any order; their relative order matters only within a
kind (`.func`, `.type`, and `.const` order, and which `.file` precedes a
`.func`). The
grammar leaves room for named constants (`.const @name <value>`) later.

Parameter and symbol names contain no whitespace and none of
`` : @ , ; ( ) [ ] { } " ' ` ``. A long `.func` may be broken inside its
parentheses.

### Derived tables

`ProgramHeader` assembles the directives into `ProgramMetadata`:

- **functions**: one per `.func`, in order; `.entry` and `.const fn` resolve to
  these indices.
- **types**: one entry per `.type` in declaration order. Anonymous arrays
  follow the declarations. The assembler visits type bodies first, then function
  parameters and results, then instruction operands in address order. Inner
  arrays precede outer arrays. Each distinct element type gets one anonymous
  array entry.
- **constants**: one per `.const`, in order.
- **source symbols**: one per `.source_symbol`, in order.
- **strings**: each distinct string once, at its first occurrence, in this
  order: function names in `.func` order; then parameter names, by function and
  then by position; then file names in `.func` order; then `.const str`
  literals in `.const` order, then type and field names in declaration order.
  Lowering appends the string literals that
  `.text` instructions intern, in address order. The same file always yields
  the same table.

For the example above, `strings` is `["helper", "main", "x", "loadable.sst",
"hello"]`, `functions[0]` is `@helper`, `main_function` is `1`, and the
constants are `[u64 42, str 4, fn 0]`.

Addresses and table references use `u32` and count decoded instructions, not
bytes, source lines, or symbol definitions. In the first example, `main`
covers `0..2`. Function-reference constants lower to function-table indices,
independently of address order.

### Application directives

A loader can accept its own directives in the same header, such as device
configuration or `experiment.description` above. Its declaration enum holds a
`ProgramDirective` variant (usually `#[pattern = "$0"]`) next to its own
variants and implements `StandardDirective` to expose it; the loader pushes the
standard directives into a `ProgramHeader` and handles the rest, then passes
its own result as the metadata's `extra`. These directives require an explicit
agreement with the consuming loader. See
[loading SST programs](/guide/parser-advanced) for declaration preparation and
custom contexts.

### Structs and arrays

```text
.type @Duration u64
.type @Point struct(x: u64, y: u64)
.type @Path array @Point
.type @Samples array @Point
.func @draw(points: @Path), locals 1
```

Each declaration creates a distinct type in this section. Fields can refer
to later declarations or their own type. Use `@Point` wherever that type is
needed. References can also be primitive scalars, `str`, `fn` or inline arrays
with up to 32 nested `array` prefixes. Every occurrence of `array @Point`
shares one anonymous ID, distinct from both `@Path` and `@Samples`.

The standard CPU dialect provides these instructions. Prefix each mnemonic
with the CPU's device route and dialect, for example
`cpu::cpu::get_field @Point.y`.

| Instruction | Operation |
|---|---|
| `struct_new @Point` | Consume the field values in declaration order and return a struct reference. |
| `get_field @Point.y` | Consume a struct reference and return the field value. |
| `set_field @Point.y` | Consume a struct reference and a value and replace that field. |
| `array_new T, N` | Consume N elements and return an array reference. |
| `array_reserve T` | Consume a capacity and return a reference to an empty array. |
| `array_push T` | Consume an array reference and element, append within capacity, and return the reference. |
| `array_get T` / `array_set T` | Read or replace a slot within the current length. Indices are `u64`. |
| `array_len` | Consume an array reference and return its length. |
| `heap_dealloc` | Consume and free a reference to any heap object. |

In these instructions `T` is the whole array type. With two point references
on the stack, `array_new @Path, 2` creates a path. Push index zero and use
`array_get @Path` to read the first point. Reading it with `array_get @Samples`
fails at runtime. Using `array_get @Point` fails at load time because
`@Point` denotes a struct. The CPU checks the container's kind and ID, bounds
and reference lifetime. It cannot infer the type of an arbitrary stored word.

### Migrating from SST v2

Read the old declarations in order to map struct ordinals and field slots
to names. Resolve every index before reordering declarations. Stop on an
unknown ordinal or slot. Change the version line to `sst v3` after rewriting
the operands. The v3 reader rejects a file marked `sst v2`.

| SST v2 | SST v3 |
|---|---|
| `.struct @Point(x: f64, y: f64)` | `.type @Point struct(x: f64, y: f64)` |
| `struct 0` in a signature or field | `@Point` if Point was first |
| `array struct 0` in a signature | `array @Point` |
| `array array f64` in a signature | `array array f64` |
| `array_get struct @Point` | `array_get array @Point` |
| `array_new f64, 8` | `array_new array f64, 8` |
| `array_get array f64` | `array_get array array f64` |
| `struct_new 0` | `struct_new @Point` |
| `get_field 0, 1` | `get_field @Point.y` |
| `set_field 0, 0` | `set_field @Point.x` |

For `array_new`, `array_get`, `array_set`, `array_push` and `array_reserve`,
prefix the old element operand with `array` exactly once. This preserves
structural equality. To give a collection its own identity, declare a named
array and change its allocations, accesses, fields and signatures together.
Replace raw `heap` or `undefined` signatures with concrete types appropriate
to the program. Rebuild binary payloads from the migrated source.

## Constants, strings, and symbol resolution

`MetadataLoweringContext` resolves symbols through the whole section's table
and returns absolute, section-local addresses. Function lookup preserves the
`.func` indices. Its string lookup interns: a string already in the table
(including the header's strings) keeps its index, and a new one is appended,
so `.text` string literals need no header entry. Store the completed table with
`context.finish(&mut metadata)` before assembling the module.

## Validate compiler output

Load emitted files through the same path as the target application:
`SSTFile::from_text`, `ParsedModule::parse_section`, assembling the directives
with `ProgramHeader`, `MetadataLoweringContext::new`, `lower_code_with_metadata`,
storing the interned strings and array types, then `metadata.into_module(code, symbols)`. This
binds each function to its symbol, rejects duplicate or missing symbols,
derives instruction ranges, resolves symbolic operands, and checks standard
constant references. Loading preserves directive order and does not invent
missing declarations or select an entry function for you.

For the minimal file above, this loader validates and assembles the program:

```rust
use vihaco::{HasInstructionSet, NoContext, SSTFile, composite};
use vihaco::loader::MetadataLoweringContext;
use vihaco::module::{NoInfo, ProgramDirective, ProgramHeader};
use vihaco::syntax::{HeaderDeclarations, ParsedModule, lower_code_with_metadata};

#[composite]
struct Machine {
    #[device(0)]
    execution: vihaco_stdlib::ExecutionState,
}

fn validate(source: &str) -> eyre::Result<()> {
    type SourceInstruction = <Machine as HasInstructionSet>::Syntax;
    let file = SSTFile::<NoContext>::from_text(source)?;
    let section = file
        .section("main")
        .ok_or_else(|| eyre::eyre!("missing main section"))?;
    let ParsedModule {
        header,
        code,
        symbols,
    } = ParsedModule::<
        SourceInstruction, HeaderDeclarations<ProgramDirective>
    >::parse_section(section)?;
    let mut metadata = header.into_iter().collect::<ProgramHeader>().finish(NoInfo)?;
    let mut context = MetadataLoweringContext::new(&metadata, &symbols)?;
    let code = lower_code_with_metadata(code, &symbols, &metadata, &mut context)?;
    context.finish(&mut metadata);
    let module = metadata.into_module(code, symbols)?;
    assert_eq!(module.code.len(), 2);
    assert_eq!(module.main_function, Some(0));
    assert_eq!(module.strings, ["main", "output.sst"]);
    Ok(())
}
# let page = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/src/pages/guide/sst-reference.md"));
# let source = page.split_once("```text\n").unwrap().1.split_once("```").unwrap().0;
# validate(source)?;
# Ok::<(), eyre::Report>(())
```

Use [your first machine](/guide/first-machine) as a minimal consumer and the
[Loadable example](/guide/parser-advanced#run-the-complete-example) for
an application directive, a function table in a different order from the code,
a helper call, and a forward branch. Test both accepted programs and malformed
output: duplicate or missing symbols, `.func` without a symbol, insufficient
locals, an unknown `.entry`, and unresolved symbolic operands. Execute accepted
programs to check behavior as well as syntax.

## Checking SST files

The loading path stops at the first problem. To report every problem in a file
at once, with its line and column, use the `vihaco-sst` crate. It checks a file
against your machine's instruction set without loading or executing anything:

```rust
# macro_rules! include_str {
#     ("first-machine.sst") => {
#         std::include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/examples/first-machine.sst"))
#     };
# }
use vihaco::{Execute, PopFromStack, PushToStack, component, composite, dialect};
use vihaco_sst::{SourceFile, check_program};

#[dialect]
pub mod arithmetic {
    #[instruction]
    pub struct Add;
}

#[component]
#[instructions { arithmetic }]
#[derive(Default)]
pub struct Calculator;

impl Execute<arithmetic::Add> for Calculator {
    type Message = PopFromStack<(u64, u64)>;
    type Effect = PushToStack<(u64,)>;
    type Error = eyre::Report;

    fn execute(&mut self, _: &arithmetic::Add, message: Self::Message) -> eyre::Result<Self::Effect> {
        let PopFromStack((lhs, rhs)) = message;
        Ok(PushToStack((lhs + rhs,)))
    }
}

#[composite]
struct Machine {
    #[device(0)]
    #[program]
    execution: vihaco_stdlib::ExecutionState,
    #[device(1)]
    calculator: Calculator,
}

fn main() {
    let text = include_str!("first-machine.sst");
    let source = SourceFile::new("first-machine.sst", text);
    assert!(check_program::<Machine>(&source).is_ok());

    let broken = text
        .replace(".entry @main", ".entry @start")
        .replace("const_u64 22", "const_u64 x")
        .replace("arithmetic::add", "arithmetic::sub");
    let source = SourceFile::new("broken.sst", broken);
    let report = check_program::<Machine>(&source);
    let messages: Vec<String> = report.iter().map(ToString::to_string).collect();
    assert_eq!(messages, [
        "7:12: error: `.entry @start` names no `.func` directive",
        "11:35: error: unexpected `x` in operands of `execution::program::const_u64`",
        "12:5: error: expected an instruction, found `calculator::arithmetic::sub`",
    ]);
    eprint!("{}", report.render(&source));
}
```

Each diagnostic carries a severity, a message, a file span with its line and
column, and optional secondary labels and notes. `render` prints them in the
style of rustc:

```text
error: unexpected `x` in operands of `execution::program::const_u64`
   --> broken.sst:11:35
   |
11 |     execution::program::const_u64 x
   |                                   ^ unexpected operand
```

`check_program` checks every section with the standard directive header and
`MetadataLoweringContext` lowering. It reports framing errors; header and
`.text` syntax errors, one per bad line, including unknown directives, two
statements on a line, and unclosed brackets; duplicate symbols; header
directive problems (duplicate `.func` names, too few `locals`, more than one
`.entry` or one naming no `.func`, a `.const fn` naming no `.func`, a constant
written as a table index, duplicate `.source_symbol` indices), each pointing at
the offending part of its line; `.func` directives without a `@name:` symbol;
and instructions that fail to lower, such as an unresolved `@name`. A bad
directive does not stop the `.text` checks: they run against the directives
that were fine. Use `ProgramChecker` to select sections with
`require_sections`, parse an application header with
`with_header::<Declarations<YourDeclaration>>()` and check its application
rules with `with_header_validation`, or lower with your own context.
`check_framing` needs no machine, and `check_file` accepts any
`SectionChecker` for other header or instruction grammars.

## Formatting SST files

`vihaco-sst` also formats SST files into one canonical layout. Like the checker,
the formatter is generic over your machine and never executes anything. It
keeps your `;` comments and writes `;;` comments that spell out what indices
and symbols refer to:

```rust
# macro_rules! include_str {
#     ("first-machine.sst") => {
#         std::include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/examples/first-machine.sst"))
#     };
# }
# use vihaco::{Execute, PopFromStack, PushToStack, component, composite, dialect};
# #[dialect]
# pub mod arithmetic {
#     #[instruction]
#     pub struct Add;
# }
# #[component]
# #[instructions { arithmetic }]
# #[derive(Default)]
# pub struct Calculator;
# impl Execute<arithmetic::Add> for Calculator {
#     type Message = PopFromStack<(u64, u64)>;
#     type Effect = PushToStack<(u64,)>;
#     type Error = eyre::Report;
#     fn execute(&mut self, _: &arithmetic::Add, message: Self::Message) -> eyre::Result<Self::Effect> {
#         let PopFromStack((lhs, rhs)) = message;
#         Ok(PushToStack((lhs + rhs,)))
#     }
# }
# #[composite]
# struct Machine {
#     #[device(0)]
#     #[program]
#     execution: vihaco_stdlib::ExecutionState,
#     #[device(1)]
#     calculator: Calculator,
# }
use vihaco_sst::{FormatOptions, SourceFile, check_program, format_program};

fn main() {
    let source = SourceFile::new("first-machine.sst", include_str!("first-machine.sst"));
    let formatted = format_program::<Machine>(&source, FormatOptions::default())
        .unwrap_or_else(|report| panic!("{}", report.render(&source)));

    // Formatting is idempotent and the result is still a valid program.
    let again = SourceFile::new("first-machine.sst", formatted.as_str());
    assert_eq!(format_program::<Machine>(&again, FormatOptions::default()).unwrap(), formatted);
    assert!(check_program::<Machine>(&again).is_ok());

    // Without generated comments, only the layout changes.
    let plain = format_program::<Machine>(&source, FormatOptions::without_generated_comments());
    assert!(!plain.unwrap().lines().any(|line| line.trim_start().starts_with(";;")));
#   let page = std::include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/src/pages/guide/sst-reference.md"));
#   let section = page.split_once("## Formatting SST files").unwrap().1;
#   let expected = section.split_once("```text\n").unwrap().1.split_once("```").unwrap().0;
#   assert_eq!(formatted, expected);
}
```

For [`first-machine.sst`](/guide/first-machine) the result is:

```text
sst v3

.section main
.header
    .file "first-machine.sst"
    ;; functions[0], @main = 0x0000..0x0004
    .func @main() -> u64, locals 0
    .entry @main
.text
;; fn main() -> u64, locals 0, functions[0]
@main:
    execution::program::const_u64 20
    execution::program::const_u64 22
    calculator::arithmetic::add
    execution::program::ret 1
```

The file is checked first, with the same `ProgramChecker` as
[`check_program`](#checking-sst-files); if it has errors, `format_program`
returns the `Report` instead. Instructions and header directives are
re-spelled with their `Print` implementations, so operands, keywords, and
punctuation take their canonical spelling. A value that has no spelling that
parses back to itself is reported as an error rather than altered. Before
returning, the formatter parses its own output and checks that every section
has the same headers, code, symbols, and comments as the input.

### Layout

- Block directives start at column 0, one per line; a directive's comment
  follows it after two spaces. One blank line precedes `.global` and each
  `.section`, except that the first section after `.global` keeps its spacing.
  `.header` and `.text` follow without a blank line and keep their order.
- The consumer defines the grammar for the `.global` body. The formatter
  preserves every byte of the body, including whitespace before the next
  section.
- Header directives are indented four spaces under `.header`, like
  instructions under `.text`, one per line, in source order. Indentation is
  only layout: the parser ignores it.
  Their order is meaningful (`.func` and `.const` order define the tables, and
  `.file` applies to the `.func` lines after it), so the formatter never
  reorders them, and application directives stay where they are. A directive
  stays on one line; an application directive with a list or record that does
  not fit in `max_width` (80 columns by default), or that carries comments, is
  broken one item per line inside its brackets with a trailing comma, like
  rustfmt. Tuples and declarations whose pattern needs its punctuation on one
  line stay on one line when possible.
- In `.text`, each symbol definition and each instruction gets its own line:
  `@name:` at column 0 and instructions indented four spaces.
- Blank lines between items are kept, collapsed to at most one. Blank lines at
  the start of a block and inside a declaration are removed.
- Generated `;;` comments always sit on their own lines, directly above the
  item they describe and at its indentation, one line per note.
- Trailing user comments of a block are aligned to one column: two spaces past
  the longest commented line, but no further than `comment_column` (column 60
  by default). Longer lines put their comment two spaces after the code.
- Formatted lines have no trailing whitespace and use `\n` line endings. The
  formatter ends the file with a single newline when the final block is
  formatted.

### Comments

A `;` comment on its own line stays above the item that follows it. A trailing
comment stays at the end of its item's line; inside a bracket-continued
declaration, the item is the list entry or record field, and it travels with
that field when `Print` reorders fields. A comment never leaves the block it
was written in: comments after the last item of a `.header` or `.text` stay at
the end of that block, after a blank line if there was one. When one item had
several trailing comments, the first stays trailing and the others move above
the item. If a comment's position inside a declaration cannot be matched to the
printed declaration, it is moved above the declaration. A multiline
declaration with an inline `;;` comment keeps its line breaks so the
comment remains a user comment. A comment outside
every block (before `sst v3`, before the first `.global` or `.section`, or
between `.section` and its first block) stays directly above the directive
that follows it.

Generated comments are rewritten every time: every own-line `;;` comment is
removed and fresh ones are written. Without them
(`FormatOptions::without_generated_comments()`), existing own-line `;;`
comments are still removed. Each note is written on the line above the item it
describes. Directives that only restate their operand, `.entry` and `.file`,
get none:

| Item | Generated comment |
|---|---|
| `.func @main(...)` | `;; functions[1], @main = 0x0000..0x0006` (its index and range) |
| `.const u64 42` | `;; constants[0]` |
| `.const str "hello"` / `.const fn @helper` | `;; constants[1] = strings[3]` / `;; constants[2] = functions[0]` |
| Function symbol `@main:` | `;; fn main() -> u64, locals 0, functions[1]` |
| Other symbol `@done:` | `;; 0x0005` (its address) |
| Instruction with an `@name` operand | `;; @done = 0x0005`; functions add their index: `;; @helper = 0x0006 (functions[0])` |
| Instruction with a string literal | `;; "hi" = strings[3]` |

For example:

```text
;; fn main() -> u64, locals 0, functions[1]
@main:
    ;; @helper = 0x0006 (functions[0])
    execution::program::call 0, @helper
    execution::program::const_u64 999  ; never reached
```

Notes are looked up in the section's assembled metadata and symbol table. The
string indices of `.text` literals follow the [derived table](#derived-tables),
assuming each string literal operand is interned as it lowers, as the standard
dialects do. An item with several notes gets one `;;` line per note.
Machine-specific notes can be added with `Formatter::with_annotator`, which
receives each instruction with its address, the symbol table, and the string
table. For an application header, use `Formatter::with_checker` with the same
checker you would use for `ProgramChecker`, for example
`ProgramChecker::<Machine>::new().with_header::<Declarations<YourDeclaration>>()`.
The standard directives inside an application header get the same notes.

### Sections for different machines

Sections are loaded independently, so one file can hold programs for
different machines, such as a controller and an FPGA. `check_program::<M>` and
`format_program::<M>` apply one machine to every section; for a mixed file,
register a machine per section name with `FileChecker` and `FileFormatter`:

```rust
# use vihaco::{Execute, NoMessage, PopFromStack, PushToStack, component, composite, dialect};
# #[dialect]
# pub mod arithmetic {
#     #[instruction]
#     pub struct Add;
# }
# #[component]
# #[instructions { arithmetic }]
# #[derive(Default)]
# pub struct Calculator;
# impl Execute<arithmetic::Add> for Calculator {
#     type Message = PopFromStack<(u64, u64)>;
#     type Effect = PushToStack<(u64,)>;
#     type Error = eyre::Report;
#     fn execute(&mut self, _: &arithmetic::Add, message: Self::Message) -> eyre::Result<Self::Effect> {
#         let PopFromStack((lhs, rhs)) = message;
#         Ok(PushToStack((lhs + rhs,)))
#     }
# }
# #[composite]
# struct Machine {
#     #[device(0)]
#     #[program]
#     execution: vihaco_stdlib::ExecutionState,
#     #[device(1)]
#     calculator: Calculator,
# }
# #[dialect]
# pub mod pulse {
#     #[instruction]
#     pub struct Wait(pub u64);
# }
# #[component]
# #[instructions { pulse }]
# #[derive(Default)]
# pub struct Pulser;
# impl Execute<pulse::Wait> for Pulser {
#     type Message = NoMessage;
#     type Effect = ();
#     type Error = eyre::Report;
#     fn execute(&mut self, _: &pulse::Wait, _: NoMessage) -> eyre::Result<()> {
#         Ok(())
#     }
# }
use vihaco_sst::{FileChecker, FileFormatter, SourceFile};

/// The second machine: program control and a pulse generator.
#[composite]
struct Fpga {
    #[device(0)]
    #[program]
    execution: vihaco_stdlib::ExecutionState,
    #[device(1)]
    pulser: Pulser,
}

fn main() {
    let text = "sst v3\n\
        .section main\n.header\n.func @main() -> u64, locals 0\n.text\n@main:\n\
        execution::program::const_u64 1\ncalculator::arithmetic::add\n\
        .section fpga\n.header\n.func @play(), locals 0\n.text\n@play:\npulser::pulse::wait 10\n";
    let source = SourceFile::new("two.sst", text);
    let mut checker = FileChecker::new().section::<Machine>("main").section::<Fpga>("fpga");
    assert!(checker.check(&source).is_ok());

    let formatted = FileFormatter::new()
        .section::<Machine>("main")
        .section::<Fpga>("fpga")
        .format(&source)
        .unwrap();
    assert!(formatted.contains("\n@play:\n    pulser::pulse::wait 10\n"));

    // Each section is checked against its own machine only.
    let mixed = SourceFile::new("two.sst", text.replace("wait 10", "wait 10\ncalculator::arithmetic::add"));
    let messages: Vec<String> = checker.check(&mixed).iter().map(ToString::to_string).collect();
    assert_eq!(messages, ["15:1: error: expected an instruction, found `calculator::arithmetic::add`"]);
}
```

A section is checked and formatted by the machine registered for its name,
or by the default set with `default_section::<M>()`; a section with neither is
an error (``no machine is registered for section `dsp` ``), and so is a
registered section the file lacks. `section_with` and `default_with` accept a
configured `ProgramChecker` or `Formatter`, for example one with an
application header. The `.global` block belongs to the file: set its grammar
with `with_global_context::<C>()` on the `FileChecker` or `FileFormatter`.

## Disassembling programs

A disassembler goes the other way: from loaded programs back to SST. Each
loaded `LocalModule` becomes one section. Its header is rebuilt from the
module's tables and its instructions are raised back to source syntax, the
inverse of lowering. The output goes through the formatter's writer, so it has
the same layout and `;;` notes as `format_program`:

```rust
# macro_rules! include_str {
#     ("first-machine.sst") => {
#         std::include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/examples/first-machine.sst"))
#     };
# }
# use vihaco::{Execute, PopFromStack, PushToStack, component, composite, dialect};
# #[dialect]
# pub mod arithmetic {
#     #[instruction]
#     pub struct Add;
# }
# #[component]
# #[instructions { arithmetic }]
# #[derive(Default)]
# pub struct Calculator;
# impl Execute<arithmetic::Add> for Calculator {
#     type Message = PopFromStack<(u64, u64)>;
#     type Effect = PushToStack<(u64,)>;
#     type Error = eyre::Report;
#     fn execute(&mut self, _: &arithmetic::Add, message: Self::Message) -> eyre::Result<Self::Effect> {
#         let PopFromStack((lhs, rhs)) = message;
#         Ok(PushToStack((lhs + rhs,)))
#     }
# }
# #[composite]
# struct Machine {
#     #[device(0)]
#     #[program]
#     execution: vihaco_stdlib::ExecutionState,
#     #[device(1)]
#     calculator: Calculator,
# }
use vihaco::{HasInstructionSet, NoContext, SSTFile};
use vihaco::loader::MetadataLoweringContext;
use vihaco::module::{LocalModule, NoInfo, ProgramDirective, ProgramHeader};
use vihaco::syntax::{HeaderDeclarations, ParsedModule, lower_code_with_metadata};
use vihaco_sst::{Disassembler, FormatOptions, SourceFile, format_program};

type Program = LocalModule<<Machine as HasInstructionSet>::Runtime>;

/// Load the `main` section, as in "Validate compiler output".
fn load(source: &str) -> eyre::Result<Program> {
    let file = SSTFile::<NoContext>::from_text(source)?;
    let section = file.section("main").ok_or_else(|| eyre::eyre!("missing main section"))?;
    let ParsedModule { header, code, symbols } = ParsedModule::<
        <Machine as HasInstructionSet>::Syntax, HeaderDeclarations<ProgramDirective>
    >::parse_section(section)?;
    let mut metadata = header.into_iter().collect::<ProgramHeader>().finish(NoInfo)?;
    let mut context = MetadataLoweringContext::new(&metadata, &symbols)?;
    let code = lower_code_with_metadata(code, &symbols, &metadata, &mut context)?;
    context.finish(&mut metadata);
    metadata.into_module(code, symbols)
}

fn main() -> eyre::Result<()> {
    let module = load(include_str!("first-machine.sst"))?;
    let text = Disassembler::new()
        .section::<Machine>("main", &module)
        .finish(FormatOptions::default())?;

    // The disassembly loads back to the same program...
    assert_eq!(load(&text)?, module);
    // ...and is exactly the formatted source, which has no user comments.
    let source = SourceFile::new("first-machine.sst", include_str!("first-machine.sst"));
    assert_eq!(format_program::<Machine>(&source, FormatOptions::default()).unwrap(), text);
    Ok(())
}
```

Add one section per program, in output order, each with its own machine:
`.section::<Controller>("controller", &controller).section::<Fpga>("fpga",
&fpga)`. `section` writes the standard header; `section_with::<M, D>` writes an
application header of declarations `D`, and `section_with_formatter` takes a
configured `Formatter` (for annotators or a custom lowering context).

### What a disassembly contains

- **Header.** First the application directives for the module's `extra`
  metadata, from its `ExtraDirectives<D>` implementation (`NoInfo` has none).
  For the [loadable example](/guide/parser-advanced#run-the-complete-example),
  `ExperimentInfo` returns its `experiment.description`, and the declaration
  enum implements `From<ProgramDirective>` so the standard directives can be
  wrapped. Then the standard directives, from
  `vihaco::raising::header_directives`: one `.file` before each run of
  `.func`s that share a file (none for a leading run in the empty file `""`),
  every `.func` in table order with its signature and `locals`, the `.entry`,
  every `.const` (string constants as `.const str "text"`, function references
  as `.const fn @name`), and every `.source_symbol`.
- **Text.** Every symbol in the module's symbol table and every instruction,
  in address order; symbols at one address keep their table order. A function
  without a symbol gets `@name:` at its start address. A branch target without
  a symbol gets a synthesized label: `@L` and the address in at least four
  lowercase hex digits, such as `@L0006:`, or `@L0006_1` if that name is
  taken.

Loading the output gives back the same code, functions, constants, entry
function, and source symbols, and the symbol table plus any synthesized
symbols. String operands resolve to the same text; for a module loaded from
SST, the string table is identical too. The disassembler checks its output
with each section's checker and reads it back before returning it.

A program that SST cannot express exactly is an error, not a different
program: a call to an address where no function starts, a function whose
range does not end where the next function starts, a word that no literal
lowers to (such as a `const_bool` word other than `0` or `1`), or a value with
no faithful spelling, such as a NaN `f64` operand.

### Raising instructions

Raising is the inverse of lowering: `Raise<C>` turns a runtime instruction
back into its syntax form, looking up names through capabilities on the
context `C`, as `Lower<C>` does. Dialect leaves whose syntax and runtime
operands are the same get an identity `Raise` from `#[dialect]`, and
`#[composite]` raises its instruction enum through its devices. A leaf with
`$0:Target`-style operands needs a hand-written `Raise` next to its `Lower`;
`vihaco-cpu` and the standard `program` dialect ship theirs. The
capabilities, in `vihaco::raising`, mirror the lowering ones:

| Lowering capability | Raising capability | `RaiseContext` answer |
|---|---|---|
| `LabelLookup::label_address(name)` | `LabelNames::label_name(address)` | the first symbol at the address |
| `FunctionLookup::function_address(name)` | `FunctionNames::function_at(address)` | the function that starts there |
| `FunctionLookup::function_index(name)` | `FunctionNames::function_name(index)` | the function's name |
| `StringIntern::intern_string(text)` | `StringTable::string(index)` | the string's text |
| `StructLookup::struct_field_count(index)` | `StructLayouts::struct_field_count(index)` | the number of fields in the struct layout |

A raise only looks names up and never invents one: `RaiseContext` records each
address it was asked to name but has no symbol for, and the disassembler
names those addresses and raises again. `vihaco::raising::decode_canonical`
decodes a literal word and rejects words that encoding the decoded value would
not reproduce.

Continue with [binary formats](/guide/instructions-advanced) for encoded programs
and compatibility planning.
