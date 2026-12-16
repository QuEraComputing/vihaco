// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Raising a loaded module back to source: the name lookups instructions
//! use to [`Raise`](vihaco_abi::Raise) themselves, and the standard header
//! rebuilt from the module's tables.
//!
//! Raising is the inverse of lowering. Where lowering resolved `@name`
//! operands to addresses and indices and interned string literals, raising
//! looks the names and the text up again. The capability traits mirror the
//! lowering ones ([`LabelNames`] for `LabelLookup`, [`FunctionNames`] for
//! `FunctionLookup`, [`StringTable`] for `StringIntern`), so dialect `Raise`
//! implementations stay generic over the context. [`RaiseContext`]
//! implements all three for a loaded [`LocalModule`].

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use vihaco_abi::TypeId;

use crate::module::{Constant, FunctionId, StringId};
use crate::module::{
    ConstantDirective, FunctionDirective, LocalModule, NoInfo, ProgramDirective, Symbol, TypeBody,
    TypeDef, TypeDirective, TypeExpr, TypeKind, type_expr,
};

/// Name the symbol at an instruction address, for branch targets.
pub trait LabelNames {
    /// A symbol defined at `address`.
    ///
    /// # Errors
    /// Fails if no symbol is defined there.
    fn label_name(&self, address: u32) -> eyre::Result<&str>;
}

/// Name functions, for calls and function references.
///
/// Calls hold an executable address; reference constants hold a
/// function-table index. These are separate lookups, as in lowering.
pub trait FunctionNames {
    /// The name of function-table entry `index`.
    fn function_name(&self, index: u32) -> eyre::Result<&str>;
    /// The name of a function that starts at `address`.
    fn function_at(&self, address: u32) -> eyre::Result<&str>;
}

/// Read the section's string table, for string operands.
pub trait StringTable {
    /// The text of `strings[index]`.
    fn string(&self, index: u32) -> eyre::Result<&str>;
}

/// Resolve typed CPU operands to their canonical SST spelling.
pub trait TypeNames {
    fn struct_layout(&self, id: TypeId) -> eyre::Result<(&str, u32)>;
    fn field_name(&self, id: TypeId, slot: u32) -> eyre::Result<&str>;
    fn array_type(&self, id: TypeId) -> eyre::Result<TypeExpr>;
}

/// Name lookups backed by a loaded module: its symbol table, function
/// table, and string table.
///
/// Every lookup only reads the tables; nothing is invented. A label lookup
/// for an address without a symbol fails and is remembered, so a
/// disassembler can raise once, read [`unlabeled`](Self::unlabeled), add
/// symbols for those addresses, and raise again with
/// [`with_symbols`](Self::with_symbols).
///
/// When several symbols share an address, the first one in table order
/// names it; likewise for functions that start at the same address.
#[derive(Debug, Clone)]
pub struct RaiseContext {
    strings: Vec<String>,
    functions: Vec<String>,
    types: Vec<TypeDef>,
    array_uses: RefCell<Vec<TypeId>>,
    function_starts: HashMap<u32, usize>,
    labels: HashMap<u32, String>,
    unlabeled: RefCell<BTreeSet<u32>>,
}

impl RaiseContext {
    /// Lookups for `module`, naming addresses with its own symbol table.
    ///
    /// # Errors
    /// Fails if a function's name is not in the string table.
    pub fn new<I, Info>(module: &LocalModule<I, Info>) -> eyre::Result<Self> {
        Self::with_symbols(module, &module.symbols)
    }

    /// Lookups for `module`, naming addresses with `symbols` instead of the
    /// module's symbol table, for example the module's symbols plus
    /// synthesized labels.
    ///
    /// # Errors
    /// Fails if a function's name is not in the string table.
    pub fn with_symbols<I, Info>(
        module: &LocalModule<I, Info>,
        symbols: &[Symbol],
    ) -> eyre::Result<Self> {
        let mut functions = Vec::with_capacity(module.functions.len());
        let mut function_starts = HashMap::new();
        for (index, function) in module.functions.iter().enumerate() {
            let name = module.strings.get(function.name as usize).ok_or_else(|| {
                eyre::eyre!(
                    "functions[{index}].name: index {} is outside the string table of length {}",
                    function.name,
                    module.strings.len()
                )
            })?;
            functions.push(name.clone());
            function_starts
                .entry(function.start_address)
                .or_insert(index);
        }
        let mut labels = HashMap::with_capacity(symbols.len());
        for symbol in symbols {
            labels
                .entry(symbol.address)
                .or_insert_with(|| symbol.name.clone());
        }
        Ok(Self {
            strings: module.strings.clone(),
            functions,
            types: module.types.clone(),
            array_uses: RefCell::default(),
            function_starts,
            labels,
            unlabeled: RefCell::new(BTreeSet::new()),
        })
    }

