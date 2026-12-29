// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

pub use crate::builder::ModuleBuilder;
use crate::color::Themed;
pub use crate::names::is_program_name;
pub use crate::program_header::{
    ConstantDirective, Focus, FunctionDirective, HeaderError, ProgramDirective, ProgramHeader,
    StandardDirective,
};
pub use crate::program_metadata::ProgramMetadata;
pub use crate::types::{TypeBody, TypeDef, TypeDirective, TypeExpr, TypeKind, type_expr};
use vihaco_abi::{Scalar, TypeRef};

/// Index into a section's interned strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StringId(pub u32);
/// Index into a section's function table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FunctionId(pub u32);

/// Portable data stored in a module's constant pool.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Constant {
    Scalar(Scalar),
    String(StringId),
    Function(FunctionId),
}

impl std::fmt::Display for Constant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Scalar(value) => value.fmt(f),
            Self::String(StringId(id)) => write!(f, "0x{id:X}"),
            Self::Function(FunctionId(id)) => write!(f, "<fn {id}>"),
        }
    }
}

/// A module for a single section.
///
/// `I` is the runtime instruction set. Constants use [`Constant`], and signatures
/// and struct fields use [`TypeRef`]. Store application metadata in `Info`.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalModule<I, Info = NoInfo> {
    pub code: Vec<I>,
    pub functions: Vec<FunctionInfo>,
    pub types: Vec<TypeDef>,
    /// The section's symbol table: every `@name:` definition and its address.
    pub symbols: Vec<Symbol>,
    pub constants: Vec<Constant>,
    pub strings: Vec<String>,
    pub main_function: Option<u32>,
    pub source_symbols: Vec<SourceSymbolInfo>,
    pub extra: Info,
}

impl<I, Info> Default for LocalModule<I, Info>
where
    Info: Default,
{
    fn default() -> Self {
        Self {
            code: Vec::new(),
            functions: Vec::new(),
            types: Vec::new(),
            symbols: Vec::new(),
            constants: Vec::new(),
            strings: Vec::new(),
            main_function: None,
            source_symbols: Vec::new(),
            extra: Info::default(),
        }
    }
}

/// A source-level symbol, declared by `.source_symbol <index> "<name>"`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceSymbolInfo {
    pub index: u32,
    pub name: String,
}

/// A function's runtime record: its declaration plus the executable range
/// resolved from the section's symbol table.
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionInfo {
    pub name: u32, // index into the string interner
    pub signature: Signature,
    /// Reserved local slots, including parameters, for this function.
    pub local_count: u32,
    /// Address of the function's symbol definition.
    pub start_address: u32,
    /// Exclusive end: the next function symbol's address, or the code length.
    pub end_address: u32,
    pub file: u32,
}

