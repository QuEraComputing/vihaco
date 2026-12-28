// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use std::convert::TryFrom;

use vihaco_abi::instruction::{FromBytes, OpCode, WriteBytes};
use vihaco_abi::traits::FromText;
use vihaco_abi::{Scalar, ScalarType, TypeId, TypeRef};

fn encoded<T>(value: &T) -> Vec<u8>
where
    T: WriteBytes,
{
    let mut bytes = Vec::new();
    value.write_bytes(&mut bytes).unwrap();
    bytes
}

#[test]
fn new_values_have_types_and_rust_conversions() {
    let values = [Scalar::from(-7_i32), Scalar::from(1.5_f32)];
    assert_eq!(values[0].type_of(), ScalarType::I32);
    assert_eq!(values[1].type_of(), ScalarType::F32);
    assert_eq!(i32::try_from(values[0]).unwrap(), -7);
    assert_eq!(f32::try_from(values[1]).unwrap(), 1.5);
    assert_eq!(
        Scalar::I32(-7).cast(ScalarType::I64).unwrap(),
        Scalar::I64(-7)
    );
    assert_eq!(
        Scalar::F32(1.5).cast(ScalarType::F64).unwrap(),
        Scalar::F64(1.5)
    );
}

#[test]
fn new_values_round_trip_through_binary_encoding() {
    let value = Scalar::I32(i32::MIN);
    let bytes = encoded(&value);
    let decoded = Scalar::from_bytes(&mut std::io::Cursor::new(bytes)).unwrap();
    assert_eq!(decoded, value);

    let value = Scalar::F32(f32::from_bits(0x7fc0_1234));
    let bytes = encoded(&value);
    let decoded = Scalar::from_bytes(&mut std::io::Cursor::new(bytes)).unwrap();
    assert!(matches!(decoded, Scalar::F32(value) if value.to_bits() == 0x7fc0_1234));

    assert_eq!(encoded(&ScalarType::I32), vec![0x09]);
    assert_eq!(encoded(&ScalarType::F32), vec![0x0A]);
}

#[test]
fn new_values_parse_and_display() {
    assert_eq!(ScalarType::from_text("i32").unwrap(), ScalarType::I32);
    assert_eq!(ScalarType::from_text("f32").unwrap(), ScalarType::F32);
    assert_eq!(Scalar::from_text("i32 -7").unwrap(), Scalar::I32(-7));
    assert_eq!(Scalar::from_text("f32 1.5").unwrap(), Scalar::F32(1.5));
    assert_eq!(ScalarType::I32.to_string(), "i32");
    assert_eq!(ScalarType::F32.to_string(), "f32");
}

#[test]
fn reference_tags_and_id_widths() {
    let id = TypeId(0x12345678);
    assert_eq!(TypeId::width(), 4);
    assert_eq!(encoded(&id), [0x78, 0x56, 0x34, 0x12]);
    let cases = [
        (TypeRef::StringRef, vec![1]),
        (TypeRef::FunctionRef, vec![7]),
        (TypeRef::Defined(id), vec![0x0d, 0x78, 0x56, 0x34, 0x12]),
    ];
    for (ty, bytes) in cases {
        assert_eq!(encoded(&ty), bytes);
        assert_eq!(TypeRef::from_bytes(&mut bytes.as_slice()).unwrap(), ty);
        for n in 0..bytes.len() {
            assert!(TypeRef::from_bytes(&mut &bytes[..n]).is_err());
        }
    }
    for tag in [0, 8, 11, 12, 14, 255] {
        assert!(TypeRef::from_bytes(&mut &[tag, 0, 0, 0, 0][..]).is_err());
    }
    for (ty, tag) in [
        (ScalarType::Bool, 2),
        (ScalarType::I64, 3),
        (ScalarType::U32, 4),
        (ScalarType::U64, 5),
        (ScalarType::F64, 6),
        (ScalarType::I32, 9),
        (ScalarType::F32, 10),
    ] {
        let reference = TypeRef::Scalar(ty);
        assert_eq!(encoded(&reference), [tag]);
        assert_eq!(TypeRef::from_bytes(&mut &[tag][..]).unwrap(), reference);
    }
}

