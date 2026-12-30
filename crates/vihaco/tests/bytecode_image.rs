// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Load the guide's actual generated instruction type directly from its composite.
include!("../../../docs/examples/quickstart.rs");

use eyre::Result;
use vihaco::bytecode::{self, Directory, Encoded, Limits, assemble};
use vihaco_stdlib::program::program;

fn source(text: &str) -> Result<Program> {
    let file = SSTFile::from_text(text)?;
    let parsed =
        ParsedModule::<SourceInstruction, HeaderDeclarations<ProgramDirective>>::parse_section(
            file.section("main").unwrap(),
        )?;
    let mut tables = ProgramHeader::from_iter(parsed.header).finish(NoInfo)?;
    let mut context = MetadataLoweringContext::new(&tables, &parsed.symbols)?;
    let ops = lower_code_with_metadata(parsed.code, &parsed.symbols, &tables, &mut context)?;
    context.finish(&mut tables);
    tables.into_module(ops, parsed.symbols)
}

#[composite]
#[vihaco(crate = ::vihaco)]
struct Standalone<T: Clone> {
    _state: T,
    #[device(17)]
    calculator: Calculator,
}

#[test]
fn select_a_machine_per_section() -> Result<()> {
    let main = source("sst v3\n.section main\n.text\nexecution::program::halt\n")?;
    let calculator = Standalone::<u32>::instruction_at::<field!(Standalone::calculator)>();
    let math = LocalModule {
        code: vec![calculator.build(arithmetic::Add)],
        ..Default::default()
    };
    let mut bytes = assemble(vec![
        Encoded::new::<Machine>("main", &main)?,
        Encoded::new::<Standalone<u32>>("math", &math)?,
    ])?;
    let directory = Directory::open(&bytes)?;
    let section = directory.select("math")?;
    assert_eq!(section.record(0)?, [17, 0, 0]);
    assert_eq!(section.load::<Standalone<u32>>()?, math);
    assert_eq!(bytecode::decode::<Standalone<u32>>(&bytes, "math")?, math);
    assert!(section.load::<Machine>().is_err());
    assert_eq!(directory.select("main")?.load::<Machine>()?, main);

    // An unknown arithmetic instruction leaves the main program readable.
    *bytes.last_mut().unwrap() = 255;
    let directory = Directory::open(&bytes)?;
    assert!(directory.select("math")?.load::<Standalone<u32>>().is_err());
    assert_eq!(bytecode::decode::<Machine>(&bytes, "main")?, main);
    Ok(())
}

#[test]
fn named_section_round_trip() -> Result<()> {
    let module = source(include_str!("../../../docs/examples/first-machine.sst"))?;
    let bytes = bytecode::encode::<Machine>("controller", &module)?;
    let decoded = bytecode::decode::<Machine>(&bytes, "controller")?;
    assert_eq!(decoded, module);
    assert_eq!(
        bytes,
        assemble(vec![Encoded::new::<Machine>("controller", &module)?])?
    );
    assert!(bytecode::decode::<Machine>(&bytes, "main").is_err());
    assert!(bytecode::encode::<Machine>("", &module).is_err());
    Ok(())
}

fn image(m: &Program) -> Result<Vec<u8>> {
    bytecode::encode::<Machine>("main", m)
}
fn load(b: &[u8]) -> Result<Program> {
    bytecode::decode::<Machine>(b, "main")
}

#[test]
fn directory_limits_and_section_isolation() -> Result<()> {
    let small = source("sst v3\n.section main\n.text\nexecution::program::halt\n")?;
    let large = source(
        "sst v3\n.section main\n.text\nexecution::program::load_i32 2\nexecution::program::halt\n",
    )?;
    let bytes = assemble(vec![
        Encoded::new::<Machine>("small", &small)?,
        Encoded::new::<Machine>("large", &large)?,
    ])?;
    let limits = Limits {
        max_image_bytes: bytes.len(),
        max_sections: 2,
        max_instructions: 1,
        ..Limits::default()
    };
    let directory = Directory::open_with_limits(&bytes, &limits)?;
    let section = directory.select("large")?;
    assert_eq!(section.record(1)?, [0, 0, 5]);
    assert!(section.load::<Machine>().is_err());
    assert_eq!(directory.select("small")?.load::<Machine>()?, small);
    assert_eq!(
        Directory::open(&bytes)?
            .select("large")?
            .load::<Machine>()?,
        large
    );

    let too_small = Limits {
        max_image_bytes: bytes.len() - 1,
        ..limits
    };
    assert!(Directory::open_with_limits(&bytes, &too_small).is_err());
    let too_few = Limits {
        max_sections: 1,
        ..limits
    };
    assert!(Directory::open_with_limits(&bytes, &too_few).is_err());
    Ok(())
}

