// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Section-local program metadata and its validation against `.text`.
//!
//! [`ProgramMetadata`] holds the tables a header describes, with table
//! indices resolved. It is assembled from the header's directives by
//! [`ProgramHeader`](crate::module::ProgramHeader), which derives the string
//! table; lowering then interns the string literals of `.text`
//! (`MetadataLoweringContext`). Loading never invents signatures or infers an
//! entrypoint.
//!
//! The header says *what* each function is; the section's symbol table says
//! *where* it is. A function declaration is bound to the `@name:` symbol with
//! the same name, and its executable range runs from that symbol to the next
//! function symbol (or the end of the code).

use std::collections::{BTreeMap, HashMap};

use crate::module::{
    ConstantValue, FunctionDecl, FunctionInfo, LocalModule, NoInfo, SourceSymbolInfo, StructInfo,
    StructTypeRef, Symbol,
};
use vihaco_abi::{Type, Value};

/// All non-code fields of a `LocalModule` that a section header supplies, with
/// every name resolved to a table index.
#[derive(Debug, Clone, PartialEq)]
pub struct ProgramMetadata<V = Value, Ty = Type, Info = NoInfo> {
    pub strings: Vec<String>,
    pub functions: Vec<FunctionDecl<Ty>>,
    pub structs: Vec<StructInfo<Ty>>,
    pub constants: Vec<V>,
    pub main_function: Option<u32>,
    pub source_symbols: Vec<SourceSymbolInfo>,
    pub extra: Info,
}

fn check_index(index: u32, len: usize, what: &str) -> eyre::Result<()> {
    eyre::ensure!(
        (index as usize) < len,
        "{what}: index {index} is outside table of length {len}"
    );
    Ok(())
}

/// Check a symbol table against its code length and index it by name.
///
/// Names must be unique within a section, and every address must lie within
/// the code (an address equal to the code length marks the end).
pub fn index_symbols(
    symbols: &[Symbol],
    instruction_count: usize,
) -> eyre::Result<HashMap<&str, u32>> {
    let mut table = HashMap::with_capacity(symbols.len());
    for symbol in symbols {
        eyre::ensure!(
            symbol.address as usize <= instruction_count,
            "symbol `@{}` at {} is outside the instruction stream of length {instruction_count}",
            symbol.name,
            symbol.address
        );
        eyre::ensure!(
            table.insert(symbol.name.as_str(), symbol.address).is_none(),
            "duplicate symbol `@{}`",
            symbol.name
        );
    }
    Ok(table)
}

impl<V, Ty, Info> ProgramMetadata<V, Ty, Info> {
    /// Transform consumer-specific extra metadata while preserving every table.
    pub fn map_extra<NewInfo>(
        self,
        map: impl FnOnce(Info) -> NewInfo,
    ) -> ProgramMetadata<V, Ty, NewInfo> {
        ProgramMetadata {
            functions: self.functions,
            structs: self.structs,
            constants: self.constants,
            strings: self.strings,
            main_function: self.main_function,
            source_symbols: self.source_symbols,
            extra: map(self.extra),
        }
    }

    /// The name of function declaration `index`, resolved through `strings`.
    pub fn function_name(&self, index: usize) -> eyre::Result<&str> {
        let function = self
            .functions
            .get(index)
            .ok_or_else(|| eyre::eyre!("metadata.functions[{index}] does not exist"))?;
        self.strings
            .get(function.name as usize)
            .map(String::as_str)
            .ok_or_else(|| {
                eyre::eyre!(
                    "metadata.functions[{index}].name: index {} is outside table of length {}",
                    function.name,
                    self.strings.len()
                )
            })
    }

    /// Validate table references and bind declarations to the symbol table,
    /// without altering the supplied metadata.
    pub fn validate(&self, symbols: &[Symbol], instruction_count: usize) -> eyre::Result<()>
    where
        Ty: Clone,
    {
        self.resolve_functions(symbols, instruction_count)
            .map(|_| ())
    }

