// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use crate::ScalarType;

/// An index into one section's type table. Never compare IDs across sections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct TypeId(pub u32);

/// A resolved signature, field, or array element type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TypeRef {
    Scalar(ScalarType),
    Defined(TypeId),
    StringRef,
    FunctionRef,
}

impl std::fmt::Display for TypeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl From<ScalarType> for TypeRef {
    fn from(ty: ScalarType) -> Self {
        Self::Scalar(ty)
    }
}

impl From<TypeId> for TypeRef {
    fn from(id: TypeId) -> Self {
        Self::Defined(id)
    }
}

impl std::fmt::Display for TypeRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Scalar(ty) => ty.fmt(f),
            Self::Defined(TypeId(id)) => write!(f, "#{id}"),
            Self::StringRef => f.write_str("str"),
            Self::FunctionRef => f.write_str("fn"),
        }
    }
}

use crate::instruction::{FromBytes, OpCode, WriteBytes};

impl FromBytes for TypeId {
    fn from_bytes<R: std::io::Read>(bytes: &mut R) -> eyre::Result<Self> {
        Ok(Self(u32::from_bytes(bytes)?))
    }
}

impl WriteBytes for TypeId {
    fn write_bytes<W: std::io::Write>(&self, io: &mut W) -> eyre::Result<()> {
        self.0.write_bytes(io)
    }
}

impl OpCode for TypeId {
    fn width() -> u32 {
        u32::width()
    }
    fn opcode(&self) -> u8 {
        self.0.opcode()
    }
}

// Keep scalar and handle tags stable. Never interpret the legacy struct
// ordinal (0x0b) or recursive array prefix (0x0c) as a unified ID.
const STRING: u8 = 0x01;
const FUNCTION: u8 = 0x07;
const DEFINED: u8 = 0x0d;

impl FromBytes for TypeRef {
    fn from_bytes<R: std::io::Read>(bytes: &mut R) -> eyre::Result<Self> {
        let mut tag = [0];
        bytes.read_exact(&mut tag)?;
        Ok(match tag[0] {
            STRING => Self::StringRef,
            FUNCTION => Self::FunctionRef,
            DEFINED => Self::Defined(TypeId::from_bytes(bytes)?),
            _ => Self::Scalar(ScalarType::from_bytes(&mut &tag[..])?),
        })
    }
}

impl WriteBytes for TypeRef {
    fn write_bytes<W: std::io::Write>(&self, io: &mut W) -> eyre::Result<()> {
        match self {
            Self::Scalar(ty) => ty.write_bytes(io),
            Self::StringRef => Ok(io.write_all(&[STRING])?),
            Self::FunctionRef => Ok(io.write_all(&[FUNCTION])?),
            Self::Defined(id) => {
                io.write_all(&[DEFINED])?;
                id.write_bytes(io)
            }
        }
    }
}
