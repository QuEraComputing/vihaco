// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

mod scan;
#[cfg(test)]
mod tests;
pub use scan::{
    SSTBlockLayout, SSTFramingError, SSTLayout, SSTSectionLayout, VERSION as SST_VERSION,
    scan as scan_sst,
};
pub trait SSTHeader: Sized + vihaco_abi::traits::FromText {}
#[derive(Clone, Debug)]
struct SectionEntry {
    name: String,
    header: std::ops::Range<usize>,
    code: std::ops::Range<usize>,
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
        let sections = scan::parse_file(text)?;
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

/// A lightweight view into one section of an SST file.
#[derive(Clone)]
pub struct SSTSectionView<'bc> {
    contents: &'bc str,
    entry: &'bc SectionEntry,
}

impl<'bc> SSTSectionView<'bc> {
    fn from_parts(contents: &'bc str, entry: &'bc SectionEntry) -> Self {
        Self { contents, entry }
    }

    /// The section's name (from `.section <name>`). Names only select
    /// sections; execution uses addresses.
    pub fn name(&self) -> &'bc str {
        &self.entry.name
    }

    /// The raw text of the section's `.header` block (empty when omitted).
    pub fn header_text(&self) -> &'bc str {
        &self.contents[self.entry.header.clone()]
    }

    /// The raw text of the section's `.text` block (empty when omitted).
    pub fn text(&self) -> &'bc str {
        &self.contents[self.entry.code.clone()]
    }

    /// The byte range of [`header_text`](Self::header_text) within
    /// [`file_text`](Self::file_text).
    pub fn header_span(&self) -> std::ops::Range<usize> {
        self.entry.header.clone()
    }

    /// The byte range of [`text`](Self::text) within
    /// [`file_text`](Self::file_text).
    pub fn text_span(&self) -> std::ops::Range<usize> {
        self.entry.code.clone()
    }

    /// The complete text of the file this section belongs to, so block-relative
    /// offsets can be reported as file lines and columns.
    pub fn file_text(&self) -> &'bc str {
        self.contents
    }

    /// Parse the specified header from the section's header text.
    pub fn parse_header<H: SSTHeader>(&self) -> eyre::Result<H> {
        H::from_text(self.header_text())
    }
}

impl std::fmt::Debug for SSTSectionView<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SSTSectionView")
            .field("name", &self.name())
            .field("header_len", &self.header_text().len())
            .field("text_len", &self.text().len())
            .finish()
    }
}
