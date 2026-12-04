// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Literal parser values converted into encoded runtime words.

use vihaco_abi::word::Word;

#[derive(vihaco_parser_derive::Parse, Clone, Debug, PartialEq)]
#[syntax_class(value)]
pub struct I32Literal(pub(crate) i32);

impl From<i32> for I32Literal {
    fn from(value: i32) -> Self {
        Self(value)
    }
}

impl From<I32Literal> for Word {
    fn from(value: I32Literal) -> Self {
        vihaco_abi::word::encode_i32(value.0)
    }
}

#[derive(vihaco_parser_derive::Parse, Clone, Debug, PartialEq)]
#[syntax_class(value)]
pub struct I64Literal(pub(crate) i64);

impl From<i64> for I64Literal {
    fn from(value: i64) -> Self {
        Self(value)
    }
}

impl From<I64Literal> for Word {
    fn from(value: I64Literal) -> Self {
        vihaco_abi::word::encode_i64(value.0)
    }
}

#[derive(vihaco_parser_derive::Parse, Clone, Debug, PartialEq)]
#[syntax_class(value)]
pub struct F32Literal(pub(crate) f32);

impl From<f32> for F32Literal {
    fn from(value: f32) -> Self {
        Self(value)
    }
}

impl From<F32Literal> for Word {
    fn from(value: F32Literal) -> Self {
        vihaco_abi::word::encode_f32(value.0)
    }
}

#[derive(vihaco_parser_derive::Parse, Clone, Debug, PartialEq)]
#[syntax_class(value)]
pub struct F64Literal(pub(crate) f64);

impl From<f64> for F64Literal {
    fn from(value: f64) -> Self {
        Self(value)
    }
}

impl From<F64Literal> for Word {
    fn from(value: F64Literal) -> Self {
        vihaco_abi::word::encode_f64(value.0)
    }
}
