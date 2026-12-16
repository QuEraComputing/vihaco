// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use std::convert::TryFrom;

use byteorder::{LittleEndian, ReadBytesExt, WriteBytesExt};
use chumsky::{error::Simple, extra, prelude::*};
use eyre::Result;

type ScalarParseExtra<'src> = extra::Err<Simple<'src, char>>;

/// The primitive types that fit in one word. Each scalar type has a stable one-byte tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ScalarType {
    Bool = 0x02,
    I64 = 0x03,
    U32 = 0x04,
    U64 = 0x05,
    F64 = 0x06,
    I32 = 0x09,
    F32 = 0x0A,
}

impl ScalarType {
    fn spelling(self) -> &'static str {
        match self {
            Self::Bool => "bool",
            Self::I32 => "i32",
            Self::I64 => "i64",
            Self::U32 => "u32",
            Self::U64 => "u64",
            Self::F32 => "f32",
            Self::F64 => "f64",
        }
    }
}

impl std::fmt::Display for ScalarType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.spelling())
    }
}

impl vihaco_parser::Print for ScalarType {
    fn print(&self, out: &mut dyn std::fmt::Write) -> std::fmt::Result {
        out.write_str(self.spelling())
    }
}

impl<'src> vihaco_parser::Parse<'src> for ScalarType {
    fn parser() -> impl Parser<'src, &'src str, Self, ScalarParseExtra<'src>> {
        choice((
            just(Self::Bool.spelling()).to(Self::Bool),
            just(Self::I32.spelling()).to(Self::I32),
            just(Self::I64.spelling()).to(Self::I64),
            just(Self::U32.spelling()).to(Self::U32),
            just(Self::U64.spelling()).to(Self::U64),
            just(Self::F32.spelling()).to(Self::F32),
            just(Self::F64.spelling()).to(Self::F64),
        ))
    }
}

impl crate::traits::FromText for ScalarType {
    fn from_text(text: &str) -> Result<Self> {
        use vihaco_parser::Parse;
        Self::parser()
            .parse(text)
            .into_result()
            .map_err(|_| eyre::eyre!("unknown scalar type {text:?}"))
    }
}

impl crate::traits::FromBytes for ScalarType {
    fn from_bytes<R: std::io::Read>(bytes: &mut R) -> Result<Self> {
        let tag = bytes.read_u8()?;
        match tag {
            x if x == Self::Bool as u8 => Ok(Self::Bool),
            x if x == Self::I32 as u8 => Ok(Self::I32),
            x if x == Self::I64 as u8 => Ok(Self::I64),
            x if x == Self::U32 as u8 => Ok(Self::U32),
            x if x == Self::U64 as u8 => Ok(Self::U64),
            x if x == Self::F32 as u8 => Ok(Self::F32),
            x if x == Self::F64 as u8 => Ok(Self::F64),

            _ => Err(eyre::eyre!("unknown scalar tag {tag:#x}")),
        }
    }
}

impl crate::traits::WriteBytes for ScalarType {
    fn write_bytes<W: std::io::Write>(&self, io: &mut W) -> Result<()> {
        Ok(io.write_u8(*self as u8)?)
    }
}

/// A portable scalar literal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scalar {
    Bool(bool),
    I32(i32),
    I64(i64),
    U32(u32),
    U64(u64),
    F32(f32),
    F64(f64),
}

impl<'src> vihaco_parser::Parse<'src> for Scalar {
    fn parser() -> impl Parser<'src, &'src str, Self, ScalarParseExtra<'src>> {
        scalar_parser()
    }
}

/// Print a type-tagged value such as `u64 3` or `f64 -0.5`.
///
/// Finite floats print as their shortest round-tripping decimal. NaN and the
/// infinities print as `f64_bits`/`f32_bits` so the exact bit pattern
/// (including NaN payloads) survives a reparse.
impl vihaco_parser::Print for Scalar {
    fn print(&self, out: &mut dyn std::fmt::Write) -> std::fmt::Result {
        match self {
            Scalar::Bool(value) => write!(out, "bool {value}"),
            Scalar::I64(value) => write!(out, "i64 {value}"),
            Scalar::I32(value) => write!(out, "i32 {value}"),
            Scalar::U32(value) => write!(out, "u32 {value}"),
            Scalar::U64(value) => write!(out, "u64 {value}"),
            Scalar::F64(value) if value.is_finite() => write!(out, "f64 {value:?}"),
            Scalar::F64(value) => write!(out, "f64_bits {}", value.to_bits()),
            Scalar::F32(value) if value.is_finite() => write!(out, "f32 {value:?}"),
            Scalar::F32(value) => write!(out, "f32_bits {}", value.to_bits()),
        }
    }
}

