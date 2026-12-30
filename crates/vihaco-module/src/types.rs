// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use std::collections::{HashMap, HashSet};

use chumsky::{error::Simple, extra, prelude::*};
use eyre::{Result, ensure, eyre};
use vihaco_abi::{ScalarType, TypeId, TypeRef};
use vihaco_parser::{Parse, Print};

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

    pub(crate) fn is_named(&self) -> bool {
        matches!(self.base, Base::Name(_))
    }

    pub(crate) fn resolve(
        &self,
        names: &HashMap<String, TypeId>,
        arrays: &mut ArrayInterner,
    ) -> Result<TypeRef> {
        let mut ty = match &self.base {
            Base::Name(name) => TypeRef::Defined(
                *names
                    .get(name)
                    .ok_or_else(|| eyre!("undefined type `@{name}`"))?,
            ),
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

    pub(crate) fn is_new(&self, id: TypeId) -> bool {
        (self.offset..self.len()).contains(&(id.0 as usize))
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
    // Hash each field spelling once per string ID, even across structs.
    // Hand-built modules may use different IDs for the same spelling.
    let mut field_ids = HashMap::new();
    let mut canonical_ids = HashMap::new();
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
                    let id = *field_ids
                        .entry(field.name)
                        .or_insert_with(|| *canonical_ids.entry(name).or_insert(field.name));
                    ensure!(seen.insert(id), "types[{i}]: duplicate field `{name}`");
                    check_ref(field.ty, types.len())?;
                }
            }
        }
    }
    Ok(())
}

impl<'src> Parse<'src> for TypeExpr {
    fn parser() -> impl Parser<'src, &'src str, Self, extra::Err<Simple<'src, char>>> {
        let prefixes = just("array")
            .then(text::whitespace().at_least(1))
            .repeated()
            .count();
        let base = choice((
            just('@').ignore_then(crate::names::name()).map(Self::named),
            ScalarType::parser().map(Self::from),
            just("str").to(Self::from(TypeRef::StringRef)),
            just("fn").to(Self::from(TypeRef::FunctionRef)),
        ));
        prefixes.then(base).try_map(|(depth, mut expr), span| {
            if depth > Self::MAX_ARRAY_DEPTH {
                return Err(Simple::new(None, span));
            }
            expr.depth = depth;
            Ok(expr)
        })
    }
}
impl TypeExpr {
    pub const MAX_ARRAY_DEPTH: usize = 32;
    /// Explain a failed type parse as too-deep nesting, if it is one.
    ///
    /// The type parsers reject a type nested past [`TypeExpr::MAX_ARRAY_DEPTH`]
    /// with a position-only parse error, which reads like truncated input.
    /// Pass the source text and the start offset of a parse error's span: if
    /// the text there is a run of more than `MAX_ARRAY_DEPTH` `array`
    /// prefixes, this returns the message to report instead.
    ///
    /// ```
    /// # use vihaco_module::module::TypeExpr;
    /// let text = format!("{}i64", "array ".repeat(40));
    /// assert_eq!(
    ///     TypeExpr::nesting_error_at(&text, 0).unwrap(),
    ///     "array type nested 40 levels deep; at most 32 are allowed",
    /// );
    /// assert_eq!(TypeExpr::nesting_error_at("array array i64", 0), None);
    /// ```
    pub fn nesting_error_at(text: &str, start: usize) -> Option<String> {
        let mut rest = text.get(start..)?.trim_start();
        let mut depth = 0usize;
        while let Some(after) = rest.strip_prefix("array") {
            let trimmed = after.trim_start();
            if trimmed.len() == after.len() {
                break;
            }
            depth += 1;
            rest = trimmed;
        }
        (depth > Self::MAX_ARRAY_DEPTH).then(|| Self::nesting_message(depth))
    }

