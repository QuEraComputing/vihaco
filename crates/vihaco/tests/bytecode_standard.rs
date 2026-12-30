// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Exercise every standard leaf with independently specified bytes.
use vihaco::{
    Execute, HasInstructionSet, SSTFile, TypeId, TypeRef,
    bytecode::{Directory, Encoded, Machine, assemble},
    component, composite,
    eyre::Result,
    loader::MetadataLoweringContext,
    module::{FieldInfo, LocalModule, NoInfo, ProgramDirective, ProgramHeader, TypeDef, TypeKind},
    syntax::{HeaderDeclarations, ParsedModule, lower_code_with_metadata},
};
use vihaco_stdlib::debugger::dialect::debug;

#[component]
#[instructions { debug }]
struct Trace;

impl Execute<debug::Breakpoint> for Trace {
    type Message = ();
    type Effect = ();
    type Error = std::convert::Infallible;
    fn execute(&mut self, _: &debug::Breakpoint, _: ()) -> Result<(), Self::Error> {
        Ok(())
    }
}

#[composite]
struct Hardware {
    #[device(0)]
    execution: vihaco_stdlib::ExecutionState,
    #[device(9)]
    cpu: vihaco_cpu::CPU,
    #[device(255)]
    trace: Trace,
}

#[test]
fn every_standard_record() -> Result<()> {
    let types = vec![
        TypeDef {
            name: Some(0),
            kind: TypeKind::Struct(vec![FieldInfo {
                name: 1,
                ty: TypeRef::StringRef,
            }]),
        },
        TypeDef {
            name: None,
            kind: TypeKind::Array(TypeRef::Defined(TypeId(0))),
        },
    ];
    let mut records = Vec::new();
    let mut code = Vec::new();
    for line in include_str!("fixtures/catalog.tsv").lines().skip(1) {
        let row: [&str; 4] = line.split('\t').collect::<Vec<_>>().try_into().unwrap();
        let device = match row[0] {
            "program" => 0,
            "cpu" => 9,
            "debug" => 255,
            _ => unreachable!(),
        };
        let mut bytes = vec![device, 0, u8::from_str_radix(row[1], 16)?];
        let route = &Hardware::ROUTES[records.len()];
        assert_eq!(route.key, bytes);
        assert_eq!(route.mnemonic, row[2]);
        for (i, arg) in row[3].split_whitespace().enumerate() {
            match arg {
                "-" => (),
                "array:u32" => bytes.extend(1u32.to_le_bytes()),
                "struct:u32" | "field:u32" => bytes.extend(0u32.to_le_bytes()),
                "value:bool" => bytes.push(1),
                "value:f64" | "value:u64" | "value:i64" => {
                    bytes.extend(0xfff8000012345678u64.to_le_bytes())
                }
                _ => bytes.extend((0xffc00042u32 + i as u32).to_le_bytes()),
            }
        }
        let op = Hardware::parse(&bytes, &types)?;
        let mut encoded = Vec::new();
        Hardware::emit(&op, &types, &mut encoded)?;
        assert_eq!(encoded, bytes, "{line}");
        for end in 0..bytes.len() {
            assert!(
                Hardware::parse(&bytes[..end], &types).is_err(),
                "{line}, length {end}"
            );
        }
        encoded.push(0);
        assert!(
            Hardware::parse(&encoded, &types).is_err(),
            "{line}, overlong"
        );
        records.push(bytes);
        code.push(op);
    }
    assert_eq!(records.len(), 143);
    assert_eq!(Hardware::ROUTES.len(), records.len());
    assert!(Hardware::parse(&[0, 0, 27, 2], &types).is_err());
    assert!(Hardware::parse(&[9, 0, 1, 0, 0, 0, 0], &types).is_err());
    assert!(Hardware::parse(&[9, 0, 109, 0, 0, 0, 0, 1, 0, 0, 0], &types).is_err());
    assert!(Hardware::parse(&[9, 0, 111, 1, 0, 0, 0], &types).is_err());
    let module = LocalModule {
        types,
        strings: vec!["Record".into(), "key".into()],
        code,
        ..Default::default()
    };
    let data = assemble(vec![Encoded::new::<Hardware>("all", &module)?])?;
    let dir = Directory::open(&data)?;
    let section = dir.select("all")?;
    for (pc, bytes) in records.iter().enumerate() {
        assert_eq!(section.record(pc)?, bytes);
    }
    assert_eq!(section.load::<Hardware>()?, module);
    Ok(())
}

#[test]
fn lowered_operands_retain_table_identity() -> Result<()> {
    let file = SSTFile::from_text(
        r#"sst v3
.section mixed
.header
    .type @Pair struct(a: u32, b: u32)
    .type @Pairs array @Pair
    .func @helper() -> u64, locals 0
    .func @main() -> u64, locals 0
    .entry @main
.text
@main:
    execution::program::const_string "pulse"
    execution::program::const_fn_ref @helper
    execution::program::call 0, @helper
    cpu::cpu::array_new @Pairs, 0
    cpu::cpu::array_get array @Pair
    cpu::cpu::struct_new @Pair
    trace::debug::breakpoint
@helper:
    execution::program::const_i32 -1
    execution::program::ret 1
"#,
    )?;
    let p = ParsedModule::<
        <Hardware as HasInstructionSet>::Syntax,
        HeaderDeclarations<ProgramDirective>,
    >::parse_section(file.section("mixed").unwrap())?;
    let mut md = ProgramHeader::from_iter(p.header).finish(NoInfo)?;
    let mut cx = MetadataLoweringContext::new(&md, &p.symbols)?;
    let code = lower_code_with_metadata(p.code, &p.symbols, &md, &mut cx)?;
    cx.finish(&mut md);
    let module = md.into_module(code, p.symbols)?;
    let data = assemble(vec![Encoded::new::<Hardware>("mixed", &module)?])?;
    let dir = Directory::open(&data)?;
    let s = dir.select("mixed")?;
    assert_eq!(s.record(1)?, [0, 0, 29, 0, 0, 0, 0]);
    assert_eq!(s.record(2)?, [0, 0, 4, 0, 0, 0, 0, 7, 0, 0, 0]);
    assert_eq!(s.record(3)?, [9, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(s.record(4)?, [9, 0, 1, 2, 0, 0, 0]);
    assert_eq!(s.record(6)?, [255, 0, 0]);
    assert_eq!(s.record(7)?, [0, 0, 21, 255, 255, 255, 255]);
    assert_eq!(s.load::<Hardware>()?, module);
    Ok(())
}