#[test]
fn metadata_limits_are_independent_and_nested_counts_restart() -> Result<()> {
    let module = source(
        r#"sst v3
.section main
.text
@left: execution::program::halt
@right: execution::program::halt
.header
    .type @A struct(x: u64)
    .type @B struct(y: u64)
    .file "source"
    .func @left(a: @A) -> u64, locals 1
    .func @right(b: @B) -> u64, locals 1
    .const str "literal"
    .source_symbol 42 "timing"
"#,
    )?;
    let bytes = image(&module)?;
    let read = |limits: &Limits| {
        Directory::open_with_limits(&bytes, limits)?
            .select("main")?
            .load::<Machine>()
    };
    let exact = Limits {
        max_strings: module.strings.len().try_into()?,
        max_symbols: 2,
        max_functions: 2,
        max_params_per_function: 1,
        max_results_per_function: 1,
        max_locals_per_function: 1,
        max_types: 2,
        max_fields_per_struct: 1,
        max_constants: 1,
        max_source_symbols: 1,
        ..Limits::default()
    };
    assert_eq!(read(&exact)?, module);
    macro_rules! reject_one_less {
        ($field:ident, $resource:literal) => {{
            let mut limits = exact;
            limits.$field -= 1;
            let error = read(&limits).unwrap_err();
            assert!(
                error.root_cause().to_string().starts_with($resource),
                "{error:#}"
            );
        }};
    }
    reject_one_less!(max_strings, "string count");
    reject_one_less!(max_symbols, "symbol count");
    reject_one_less!(max_functions, "function count");
    reject_one_less!(max_params_per_function, "parameter count");
    reject_one_less!(max_results_per_function, "result count");
    reject_one_less!(max_locals_per_function, "local count");
    reject_one_less!(max_types, "type count");
    reject_one_less!(max_fields_per_struct, "field count");
    reject_one_less!(max_constants, "constant count");
    reject_one_less!(max_source_symbols, "source symbol count");
    Ok(())
}

#[test]
fn writer_is_independent_of_default_reader_limits() -> Result<()> {
    let mut module = source(include_str!("../../../docs/examples/first-machine.sst"))?;
    // This list alone fills the former shared allowance. The function
    // declaration and its strings must still fit alongside it.
    let results = 1 << 20;
    let ret = &mut module.functions[0].signature.ret;
    ret.resize(results, ret[0]);
    let bytes = image(&module)?;
    assert!(load(&bytes).is_err());
    let limits = Limits {
        max_results_per_function: results.try_into()?,
        ..Limits::default()
    };
    let directory = Directory::open_with_limits(&bytes, &limits)?;
    assert_eq!(directory.select("main")?.load::<Machine>()?, module);
    Ok(())
}

#[test]
fn halt_and_load() -> Result<()> {
    use vihaco::__private::{DialectSpec, LeafAt};
    type D = program::__VihacoDialect;
    let _: <D as LeafAt<5>>::Instruction = program::Halt;
    let _: <D as LeafAt<6>>::Instruction = program::LoadI32(2);
    assert_eq!(D::LEAVES[5].mnemonic, "halt");
    let halt = source("sst v3\n.section main\n.text\nexecution::program::halt\n")?;
    let b = image(&halt)?;
    assert_eq!(b.len(), 63);
    assert_eq!(&b[56..], &[3, 0, 0, 0, 0, 0, 5]);
    assert_eq!(load(&b)?, halt);
    let mut short = b.clone();
    short[62] = 6;
    assert!(load(&short).is_err());
    let pair = source(
        "sst v3\n.section main\n.text\nexecution::program::load_i32 2\nexecution::program::halt\n",
    )?;
    let mut b = image(&pair)?;
    assert_eq!(
        &b[56..],
        &[7, 0, 0, 0, 10, 0, 0, 0, 0, 0, 6, 2, 0, 0, 0, 0, 0, 5]
    );
    assert_eq!(load(&b)?, pair);
    // Leave the code untouched. Both slices still have the minimum route length.
    b[56] = 6;
    assert!(load(&b).is_err());
    Ok(())
}

#[test]
fn guide_executes() -> Result<()> {
    let m = source(include_str!("../../../docs/examples/first-machine.sst"))?;
    let bytes = image(&m)?;
    let section = Directory::open(&bytes)?;
    let s = section.select("main")?;
    assert_eq!(
        (0..4)
            .map(|i| s.record(i).unwrap().len())
            .collect::<Vec<_>>(),
        [11, 11, 3, 7]
    );
    let decoded = s.load::<Machine>()?;
    assert_eq!(m, decoded);
    for program in [m, decoded] {
        let mut vm = Loadable::new(
            Image::new(program),
            Machine {
                execution: ExecutionState::new(),
                calculator: Calculator::default(),
            },
        );
        vm.execute(&[])?;
        assert_eq!(vm.machine().execution.stack(), &[42]);
        assert_eq!(vm.machine().calculator.additions, 1);
    }
    Ok(())
}

