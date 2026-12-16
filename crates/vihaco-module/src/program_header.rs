// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! The standard SST header: flat, assembler-style directives that name things
//! by symbol, assembled into [`ProgramMetadata`].
//!
//! ```text
//! .header
//!     .file "loadable.sst"
//!     .func @helper() -> u64, locals 0
//!     .func @main(x: u64) -> (u64, bool), locals 2
//!     .type @Point struct(x: u64, y: u64)
//!     .entry @main
//!     .const u64 42
//!     .const str "hello"
//!     .const fn @helper
//!     .source_symbol 12 "user"
//! ```
//!
//! [`ProgramHeader`] documents how the directives become tables.

use std::collections::HashMap;
use std::fmt;

use chumsky::error::Simple;
use chumsky::extra;
use chumsky::prelude::*;
use vihaco_abi::{Scalar, ScalarType, TypeId, TypeRef};
use vihaco_parser::{Parse, Print, QuotedString, print_quoted, trivia};

use crate::module::{
    Constant, FieldInfo, FunctionDecl, FunctionId, Parameter, ProgramMetadata, Signature,
    SourceSymbolInfo, StringId, TypeBody, TypeDef, TypeDirective, TypeExpr, TypeKind,
};

type E<'src> = extra::Err<Simple<'src, char>>;

/// Characters allowed in a symbol or parameter name.
fn name_char(c: char) -> bool {
    !c.is_whitespace()
        && !matches!(
            c,
            ':' | '@' | ',' | ';' | '(' | ')' | '{' | '}' | '[' | ']' | '"' | '\'' | '`'
        )
}

pub(crate) fn name<'src>() -> impl Parser<'src, &'src str, String, E<'src>> + Clone {
    any()
        .filter(|c: &char| name_char(*c))
        .repeated()
        .at_least(1)
        .collect::<String>()
}

pub(crate) fn print_name(text: &str, out: &mut dyn fmt::Write) -> fmt::Result {
    // A name that starts like an arrow or a number is still a valid name;
    // only the characters matter.
    if text.is_empty() || !text.chars().all(name_char) {
        return Err(fmt::Error);
    }
    out.write_str(text)
}

/// `( item, item, ... )` with trivia (and so line breaks) inside.
fn parenthesized<'src, T>(
    item: impl Parser<'src, &'src str, T, E<'src>>,
) -> impl Parser<'src, &'src str, Vec<T>, E<'src>> {
    item.separated_by(just(',').then(trivia()))
        .allow_trailing()
        .collect::<Vec<_>>()
        .delimited_by(just('(').then(trivia()), just(')'))
}

/// `.func @name(param: type, ...) -> ret, locals N`.
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionDirective {
    /// The function's name, without `@`. It must match an `@name:` symbol in
    /// `.text`.
    pub name: String,
    /// Parameter names and types, in order.
    pub params: Vec<(String, TypeExpr)>,
    /// Return types: none (`-> ...` omitted), one (`-> u64`), or several
    /// (`-> (u64, bool)`).
    pub ret: Vec<TypeExpr>,
    /// Reserved local slots, including parameters.
    pub locals: u32,
}

/// The value of a `.const` directive.
#[derive(Debug, Clone, PartialEq)]
pub enum ConstantDirective {
    /// `.const str "text"`: a string constant, interned in the string table.
    Str(String),
    /// `.const fn @name`: a reference to the function declared by
    /// `.func @name`.
    Function(String),
    /// `.const <value>` in the syntax of [`Scalar`], such as `u64 42`.
    Scalar(Scalar),
    /// Kept in syntax to diagnose hand-written indices during assembly.
    StringIndex(u32),
    /// Kept in syntax to diagnose hand-written indices during assembly.
    FunctionIndex(u32),
}

/// One standard header directive.
#[derive(Debug, Clone, PartialEq)]
pub enum ProgramDirective {
    /// `.file "path"`: the file of the `.func` directives that follow.
    File(String),
    /// `.func @name(...) -> ..., locals N`: a function declaration.
    Function(FunctionDirective),
    /// `.type @name definition` declares a nominal type.
    Type(TypeDirective),
    /// `.entry @name`: the entry function.
    Entry(String),
    /// `.const <value>`: the next constant-pool entry.
    Const(ConstantDirective),
    /// `.source_symbol <index> "<name>"`: a source-level symbol.
    SourceSymbol(SourceSymbolInfo),
}

