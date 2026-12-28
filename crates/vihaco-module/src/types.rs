// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use std::collections::{HashMap, HashSet};

use eyre::{Result, ensure, eyre};
use vihaco_abi::{ScalarType, Type, TypeId, TypeRef};
use vihaco_parser::Print;

use crate::module::FieldInfo;

/// Named entries are nominal. Only inline arrays have no name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeDef {
    /// String table index, if declared.
    pub name: Option<u32>,
    pub kind: TypeKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypeKind {
    Scalar(ScalarType),
    Struct(Vec<FieldInfo>),
    Array(TypeRef),
}

/// A declaration before the section's names have been resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeDirective {
    pub name: String,
    pub body: TypeBody,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypeBody {
    Scalar(ScalarType),
    Struct(Vec<(String, TypeExpr)>),
    Array(TypeExpr),
}

/// A symbolic or indexed type with zero or more inline array constructors.
/// The flat representation bounds the stack usage of parsing and dropping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeExpr {
    base: Base,
    depth: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Base {
    Name(String),
    Resolved(TypeRef),
    // SST v2's struct N must identify a struct, even in mixed Rust headers.
    Struct(u32),
}

impl From<ScalarType> for TypeExpr {
    fn from(ty: ScalarType) -> Self {
        Self::from(TypeRef::Scalar(ty))
    }
}

impl From<TypeId> for TypeExpr {
    fn from(id: TypeId) -> Self {
        Self::from(TypeRef::Defined(id))
    }
}

impl From<TypeRef> for TypeExpr {
    fn from(ty: TypeRef) -> Self {
        Self {
            base: Base::Resolved(ty),
            depth: 0,
        }
    }
}

impl TypeExpr {
    /// Reference a declaration by name, without the leading @.
    pub fn named(name: impl Into<String>) -> Self {
        Self {
            base: Base::Name(name.into()),
            depth: 0,
        }
    }

    /// The structural array of this element type.
    #[must_use]
    pub fn array(mut self) -> Self {
        self.depth += 1;
        self
    }

    pub(crate) fn resolve(
        &self,
        names: &HashMap<String, TypeId>,
        is_struct: impl Fn(u32) -> bool,
        arrays: &mut ArrayInterner,
    ) -> Result<TypeRef> {
        let mut ty = match &self.base {
            Base::Name(name) => TypeRef::Defined(
                *names
                    .get(name)
                    .ok_or_else(|| eyre!("undefined type `@{name}`"))?,
            ),
            Base::Struct(id) => {
                ensure!(
                    is_struct(*id),
                    "struct {id} does not name a declared struct"
                );
                TypeRef::Defined(TypeId(*id))
            }
            Base::Resolved(ty) => {
                check_ref(*ty, arrays.len())?;
                *ty
            }
        };
        for _ in 0..self.depth {
            ty = TypeRef::Defined(arrays.intern(ty)?);
        }
        Ok(ty)
    }
}

/// Intern only structural arrays. Named arrays never enter this index.
#[derive(Debug)]
pub(crate) struct ArrayInterner {
    offset: usize,
    index: HashMap<TypeRef, TypeId>,
    added: Vec<TypeDef>,
}

impl ArrayInterner {
    pub(crate) fn new(offset: usize) -> Self {
        Self {
            offset,
            index: HashMap::new(),
            added: Vec::new(),
        }
    }

    pub(crate) fn seeded(types: &[TypeDef]) -> Result<Self> {
        let mut arrays = Self::new(types.len());
        for (i, def) in types.iter().enumerate() {
            if let TypeDef {
                name: None,
                kind: TypeKind::Array(elem),
            } = def
            {
                arrays.index.insert(*elem, TypeId(u32::try_from(i)?));
            }
        }
        Ok(arrays)
    }

    fn len(&self) -> usize {
        self.offset + self.added.len()
    }

    pub(crate) fn intern(&mut self, elem: TypeRef) -> Result<TypeId> {
        let len = self.len();
        check_ref(elem, len)?;
        if let Some(id) = self.index.get(&elem) {
            return Ok(*id);
        }
        let id = TypeId(u32::try_from(len)?);
        self.index.insert(elem, id);
        self.added.push(TypeDef {
            name: None,
            kind: TypeKind::Array(elem),
        });
        Ok(id)
    }

    pub(crate) fn finish(self) -> Vec<TypeDef> {
        self.added
    }
}

pub(crate) fn check_ref(ty: TypeRef, len: usize) -> Result<()> {
    if let TypeRef::Defined(TypeId(id)) = ty {
        ensure!(
            (id as usize) < len,
            "type index {id} is outside table of length {len}"
        );
    }
    Ok(())
}

