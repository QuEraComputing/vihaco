// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

extern crate self as vihaco;

use vihaco_bytecode as binary;
// Extracted crates re-exported at their original module paths so the public
// API is unchanged (see design/crate-split.md §7).
pub use vihaco_abi::{effect, frame, instruction_syntax, metadata, program, word};
pub use vihaco_module::{color, module, raising, show, show_instruction};

pub use vihaco_module::loader;
pub use vihaco_module::module::{Constant, FunctionId, StringId};

pub use vihaco_syntax as syntax;
// The runtime layer and standard-library observers now live in their focused
// crates; re-export them at the original paths (see design/crate-split.md §7).
pub use vihaco_runtime as runtime;
pub use vihaco_stdlib::observer;

pub mod instruction;
pub mod macros;

#[doc(hidden)]
pub mod traits;
pub mod value {
    pub use vihaco_abi::{Scalar, ScalarType, Type};
}

pub use binary::{
    BytecodeFile, BytecodeGlobalContext, BytecodeHeader, BytecodeSectionView, ConstantId,
    ContextHandle, FLAGS, GlobalContext, MAGIC, NoContext, SST_VERSION, SSTFile, SSTGlobalContext,
    SSTHeader, SSTSectionView, SectionNameResolver, VERSION, WriteBytecodeHeader,
    decode_instruction_stream,
};

pub use chumsky;
pub use effect::Effects;

#[doc(hidden)]
pub use eyre;
pub use instruction_syntax::{
    CanonicalInstructionSyntax, CanonicalInstructionVariantSyntax, InstructionSugarSyntax,
    InstructionSugarVariantSyntax, OperandKind, SugarOperandKind,
};

pub use macros::{Instruction, Message, component, composite, observe};
pub use program::{Scalar, ScalarType, Type};
pub use runtime::{
    Component, Composite, CompositeMetadata, EffectSink, HasInstructionSet, InstructionBuilder,
    IntoInstruction, MemberOf, Message as MessageMarker, NoMessage, Observe,
    expect_exactly_one_effect,
};

pub use traits::{FromBytes, FromText, Reset};
pub use vihaco_abi::{Lower, Raise, Runtime, Syntax, TypeId, TypeRef};
pub use vihaco_parser::Parse;
pub use vihaco_parser::Print;
pub use vihaco_parser::SurfaceInstruction;
#[doc(hidden)]
pub use vihaco_parser::trivia;
pub use vihaco_parser_derive::Parse;

#[doc(hidden)]
pub use runtime::__private;

pub use runtime::{
    Apply, AsyncApply, AsyncBuildMessage, AsyncExecute, AsyncHandleEffect,
    AsyncReusableMessageRecipe, BuildMessage, Dispatch, Execute, ExecutionCapability, Field,
    FieldPath, HandleEffect, ReusableMessageRecipe, Step,
};

/// Name a composite field or nested route. See [`runtime::field`].
pub use runtime::field;

/// Match a routed composite instruction. See [`runtime::instruction_pat`].
pub use runtime::instruction_pat;

/// Declare instruction leaves with phase-aware parsers.
/// See [`runtime::dialect`] for the `#[vihaco(crate = path)]` framework-root override.
///
/// ```
/// use vihaco::{dialect, Parse, chumsky::Parser};
/// #[dialect]
/// # #[vihaco(crate = ::vihaco)]
/// pub mod arithmetic {
///     #[instruction]
///     pub struct Add(pub i64);
/// }
/// assert_eq!(arithmetic::Add::parser().parse("add 2")
///     .into_result().unwrap().0, 2);
/// ```
pub use runtime::dialect;

pub use runtime::{
    HasOperandStack, InputCount, PopFromStack, PopStack, PushStack, PushToStack, StackBatch,
    StackBatchIntoIter, StackInputCount, StackValue,
};

pub use vihaco_runtime::HasProgram;

pub use vihaco_stdlib::{
    ExecutionState, Image, Loadable,
    execution_state::{execute, resume},
};

#[cfg(test)]
mod public_api_tests {
    use crate::{
        BytecodeGlobalContext, BytecodeHeader, ConstantId, EffectSink, GlobalContext, Reset,
        SSTGlobalContext, SSTHeader, SectionNameResolver, WriteBytecodeHeader,
        instruction::{FromBytes, OpCode, WriteBytes},
        module::FunctionInfo,
        observer::stdio::StdoutEffect,
    };

    struct PublicReset;

    impl Reset for PublicReset {
        fn reset(&mut self) {}
    }

    struct PublicContext;

    impl SectionNameResolver for PublicContext {
        fn section_name(&self, _index: u32) -> Option<&str> {
            None
        }
    }

    impl BytecodeGlobalContext for PublicContext {
        fn from_bytes(_bytes: &[u8]) -> eyre::Result<Self> {
            Ok(Self)
        }
    }

    impl SSTGlobalContext for PublicContext {
        fn from_text(_text: &str) -> eyre::Result<Self> {
            Ok(Self)
        }
    }

    struct PublicSstHeader;

    impl crate::traits::FromText for PublicSstHeader {
        fn from_text(_text: &str) -> eyre::Result<Self> {
            Ok(Self)
        }
    }

    impl SSTHeader for PublicSstHeader {}

    #[test]
    fn crate_root_exports_new_traits() {
        fn require_effect_sink<S: EffectSink<()>>() {}
        fn require_reset<T: Reset>() {}
        fn require_instruction<T: FromBytes + OpCode + WriteBytes>() {}
        fn require_bytecode_header<T: BytecodeHeader>() {}
        fn require_sst_header<T: SSTHeader>() {}
        fn require_write_bytecode_header<T: WriteBytecodeHeader>() {}
        fn require_section_name_resolver<T: SectionNameResolver>() {}
        fn require_bytecode_global_context<T: BytecodeGlobalContext>() {}
        fn require_sst_global_context<T: SSTGlobalContext>() {}
        fn require_global_context<T: GlobalContext>() {}
        fn require_stdout_effect(_effect: StdoutEffect) {}
        fn require_metadata(_metadata: crate::CompositeMetadata) {}

        require_effect_sink::<Vec<()>>();
        require_reset::<PublicReset>();
        require_instruction::<u32>();
        require_bytecode_header::<u32>();
        require_sst_header::<PublicSstHeader>();
        require_write_bytecode_header::<u32>();
        require_section_name_resolver::<PublicContext>();
        require_bytecode_global_context::<PublicContext>();
        require_sst_global_context::<PublicContext>();
        require_sst_global_context::<crate::NoContext>();
        require_global_context::<PublicContext>();
        let _constant = ConstantId(0);
        let _function: Option<FunctionInfo> = None;
        require_stdout_effect(StdoutEffect(String::new()));
        require_metadata(crate::CompositeMetadata {
            devices: &[],
            source_symbol_aliases: &[],
        });
    }
}