    /// Bind every function declaration to its symbol and derive its range.
    ///
    /// Returns runtime function records in metadata table order. A function
    /// starts at its symbol's address and ends at the next function symbol's
    /// address, or at `instruction_count` for the last function.
    pub fn resolve_functions(
        &self,
        symbols: &[Symbol],
        instruction_count: usize,
    ) -> eyre::Result<Vec<FunctionInfo<Ty>>>
    where
        Ty: Clone,
    {
        eyre::ensure!(
            u32::try_from(instruction_count).is_ok(),
            "instruction stream exceeds u32 address space"
        );
        let table = index_symbols(symbols, instruction_count)?;
        if let Some(main) = self.main_function {
            check_index(main, self.functions.len(), "metadata.main_function")?;
        }

        let mut starts = Vec::with_capacity(self.functions.len());
        let mut names = BTreeMap::new();
        for (index, function) in self.functions.iter().enumerate() {
            let path = format!("metadata.functions[{index}]");
            let name = self.function_name(index)?;
            check_index(function.file, self.strings.len(), &format!("{path}.file"))?;
            if let Some(previous) = names.insert(name, index) {
                eyre::bail!(
                    "function `@{name}` is declared by both metadata.functions[{previous}] and {path}"
                );
            }
            eyre::ensure!(
                function.local_count as usize >= function.signature.params.len(),
                "{path}.local_count: fewer slots than parameters"
            );
            for parameter in &function.signature.params {
                check_index(
                    parameter.name,
                    self.strings.len(),
                    &format!("{path}.signature.params.name"),
                )?;
            }
            let start = *table.get(name).ok_or_else(|| {
                eyre::eyre!("function `@{name}` ({path}) has no `@{name}:` symbol definition")
            })?;
            starts.push(start);
        }

        let mut struct_names = std::collections::BTreeSet::new();
        for (index, info) in self.structs.iter().enumerate() {
            let path = format!("metadata.structs[{index}]");
            check_index(info.name, self.strings.len(), &format!("{path}.name"))?;
            let name = &self.strings[info.name as usize];
            eyre::ensure!(
                struct_names.insert(name),
                "{path}.name: duplicate struct `{name}`"
            );
            let mut field_names = std::collections::BTreeSet::new();
            for (field_index, field) in info.fields.iter().enumerate() {
                let field_path = format!("{path}.fields[{field_index}].name");
                check_index(field.name, self.strings.len(), &field_path)?;
                let field_name = &self.strings[field.name as usize];
                eyre::ensure!(
                    field_names.insert(field_name),
                    "{field_path}: duplicate field `{field_name}` in struct `{name}`"
                );
            }
        }

        let mut boundaries = starts.clone();
        boundaries.sort_unstable();
        boundaries.dedup();
        let end_of = |start: u32| {
            boundaries
                .iter()
                .copied()
                .find(|&boundary| boundary > start)
                .unwrap_or(instruction_count as u32)
        };

        let mut seen = std::collections::BTreeSet::new();
        for symbol in &self.source_symbols {
            eyre::ensure!(
                seen.insert(symbol.index),
                "metadata.source_symbols: duplicate index {}",
                symbol.index
            );
        }

        Ok(self
            .functions
            .iter()
            .zip(starts)
            .map(|(function, start)| FunctionInfo {
                name: function.name,
                signature: function.signature.clone(),
                local_count: function.local_count,
                start_address: start,
                end_address: end_of(start),
                file: function.file,
            })
            .collect())
    }
}

impl<V, Ty: StructTypeRef, Info> ProgramMetadata<V, Ty, Info> {
    /// Check that every struct type in signatures and struct fields names an
    /// entry of the struct table. Structs may refer to themselves or each other.
    pub fn validate_struct_types(&self) -> eyre::Result<()> {
        let check = |ty: &Ty, what: &dyn Fn() -> String| {
            let mut result = Ok(());
            ty.visit_struct_refs(&mut |index| {
                if result.is_ok() {
                    result = check_index(index, self.structs.len(), &what());
                }
            });
            result
        };
        for (index, function) in self.functions.iter().enumerate() {
            let path = format!("metadata.functions[{index}].signature");
            for (param, parameter) in function.signature.params.iter().enumerate() {
                check(&parameter.ty, &|| format!("{path}.params[{param}].ty"))?;
            }
            for (ret, ty) in function.signature.ret.iter().enumerate() {
                check(ty, &|| format!("{path}.ret[{ret}]"))?;
            }
        }
        for (index, info) in self.structs.iter().enumerate() {
            for (field, info) in info.fields.iter().enumerate() {
                check(&info.ty, &|| {
                    format!("metadata.structs[{index}].fields[{field}].ty")
                })?;
            }
        }
        Ok(())
    }
}

impl<Ty: Clone + StructTypeRef, Info> ProgramMetadata<Value, Ty, Info> {
    /// Assemble the standard value model, checking the supplied tables and
    /// constant references.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid function declarations, symbols, or
    /// references to missing functions or strings.
    pub fn into_module<I>(
        self,
        code: Vec<I>,
        symbols: Vec<Symbol>,
    ) -> eyre::Result<LocalModule<I, Value, Ty, Info>> {
        self.assemble_module(code, symbols)
    }
}

impl<V: ConstantValue, Ty: Clone + StructTypeRef, Info> ProgramMetadata<V, Ty, Info> {
    pub(crate) fn assemble_module<I>(
        self,
        code: Vec<I>,
        symbols: Vec<Symbol>,
    ) -> eyre::Result<LocalModule<I, V, Ty, Info>> {
        self.validate_struct_types()?;
        let functions = self.resolve_functions(&symbols, code.len())?;
        for (index, constant) in self.constants.iter().enumerate() {
            if let Some(id) = constant.string_index() {
                check_index(
                    id,
                    self.strings.len(),
                    &format!("metadata.constants[{index}] string"),
                )?;
            }
            if let Some(id) = constant.function_index() {
                check_index(
                    id,
                    self.functions.len(),
                    &format!("metadata.constants[{index}] function"),
                )?;
            }
        }
        Ok(LocalModule {
            code,
            functions,
            structs: self.structs,
            symbols,
            constants: self.constants,
            strings: self.strings,
            main_function: self.main_function,
            source_symbols: self.source_symbols,
            extra: self.extra,
        })
    }
}