/// Anonymous entries follow all declarations and refer only to earlier IDs.
/// This admits recursion through named declarations without following cycles.
pub(crate) fn validate_table(types: &[TypeDef], strings: &[String]) -> Result<()> {
    let mut names = HashSet::new();
    let mut arrays = HashSet::new();
    for (i, def) in types.iter().enumerate() {
        u32::try_from(i)?;
        let string = |id: u32| {
            strings
                .get(id as usize)
                .ok_or_else(|| eyre!("types[{i}]: invalid string index {id}"))
        };
        if let Some(name) = def.name {
            ensure!(
                arrays.is_empty(),
                "types[{i}]: declaration follows an anonymous array"
            );
            let name = string(name)?;
            ensure!(names.insert(name), "duplicate type `@{name}`");
        } else {
            let TypeKind::Array(elem) = def.kind else {
                eyre::bail!("types[{i}]: only arrays may be anonymous");
            };
            ensure!(arrays.insert(elem), "types[{i}]: duplicate anonymous array");
        }
        match &def.kind {
            TypeKind::Scalar(_) => {}
            TypeKind::Array(elem) => {
                let limit = if def.name.is_some() { types.len() } else { i };
                check_ref(*elem, limit)?;
            }
            TypeKind::Struct(fields) => {
                u32::try_from(fields.len())?;
                let mut seen = HashSet::new();
                for field in fields {
                    let name = string(field.name)?;
                    ensure!(seen.insert(name), "types[{i}]: duplicate field `{name}`");
                    check_ref(field.ty, types.len())?;
                }
            }
        }
    }
    Ok(())
}

// SST v2 adapter. The runtime CPU dialect still uses Type for element operands.
impl From<Type> for TypeExpr {
    fn from(mut ty: Type) -> Self {
        let mut depth = 0;
        while let Type::Array(inner) = ty {
            depth += 1;
            ty = *inner;
        }
        let base = match ty {
            Type::Struct(i) => Base::Struct(i),
            Type::Array(_) => unreachable!(),
            Type::Undefined => Base::Resolved(TypeRef::Undefined),
            Type::HeapRef => Base::Resolved(TypeRef::HeapRef),
            Type::String => Base::Resolved(TypeRef::StringRef),
            Type::FunctionRef => Base::Resolved(TypeRef::FunctionRef),
            Type::Bool => Base::Resolved(ScalarType::Bool.into()),
            Type::I32 => Base::Resolved(ScalarType::I32.into()),
            Type::I64 => Base::Resolved(ScalarType::I64.into()),
            Type::U32 => Base::Resolved(ScalarType::U32.into()),
            Type::U64 => Base::Resolved(ScalarType::U64.into()),
            Type::F32 => Base::Resolved(ScalarType::F32.into()),
            Type::F64 => Base::Resolved(ScalarType::F64.into()),
        };
        Self { base, depth }
    }
}

impl Print for TypeExpr {
    fn print(&self, out: &mut dyn std::fmt::Write) -> std::fmt::Result {
        if self.depth > Type::MAX_ARRAY_DEPTH {
            return Err(std::fmt::Error);
        }
        for _ in 0..self.depth {
            out.write_str("array ")?;
        }
        match self.base {
            Base::Struct(id) => write!(out, "struct {id}"),
            Base::Name(_) | Base::Resolved(TypeRef::Defined(_)) => Err(std::fmt::Error),
            Base::Resolved(ty) => write!(out, "{ty}"),
        }
    }
}

/// Recover an SST v2 operand, failing if it would lose nominal identity.
pub fn v2_type(mut ty: TypeRef, types: &[TypeDef]) -> Result<TypeExpr> {
    let mut depth = 0;
    let base = loop {
        let TypeRef::Defined(TypeId(id)) = ty else {
            break Base::Resolved(ty);
        };
        match types
            .get(id as usize)
            .ok_or_else(|| eyre!("unknown type {id}"))?
        {
            TypeDef {
                name: Some(_),
                kind: TypeKind::Struct(_),
            } => break Base::Struct(id),
            TypeDef {
                name: None,
                kind: TypeKind::Array(elem),
            } => {
                depth += 1;
                ensure!(
                    depth <= Type::MAX_ARRAY_DEPTH,
                    "array exceeds SST v2 nesting limit"
                );
                ty = *elem;
            }
            _ => return Err(eyre!("SST v2 cannot represent type {id}")),
        }
    };
    Ok(TypeExpr { base, depth })
}
