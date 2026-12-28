// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use eyre::{Result, WrapErr};
use vihaco_abi::Lower;

use crate::loader::MetadataLoweringContext;
use crate::module::{LocalModule, ProgramDirective, ProgramHeader, Symbol};

type ResolveInstruction<'a, I> = Box<dyn FnOnce(&mut MetadataLoweringContext) -> Result<I> + 'a>;

enum PendingInstruction<'a, I> {
    Ready(I),
    Resolve(ResolveInstruction<'a, I>),
}

/// Builds one section from typed program declarations and instructions.
///
/// Labels bind to the next instruction address. Deferred instructions resolve
/// against the complete symbol and function tables when the module is finished.
#[must_use = "call finish to assemble the module"]
pub struct ModuleBuilder<'a, I> {
    header: ProgramHeader,
    symbols: Vec<Symbol>,
    code: Vec<PendingInstruction<'a, I>>,
}

impl<I> Default for ModuleBuilder<'_, I> {
    fn default() -> Self {
        Self {
            header: ProgramHeader::new(),
            symbols: Vec::new(),
            code: Vec::new(),
        }
    }
}

impl<'a, I> ModuleBuilder<'a, I> {
    /// Start an empty section.
    pub fn new() -> Self {
        Self::default()
    }

    /// Append a program declaration. Declaration order determines type,
    /// function and constant indices and associates each function with its source file.
    pub fn declare(&mut self, directive: ProgramDirective) {
        self.header.push(directive);
    }

    /// Return the address at which the next instruction will be emitted.
    pub fn position(&self) -> usize {
        self.code.len()
    }

    /// Bind a section-local name to the current instruction address.
    ///
    /// # Errors
    ///
    /// Returns an error if the address exceeds the module's `u32` address
    /// space. Duplicate names are rejected by [`Self::finish`].
    pub fn label(&mut self, name: impl Into<String>) -> Result<()> {
        let address = u32::try_from(self.position()).wrap_err("label exceeds u32 address space")?;
        self.symbols.push(Symbol {
            name: name.into(),
            address,
        });
        Ok(())
    }

    /// Append an instruction whose runtime operands are already resolved.
    /// The builder cannot check arbitrary instruction payloads. Validate raw
    /// operands in the dialect or use [`Self::emit_lowered`] for checked lookup.
    pub fn emit(&mut self, instruction: I) {
        self.code.push(PendingInstruction::Ready(instruction));
    }

    /// Reserve one instruction and construct it at finalization.
    ///
    /// The resolver can look up forward references to labels, functions and types,
    /// and intern strings and anonymous arrays. Resolvers run once in instruction order.
    pub fn emit_with(
        &mut self,
        resolve: impl FnOnce(&mut MetadataLoweringContext) -> Result<I> + 'a,
    ) {
        self.code
            .push(PendingInstruction::Resolve(Box::new(resolve)));
    }

    /// Append an instruction whose operands use the standard lowering context.
    pub fn emit_lowered(
        &mut self,
        instruction: impl Lower<MetadataLoweringContext, Runtime = I> + 'a,
    ) {
        self.emit_with(|context| instruction.lower(context));
    }

    /// Resolve deferred instructions and assemble the module with `extra` metadata.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid declarations, symbols or metadata
    /// references, or for an instruction that fails to resolve.
    pub fn finish<Info>(self, extra: Info) -> Result<LocalModule<I, Info>> {
        let mut metadata = self.header.finish(extra)?;
        let mut context = MetadataLoweringContext::new(&metadata, &self.symbols)?;
        let code = self
            .code
            .into_iter()
            .enumerate()
            .map(|(address, instruction)| match instruction {
                PendingInstruction::Ready(instruction) => Ok(instruction),
                PendingInstruction::Resolve(resolve) => resolve(&mut context)
                    .wrap_err_with(|| format!("resolving instruction {address}")),
            })
            .collect::<Result<Vec<_>>>()?;
        context.finish(&mut metadata);
        metadata.into_module(code, self.symbols)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::module::{Constant, StringId};
    use crate::module::{ConstantDirective, FunctionDirective, NoInfo};

    #[test]
    fn resolves_forward_references_and_preserves_table_indices() -> Result<()> {
        struct StringOperand(&'static str);

        impl Lower<MetadataLoweringContext> for StringOperand {
            type Runtime = u32;

            fn lower(self, context: &mut MetadataLoweringContext) -> Result<u32> {
                context.string_index(self.0)
            }
        }

        let mut builder = ModuleBuilder::<u32>::new();
        builder.declare(ProgramDirective::Const(ConstantDirective::Str(
            "header".into(),
        )));
        builder.emit_with(|context| context.function_address("helper"));
        builder.emit_with(|context| context.function_index("helper"));
        builder.emit_lowered(StringOperand("literal"));
        builder.emit_lowered(StringOperand("literal"));
        builder.declare(ProgramDirective::Function(FunctionDirective {
            name: "helper".into(),
            params: vec![],
            ret: vec![],
            locals: 0,
        }));
        builder.label("helper")?;
        builder.emit(42);
        let module = builder.finish(NoInfo)?;

        assert_eq!(module.code, [4, 0, 3, 3, 42]);
        assert_eq!(module.strings, ["helper", "", "header", "literal"]);
        assert_eq!(module.constants, [Constant::String(StringId(2))]);
        assert_eq!(module.functions[0].start_address, 4);
        assert_eq!(module.functions[0].end_address, 5);
        Ok(())
    }

    #[test]
    fn missing_label_error_includes_the_instruction_address() {
        let mut builder = ModuleBuilder::<u32>::new();
        builder.emit(42);
        builder.emit_with(|context| context.label_address("missing"));
        let error = builder.finish(NoInfo).unwrap_err();
        assert_eq!(
            format!("{error:#}"),
            "resolving instruction 1: undefined symbol `@missing`"
        );
    }

    #[test]
    fn duplicate_labels_fail_even_without_deferred_instructions() -> Result<()> {
        let mut builder = ModuleBuilder::<u32>::new();
        builder.label("dup")?;
        builder.emit(42);
        builder.label("dup")?;
        let error = builder.finish(NoInfo).unwrap_err();
        assert_eq!(error.to_string(), "duplicate symbol `@dup`");
        Ok(())
    }
}
