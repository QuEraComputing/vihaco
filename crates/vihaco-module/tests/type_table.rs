// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use chumsky::Parser;
use vihaco_abi::{Lower, ScalarType, TypeId, TypeRef};
use vihaco_module::loader::MetadataLoweringContext;
use vihaco_module::module::{
    FunctionDirective, ModuleBuilder, NoInfo, ProgramDirective, ProgramHeader, TypeBody, TypeDef,
    TypeDirective, TypeExpr, TypeKind,
};
use vihaco_module::raising::header_directives;
use vihaco_parser::{Parse, Print};

fn declare(name: &str, body: TypeBody) -> ProgramDirective {
    ProgramDirective::Type(TypeDirective {
        name: name.into(),
        body,
    })
}

struct ArrayOf(TypeRef);
impl Lower<MetadataLoweringContext> for ArrayOf {
    type Runtime = TypeId;
    fn lower(self, c: &mut MetadataLoweringContext) -> eyre::Result<TypeId> {
        c.intern_array(self.0)
    }
}

#[test]
fn nominal_and_inline_arrays_have_separate_identities() -> eyre::Result<()> {
    let mut b = ModuleBuilder::new();
    b.declare(ProgramDirective::Function(FunctionDirective {
        name: "plot".into(),
        params: vec![
            ("path".into(), TypeExpr::named("Path")),
            ("points".into(), TypeExpr::named("Point").array()),
        ],
        ret: vec![TypeExpr::named("Point").array().array()],
        locals: 2,
    }));
    b.declare(declare(
        "Point",
        TypeBody::Struct(vec![("x".into(), ScalarType::F64.into())]),
    ));
    b.declare(declare("Path", TypeBody::Array(TypeExpr::named("Point"))));
    b.declare(declare("Samples", TypeBody::Array(TypeId(0).into())));
    b.label("plot")?;
    b.emit_with(|cx| cx.type_id("Path"));
    b.emit_with(|cx| cx.type_id("Samples"));
    b.emit_lowered(ArrayOf(TypeId(0).into()));
    b.emit_lowered(ArrayOf(TypeId(3).into()));
    b.emit_lowered(ArrayOf(TypeId(2).into()));
    b.emit_with(|cx| cx.intern_array(TypeId(2).into()));
    b.emit_with(|cx| {
        let inner = cx.resolve_type(&TypeId(5).into())?;
        cx.intern_array(inner)
    });
    let module = b.finish("extra")?;
    assert_eq!(module.code, [1, 2, 3, 4, 5, 5, 6].map(TypeId));
    assert_eq!(module.extra, "extra");
    assert_eq!(module.types.len(), 7);
    assert_eq!(module.types[1].kind, module.types[2].kind);
    assert_eq!(
        module.types[3],
        TypeDef {
            name: None,
            kind: TypeKind::Array(TypeId(0).into())
        }
    );
    let sig = &module.functions[0].signature;
    assert_eq!(sig.params[0].ty, TypeId(1).into());
    assert_eq!(sig.params[1].ty, TypeId(3).into());
    assert_eq!(sig.ret, [TypeRef::Defined(TypeId(4))]);
    assert!(header_directives(&module).is_ok());
    Ok(())
}

#[test]
fn forward_references_and_named_recursion_are_finite() -> eyre::Result<()> {
    let header: ProgramHeader = [
        declare(
            "Node",
            TypeBody::Struct(vec![
                ("children".into(), TypeExpr::named("Node").array()),
                ("weight".into(), TypeExpr::named("Weight")),
            ]),
        ),
        declare("Weight", TypeBody::Scalar(ScalarType::U64)),
        declare("Other", TypeBody::Struct(vec![])),
    ]
    .into_iter()
    .collect();
    let m = header.finish(NoInfo)?;
    m.validate_types()?;
    let TypeKind::Struct(fields) = &m.types[0].kind else {
        panic!()
    };
    assert_eq!(fields[0].ty, TypeId(3).into());
    assert_eq!(fields[1].ty, TypeId(1).into());
    let cx = MetadataLoweringContext::new(&m, &[])?;
    assert_eq!(cx.type_id("Other")?, TypeId(2));
    assert_eq!(cx.field_index(TypeId(0), "weight")?, 1);
    assert!(cx.struct_field_count(TypeId(1)).is_err());
    assert!(cx.struct_field_count(TypeId(3)).is_err());
    Ok(())
}