    /// Explain a failed type parse as too-deep nesting, wherever it is.
    ///
    /// Like [`TypeExpr::nesting_error_at`], but scans the whole `text` for a run
    /// of more than [`TypeExpr::MAX_ARRAY_DEPTH`] `array` prefixes instead of
    /// looking only where a parse error starts. Use it as the fallback when
    /// the parser reports the error at an enclosing token, such as the `(` of a
    /// return list. Quoted strings and line comments are skipped.
    ///
    /// ```
    /// # use vihaco_module::module::TypeExpr;
    /// let text = format!("fn @main() -> (u64, {}i64) {{ }}", "array ".repeat(33));
    /// assert_eq!(
    ///     TypeExpr::nesting_error_in(&text).unwrap(),
    ///     "array type nested 33 levels deep; at most 32 are allowed",
    /// );
    /// assert_eq!(TypeExpr::nesting_error_in("(array array i64, array i64)"), None);
    /// ```
    pub fn nesting_error_in(text: &str) -> Option<String> {
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let (mut run, mut deepest) = (0usize, 0usize);
        let mut rest = text;
        while let Some(first) = rest.chars().next() {
            if let Some(quoted) = rest.strip_prefix('"') {
                let mut chars = quoted.chars();
                let mut escaped = false;
                for c in chars.by_ref() {
                    if c == '\n' || (c == '"' && !escaped) {
                        break;
                    }
                    escaped = c == '\\' && !escaped;
                }
                rest = chars.as_str();
                run = 0;
                continue;
            }
            if first == ';' {
                rest = rest.split_once('\n').map_or("", |(_, after)| after);
                run = 0;
                continue;
            }
            let word_len = rest.find(|c: char| !is_word(c)).unwrap_or(rest.len());
            if word_len == 0 {
                // Whitespace keeps a run of prefixes going; punctuation ends it.
                if !first.is_whitespace() {
                    run = 0;
                }
                rest = &rest[first.len_utf8()..];
                continue;
            }
            let (word, after) = rest.split_at(word_len);
            if word == "array" && after.starts_with(char::is_whitespace) {
                run += 1;
                deepest = deepest.max(run);
            } else {
                run = 0;
            }
            rest = after;
        }
        (deepest > Self::MAX_ARRAY_DEPTH).then(|| Self::nesting_message(deepest))
    }

    fn nesting_message(depth: usize) -> String {
        format!(
            "array type nested {depth} levels deep; at most {} are allowed",
            Self::MAX_ARRAY_DEPTH
        )
    }
}
impl Print for TypeExpr {
    fn print(&self, out: &mut dyn std::fmt::Write) -> std::fmt::Result {
        if self.depth > Self::MAX_ARRAY_DEPTH {
            return Err(std::fmt::Error);
        }
        for _ in 0..self.depth {
            out.write_str("array ")?;
        }
        match &self.base {
            Base::Name(name) => {
                out.write_str("@")?;
                crate::names::print_name(name, out)
            }
            Base::Resolved(TypeRef::Defined(_)) => Err(std::fmt::Error),
            Base::Resolved(ty) => write!(out, "{ty}"),
        }
    }
}

/// Reconstruct an SST reference. Only anonymous arrays expand inline.
pub fn type_expr(mut ty: TypeRef, types: &[TypeDef], strings: &[String]) -> Result<TypeExpr> {
    let mut depth = 0;
    let base = loop {
        let TypeRef::Defined(TypeId(id)) = ty else {
            break Base::Resolved(ty);
        };
        let def = types
            .get(id as usize)
            .ok_or_else(|| eyre!("unknown type {id}"))?;
        if let Some(name) = def.name {
            let name = strings
                .get(name as usize)
                .ok_or_else(|| eyre!("invalid name for type {id}"))?;
            ensure!(
                crate::names::is_program_name(name),
                "unprintable type name {name:?}"
            );
            break Base::Name(name.clone());
        }
        let TypeKind::Array(elem) = def.kind else {
            eyre::bail!("anonymous non-array type {id}");
        };
        depth += 1;
        ensure!(
            depth <= TypeExpr::MAX_ARRAY_DEPTH,
            "array exceeds SST nesting limit"
        );
        ty = elem;
    };
    Ok(TypeExpr { base, depth })
}
