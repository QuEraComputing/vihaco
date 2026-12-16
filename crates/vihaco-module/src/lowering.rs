// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Symbol lookups and string interning for metadata-backed instruction
//! lowering.

use crate::module::{ProgramMetadata, Symbol, TypeKind};
use crate::types::ArrayInterner;
use std::collections::HashMap;
use vihaco_abi::{TypeId, TypeRef};

/// Transfer interned literals and anonymous types after successful lowering.
/// Wrappers around MetadataLoweringContext should delegate to it.
pub trait InternedTables {
    fn finish_tables<Info>(&mut self, metadata: &mut ProgramMetadata<Info>);
}

/// Symbol lookups and string interning backed by program metadata and the
/// section's symbol table.
///
/// Every `@name` operand resolves through one section-wide symbol table:
/// [`label_address`](Self::label_address) accepts any symbol, while
/// [`function_address`](Self::function_address) additionally requires a
/// function declaration with that name. Function indices retain metadata table
/// order, independently of executable addresses.
///
/// [`string_index`](Self::string_index) interns: a string already in the
/// table keeps its index, and a new one is appended. Lowering a code stream
/// in address order therefore appends its literals in address order, after
/// the strings the header derived. Call [`finish`](Self::finish) before
/// assembling the module. The context is independent of any instruction set;
/// dialect crates implement their lowering-capability traits for it.
#[derive(Debug)]
pub struct MetadataLoweringContext {
    table: Vec<String>,
    strings: HashMap<String, u32>,
    functions: HashMap<String, u32>,
    symbols: HashMap<String, u32>,
    names: HashMap<String, TypeId>,
    structs: HashMap<u32, StructFields>,
    arrays: ArrayInterner,
    array_ids: std::collections::HashSet<TypeId>,
}

#[derive(Debug)]
struct StructFields {
    name: String,
    count: u32,
    slots: HashMap<String, u32>,
}

impl MetadataLoweringContext {
    /// Prepare section-wide string, function, and symbol lookups.
    ///
    /// # Errors
    /// Rejects invalid function-name indices, duplicate function names,
    /// duplicate symbols, and tables whose indices cannot be represented by
    /// `u32`. Full program validation remains the responsibility of the
    /// metadata loading driver.
    pub fn new<Info>(metadata: &ProgramMetadata<Info>, symbols: &[Symbol]) -> eyre::Result<Self> {
        let mut strings = HashMap::new();
        for (index, text) in metadata.strings.iter().enumerate() {
            strings.entry(text.clone()).or_insert(u32::try_from(index)?);
        }
        let string_table = metadata.strings.clone();
        let mut functions = HashMap::new();
        for index in 0..metadata.functions.len() {
            let name = metadata.function_name(index)?;
            eyre::ensure!(
                functions
                    .insert(name.to_owned(), u32::try_from(index)?)
                    .is_none(),
                "function `@{name}` has duplicate metadata"
            );
        }
        let mut table = HashMap::with_capacity(symbols.len());
        for symbol in symbols {
            eyre::ensure!(
                table.insert(symbol.name.clone(), symbol.address).is_none(),
                "duplicate symbol `@{}`",
                symbol.name
            );
        }
        crate::types::validate_table(&metadata.types, &metadata.strings)?;
        let mut names = HashMap::new();
        let mut structs = HashMap::new();
        for (i, def) in metadata.types.iter().enumerate() {
            let Some(name) = def.name else { continue };
            let name = &metadata.strings[name as usize];
            let index = u32::try_from(i)?;
            names.insert(name.clone(), TypeId(index));
            if let TypeKind::Struct(fields) = &def.kind {
                let slots = fields
                    .iter()
                    .enumerate()
                    .map(|(slot, f)| {
                        Ok((
                            metadata.strings[f.name as usize].clone(),
                            u32::try_from(slot)?,
                        ))
                    })
                    .collect::<eyre::Result<_>>()?;
                structs.insert(
                    index,
                    StructFields {
                        name: name.clone(),
                        count: u32::try_from(fields.len())?,
                        slots,
                    },
                );
            }
        }
        Ok(Self {
            table: string_table,
            strings,
            functions,
            names,
            array_ids: metadata
                .types
                .iter()
                .enumerate()
                .filter_map(|(i, d)| {
                    matches!(d.kind, TypeKind::Array(_)).then_some(TypeId(i as u32))
                })
                .collect(),
            arrays: ArrayInterner::seeded(&metadata.types)?,
            structs,
            symbols: table,
        })
    }

    /// Find a declared type by its unqualified name.
    pub fn type_id(&self, name: &str) -> eyre::Result<TypeId> {
        self.names
            .get(name)
            .copied()
            .ok_or_else(|| eyre::eyre!("undefined type `@{name}`"))
    }