impl<'src> Parse<'src> for ProgramDirective {
    fn parser() -> impl Parser<'src, &'src str, Self, E<'src>> {
        let space = one_of(" \t").repeated().at_least(1);
        let gap = one_of(" \t").repeated();
        let symbol = just('@').ignore_then(name());
        let keyword = |word: &'static str| just(word).then(space);

        let file = keyword(".file")
            .ignore_then(QuotedString::parser())
            .map(|path| ProgramDirective::File(path.into_inner()));

        let ty = || TypeExpr::parser().padded_by(trivia());
        let param = || name().padded_by(trivia()).then_ignore(just(':')).then(ty());
        let ret = gap
            .ignore_then(just("->"))
            .ignore_then(gap)
            .ignore_then(choice((
                parenthesized(ty()),
                TypeExpr::parser().map(|ty| vec![ty]),
            )))
            .or_not()
            .map(Option::unwrap_or_default);
        let function = keyword(".func")
            .ignore_then(symbol.clone())
            .then(parenthesized(param()))
            .then(ret)
            .then_ignore(gap)
            .then_ignore(just(','))
            .then_ignore(gap)
            .then_ignore(keyword("locals"))
            .then(u32::parser())
            .map(|(((name, params), ret), locals)| {
                ProgramDirective::Function(FunctionDirective {
                    name,
                    params,
                    ret,
                    locals,
                })
            });

        let body = choice((
            just("struct")
                .then_ignore(gap)
                .ignore_then(parenthesized(param()))
                .map(TypeBody::Struct),
            keyword("array")
                .ignore_then(TypeExpr::parser())
                .map(TypeBody::Array),
            ScalarType::parser().map(TypeBody::Scalar),
        ));
        let declaration = keyword(".type")
            .ignore_then(symbol.clone())
            .then_ignore(space)
            .then(body)
            .map(|(name, body)| ProgramDirective::Type(TypeDirective { name, body }));

        let entry = keyword(".entry")
            .ignore_then(symbol.clone())
            .map(ProgramDirective::Entry);

        let constant = keyword(".const")
            .ignore_then(choice((
                keyword("str")
                    .ignore_then(QuotedString::parser())
                    .map(|text| ConstantDirective::Str(text.into_inner())),
                keyword("fn")
                    .ignore_then(symbol)
                    .map(ConstantDirective::Function),
                keyword("str")
                    .or(keyword("string"))
                    .ignore_then(u32::parser())
                    .map(ConstantDirective::StringIndex),
                keyword("fn")
                    .ignore_then(u32::parser())
                    .map(ConstantDirective::FunctionIndex),
                Scalar::parser().map(ConstantDirective::Scalar),
            )))
            .map(ProgramDirective::Const);

        let source_symbol = keyword(".source_symbol")
            .ignore_then(u32::parser())
            .then_ignore(space)
            .then(QuotedString::parser())
            .map(|(index, name)| {
                ProgramDirective::SourceSymbol(SourceSymbolInfo {
                    index,
                    name: name.into_inner(),
                })
            });

        choice((file, function, declaration, entry, constant, source_symbol))
    }
}