#[test]
fn declarations_and_bits() -> Result<()> {
    use vihaco::{Constant, Scalar};
    let mut m = source(
        r#"sst v3
.section main
.text
@start:
    execution::program::halt
@finish:
    execution::program::halt
@limit:
.header
    .type @Loop struct(items: array @Loop)
    .type @Batch array @Loop
    .file "old"
    .func @finish() -> u64, locals 0
    .file "new"
    .func @start(x: @Batch) -> u64, locals 1
    .entry @start
    .source_symbol 77 "timing"
    .const fn @finish
    .const str "pulse"
    .const f32_bits 2143289386
    .const f64_bits 9223372036854775808
"#,
    )?;
    let b = image(&m)?;
    let other = load(&b)?;
    assert_eq!(other.main_function, Some(1));
    assert_eq!(other.functions[0].start_address, 1);
    assert_eq!(other.functions[1].end_address, 1);
    assert_eq!(other.symbols[2].address, 2);
    assert_eq!(other.types.len(), 3);
    assert_eq!(other.types, m.types);
    assert_eq!(other.strings, m.strings);
    assert_eq!(other.source_symbols[0].index, 77);
    assert!(
        matches!(other.constants[2],Constant::Scalar(Scalar::F32(x)) if x.to_bits()==0x7fc0002a)
    );
    assert!(matches!(other.constants[3],Constant::Scalar(Scalar::F64(x)) if x.to_bits()==1<<63));
    assert_eq!(image(&other)?, b);
    m.functions[0].start_address = 0;
    assert!(image(&m).is_err());
    Ok(())
}

#[test]
fn golden_and_hostile_inputs() -> Result<()> {
    let m = source("sst v3\n.section main\n.text\nexecution::program::halt\n")?;
    let bytes: Vec<u8> = include_str!("fixtures/halt.hex")
        .split_whitespace()
        .map(|x| u8::from_str_radix(x, 16).unwrap())
        .collect();
    assert_eq!(image(&m)?, bytes);
    for n in 0..bytes.len() {
        assert!(load(&bytes[..n]).is_err());
    }
    for i in [0, 4, 8, 12, 16, 20, 24, 28, 32, 56, 60, 61, 62] {
        let mut b = bytes.clone();
        b[i] ^= 0xff;
        assert!(load(&b).is_err(), "offset {i}");
    }
    let mut b = bytes;
    b.push(0);
    assert!(Directory::open(&b).is_err());
    assert!(
        assemble(vec![
            Encoded::new::<Machine>("same", &m)?,
            Encoded::new::<Machine>("same", &m)?
        ])
        .is_err()
    );
    let copy = || Encoded::new::<Machine>("other", &m);
    let mut b = assemble(vec![Encoded::new::<Machine>("main", &m)?, copy()?])?;
    let last = b.len() - 1;
    b[last] = 255;
    let d = Directory::open(&b)?;
    assert_eq!(d.select("main")?.load::<Machine>()?, m);
    assert!(d.select("other")?.load::<Machine>().is_err());
    let empty = source("sst v3\n.section main\n")?;
    assert_eq!(load(&image(&empty)?)?, empty);
    assert!(Directory::open(&assemble(vec![])?)?.sections().is_empty());
    Ok(())
}

#[test]
fn catalog_matches_declarations() {
    use vihaco::__private::DialectSpec;
    use vihaco_stdlib::debugger::dialect::debug;
    let mut table = include_str!("fixtures/catalog.tsv").lines().skip(1);
    for list in [
        program::__VihacoDialect::LEAVES,
        vihaco_cpu::cpu::__VihacoDialect::LEAVES,
        debug::__VihacoDialect::LEAVES,
    ] {
        for (i, op) in list.iter().enumerate() {
            let (key, _) = table.next().unwrap().rsplit_once('\t').unwrap();
            assert_eq!(key, format!("{}\t{i:02x}\t{}", op.dialect, op.mnemonic));
        }
    }
    assert_eq!(table.next(), None);
}

#[test]
fn invalid_binary_bindings() {
    trybuild::TestCases::new().compile_fail("tests/compile_fail/bytecode/*.rs");
}

#[test]
fn shared_parameter_and_field_names_are_checked_by_string_id() -> Result<()> {
    let mut module = source(
        r#"sst v3
.section main
.header
    .type @A struct(shared: u64)
    .type @B struct(shared: u64)
    .func @left(shared: @A) -> u64, locals 1
    .func @right(shared: @B) -> u64, locals 1
.text
@left: execution::program::halt
@right: execution::program::halt
"#,
    )?;
    let id = module.functions[0].signature.params[0].name as usize;
    module.strings[id] = "shared".repeat(4096);
    let mut bytes = image(&module)?;
    assert_eq!(load(&bytes)?, module);

    let offset = bytes.windows(6).position(|s| s == b"shared").unwrap();
    bytes[offset] = b' ';
    assert!(load(&bytes).is_err());
    module.strings[id].replace_range(..1, " ");
    assert!(image(&module).is_err());
    Ok(())
}

#[test]
fn names_and_literal_data_have_different_rules() -> Result<()> {
    let mut module = source("sst v3\n.section main\n.text\n@ok: execution::program::halt\n")?;
    module.strings.push("literal with spaces\0".to_owned());
    assert_eq!(load(&image(&module)?)?, module);
    module.symbols[0].name = "two names".to_owned();
    assert!(image(&module).is_err());
    Ok(())
}