    fn structure(&self, id: TypeId) -> eyre::Result<(&str, &[crate::module::FieldInfo])> {
        let Some(TypeDef {
            name: Some(name),
            kind: TypeKind::Struct(fields),
        }) = self.types.get(id.0 as usize)
        else {
            eyre::bail!("expected struct at type {id}");
        };
        Ok((self.string(*name)?, fields))
    }

    /// Replay array uses in instruction order against the reconstructed header.
    /// An unreferenced or reordered anonymous entry has no faithful SST spelling.
    pub fn check_array_order(
        &self,
        metadata: &mut crate::module::ProgramMetadata,
    ) -> eyre::Result<()> {
        let mut context = crate::loader::MetadataLoweringContext::new(metadata, &[])?;
        for &id in self.array_uses.borrow().iter() {
            let expr = type_expr(id.into(), &self.types, &self.strings)?;
            eyre::ensure!(
                context.array_id(&expr)? == id,
                "SST would change array type ID {id}"
            );
        }
        context.finish(metadata);
        let anonymous = |d: &&TypeDef| d.name.is_none();
        eyre::ensure!(
            metadata
                .types
                .iter()
                .filter(anonymous)
                .eq(self.types.iter().filter(anonymous)),
            "SST cannot reproduce the anonymous array table"
        );
        Ok(())
    }

    /// Every address a [`label_name`](LabelNames::label_name) lookup asked
    /// for that has no symbol, in ascending order.
    pub fn unlabeled(&self) -> Vec<u32> {
        self.unlabeled.borrow().iter().copied().collect()
    }
}

impl LabelNames for RaiseContext {
    fn label_name(&self, address: u32) -> eyre::Result<&str> {
        match self.labels.get(&address) {
            Some(name) => Ok(name),
            None => {
                self.unlabeled.borrow_mut().insert(address);
                Err(eyre::eyre!(
                    "no symbol is defined at address {address:#06x}"
                ))
            }
        }
    }
}

impl FunctionNames for RaiseContext {
    fn function_name(&self, index: u32) -> eyre::Result<&str> {
        self.functions
            .get(index as usize)
            .map(String::as_str)
            .ok_or_else(|| {
                eyre::eyre!(
                    "function index {index} is outside the function table of length {}",
                    self.functions.len()
                )
            })
    }

    fn function_at(&self, address: u32) -> eyre::Result<&str> {
        self.function_starts
            .get(&address)
            .map(|&index| self.functions[index].as_str())
            .ok_or_else(|| eyre::eyre!("no function starts at address {address:#06x}"))
    }
}

impl StringTable for RaiseContext {
    fn string(&self, index: u32) -> eyre::Result<&str> {
        self.strings
            .get(index as usize)
            .map(String::as_str)
            .ok_or_else(|| {
                eyre::eyre!(
                    "string index {index} is outside the string table of length {}",
                    self.strings.len()
                )
            })
    }
}

impl TypeNames for RaiseContext {
    fn struct_layout(&self, id: TypeId) -> eyre::Result<(&str, u32)> {
        let (name, fields) = self.structure(id)?;
        Ok((name, u32::try_from(fields.len())?))
    }
    fn field_name(&self, id: TypeId, slot: u32) -> eyre::Result<&str> {
        let field = self
            .structure(id)?
            .1
            .get(slot as usize)
            .ok_or_else(|| eyre::eyre!("invalid field {slot} for type {id}"))?;
        self.string(field.name)
    }
    fn array_type(&self, id: TypeId) -> eyre::Result<TypeExpr> {
        eyre::ensure!(
            matches!(
                self.types.get(id.0 as usize).map(|d| &d.kind),
                Some(TypeKind::Array(_))
            ),
            "expected array at type {id}"
        );
        let expr = type_expr(id.into(), &self.types, &self.strings)?;
        self.array_uses.borrow_mut().push(id);
        Ok(expr)
    }
}

/// Decode a literal word that lowering encoded, requiring that encoding it
/// again gives back the same word.
///
/// Raising must be faithful: a word such as a `bool` other than `0` or `1`
/// has no literal that lowers back to it, so `what` names the literal kind in
/// the error.
pub fn decode_canonical<T: Copy>(
    word: u64,
    decode: impl FnOnce(u64) -> T,
    encode: impl FnOnce(T) -> u64,
    what: &str,
) -> eyre::Result<T> {
    let value = decode(word);
    eyre::ensure!(
        encode(value) == word,
        "word {word:#x} is not the encoding of any {what} literal"
    );
    Ok(value)
}