impl Print for ProgramDirective {
    fn print(&self, out: &mut dyn fmt::Write) -> fmt::Result {
        match self {
            ProgramDirective::File(path) => {
                out.write_str(".file ")?;
                print_quoted(path, out)
            }
            ProgramDirective::Function(function) => {
                out.write_str(".func @")?;
                print_name(&function.name, out)?;
                out.write_char('(')?;
                for (index, (name, ty)) in function.params.iter().enumerate() {
                    if index > 0 {
                        out.write_str(", ")?;
                    }
                    print_name(name, out)?;
                    out.write_str(": ")?;
                    ty.print(out)?;
                }
                out.write_char(')')?;
                match function.ret.as_slice() {
                    [] => {}
                    [ty] => {
                        out.write_str(" -> ")?;
                        ty.print(out)?;
                    }
                    types => {
                        out.write_str(" -> (")?;
                        for (index, ty) in types.iter().enumerate() {
                            if index > 0 {
                                out.write_str(", ")?;
                            }
                            ty.print(out)?;
                        }
                        out.write_char(')')?;
                    }
                }
                write!(out, ", locals {}", function.locals)
            }
            ProgramDirective::Type(info) => {
                out.write_str(".type @")?;
                print_name(&info.name, out)?;
                let fields = match &info.body {
                    TypeBody::Scalar(s) => return write!(out, " {s}"),
                    TypeBody::Array(elem) => {
                        out.write_str(" array ")?;
                        return elem.print(out);
                    }
                    TypeBody::Struct(fields) => fields,
                };
                out.write_str(" struct")?;
                out.write_char('(')?;
                for (index, (name, ty)) in fields.iter().enumerate() {
                    if index > 0 {
                        out.write_str(", ")?;
                    }
                    print_name(name, out)?;
                    out.write_str(": ")?;
                    ty.print(out)?;
                }
                out.write_char(')')
            }
            ProgramDirective::Entry(name) => {
                out.write_str(".entry @")?;
                print_name(name, out)
            }
            ProgramDirective::Const(constant) => {
                out.write_str(".const ")?;
                match constant {
                    ConstantDirective::Str(text) => {
                        out.write_str("str ")?;
                        print_quoted(text, out)
                    }
                    ConstantDirective::Function(name) => {
                        out.write_str("fn @")?;
                        print_name(name, out)
                    }
                    ConstantDirective::Scalar(value) => value.print(out),
                    ConstantDirective::StringIndex(index) => write!(out, "str {index}"),
                    ConstantDirective::FunctionIndex(index) => write!(out, "fn {index}"),
                }
            }
            ProgramDirective::SourceSymbol(symbol) => {
                write!(out, ".source_symbol {} ", symbol.index)?;
                print_quoted(&symbol.name, out)
            }
        }
    }
}

/// A header declaration that may be a standard directive.
///
/// Implemented by [`ProgramDirective`] itself. An application declaration
/// enum implements it by returning its standard variant, so that checkers,
/// formatters, and loaders can find the standard directives among the
/// application's own:
///
/// ```
/// use vihaco_module::module::{ProgramDirective, StandardDirective};
///
/// enum Declaration {
///     Standard(ProgramDirective),
///     Description(String),
/// }
///
/// impl StandardDirective for Declaration {
///     fn as_standard(&self) -> Option<&ProgramDirective> {
///         match self {
///             Self::Standard(directive) => Some(directive),
///             Self::Description(_) => None,
///         }
///     }
/// }
/// ```
pub trait StandardDirective {
    fn as_standard(&self) -> Option<&ProgramDirective>;
}

impl StandardDirective for ProgramDirective {
    fn as_standard(&self) -> Option<&ProgramDirective> {
        Some(self)
    }
}

/// Which part of a directive a [`HeaderError`] is about, so tools can point
/// at it precisely.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    /// The whole directive.
    Directive,
    /// The `@name` in the directive.
    Symbol,
    /// A zero-based named type use after the declaration's own symbol.
    TypeReference(usize),
    /// The `locals N` part of a `.func`.
    Locals,
    /// Everything after the directive keyword.
    Argument,
}

/// A problem found while assembling a [`ProgramHeader`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderError {
    /// The position of the offending directive among the pushed directives.
    pub directive: usize,
    pub focus: Focus,
    pub message: String,
    /// A short annotation for the focused text.
    pub label: String,
    /// An earlier directive the problem relates to, such as the first
    /// declaration of a duplicated function.
    pub related: Option<(usize, Focus, String)>,
}

impl fmt::Display for HeaderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for HeaderError {}

