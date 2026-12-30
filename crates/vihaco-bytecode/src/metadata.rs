// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use crate::{Extra, Limits, numbers::*};
use eyre::{Result, bail, ensure};
use std::collections::HashSet;
use vihaco_abi::{Scalar, ScalarType, TypeId, TypeRef};
use vihaco_module::module::*;

const TYPES: [ScalarType; 7] = [
    ScalarType::Bool,
    ScalarType::I32,
    ScalarType::U32,
    ScalarType::F32,
    ScalarType::I64,
    ScalarType::U64,
    ScalarType::F64,
];

fn ty(dst: &mut Vec<u8>, t: TypeRef) {
    match t {
        TypeRef::Scalar(s) => dst.push(TYPES.iter().position(|v| *v == s).unwrap() as u8),
        TypeRef::StringRef => dst.push(7),
        TypeRef::FunctionRef => dst.push(8),
        TypeRef::Defined(TypeId(id)) => {
            dst.push(9);
            put(dst, id);
        }
    }
}

fn reference(r: &mut Input<'_>) -> Result<TypeRef> {
    Ok(match r.byte()? {
        b @ 0..=6 => TypeRef::Scalar(TYPES[b as usize]),
        7 => TypeRef::StringRef,
        8 => TypeRef::FunctionRef,
        9 => TypeRef::Defined(TypeId(r.word()?)),
        _ => {
            bail!("bad type reference");
        }
    })
}

fn optional(id: u32) -> Option<u32> {
    (id != u32::MAX).then_some(id)
}

fn constant(dst: &mut Vec<u8>, c: Constant) {
    use Constant::{Function, String};
    match c {
        Constant::Scalar(v) => match v {
            Scalar::Bool(x) => dst.extend([0, u8::from(x)]),
            Scalar::I32(x) => {
                dst.push(1);
                dst.extend(x.to_le_bytes());
            }
            Scalar::U32(x) => {
                dst.push(2);
                put(dst, x);
            }
            Scalar::F32(x) => {
                dst.push(3);
                dst.extend(x.to_le_bytes());
            }
            Scalar::I64(x) => {
                dst.push(4);
                dst.extend(x.to_le_bytes());
            }
            Scalar::U64(x) => {
                dst.push(5);
                dst.extend(x.to_le_bytes());
            }
            Scalar::F64(x) => {
                dst.push(6);
                dst.extend(x.to_le_bytes());
            }
        },
        String(StringId(i)) => {
            dst.push(7);
            put(dst, i);
        }
        Function(FunctionId(i)) => {
            dst.push(8);
            put(dst, i);
        }
    }
}

fn value(r: &mut Input<'_>) -> Result<Constant> {
    Ok(Constant::Scalar(match r.byte()? {
        0 => Scalar::Bool(match r.byte()? {
            0 => false,
            1 => true,
            _ => {
                bail!("bad boolean");
            }
        }),
        1 => Scalar::I32(r.word()? as i32),
        2 => Scalar::U32(r.word()?),
        3 => Scalar::F32(f32::from_bits(r.word()?)),
        4 => Scalar::I64(r.long()? as i64),
        5 => Scalar::U64(r.long()?),
        6 => Scalar::F64(f64::from_bits(r.long()?)),
        7 => return Ok(Constant::String(StringId(r.word()?))),
        8 => return Ok(Constant::Function(FunctionId(r.word()?))),
        _ => {
            bail!("bad constant");
        }
    }))
}