    /// Resolve an instruction operand against the header and intern inline arrays.
    pub fn resolve_type(&mut self, expr: &crate::module::TypeExpr) -> eyre::Result<TypeRef> {
        expr.resolve(&self.names, &mut self.arrays)
    }

    /// Require a whole array type, preserving nominal identity.
    pub fn array_id(&mut self, expr: &crate::module::TypeExpr) -> eyre::Result<TypeId> {
        if let TypeRef::Defined(id) = self.resolve_type(expr)?
            && (self.array_ids.contains(&id) || self.arrays.is_new(id))
        {
            return Ok(id);
        }
        eyre::bail!("expected an array type");
    }

    /// Resolve or append an anonymous array, preserving named identities.
    pub fn intern_array(&mut self, element: TypeRef) -> eyre::Result<TypeId> {
        self.arrays.intern(element)
    }

    /// Resolve a struct operand against the unified table.
    pub fn struct_index(&self, name: &str) -> eyre::Result<u32> {
        let id = self
            .names
            .get(name)
            .ok_or_else(|| eyre::eyre!("undefined struct `{name}`"))?;
        self.struct_entry(id.0)?;
        Ok(id.0)
    }

    fn struct_entry(&self, index: u32) -> eyre::Result<&StructFields> {
        self.structs
            .get(&index)
            .ok_or_else(|| eyre::eyre!("type {index} does not name a declared struct"))
    }

    /// The number of fields of a type-table entry.
    pub fn struct_field_count(&self, struct_index: u32) -> eyre::Result<u32> {
        Ok(self.struct_entry(struct_index)?.count)
    }

    /// Look up a field's slot index within a type-table entry.
    pub fn field_index(&self, struct_index: u32, field: &str) -> eyre::Result<u32> {
        let entry = self.struct_entry(struct_index)?;
        entry
            .slots
            .get(field)
            .copied()
            .ok_or_else(|| eyre::eyre!("struct `{}` has no field `{field}`", entry.name))
    }

    /// Look up a function's executable start address.
    pub fn function_address(&self, name: &str) -> eyre::Result<u32> {
        eyre::ensure!(
            self.functions.contains_key(name),
            "undefined function `@{name}`"
        );
        self.symbols
            .get(name)
            .copied()
            .ok_or_else(|| eyre::eyre!("function `@{name}` has no `@{name}:` symbol definition"))
    }

    /// Look up a function's index in the supplied metadata table.
    pub fn function_index(&self, name: &str) -> eyre::Result<u32> {
        self.functions
            .get(name)
            .copied()
            .ok_or_else(|| eyre::eyre!("undefined function `@{name}`"))
    }

    /// Look up any symbol's address in the section's symbol table.
    pub fn label_address(&self, name: &str) -> eyre::Result<u32> {
        self.symbols
            .get(name)
            .copied()
            .ok_or_else(|| eyre::eyre!("undefined symbol `@{name}`"))
    }

    /// Intern decoded string contents: the index of the first equal entry, or
    /// of a new entry appended to the table.
    ///
    /// # Errors
    /// Fails only if the table cannot represent another `u32` index.
    pub fn string_index(&mut self, text: &str) -> eyre::Result<u32> {
        if let Some(&index) = self.strings.get(text) {
            return Ok(index);
        }
        let index = u32::try_from(self.table.len())
            .map_err(|_| eyre::eyre!("string table exceeds u32 index space"))?;
        self.table.push(text.to_owned());
        self.strings.insert(text.to_owned(), index);
        Ok(index)
    }

    /// The string table so far: the metadata's strings, then every interned
    /// string.
    pub fn strings(&self) -> &[String] {
        &self.table
    }

    /// Transfer both tables to the metadata used to prepare this context.
    pub fn finish<Info>(mut self, metadata: &mut ProgramMetadata<Info>) {
        self.finish_tables(metadata);
    }
}

