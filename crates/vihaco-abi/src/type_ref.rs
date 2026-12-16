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
    /// Legacy untyped heap reference from SST v2.
    HeapRef,
    /// Legacy placeholder from SST v2.
    Undefined,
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
            Self::HeapRef => f.write_str("heap"),
            Self::Undefined => f.write_str("undefined"),
        }
    }
}