// Keep literal strings unrestricted. Only names occupying a syntactic
// identifier position are subject to SST's name grammar.
fn validate_names<'a>(
    strings: &[String],
    labels: &[Symbol],
    functions: impl Iterator<Item = (u32, &'a Signature)>,
    types: &[TypeDef],
) -> Result<()> {
    let mut unique = HashSet::new();
    ensure!(
        strings.iter().all(|s| unique.insert(s)),
        "duplicate interned string"
    );
    // A long parameter or field name can be shared by many declarations.
    // Check the spelling once, only when the string is used as a name.
    let mut checked = vec![false; strings.len()];
    let mut check = |id: u32| -> Result<()> {
        let index = id as usize;
        let valid = checked
            .get_mut(index)
            .ok_or_else(|| eyre::eyre!("invalid name at string {id}"))?;
        if !*valid {
            ensure!(
                is_program_name(&strings[index]),
                "invalid name at string {id}"
            );
            *valid = true;
        }
        Ok(())
    };
    for label in labels {
        ensure!(is_program_name(&label.name), "invalid label name");
    }
    for (id, signature) in functions {
        check(id)?;
        for p in &signature.params {
            check(p.name)?;
        }
    }
    for def in types {
        if let Some(id) = def.name {
            check(id)?;
        }
        if let TypeKind::Struct(fields) = &def.kind {
            for f in fields {
                check(f.name)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn write<I, E: Extra>(m: &LocalModule<I, E>) -> Result<Vec<u8>> {
    m.validate_metadata()?;
    validate_names(
        &m.strings,
        &m.symbols,
        m.functions.iter().map(|f| (f.name, &f.signature)),
        &m.types,
    )?;
    let mut out = Vec::new();
    let w = &mut out;
    put(w, m.main_function.unwrap_or(u32::MAX));
    size(w, m.strings.len())?;
    for s in &m.strings {
        string(w, s)?;
    }
    size(w, m.symbols.len())?;
    for label in &m.symbols {
        put(w, label.address);
        string(w, &label.name)?;
    }
    size(w, m.functions.len())?;
    for f in &m.functions {
        put(w, f.name);
        put(w, f.file);
        put(w, f.local_count);
        size(w, f.signature.params.len())?;
        for p in &f.signature.params {
            put(w, p.name);
            ty(w, p.ty);
        }
        size(w, f.signature.ret.len())?;
        for t in &f.signature.ret {
            ty(w, *t);
        }
    }
    size(w, m.types.len())?;
    for t in &m.types {
        ensure!(t.name != Some(u32::MAX), "invalid name ID");
        put(w, t.name.unwrap_or(u32::MAX));
        match &t.kind {
            TypeKind::Scalar(s) => ty(w, (*s).into()),
            TypeKind::Array(t) => {
                w.push(10);
                ty(w, *t);
            }
            TypeKind::Struct(fields) => {
                w.push(11);
                size(w, fields.len())?;
                for field in fields {
                    put(w, field.name);
                    ty(w, field.ty);
                }
            }
        }
    }
    size(w, m.constants.len())?;
    for c in &m.constants {
        constant(w, *c);
    }
    size(w, m.source_symbols.len())?;
    for s in &m.source_symbols {
        put(w, s.index);
        string(w, &s.name)?;
    }
    m.extra.encode(w)?;
    Ok(out)
}

type Declarations<T> = (ProgramMetadata<T>, Vec<Symbol>);
pub(crate) fn read<E: Extra>(bytes: &[u8], limits: &Limits) -> Result<Declarations<E>> {
    let mut r = Input::new(bytes);
    let main_function = optional(r.word()?);
    let strings = r.list("string", limits.max_strings, |r| Ok(r.text()?.to_owned()))?;
    let labels = r.list("symbol", limits.max_symbols, |r| {
        Ok(Symbol {
            address: r.word()?,
            name: r.text()?.into(),
        })
    })?;
    let functions = r.list("function", limits.max_functions, |r| {
        Ok(FunctionDecl {
            name: r.word()?,
            file: r.word()?,
            local_count: r.count("local", limits.max_locals_per_function)?,
            signature: Signature {
                params: r.list("parameter", limits.max_params_per_function, |r| {
                    Ok(Parameter {
                        name: r.word()?,
                        ty: reference(r)?,
                    })
                })?,
                ret: r.list("result", limits.max_results_per_function, reference)?,
            },
        })
    })?;
    let types = r.list("type", limits.max_types, |r| {
        Ok(TypeDef {
            name: optional(r.word()?),
            kind: match r.byte()? {
                b @ 0..=6 => TypeKind::Scalar(TYPES[b as usize]),
                10 => TypeKind::Array(reference(r)?),
                11 => TypeKind::Struct(r.list("field", limits.max_fields_per_struct, |r| {
                    Ok(FieldInfo {
                        name: r.word()?,
                        ty: reference(r)?,
                    })
                })?),
                _ => {
                    bail!("bad type definition");
                }
            },
        })
    })?;
    validate_names(
        &strings,
        &labels,
        functions.iter().map(|f| (f.name, &f.signature)),
        &types,
    )?;
    let constants = r.list("constant", limits.max_constants, value)?;
    let source_symbols = r.list("source symbol", limits.max_source_symbols, |r| {
        Ok(SourceSymbolInfo {
            index: r.word()?,
            name: r.text()?.into(),
        })
    })?;
    Ok((
        ProgramMetadata {
            main_function,
            strings,
            functions,
            types,
            constants,
            source_symbols,
            extra: E::decode(r.rest())?,
        },
        labels,
    ))
}
