// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Lower both sections to the composite's generated instruction type.

use vihaco_bytecode::{NoContext, SSTFile};
use vihaco_module::{
    loader::MetadataLoweringContext,
    module::{NoInfo, ProgramDirective, ProgramHeader},
};
use vihaco_runtime::eyre::{Result, eyre};
use vihaco_stdlib::Image;
use vihaco_syntax::{HeaderDeclarations, ParsedModule};

use super::machine::{Instruction, Syntax};

pub(crate) fn load(source: &str) -> Result<[Image<Instruction>; 2]> {
    let file = SSTFile::<NoContext>::from_text(source)?;
    let load_section = |name: &str| {
        let section = file
            .section(name)
            .ok_or_else(|| eyre!("missing {name} section"))?;
        let ParsedModule {
            code,
            symbols,
            header,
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
        Ok::<_, vihaco_runtime::eyre::Report>(Image::new(module))
    };
    Ok([load_section("requester")?, load_section("worker")?])
}