/// Standard header directives in header order, assembled into
/// [`ProgramMetadata`].
///
/// No table index is written by hand. This collects directives
/// in header order and derives every table:
///
/// - **functions**: one per `.func`, in `.func` order. A `.func` belongs to
///   the file named by the closest `.file` before it, or to the empty file
///   `""` if there is none.
/// - **types**: one per declaration, followed by interned inline arrays.
/// - **entry**: `.entry @name` selects the function declared by
///   `.func @name`. It is optional and may appear at most once.
/// - **constants**: one per `.const`, in `.const` order. `.const str "text"`
///   is a string constant and `.const fn @name` a function reference; other
///   values use the syntax of [`Scalar`], such as `u64 42`.
/// - **source symbols**: one per `.source_symbol <index> "<name>"`; indices
///   are unique.
/// - **strings**: each distinct string once, at its first occurrence, in this
///   order: function names in `.func` order, then parameter names (by
///   function, then by position), then file names in `.func` order, then
///   `.const str` literals in `.const` order, then type and field names in
///   declaration order. Lowering then appends the
///   string literals of `.text` in address order
///   (`MetadataLoweringContext` interns them), so the same file always
///   produces the same table.
///
/// Application directives compose with these in one header: an application
/// declaration enum has a variant holding a [`ProgramDirective`] (usually
/// with `#[pattern = "$0"]`) and implements [`StandardDirective`]; a loader
/// pushes the standard directives into a [`ProgramHeader`] and handles the
/// others itself.
///
/// ```
/// use vihaco_module::module::{NoInfo, ProgramHeader};
/// use vihaco_parser::Parse;
/// use chumsky::Parser;
///
/// let header: ProgramHeader = [".file \"a.sst\"", ".func @main() -> u64, locals 0", ".entry @main"]
///     .into_iter()
///     .map(|line| vihaco_module::module::ProgramDirective::parser().parse(line).into_result().unwrap())
///     .collect();
/// let metadata = header.finish(NoInfo).unwrap();
/// assert_eq!(metadata.strings, ["main", "a.sst"]);
/// assert_eq!(metadata.main_function, Some(0));
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProgramHeader {
    directives: Vec<ProgramDirective>,
}

impl FromIterator<ProgramDirective> for ProgramHeader {
    fn from_iter<T: IntoIterator<Item = ProgramDirective>>(iter: T) -> Self {
        Self {
            directives: iter.into_iter().collect(),
        }
    }
}

impl Extend<ProgramDirective> for ProgramHeader {
    fn extend<T: IntoIterator<Item = ProgramDirective>>(&mut self, iter: T) {
        self.directives.extend(iter);
    }
}

/// Strings in first-occurrence order.
#[derive(Default)]
struct Interner {
    strings: Vec<String>,
    index: HashMap<String, u32>,
}

impl Interner {
    fn intern(&mut self, text: &str) -> u32 {
        if let Some(&index) = self.index.get(text) {
            return index;
        }
        let index = self.strings.len() as u32;
        self.strings.push(text.to_owned());
        self.index.insert(text.to_owned(), index);
        index
    }
}

impl ProgramHeader {
    pub fn new() -> Self {
        Self::default()
    }

    /// Append the next directive.
    pub fn push(&mut self, directive: ProgramDirective) {
        self.directives.push(directive);
    }

    /// The directives pushed so far, in order.
    pub fn directives(&self) -> &[ProgramDirective] {
        &self.directives
    }