impl InternedTables for MetadataLoweringContext {
    fn finish_tables<Info>(&mut self, metadata: &mut ProgramMetadata<Info>) {
        self.strings.clear();
        metadata.strings = std::mem::take(&mut self.table);
        let arrays = std::mem::replace(&mut self.arrays, ArrayInterner::new(0));
        metadata.types.extend(arrays.finish());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::module::{FieldInfo, FunctionDecl, NoInfo, Signature, TypeDef};
    use vihaco_abi::ScalarType;

    fn metadata() -> ProgramMetadata {
        let function = |name| FunctionDecl {
            name,
            signature: Signature {
                params: vec![],
                ret: vec![],
            },
            local_count: 0,
            file: 0,
        };
        ProgramMetadata {
            strings: vec![
                "later".into(),
                "first".into(),
                "hello".into(),
                "hello".into(),
                "Point".into(),
                "x".into(),
                "y".into(),
            ],
            functions: vec![function(0), function(1)],
            types: vec![TypeDef {
                name: Some(4),
                kind: TypeKind::Struct(vec![
                    FieldInfo {
                        name: 5,
                        ty: ScalarType::U64.into(),
                    },
                    FieldInfo {
                        name: 6,
                        ty: ScalarType::U64.into(),
                    },
                ]),
            }],
            constants: vec![],
            main_function: Some(0),
            source_symbols: vec![],
            extra: NoInfo,
        }
    }

    fn symbols() -> Vec<Symbol> {
        [("first", 0), ("done", 6), ("later", 7)]
            .into_iter()
            .map(|(name, address)| Symbol {
                name: name.into(),
                address,
            })
            .collect()
    }

    #[test]
    fn lookups_preserve_table_indices_and_resolve_through_symbols() -> eyre::Result<()> {
        let metadata = metadata();
        let mut context = MetadataLoweringContext::new(&metadata, &symbols())?;
        assert_eq!(context.function_index("later")?, 0);
        assert_eq!(context.function_address("later")?, 7);
        assert_eq!(context.function_index("first")?, 1);
        assert_eq!(context.function_address("first")?, 0);
        assert_eq!(context.label_address("done")?, 6);
        // Function symbols are ordinary symbols too.
        assert_eq!(context.label_address("later")?, 7);
        assert_eq!(context.struct_index("Point")?, 0);
        assert_eq!(context.struct_field_count(0)?, 2);
        assert_eq!(context.field_index(0, "y")?, 1);
        assert_eq!(context.string_index("hello")?, 2);
        // New strings are appended once, in first-occurrence order.
        assert_eq!(context.string_index("new")?, 7);
        assert_eq!(context.string_index("newer")?, 8);
        assert_eq!(context.string_index("new")?, 7);
        assert_eq!(metadata.strings.len(), 7);
        assert_eq!(&context.strings()[7..], ["new", "newer"]);
        let mut completed = metadata;
        context.finish(&mut completed);
        assert_eq!(completed.strings.len(), 9);
        Ok(())
    }

    #[test]
    fn invalid_symbols_return_errors() -> eyre::Result<()> {
        let mut metadata = metadata();
        let context = MetadataLoweringContext::new(&metadata, &symbols())?;
        assert!(context.function_index("missing").is_err());
        assert!(context.label_address("missing").is_err());
        // `done` is a symbol but not a declared function.
        assert!(context.function_address("done").is_err());

        let mut duplicate = symbols();
        duplicate.push(Symbol {
            name: "done".into(),
            address: 1,
        });
        assert!(MetadataLoweringContext::new(&metadata, &duplicate).is_err());

        let context = MetadataLoweringContext::new(&metadata, &[])?;
        let err = context.function_address("first").unwrap_err();
        assert!(err.to_string().contains("no `@first:` symbol"), "{err}");

        metadata.functions[0].name = 99;
        assert!(MetadataLoweringContext::new(&metadata, &symbols()).is_err());
        metadata.functions[0].name = 1;
        assert!(MetadataLoweringContext::new(&metadata, &symbols()).is_err());
        Ok(())
    }

    #[test]
    fn resolve_functions_derives_ranges_from_symbols() -> eyre::Result<()> {
        let metadata = metadata();
        let functions = metadata.resolve_functions(&symbols(), 9)?;
        // Table order is preserved; ranges follow address order.
        assert_eq!(
            functions
                .iter()
                .map(|f| (f.name, f.start_address, f.end_address))
                .collect::<Vec<_>>(),
            [(0, 7, 9), (1, 0, 7)]
        );

        let err = metadata.resolve_functions(&symbols(), 5).unwrap_err();
        assert!(
            err.to_string().contains("outside the instruction stream"),
            "{err}"
        );

        let err = metadata.resolve_functions(&symbols()[..2], 9).unwrap_err();
        assert!(
            err.to_string()
                .contains("function `@later` (metadata.functions[0]) has no `@later:` symbol"),
            "{err}"
        );
        Ok(())
    }

    #[test]
    fn map_extra_preserves_all_tables_without_requiring_clone() {
        struct Extra(String);
        let original = metadata();
        let converted = metadata().map_extra(|_| Extra("device".into()));
        let converted = converted.map_extra(|extra| extra.0.len());
        assert_eq!(converted.extra, 6);
        assert_eq!(converted.functions, original.functions);
        assert_eq!(converted.types, original.types);
        assert_eq!(converted.strings, original.strings);
        assert_eq!(converted.constants, original.constants);
        assert_eq!(converted.source_symbols, original.source_symbols);
        assert_eq!(converted.main_function, original.main_function);
    }
}