impl AsRef<ScalarType> for ScalarType {
    fn as_ref(&self) -> &ScalarType {
        self
    }
}

impl Scalar {
    pub fn type_of(&self) -> ScalarType {
        match self {
            Scalar::Bool(_) => ScalarType::Bool,
            Scalar::I64(_) => ScalarType::I64,
            Scalar::I32(_) => ScalarType::I32,
            Scalar::U32(_) => ScalarType::U32,
            Scalar::U64(_) => ScalarType::U64,
            Scalar::F64(_) => ScalarType::F64,
            Scalar::F32(_) => ScalarType::F32,
        }
    }

    pub fn cast(&self, to: impl AsRef<ScalarType>) -> Result<Scalar> {
        match (self, to.as_ref()) {
            (Scalar::I64(v), ScalarType::U64) => Ok(Scalar::U64(*v as u64)),
            (Scalar::I64(v), ScalarType::F64) => Ok(Scalar::F64(*v as f64)),
            (Scalar::I32(v), ScalarType::I64) => Ok(Scalar::I64(*v as i64)),
            (Scalar::I32(v), ScalarType::U64) => Ok(Scalar::U64(*v as u64)),
            (Scalar::I32(v), ScalarType::F32) => Ok(Scalar::F32(*v as f32)),
            (Scalar::I32(v), ScalarType::F64) => Ok(Scalar::F64(*v as f64)),
            (Scalar::U32(v), ScalarType::I64) => Ok(Scalar::I64(*v as i64)),
            (Scalar::U32(v), ScalarType::U64) => Ok(Scalar::U64(*v as u64)),
            (Scalar::U32(v), ScalarType::F64) => Ok(Scalar::F64(*v as f64)),
            (Scalar::U64(v), ScalarType::I64) => Ok(Scalar::I64(*v as i64)),
            (Scalar::U64(v), ScalarType::F64) => Ok(Scalar::F64(*v as f64)),
            (Scalar::F32(v), ScalarType::F64) => Ok(Scalar::F64(*v as f64)),
            (Scalar::F64(v), ScalarType::I64) => Ok(Scalar::I64(*v as i64)),
            (Scalar::F64(v), ScalarType::U64) => Ok(Scalar::U64(*v as u64)),
            _ if self.type_of() == *to.as_ref() => Ok(*self),
            _ => Err(eyre::eyre!(
                "Cannot cast value {:?} to type {:?}",
                self,
                to.as_ref()
            )),
        }
    }
}

impl std::fmt::Display for Scalar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Scalar::Bool(b) => b.fmt(f),
            Scalar::I64(i) => i.fmt(f),
            Scalar::I32(i) => i.fmt(f),
            Scalar::U32(u) => u.fmt(f),
            Scalar::U64(u) => u.fmt(f),
            Scalar::F64(fl) => fl.fmt(f),
            Scalar::F32(fl) => fl.fmt(f),
        }
    }
}

macro_rules! impl_from_for_scalar {
    ($t:ty => $variant:ident) => {
        impl From<$t> for Scalar {
            fn from(v: $t) -> Self {
                Scalar::$variant(v)
            }
        }
    };
}

impl_from_for_scalar!(bool => Bool);
impl_from_for_scalar!(i64 => I64);
impl_from_for_scalar!(i32 => I32);
impl_from_for_scalar!(u32 => U32);
impl_from_for_scalar!(u64 => U64);
impl_from_for_scalar!(f64 => F64);
impl_from_for_scalar!(f32 => F32);

macro_rules! impl_try_from_for_rust {
    ($variant:ident => $t:ty) => {
        impl TryFrom<Scalar> for $t {
            type Error = eyre::Report;
            fn try_from(v: Scalar) -> Result<Self, Self::Error> {
                if let Scalar::$variant(v) = v {
                    Ok(v)
                } else {
                    Err(eyre::eyre!("Cannot convert {:?} to {}", v, stringify!($t)))
                }
            }
        }
    };
}

