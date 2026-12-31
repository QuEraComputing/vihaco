// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

extern crate self as vihaco;

pub mod bytecode;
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
    pub use vihaco_abi::{Scalar, ScalarType};
}

pub use chumsky;
pub use effect::Effects;
pub use vihaco_syntax::{SST_VERSION, SSTFile, SSTHeader, SSTSectionView};

#[doc(hidden)]
pub use eyre;
pub use instruction_syntax::{
    CanonicalInstructionSyntax, CanonicalInstructionVariantSyntax, InstructionSugarSyntax,
    InstructionSugarVariantSyntax, OperandKind, SugarOperandKind,
};

pub use macros::{Instruction, Message, component, composite, observe};
pub use program::{Scalar, ScalarType};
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

/// Enable the binary implementations emitted alongside a composite.
#[doc(hidden)]
#[macro_export]
macro_rules! __vihaco_with_bytecode {
    ($($items:tt)*) => { $($items)* };
}

#[doc(hidden)]
pub mod __private {
    pub use crate::__vihaco_with_bytecode as with_bytecode;
    pub use crate::runtime::__private::*;
}

pub use runtime::{
    Apply, AsyncApply, AsyncBuildMessage, AsyncExecute, AsyncHandleEffect,
    AsyncReusableMessageRecipe, BuildMessage, Dispatch, Execute, ExecutionCapability, Field,
    FieldPath, HandleEffect, ReusableMessageRecipe, Step,
};

/// Name a composite field or nested route. See [`runtime::field`].
pub use runtime::field;

/// Match a routed composite instruction. See [`runtime::instruction_pat`].
pub use runtime::instruction_pat;

/// Generate items from a component or composite with `generate!(tools::bindings for Machine)`.
/// See [`runtime::generate`] for path and re-export rules.
pub use runtime::generate;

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
        EffectSink, Reset, SSTHeader,
        instruction::{FromBytes, OpCode, WriteBytes},
        module::FunctionInfo,
        observer::stdio::StdoutEffect,
    };

    struct PublicReset;

    impl Reset for PublicReset {
        fn reset(&mut self) {}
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
        fn require_sst_header<T: SSTHeader>() {}
        fn require_stdout_effect(_effect: StdoutEffect) {}
        fn require_metadata(_metadata: crate::CompositeMetadata) {}

        require_effect_sink::<Vec<()>>();
        require_reset::<PublicReset>();
        require_instruction::<u32>();
        require_sst_header::<PublicSstHeader>();
        let _function: Option<FunctionInfo> = None;
        require_stdout_effect(StdoutEffect(String::new()));
        require_metadata(crate::CompositeMetadata {
            devices: &[],
            source_symbol_aliases: &[],
        });
    }
}