    /// Assemble the tables, reporting every problem.
    ///
    /// Problems are duplicate `.func` names, `locals` smaller than the
    /// parameter count, more than one `.entry`, an `.entry` or `.const fn`
    /// naming no `.func`, a constant written as a table index (`.const str 3`
    /// or `.const fn 0`), and duplicate `.source_symbol` indices. Whether each
    /// function has an `@name:` symbol is checked when the metadata is bound
    /// to `.text` ([`ProgramMetadata::validate`]).
    pub fn assemble<Info>(self, extra: Info) -> Result<ProgramMetadata<Info>, Vec<HeaderError>> {
        let mut errors = Vec::new();
        let error = |directive, focus, message: String, label: &str| HeaderError {
            directive,
            focus,
            message,
            label: label.to_owned(),
            related: None,
        };

        let mut file = None::<String>;
        let mut functions = Vec::new();
        let mut declarations = Vec::new();
        let mut entries = Vec::new();
        let mut constants = Vec::new();
        let mut source_symbols = Vec::new();
        for (position, directive) in self.directives.into_iter().enumerate() {
            match directive {
                ProgramDirective::File(path) => file = Some(path),
                ProgramDirective::Function(function) => {
                    functions.push((position, function, file.clone().unwrap_or_default()))
                }
                ProgramDirective::Type(info) => declarations.push((position, info)),
                ProgramDirective::Entry(name) => entries.push((position, name)),
                ProgramDirective::Const(constant) => constants.push((position, constant)),
                ProgramDirective::SourceSymbol(symbol) => source_symbols.push((position, symbol)),
            }
        }

        let mut by_name = HashMap::new();
        let mut duplicates = Vec::new();
        for (index, (position, function, _)) in functions.iter().enumerate() {
            if let Some(&(first, _)) = by_name.get(function.name.as_str()) {
                duplicates.push(HeaderError {
                    directive: *position,
                    focus: Focus::Symbol,
                    message: format!("function `@{}` is declared more than once", function.name),
                    label: "declared again here".to_owned(),
                    related: Some((first, Focus::Symbol, "first declared here".to_owned())),
                });
            } else {
                by_name.insert(function.name.as_str(), (*position, index as u32));
            }
            if (function.locals as usize) < function.params.len() {
                errors.push(error(
                    *position,
                    Focus::Locals,
                    format!(
                        "`@{}` reserves {} local slots but has {} parameters",
                        function.name,
                        function.locals,
                        function.params.len()
                    ),
                    &format!("must be at least {}", function.params.len()),
                ));
            }
        }

        let mut main_function = None;
        for (count, (position, name)) in entries.iter().enumerate() {
            if count > 0 {
                errors.push(HeaderError {
                    directive: *position,
                    focus: Focus::Directive,
                    message: "the entry function is selected more than once".to_owned(),
                    label: "second `.entry`".to_owned(),
                    related: Some((entries[0].0, Focus::Directive, "first `.entry`".to_owned())),
                });
                continue;
            }
            match by_name.get(name.as_str()) {
                Some(&(_, index)) => main_function = Some(index),
                None => errors.push(HeaderError {
                    directive: *position,
                    focus: Focus::Symbol,
                    message: format!("`.entry @{name}` names no `.func` directive"),
                    label: "no such function".to_owned(),
                    related: None,
                }),
            }
        }
        errors.extend(duplicates);

        // Intern function names, parameters, files, constants, and type
        // names and fields in order, keeping each distinct string once.
        let mut strings = Interner::default();
        let names: Vec<u32> = functions
            .iter()
            .map(|(_, function, _)| strings.intern(&function.name))
            .collect();
        let params: Vec<Vec<u32>> = functions
            .iter()
            .map(|(_, function, _)| {
                function
                    .params
                    .iter()
                    .map(|(name, _)| strings.intern(name))
                    .collect()
            })
            .collect();
        let files: Vec<u32> = functions
            .iter()
            .map(|(_, _, file)| strings.intern(file))
            .collect();

        let mut pool = Vec::with_capacity(constants.len());
        for (position, constant) in constants {
            let value = match constant {
                ConstantDirective::Str(text) => {
                    Ok(Constant::String(StringId(strings.intern(&text))))
                }
                ConstantDirective::Function(name) => match by_name.get(name.as_str()) {
                    Some(&(_, index)) => Ok(Constant::Function(FunctionId(index))),
                    None => Err((
                        Focus::Symbol,
                        format!("`.const fn @{name}` names no `.func` directive"),
                        "no such function",
                    )),
                },
                ConstantDirective::StringIndex(_) => Err((
                    Focus::Argument,
                    "string constants name their text: write `.const str \"...\"`".to_owned(),
                    "table index written by hand",
                )),
                ConstantDirective::FunctionIndex(_) => Err((
                    Focus::Argument,
                    "function constants name their function: write `.const fn @name`".to_owned(),
                    "table index written by hand",
                )),
                ConstantDirective::Scalar(value) => Ok(Constant::Scalar(value)),
            };
            match value {
                Ok(value) => pool.push(value),
                Err((focus, message, label)) => errors.push(error(position, focus, message, label)),
            }
        }

        let mut seen = HashMap::new();
        let mut symbols = Vec::with_capacity(source_symbols.len());
        for (position, symbol) in source_symbols {
            if let Some(&first) = seen.get(&symbol.index) {
                errors.push(HeaderError {
                    directive: position,
                    focus: Focus::Argument,
                    message: format!("duplicate source symbol index {}", symbol.index),
                    label: "used again here".to_owned(),
                    related: Some((first, Focus::Argument, "first used here".to_owned())),
                });
            } else {
                seen.insert(symbol.index, position);
            }
            symbols.push(symbol);
        }

        // Reserve nominal IDs before traversing any body. This also keeps
        // the ID of each declaration independent of any inline arrays.
        let mut type_names = HashMap::new();
        for (index, (position, decl)) in declarations.iter().enumerate() {
            let Ok(id) = u32::try_from(index) else {
                errors.push(error(
                    *position,
                    Focus::Directive,
                    "too many types".into(),
                    "type table overflow",
                ));
                break;
            };
            if let Some(TypeId(first)) = type_names.get(decl.name.as_str()).copied() {
                errors.push(HeaderError {
                    directive: *position,
                    focus: Focus::Symbol,
                    message: format!("type `@{}` is declared more than once", decl.name),
                    label: "duplicate type".into(),
                    related: Some((
                        declarations[first as usize].0,
                        Focus::Symbol,
                        "first declared here".into(),
                    )),
                });
            } else {
                type_names.insert(decl.name.clone(), TypeId(id));
            }
        }
        let mut arrays = crate::types::ArrayInterner::new(declarations.len());
        // Every named use has an @ token in the directive. Count uses in
        // field, parameter and return order, including successful lookups.
        let mut last_position = None;
        let mut use_index = 0;
        let mut resolve = |ty: &TypeExpr, position: usize, errors: &mut Vec<HeaderError>| {
            if last_position != Some(position) {
                last_position = Some(position);
                use_index = 0;
            }
            let focus = if ty.is_named() {
                let focus = Focus::TypeReference(use_index);
                use_index += 1;
                focus
            } else {
                Focus::Directive
            };
            ty.resolve(&type_names, &mut arrays).unwrap_or_else(|err| {
                errors.push(error(
                    position,
                    focus,
                    err.to_string(),
                    "invalid type reference",
                ));
                // Continue collecting diagnostics. No table escapes on error.
                TypeRef::Scalar(ScalarType::Bool)
            })
        };
        let mut types = Vec::with_capacity(declarations.len());
        for (position, decl) in &declarations {
            let name = Some(strings.intern(&decl.name));
            let kind = match &decl.body {
                TypeBody::Scalar(scalar) => TypeKind::Scalar(*scalar),
                TypeBody::Array(elem) => TypeKind::Array(resolve(elem, *position, &mut errors)),
                TypeBody::Struct(fields) => {
                    let mut seen = std::collections::HashSet::new();
                    TypeKind::Struct(
                        fields
                            .iter()
                            .map(|(field, ty)| {
                                let name = strings.intern(field);
                                if !seen.insert(name) {
                                    errors.push(error(
                                        *position,
                                        Focus::Directive,
                                        format!(
                                            "duplicate field `{field}` in struct `@{}`",
                                            decl.name
                                        ),
                                        "duplicate field",
                                    ));
                                }
                                FieldInfo {
                                    name,
                                    ty: resolve(ty, *position, &mut errors),
                                }
                            })
                            .collect(),
                    )
                }
            };
            types.push(TypeDef { name, kind });
        }
        let functions = functions
            .into_iter()
            .enumerate()
            .map(|(index, (position, function, _))| FunctionDecl {
                name: names[index],
                signature: Signature {
                    params: function
                        .params
                        .into_iter()
                        .zip(&params[index])
                        .map(|((_, ty), &name)| Parameter {
                            name,
                            ty: resolve(&ty, position, &mut errors),
                        })
                        .collect(),
                    ret: function
                        .ret
                        .into_iter()
                        .map(|ty| resolve(&ty, position, &mut errors))
                        .collect(),
                },
                local_count: function.locals,
                file: files[index],
            })
            .collect();
        if !errors.is_empty() {
            errors.sort_by_key(|error| error.directive);
            return Err(errors);
        }
        types.extend(arrays.finish());
        Ok(ProgramMetadata {
            strings: strings.strings,
            functions,
            types,
            constants: pool,
            main_function,
            source_symbols: symbols,
            extra,
        })
    }

    /// [`assemble`](Self::assemble), failing with the first problem.
    pub fn finish<Info>(self, extra: Info) -> eyre::Result<ProgramMetadata<Info>> {
        self.assemble(extra).map_err(|errors| {
            let more = match errors.len() - 1 {
                0 => String::new(),
                1 => " (and 1 more problem)".to_owned(),
                n => format!(" (and {n} more problems)"),
            };
            eyre::eyre!("invalid header: {}{more}", errors[0])
        })
    }
}

#[cfg(test)]
mod tests;