/// Application header directives that describe a module's `extra`
/// metadata: the inverse of the application's header collection.
///
/// A disassembler writes these before the standard directives. `NoInfo`
/// has none.
pub trait ExtraDirectives<D> {
    /// The directives, in header order.
    fn extra_directives(&self) -> eyre::Result<Vec<D>>;
}

impl<D> ExtraDirectives<D> for NoInfo {
    fn extra_directives(&self) -> eyre::Result<Vec<D>> {
        Ok(Vec::new())
    }
}

/// The standard header directives that describe `module`'s tables.
///
/// In order: one `.file` before each run of consecutive `.func`s that share
/// a file (none for a leading run in the empty file `""`), one `.func` per
/// function in table order, the `.entry`, one `.const` per constant (string
/// and function constants by their text and name), and the
/// `.source_symbol`s. Assembling these directives yields the module's
/// functions, constants, entry, and source symbols again, and a string
/// table that starts with the same strings when the module was loaded from
/// SST.
///
/// # Errors
/// Fails if a table refers to a string or function that does not exist.
pub fn header_directives<I, Info>(
    module: &LocalModule<I, Info>,
) -> eyre::Result<Vec<ProgramDirective>> {
    crate::types::validate_table(&module.types, &module.strings)?;
    let string = |index: u32, what: &dyn Fn() -> String| {
        module.strings.get(index as usize).cloned().ok_or_else(|| {
            eyre::eyre!(
                "{}: string index {index} is outside the string table of length {}",
                what(),
                module.strings.len()
            )
        })
    };
    let function_name = |index: u32, what: &dyn Fn() -> String| {
        let function = module.functions.get(index as usize).ok_or_else(|| {
            eyre::eyre!(
                "{}: function index {index} is outside the function table of length {}",
                what(),
                module.functions.len()
            )
        })?;
        string(function.name, &|| format!("functions[{index}].name"))
    };

    let mut directives = Vec::new();
    let mut file = String::new();
    for (index, function) in module.functions.iter().enumerate() {
        let path = |field: &str| format!("functions[{index}].{field}");
        let function_file = string(function.file, &|| path("file"))?;
        if function_file != file {
            directives.push(ProgramDirective::File(function_file.clone()));
            file = function_file;
        }
        let params = function
            .signature
            .params
            .iter()
            .map(|param| {
                Ok((
                    string(param.name, &|| path("params"))?,
                    type_expr(param.ty, &module.types, &module.strings)?,
                ))
            })
            .collect::<eyre::Result<_>>()?;
        directives.push(ProgramDirective::Function(FunctionDirective {
            name: string(function.name, &|| path("name"))?,
            params,
            ret: function
                .signature
                .ret
                .iter()
                .map(|ty| type_expr(*ty, &module.types, &module.strings))
                .collect::<eyre::Result<_>>()?,
            locals: function.local_count,
        }));
    }
    if let Some(main) = module.main_function {
        directives.push(ProgramDirective::Entry(function_name(main, &|| {
            "main_function".to_owned()
        })?));
    }
    for (index, constant) in module.constants.iter().enumerate() {
        let what = || format!("constants[{index}]");
        let directive = match *constant {
            Constant::String(StringId(id)) => ConstantDirective::Str(string(id, &what)?),
            Constant::Function(FunctionId(id)) => {
                ConstantDirective::Function(function_name(id, &what)?)
            }
            Constant::Scalar(value) => ConstantDirective::Scalar(value),
        };
        directives.push(ProgramDirective::Const(directive));
    }
    for (index, def) in module.types.iter().enumerate() {
        let Some(id) = def.name else { continue };
        let name = string(id, &|| format!("types[{index}].name"))?;
        let body = match &def.kind {
            TypeKind::Scalar(s) => TypeBody::Scalar(*s),
            TypeKind::Array(elem) => {
                TypeBody::Array(type_expr(*elem, &module.types, &module.strings)?)
            }
            TypeKind::Struct(fields) => TypeBody::Struct(
                fields
                    .iter()
                    .enumerate()
                    .map(|(slot, field)| {
                        Ok((
                            string(field.name, &|| {
                                format!("types[{index}].fields[{slot}].name")
                            })?,
                            type_expr(field.ty, &module.types, &module.strings)?,
                        ))
                    })
                    .collect::<eyre::Result<_>>()?,
            ),
        };
        directives.push(ProgramDirective::Type(TypeDirective { name, body }));
    }
    directives.extend(
        module
            .source_symbols
            .iter()
            .cloned()
            .map(ProgramDirective::SourceSymbol),
    );
    Ok(directives)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::module::{FunctionInfo, Parameter, ProgramHeader, Signature, SourceSymbolInfo};
    use vihaco_abi::{Scalar, ScalarType};

    fn function(name: u32, file: u32, start: u32, end: u32) -> FunctionInfo {
        FunctionInfo {
            name,
            signature: Signature {
                params: vec![Parameter {
                    name: 2,
                    ty: ScalarType::U64.into(),
                }],
                ret: vec![ScalarType::U64.into()],
            },
            local_count: 1,
            start_address: start,
            end_address: end,
            file,
        }
    }

    fn module() -> LocalModule<()> {
        LocalModule {
            types: vec![],
            code: vec![(); 4],
            functions: vec![function(0, 3, 2, 4), function(1, 3, 0, 2)],
            symbols: vec![
                Symbol {
                    name: "main".into(),
                    address: 0,
                },
                Symbol {
                    name: "loop".into(),
                    address: 1,
                },
                Symbol {
                    name: "helper".into(),
                    address: 2,
                },
            ],
            constants: vec![
                Constant::Scalar(Scalar::U64(7)),
                Constant::String(StringId(4)),
                Constant::Function(FunctionId(0)),
            ],
            strings: ["helper", "main", "x", "a.sst", "hi"]
                .map(String::from)
                .to_vec(),
            main_function: Some(1),
            source_symbols: vec![SourceSymbolInfo {
                index: 9,
                name: "user".into(),
            }],
            extra: NoInfo,
        }
    }

    #[test]
    fn lookups_name_addresses_functions_and_strings() -> eyre::Result<()> {
        let module = module();
        let context = RaiseContext::new(&module)?;
        assert_eq!(context.label_name(1)?, "loop");
        assert_eq!(context.label_name(0)?, "main");
        assert_eq!(context.function_name(0)?, "helper");
        assert_eq!(context.function_at(0)?, "main");
        assert_eq!(context.string(4)?, "hi");
        assert!(context.function_at(1).is_err());
        assert!(context.string(5).is_err());
        assert!(context.function_name(2).is_err());
        assert!(context.label_name(3).is_err());
        assert!(context.label_name(9).is_err());
        assert_eq!(context.unlabeled(), [3, 9]);

        let extra = [Symbol {
            name: "L0003".into(),
            address: 3,
        }];
        let mut symbols = module.symbols.clone();
        symbols.extend(extra);
        let context = RaiseContext::with_symbols(&module, &symbols)?;
        assert_eq!(context.label_name(3)?, "L0003");
        assert!(context.unlabeled().is_empty());
        Ok(())
    }

    #[test]
    fn the_rebuilt_header_assembles_to_the_same_tables() -> eyre::Result<()> {
        let module = module();
        let directives = header_directives(&module)?;
        assert!(matches!(&directives[0], ProgramDirective::File(file) if file == "a.sst"));
        let metadata = directives
            .into_iter()
            .collect::<ProgramHeader>()
            .finish(NoInfo)?;
        assert_eq!(metadata.strings, module.strings);
        assert_eq!(metadata.constants, module.constants);
        assert_eq!(metadata.main_function, module.main_function);
        assert_eq!(metadata.source_symbols, module.source_symbols);
        let functions = metadata.resolve_functions(&module.symbols, module.code.len())?;
        assert_eq!(functions, module.functions);
        Ok(())
    }

    #[test]
    fn files_are_written_once_per_run_and_reset_to_the_empty_file() -> eyre::Result<()> {
        let mut module = module();
        module.strings.push(String::new());
        module.functions[0].file = 5;
        module.functions.push(function(1, 3, 0, 2));
        let files: Vec<String> = header_directives(&module)?
            .into_iter()
            .filter_map(|directive| match directive {
                ProgramDirective::File(file) => Some(file),
                _ => None,
            })
            .collect();
        assert_eq!(files, ["a.sst"]);
        module.functions.swap(0, 1);
        let files: Vec<String> = header_directives(&module)?
            .into_iter()
            .filter_map(|directive| match directive {
                ProgramDirective::File(file) => Some(file),
                _ => None,
            })
            .collect();
        assert_eq!(files, ["a.sst", "", "a.sst"]);
        Ok(())
    }

    #[test]
    fn literal_words_must_be_canonical() {
        let bool_word = |word| {
            decode_canonical(
                word,
                vihaco_abi::word::decode_bool,
                vihaco_abi::word::encode_bool,
                "bool",
            )
        };
        assert!(bool_word(1).unwrap());
        assert!(!bool_word(0).unwrap());
        let error = bool_word(5).unwrap_err();
        assert_eq!(
            error.to_string(),
            "word 0x5 is not the encoding of any bool literal"
        );
    }
}
