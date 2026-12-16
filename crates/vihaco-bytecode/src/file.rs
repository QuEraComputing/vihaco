// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use super::{
    context::{BytecodeGlobalContext, ContextHandle},
    section::{BytecodeSectionView, SSTSectionView},
};
use crate::container::SectionEntry;

/// A parsed bytecode file: a global context plus a flat table of named sections.
#[derive(Debug, Clone)]
pub struct BytecodeFile<C> {
    contents: Vec<u8>,
    context: ContextHandle<C>,
    sections: Vec<SectionEntry>,
}

impl<C> BytecodeFile<C> {
    pub fn context(&self) -> &C {
        self.context.get()
    }

    pub fn context_handle(&self) -> ContextHandle<C> {
        self.context.clone()
    }

    /// All sections, in file order.
    pub fn sections(&self) -> impl ExactSizeIterator<Item = BytecodeSectionView<'_, C>> + '_ {
        self.sections.iter().map(|entry| self.view(entry))
    }

    /// The section named `name`, if present.
    pub fn section(&self, name: &str) -> Option<BytecodeSectionView<'_, C>> {
        self.sections
            .iter()
            .find(|entry| entry.name == name)
            .map(|entry| self.view(entry))
    }

    fn view<'bc>(&'bc self, entry: &'bc SectionEntry) -> BytecodeSectionView<'bc, C> {
        BytecodeSectionView::from_parts(self.contents.as_slice(), self.context.clone(), entry)
    }
}

impl<C> BytecodeFile<C>
where
    C: BytecodeGlobalContext,
{
    /// Parse a bytecode file from bytes.
    pub fn from_bytes(bytes: Vec<u8>) -> eyre::Result<Self> {
        let context_range = crate::container::bytecode::context_range(&bytes)?;
        let context = C::from_bytes(
            bytes
                .get(context_range)
                .ok_or_else(|| eyre::eyre!("global context is out of bounds"))?,
        )?;
        let parsed = crate::container::bytecode::parse_file(&bytes, |index| {
            context.section_name(index).map(ToOwned::to_owned)
        })?;

        Ok(BytecodeFile {
            contents: bytes,
            context: ContextHandle::new(context),
            sections: parsed.sections,
        })
    }
}

/// An SST file and its named sections in source order.
#[derive(Debug, Clone)]
pub struct SSTFile {
    contents: String,
    sections: Vec<SectionEntry>,
}

impl SSTFile {
    /// Parse the framing and retain the source for borrowed section views.
    pub fn from_text(text: &str) -> eyre::Result<Self> {
        let sections = crate::container::sst::parse_file(text)?;
        Ok(Self {
            contents: text.to_owned(),
            sections,
        })
    }

    /// All sections, in file order.
    pub fn sections(&self) -> impl ExactSizeIterator<Item = SSTSectionView<'_>> + '_ {
        self.sections
            .iter()
            .map(|entry| SSTSectionView::from_parts(&self.contents, entry))
    }

    /// The section named `name`, if present.
    pub fn section(&self, name: &str) -> Option<SSTSectionView<'_>> {
        self.sections().find(|section| section.name() == name)
    }
}