/// A function declaration, assembled from a `.func` header directive.
///
/// It carries everything about a function except where it is: the executable
/// range comes from the `@name:` symbol definition with the same name in the
/// section's `.text`.
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionDecl {
    pub name: u32, // index into the string interner
    pub signature: Signature,
    /// Reserved local slots, including parameters, for this function.
    pub local_count: u32,
    pub file: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Signature {
    pub params: Vec<Parameter>,
    pub ret: Vec<TypeRef>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Parameter {
    pub name: u32, // index into the string interner
    pub ty: TypeRef,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldInfo {
    pub name: u32, // index into the string interner
    pub ty: TypeRef,
}

/// One symbol table entry: a name bound to an instruction address.
///
/// Symbols are defined in `.text` as `@name:` and occupy no instruction slot;
/// `address` is the index of the next instruction (possibly the code length).
/// References such as `@name` in operands are resolved through this table.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Symbol {
    pub name: String,
    pub address: u32,
}

#[derive(Debug, Clone, PartialEq, Default, vihaco_parser_derive::Parse)]
#[syntax_class(metadata)]
#[pattern = "`{` `}`"]
pub struct NoInfo;

impl std::fmt::Display for NoInfo {
    fn fmt(&self, _f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        Ok(())
    }
}

impl<I, Info> std::fmt::Display for LocalModule<I, Info>
where
    I: std::fmt::Display,
    Info: std::fmt::Display,
{
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        ".text".keyword().fmt(f)?;
        writeln!(f)?;

        for (addr, inst) in self.code.iter().enumerate() {
            write!(f, "0x{:04X} ", addr)?;
            inst.fmt(f)?;
            writeln!(f)?;
        }

        writeln!(f)?;
        ".const".keyword().fmt(f)?;
        writeln!(f)?;
        for (const_idx, constant) in self.constants.iter().enumerate() {
            write!(f, "0x{:04X} ", const_idx)?;
            constant.fmt(f)?;
            writeln!(f)?;
        }

        writeln!(f)?;
        ".string".keyword().fmt(f)?;
        writeln!(f)?;
        for (string_idx, string) in self.strings.iter().enumerate() {
            if string_idx > 0 {
                writeln!(f)?;
            }
            write!(f, "0x{:04X} \"{}\"", string_idx, string.escape_default())?;
        }

        writeln!(f)?;
        if !self.types.is_empty() {
            writeln!(f)?;
            ".type".keyword().fmt(f)?;
            writeln!(f)?;
            let name = |index: u32| {
                self.strings
                    .get(index as usize)
                    .map_or_else(|| format!("#{index}"), Clone::clone)
            };
            let spelling = |ty: TypeRef| {
                use vihaco_parser::Print;
                type_expr(ty, &self.types, &self.strings)
                    .ok()
                    .and_then(|expr| expr.to_source().ok())
                    .unwrap_or_else(|| ty.to_string())
            };
            for (index, def) in self.types.iter().enumerate() {
                write!(f, "0x{index:04X} ")?;
                if let Some(id) = def.name {
                    write!(f, "@{} ", name(id))?;
                }
                match &def.kind {
                    TypeKind::Scalar(ty) => writeln!(f, "{ty}")?,
                    TypeKind::Array(elem) => writeln!(f, "array {}", spelling(*elem))?,
                    TypeKind::Struct(fields) => {
                        write!(f, "struct(")?;
                        for (i, field) in fields.iter().enumerate() {
                            if i > 0 {
                                write!(f, ", ")?;
                            }
                            write!(f, "{}: {}", name(field.name), spelling(field.ty))?;
                        }
                        writeln!(f, ")")?;
                    }
                }
            }
        }
        if !self.source_symbols.is_empty() {
            ".machine".keyword().fmt(f)?;
            writeln!(f, " symbols {{")?;
            for symbol in &self.source_symbols {
                writeln!(f, "  {}: {},", symbol.index, symbol.name)?;
            }
            writeln!(f, "}}")?;
            writeln!(f)?;
        }
        writeln!(f)?;
        ".feature".keyword().fmt(f)?;
        writeln!(f)?;
        self.extra.fmt(f)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq)]
    enum MockInst {
        Push(u64),
        Add,
        Print,
        Halt,
    }

    impl std::fmt::Display for MockInst {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                MockInst::Push(v) => write!(f, "push {}", v),
                MockInst::Add => write!(f, "add"),
                MockInst::Print => write!(f, "print"),
                MockInst::Halt => write!(f, "halt"),
            }
        }
    }

    #[test]
    fn display_lists_instructions_and_abi_constants() {
        let mut module: LocalModule<MockInst> = LocalModule::default();
        module.code.push(MockInst::Push(42));
        module.code.push(MockInst::Push(42));
        module.code.push(MockInst::Add);
        module.code.push(MockInst::Print);
        module.code.push(MockInst::Halt);

        module.constants.push(Constant::Scalar(Scalar::U64(42)));
        module.constants.push(Constant::Scalar(Scalar::U64(100)));

        module.strings.push("hello".to_string());
        module.strings.push("world".to_string());
        let listing = module.to_string();
        assert!(listing.contains("0x0000 push 42"));
        assert!(listing.contains("0x0000 42\n0x0001 100"));
    }
}