#[test]
fn invalid_declarations_keep_their_locations() {
    let header: ProgramHeader = [
        declare("T", TypeBody::Scalar(ScalarType::U32)),
        declare("T", TypeBody::Array(TypeExpr::named("Missing"))),
        declare("Bad", TypeBody::Array(TypeId(4).into())),
        declare(
            "Record",
            TypeBody::Struct(vec![
                ("x".into(), ScalarType::Bool.into()),
                ("x".into(), ScalarType::Bool.into()),
            ]),
        ),
    ]
    .into_iter()
    .collect();
    let errors = header.assemble(NoInfo).unwrap_err();
    assert_eq!(
        errors.iter().map(|e| e.directive).collect::<Vec<_>>(),
        [1, 1, 2, 3]
    );
    assert_eq!(errors[0].related.as_ref().unwrap().0, 0);
    assert!(errors[1].message.contains("Missing"));
}

#[test]
fn field_names_are_unique_by_spelling_within_each_struct() -> eyre::Result<()> {
    let mut m = ProgramHeader::new().finish(NoInfo)?;
    m.strings = ["Left", "Right", "key", "key"].map(String::from).into();
    let field = |name| vihaco_module::module::FieldInfo {
        name,
        ty: TypeRef::StringRef,
    };
    m.types = [0, 1]
        .map(|name| TypeDef {
            name: Some(name),
            kind: TypeKind::Struct(vec![field(2)]),
        })
        .into();
    m.validate_types()?;
    for other in [2, 3] {
        m.types[1].kind = TypeKind::Struct(vec![field(2), field(other)]);
        assert!(
            m.validate_types()
                .unwrap_err()
                .to_string()
                .contains("duplicate field")
        );
    }
    Ok(())
}

#[test]
fn anonymous_cycles_and_duplicate_entries_are_rejected() -> eyre::Result<()> {
    let mut m = ProgramHeader::new().finish(NoInfo)?;
    let array = |elem| TypeDef {
        name: None,
        kind: TypeKind::Array(elem),
    };
    m.types.push(array(TypeId(0).into()));
    assert!(m.validate_types().is_err());
    m.types = vec![array(ScalarType::Bool.into()); 2];
    assert!(m.validate_types().is_err());
    Ok(())
}

#[test]
fn named_struct_ids_survive_inline_arrays_and_round_trip() -> eyre::Result<()> {
    let source = [
        ".func @f(x: array array @Edge) -> @Node, locals 1",
        ".type @Node struct(edges: array @Edge)",
        ".type @Edge struct(to: @Node)",
    ];
    let mut b = ModuleBuilder::new();
    for line in source {
        b.declare(
            ProgramDirective::parser()
                .parse(line)
                .into_result()
                .unwrap(),
        );
    }
    b.label("f")?;
    b.emit(());
    let m = b.finish(NoInfo)?;
    assert_eq!(m.types.len(), 4);
    assert_eq!(m.functions[0].signature.params[0].ty, TypeId(3).into());
    let raised = header_directives(&m)?;
    assert_eq!(
        raised
            .iter()
            .map(|d| d.to_source().unwrap())
            .collect::<Vec<_>>(),
        source
    );
    let reloaded = raised
        .into_iter()
        .collect::<ProgramHeader>()
        .finish(NoInfo)?
        .into_module(m.code.clone(), m.symbols.clone())?;
    assert_eq!(reloaded, m);
    Ok(())
}

#[test]
fn long_cycle_of_named_arrays_validates_without_unfolding() -> eyre::Result<()> {
    const COUNT: usize = 10_000;
    let header: ProgramHeader = (0..COUNT)
        .map(|i| {
            declare(
                &format!("T{i}"),
                TypeBody::Array(TypeExpr::named(format!("T{}", (i + 1) % COUNT))),
            )
        })
        .collect();
    let metadata = header.finish(NoInfo)?;
    metadata.validate_types()?;
    assert_eq!(metadata.types.len(), COUNT);
    assert_eq!(
        metadata.types[COUNT - 1].kind,
        TypeKind::Array(TypeId(0).into())
    );
    Ok(())
}

#[test]
fn byte_decoding_does_not_establish_table_membership() -> eyre::Result<()> {
    use vihaco_abi::instruction::FromBytes;
    let id = TypeId::from_bytes(&mut &[1, 0, 0, 0][..])?;
    let header: ProgramHeader = [declare("Bad", TypeBody::Array(id.into()))]
        .into_iter()
        .collect();
    assert!(header.finish(NoInfo).is_err());
    Ok(())
}
