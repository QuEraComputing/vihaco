// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use crate::{Extra, Limits, Machine, metadata, numbers::*};
use eyre::{Result, WrapErr, ensure, eyre};
use std::collections::HashSet;
use vihaco_module::module::{LocalModule, NoInfo};

const SIGNATURE: &[u8; 4] = b"VBC3";

/// An owned, complete section staged for [assemble].
pub struct Encoded {
    name: String,
    entry: Vec<u8>,
    data: Vec<u8>,
}

fn check_name(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty() && !name.contains(';') && !name.contains(char::is_whitespace),
        "bad section name"
    );
    Ok(())
}

impl Encoded {
    /// Encode a validated module for the selected composite.
    pub fn new<M: Machine>(name: &str, m: &LocalModule<M::Op>) -> Result<Self> {
        Self::new_with_extra::<M>(name, m)
    }

    /// Encode a module with application-defined metadata.
    pub fn new_with_extra<M: Machine>(
        name: &str,
        m: &LocalModule<M::Op, impl Extra>,
    ) -> Result<Self> {
        check_name(name)?;
        let mut data = metadata::write(m).wrap_err_with(|| format!("metadata for {name}"))?;
        let mut entry = Vec::new();
        string(&mut entry, name)?;
        size(&mut entry, data.len())?;
        size(&mut entry, m.code.len())?;
        let mut code = Vec::new();
        for (pc, op) in m.code.iter().enumerate() {
            let start = code.len();
            M::emit(op, &m.types, &mut code).wrap_err_with(|| format!("{name} PC {pc}"))?;
            ensure!(code.len().saturating_sub(start) >= 3, "missing route");
            size(&mut data, code.len())?;
        }
        size(&mut entry, code.len())?;
        data.extend(code);
        Ok(Self {
            name: name.into(),
            entry,
            data,
        })
    }
}

/// Write the directory followed by all section bodies in the supplied order.
pub fn assemble(sections: Vec<Encoded>) -> Result<Vec<u8>> {
    let mut out = SIGNATURE.to_vec();
    size(&mut out, sections.len())?;
    let mut seen = HashSet::new();
    for s in &sections {
        ensure!(seen.insert(&s.name), "duplicate section");
        out.extend(&s.entry);
    }
    for s in sections {
        out.extend(s.data);
    }
    Ok(out)
}

/// A borrowed VBC3 image. Only directory entries and region lengths are checked on open.
pub struct Directory<'a>(Vec<Section<'a>>);

/// A bounded view. Loading one section never decodes its siblings.
pub struct Section<'a> {
    limits: &'a Limits,
    offset: usize,
    name: &'a str,
    metadata: &'a [u8],
    ends: &'a [u8],
    code: &'a [u8],
}

impl<'a> Directory<'a> {
    /// Index all sections without selecting a machine.
    pub fn open(bytes: &'a [u8]) -> Result<Self> {
        Self::open_with_limits(bytes, &Limits::DEFAULT)
    }

    /// Borrow the reader policy for all sections. Raw inspection is still
    /// possible when a particular section exceeds a typed loading limit.
    pub fn open_with_limits(bytes: &'a [u8], limits: &'a Limits) -> Result<Self> {
        ensure!(
            bytes.len() <= limits.max_image_bytes,
            "image size {} exceeds limit {} bytes",
            bytes.len(),
            limits.max_image_bytes
        );
        let mut r = Input::new(bytes);
        ensure!(r.cut(4)? == SIGNATURE, "unrecognized image");
        let mut seen = HashSet::new();
        let entries = r.list("section", limits.max_sections, |r| {
            let name = r.text()?;
            check_name(name)?;
            ensure!(seen.insert(name), "duplicate section");
            let meta = usize::try_from(r.word()?)?;
            let count = usize::try_from(r.word()?)?;
            Ok((name, meta, count, usize::try_from(r.word()?)?))
        })?;
        let mut sections = Vec::new();
        for (name, meta, count, len) in entries {
            let offset = bytes.len() - r.rest().len();
            let metadata = r.cut(meta)?;
            let ends = r.cut(
                count
                    .checked_mul(4)
                    .ok_or_else(|| eyre!("index overflow"))?,
            )?;
            let code = r.cut(len)?;
            sections.push(Section {
                limits,
                offset,
                name,
                metadata,
                ends,
                code,
            });
        }
        ensure!(r.rest().is_empty(), "trailing image bytes");
        Ok(Self(sections))
    }
    pub fn sections(&self) -> &[Section<'a>] {
        &self.0
    }
    pub fn select(&self, name: &str) -> Result<&Section<'a>> {
        self.0
            .iter()
            .find(|s| s.name == name)
            .ok_or_else(|| eyre!("missing section {name}"))
    }
}

impl<'a> Section<'a> {
    pub fn name(&self) -> &str {
        self.name
    }
    pub fn count(&self) -> usize {
        self.ends.len() / 4
    }
    fn boundary(&self, pc: usize) -> Result<usize> {
        if pc == 0 {
            return Ok(0);
        }
        let mut src = Input::new(&self.ends[(pc - 1) * 4..]);
        Ok(usize::try_from(src.word()?)?)
    }
    /// A bounded raw slice. This performs no instruction decoding.
    pub fn record(&self, pc: usize) -> Result<&'a [u8]> {
        ensure!(pc < self.count(), "PC outside section");
        let range = self.boundary(pc)?..self.boundary(pc + 1)?;
        self.code
            .get(range)
            .filter(|s| s.len() >= 3)
            .ok_or_else(|| eyre!("invalid PC range at {pc}"))
    }
    /// Decode with the selected machine and bind all declarations.
    /// Two machines may assign different meanings to the same record.
    pub fn load<M: Machine>(&self) -> Result<LocalModule<M::Op>> {
        self.load_with_extra::<M, NoInfo>()
    }

    /// Decode a section with application-defined metadata.
    pub fn load_with_extra<M: Machine, E: Extra>(&self) -> Result<LocalModule<M::Op, E>> {
        ensure!(
            self.count() <= usize::try_from(self.limits.max_instructions)?,
            "{} instruction count {} exceeds limit {}",
            self.name,
            self.count(),
            self.limits.max_instructions
        );
        ensure!(
            self.boundary(self.count())? == self.code.len(),
            "bad last end"
        );
        let (md, labels) = metadata::read::<E>(self.metadata, self.limits)
            .wrap_err_with(|| format!("{} metadata at byte {}", self.name, self.offset))?;
        md.validate_types()?;
        let mut code = Vec::new();
        let mut offset = self.offset + self.metadata.len() + self.ends.len();
        for pc in 0..self.count() {
            let record = self.record(pc)?;
            let op = M::parse(record, &md.types)
                .wrap_err_with(|| format!("{} PC {pc} at byte {offset}", self.name))?;
            offset += record.len();
            code.try_reserve(1)?;
            code.push(op);
        }
        md.into_module(code, labels)
    }
}