impl_try_from_for_rust!(Bool => bool);
impl_try_from_for_rust!(I64 => i64);
impl_try_from_for_rust!(I32 => i32);
impl_try_from_for_rust!(U32 => u32);
impl_try_from_for_rust!(U64 => u64);
impl_try_from_for_rust!(F64 => f64);
impl_try_from_for_rust!(F32 => f32);

impl crate::traits::FromBytes for Scalar {
    fn from_bytes<R: std::io::Read>(bytes: &mut R) -> Result<Self> {
        Ok(match ScalarType::from_bytes(bytes)? {
            ScalarType::Bool => Self::Bool(bytes.read_u8()? != 0),
            ScalarType::I32 => Self::I32(bytes.read_i32::<LittleEndian>()?),
            ScalarType::I64 => Self::I64(bytes.read_i64::<LittleEndian>()?),
            ScalarType::U32 => Self::U32(bytes.read_u32::<LittleEndian>()?),
            ScalarType::U64 => Self::U64(bytes.read_u64::<LittleEndian>()?),
            ScalarType::F32 => Self::F32(bytes.read_f32::<LittleEndian>()?),
            ScalarType::F64 => Self::F64(bytes.read_f64::<LittleEndian>()?),
        })
    }
}

impl crate::traits::WriteBytes for Scalar {
    fn write_bytes<W: std::io::Write>(&self, io: &mut W) -> Result<()> {
        self.type_of().write_bytes(io)?;
        match *self {
            Self::Bool(b) => io.write_u8(u8::from(b))?,
            Self::I32(v) => io.write_i32::<LittleEndian>(v)?,
            Self::I64(v) => io.write_i64::<LittleEndian>(v)?,
            Self::U32(v) => io.write_u32::<LittleEndian>(v)?,
            Self::U64(v) => io.write_u64::<LittleEndian>(v)?,
            Self::F32(v) => io.write_f32::<LittleEndian>(v)?,
            Self::F64(v) => io.write_f64::<LittleEndian>(v)?,
        }
        Ok(())
    }
}
impl crate::traits::FromText for Scalar {
    fn from_text(text: &str) -> eyre::Result<Self>
    where
        Self: Sized,
    {
        scalar_parser()
            .then_ignore(end())
            .parse(text)
            .into_result()
            .map_err(|errors| eyre::eyre!("invalid scalar {text:?}: {errors:?}"))
    }
}

fn scalar_parser<'src>() -> impl Parser<'src, &'src str, Scalar, ScalarParseExtra<'src>> + Clone {
    let bits = just("f64_bits")
        .then_ignore(text::whitespace().at_least(1))
        .ignore_then(scalar_text::<u64>())
        .map(|bits| Scalar::F64(f64::from_bits(bits)))
        .or(just("f32_bits")
            .then_ignore(text::whitespace().at_least(1))
            .ignore_then(scalar_text::<u32>())
            .map(|bits| Scalar::F32(f32::from_bits(bits))));

    let ws = one_of(" \t").repeated().at_least(1).ignored();
    choice((
        bits,
        just("bool")
            .ignore_then(ws)
            .ignore_then(choice((just("true").to(true), just("false").to(false))))
            .map(Scalar::Bool),
        just("i64")
            .ignore_then(ws)
            .ignore_then(scalar_text::<i64>())
            .map(Scalar::I64),
        just("i32")
            .ignore_then(ws)
            .ignore_then(scalar_text::<i32>())
            .map(Scalar::I32),
        just("u32")
            .ignore_then(ws)
            .ignore_then(scalar_text::<u32>())
            .map(Scalar::U32),
        just("u64")
            .ignore_then(ws)
            .ignore_then(scalar_text::<u64>())
            .map(Scalar::U64),
        just("f64")
            .ignore_then(ws)
            .ignore_then(scalar_text::<f64>())
            .map(Scalar::F64),
        just("f32")
            .ignore_then(ws)
            .ignore_then(scalar_text::<f32>())
            .map(Scalar::F32),
    ))
}

pub(super) fn scalar_text<'src, T>()
-> impl Parser<'src, &'src str, T, ScalarParseExtra<'src>> + Clone
where
    T: std::str::FromStr,
{
    any()
        .filter(|ch: &char| !ch.is_whitespace() && !",;{}[]()/".contains(*ch))
        .repeated()
        .at_least(1)
        .to_slice()
        .try_map(|text: &str, span| text.parse::<T>().map_err(|_| Simple::new(None, span)))
}