#[test]
fn scalar_instruction_traits_use_narrow_widths() {
    assert_eq!(i32::width(), 4);
    assert_eq!(f32::width(), 4);
    assert_eq!(encoded(&1.0_f32), 1.0_f32.to_le_bytes());
    assert_eq!(encoded(&-7_i32), (-7_i32).to_le_bytes());
}

/// Bitwise equality, so NaN payloads and signed zeros are compared exactly.
fn same_value(left: Scalar, right: Scalar) -> bool {
    match (left, right) {
        (Scalar::F64(l), Scalar::F64(r)) => l.to_bits() == r.to_bits(),
        (Scalar::F32(l), Scalar::F32(r)) => l.to_bits() == r.to_bits(),
        (l, r) => l == r,
    }
}

fn reparse_value(value: Scalar) -> (String, Scalar) {
    use chumsky::Parser as _;
    use vihaco_parser::{Parse, Print};
    let source = value.to_source().unwrap();
    let parsed = Scalar::parser()
        .parse(source.as_str())
        .into_result()
        .unwrap();
    (source, parsed)
}

#[test]
fn values_print_as_source_that_reparses_bitwise() {
    let values = [
        Scalar::Bool(true),
        Scalar::Bool(false),
        Scalar::I64(i64::MIN),
        Scalar::I64(-1),
        Scalar::I32(i32::MIN),
        Scalar::U32(u32::MAX),
        Scalar::U64(u64::MAX),
        Scalar::F64(-0.0),
        Scalar::F64(1.5),
        Scalar::F64(-1.9999999999998004e-6),
        Scalar::F64(1e300),
        Scalar::F64(f64::INFINITY),
        Scalar::F64(f64::NEG_INFINITY),
        Scalar::F64(f64::from_bits(0x7ff8_0000_dead_beef)),
        Scalar::F32(-0.0),
        Scalar::F32(3.25e-12),
        Scalar::F32(f32::INFINITY),
        Scalar::F32(f32::from_bits(0x7fc0_1234)),
    ];
    for value in values {
        let bytes = encoded(&value);
        assert_eq!(encoded(&value.type_of()), [bytes[0]]);
        assert!(same_value(
            value,
            Scalar::from_bytes(&mut bytes.as_slice()).unwrap()
        ));
        assert!(Scalar::from_bytes(&mut &bytes[..bytes.len() - 1]).is_err());
        assert_eq!(
            ScalarType::from_text(&value.type_of().to_string()).unwrap(),
            value.type_of()
        );
        let (source, parsed) = reparse_value(value);
        assert!(same_value(value, parsed), "{source}: {parsed:?}");
        assert!(!source.contains("  ") && source.trim() == source);
    }
    assert_eq!(reparse_value(Scalar::U64(3)).0, "u64 3");
    assert_eq!(reparse_value(Scalar::F64(-0.5)).0, "f64 -0.5");
    assert_eq!(
        reparse_value(Scalar::F32(f32::from_bits(0x7fc0_1234))).0,
        format!("f32_bits {}", 0x7fc0_1234_u32)
    );
}

#[test]
fn types_print_their_canonical_spelling() {
    use chumsky::Parser as _;
    use vihaco_parser::{Parse, Print};
    let types = [
        (ScalarType::Bool, "bool"),
        (ScalarType::I64, "i64"),
        (ScalarType::I32, "i32"),
        (ScalarType::U32, "u32"),
        (ScalarType::U64, "u64"),
        (ScalarType::F64, "f64"),
        (ScalarType::F32, "f32"),
    ];
    for (ty, spelling) in types {
        assert_eq!(ty.to_source().unwrap(), spelling);
        assert_eq!(ScalarType::parser().parse(spelling).into_result(), Ok(ty));
    }
}

#[test]
fn scalars_reject_non_scalar_tags_and_literals() {
    for tag in [0, 1, 7, 8, 11, 12, 255] {
        assert!(ScalarType::from_bytes(&mut &[tag][..]).is_err());
    }
    for text in ["undefined", "str 3", "fn 0", "heap 1"] {
        assert!(Scalar::from_text(text).is_err());
    }
}
