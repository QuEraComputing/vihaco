// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Application loader. Lowers SST into the composite's generated runtime instructions.

use vihaco_bytecode::{NoContext, SSTFile};
use vihaco_module::{
    loader::MetadataLoweringContext,
    module::{NoInfo, ProgramDirective, ProgramHeader},
};
use vihaco_stdlib::Image;
use vihaco_syntax::{HeaderDeclarations, ParsedModule};

use super::machine::{Instruction, Syntax};

pub(crate) fn load(source: &str) -> eyre::Result<Image<Instruction>> {
    let file = SSTFile::<NoContext>::from_text(source)?;
    let section = file
        .section("jobs")
        .ok_or_else(|| eyre::eyre!("missing jobs section"))?;
    let ParsedModule {
        header,
        code,
        symbols,
    } = ParsedModule::<Syntax, HeaderDeclarations<ProgramDirective>>::parse_section(section)?;
    let metadata = header
        .into_iter()
        .collect::<ProgramHeader>()
        .finish(NoInfo)?;
    let mut context = MetadataLoweringContext::new(&metadata, &symbols)?;
    let module = ParsedModule {
        header: (),
        code,
        symbols,
    }
    .lower_with_metadata(metadata, &mut context)?;

    Ok(Image::new(module))
}
