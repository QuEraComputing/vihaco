// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

#![cfg(feature = "derive")]
#![allow(dead_code)]

use vihaco_runtime::__private::{Coverage, DialectSpec, InstructionSpec, require_coverage};
use vihaco_runtime::{Component, Execute, Parse, chumsky::Parser, dialect};

#[dialect]
pub mod arithmetic {
    use super::Operand;

    pub struct AddSurface;

    /// Preserved runtime documentation and derives.
    #[instruction]
    #[derive(Clone, Debug, PartialEq)]
    pub struct Add(pub i64);

    #[instruction]
    #[pattern = "'stop"]
    pub struct Halt;

    #[instruction]
    #[pattern = "'swap $1 `,` $0"]
    pub struct Swap(pub u32, pub i64);

    #[instruction]
    pub struct Local(pub Operand);

    #[derive(vihaco_runtime::Parse, Clone, Debug, PartialEq)]
    #[syntax_class(value)]
    pub struct Helper(u32);
    pub mod nested {
        pub struct Unmarked;
    }
}

pub type Operand = u32;
use arithmetic as renamed;

struct Cpu;
impl Component for Cpu {}
macro_rules! execute {
    ($($instruction:ty),*) => {$(
        impl Execute<$instruction> for Cpu {
            type Message = ();
            type Effect = ();
            type Error = std::convert::Infallible;
            fn execute(&mut self, _: &$instruction, _: ()) -> Result<(), Self::Error> { Ok(()) }
        }
    )*};
}
execute!(renamed::Add, renamed::Halt, renamed::Swap, renamed::Local);

#[test]
fn parsing_produces_runtime_instructions() {
    let runtime: renamed::Add = renamed::Add::parser()
        .parse("add -42")
        .into_result()
        .unwrap();
    assert_eq!(runtime, renamed::Add(-42));
    assert_eq!(
        renamed::Swap::parser()
            .parse("swap -7, 3")
            .into_result()
            .unwrap(),
        renamed::Swap(3, -7)
    );
    assert_eq!(
        renamed::Halt::parser().parse("stop").into_result().unwrap(),
        renamed::Halt
    );
    assert_eq!(
        renamed::Local::parser()
            .parse("local 5")
            .into_result()
            .unwrap(),
        renamed::Local(5)
    );
    let runtime = renamed::Add(-42);
    assert_eq!(runtime.clone(), runtime);
}

#[test]
fn description_is_complete_ordered_and_alias_independent() {
    type Identity = <renamed::Add as InstructionSpec>::Dialect;
    fn same_identity<I: InstructionSpec<Dialect = Identity>>() {}
    same_identity::<renamed::Halt>();
    require_coverage::<Cpu, Identity>();
    fn coverage<D: Coverage<Cpu>>() {}
    coverage::<Identity>();
    let leaves = Identity::LEAVES;
    assert_eq!(
        leaves
            .iter()
            .map(|leaf| (leaf.dialect, leaf.mnemonic))
            .collect::<Vec<_>>(),
        [
            ("arithmetic", "add"),
            ("arithmetic", "stop"),
            ("arithmetic", "swap"),
            ("arithmetic", "local")
        ]
    );
}

mod left {
    #[vihaco_runtime::dialect]
    pub mod shared {
        #[instruction]
        pub struct Halt;
    }
}
mod right {
    #[vihaco_runtime::dialect]
    pub mod shared {
        #[instruction]
        pub struct Halt;
    }
}

#[dialect]
mod r#type {
    #[instruction]
    pub struct Halt;
}

mod custom {
    pub use vihaco_runtime::*;
}
#[dialect]
#[vihaco(crate = self::custom)]
mod overridden {
    #[instruction]
    pub struct Halt;
}

mod nested_root {
    #[vihaco_runtime::dialect]
    #[vihaco(crate = super::custom)]
    pub mod overridden {
        #[instruction]
        pub struct Halt;
    }
}

#[dialect]
mod scoped {
    use super::{Config, Configuration};
    // These names must not be captured by generated parser bindings.
    #[allow(non_camel_case_types)]
    pub type __vihaco_field_0 = u32;
    #[allow(non_camel_case_types)]
    pub type __vihaco_pattern_for_capture = i64;
    pub type CaptureSurfaceOperand = u64;
    #[instruction]
    pub struct Capture(
        pub __vihaco_field_0,
        pub __vihaco_pattern_for_capture,
        pub CaptureSurfaceOperand,
    );
    #[instruction]
    pub struct Qualified(pub <Config as Configuration>::Operand);
    #[instruction]
    pub struct Relative(
        pub super::Operand,
        pub crate::Operand,
        pub ::std::primitive::u64,
        pub self::CaptureSurfaceOperand,
    );

    #[instruction]
    pub struct Empty();

    #[instruction]
    pub struct Private(u32);
    impl Private {
        pub fn value(&self) -> u32 {
            self.0
        }
    }
}
trait Configuration {
    type Operand;
}
struct Config;
impl Configuration for Config {
    type Operand = u32;
}

#[dialect]
mod generic_operand {
    use super::Wrapper;
    #[instruction]
    pub struct Wrapped(pub Wrapper<u32>);
}
#[derive(Clone, Debug, PartialEq)]
pub struct Wrapper<T>(pub T);
impl<'src, T: Parse<'src>> Parse<'src> for Wrapper<T> {
    fn parser() -> impl Parser<
        'src,
        &'src str,
        Self,
        vihaco_runtime::chumsky::extra::Err<vihaco_runtime::chumsky::error::Simple<'src, char>>,
    > {
        T::parser().map(Self)
    }
}
impl<T: vihaco_runtime::Print> vihaco_runtime::Print for Wrapper<T> {
    fn print(&self, out: &mut dyn std::fmt::Write) -> std::fmt::Result {
        self.0.print(out)
    }
}

#[dialect]
#[cfg_attr(all(), allow(dead_code))]
mod gated {
    #[instruction]
    pub struct Halt;
}
#[dialect]
#[cfg(any())]
mod disabled {
    #[instruction]
    pub struct Invalid<T>(T);
}

#[test]
fn declaration_scopes_roots_and_operand_names_parse_without_capture() {
    assert_eq!(
        left::shared::Halt::parser()
            .parse("halt")
            .into_result()
            .unwrap(),
        left::shared::Halt
    );
    assert_eq!(
        right::shared::Halt::parser()
            .parse("halt")
            .into_result()
            .unwrap(),
        right::shared::Halt
    );
    assert_eq!(
        <<r#type::Halt as InstructionSpec>::Dialect as DialectSpec>::LEAVES[0].dialect,
        "type"
    );
    assert!(overridden::Halt::parser().parse("halt").has_output());
    assert!(
        nested_root::overridden::Halt::parser()
            .parse("halt")
            .has_output()
    );
    assert_eq!(
        scoped::Capture::parser()
            .parse("capture 1, -2, 3")
            .into_result()
            .unwrap(),
        scoped::Capture(1, -2, 3)
    );
    assert_eq!(
        scoped::Qualified::parser()
            .parse("qualified 7")
            .into_result()
            .unwrap()
            .0,
        7
    );
    assert_eq!(
        scoped::Relative::parser()
            .parse("relative 1, 2, 3, 4")
            .into_result()
            .unwrap(),
        scoped::Relative(1, 2, 3, 4)
    );
    assert_eq!(
        generic_operand::Wrapped::parser()
            .parse("wrapped 8")
            .into_result()
            .unwrap()
            .0,
        Wrapper(8)
    );
    assert_eq!(
        scoped::Empty::parser()
            .parse("empty")
            .into_result()
            .unwrap(),
        scoped::Empty()
    );
    assert_eq!(
        scoped::Private::parser()
            .parse("private 8")
            .into_result()
            .unwrap()
            .value(),
        8
    );
    fn local() {
        #[vihaco_runtime::dialect]
        mod local {
            #[instruction]
            pub struct Halt;
        }
        assert!(local::Halt::parser().parse("halt").has_output());
    }
    local();
}

#[test]
fn invalid_dialects_have_spanned_diagnostics() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/compile_fail/dialect/*.rs");
}

#[dialect]
mod parameter_names {
    #[instruction]
    pub struct C;
    #[instruction]
    pub struct __VihacoComponent;
    #[instruction]
    pub struct __VihacoLoader;
    #[instruction]
    pub struct ConstI64(pub i64);
}
execute!(
    parameter_names::C,
    parameter_names::__VihacoComponent,
    parameter_names::__VihacoLoader,
    parameter_names::ConstI64
);

#[test]
fn coverage_parameters_do_not_capture_instruction_names() {
    require_coverage::<Cpu, <parameter_names::C as InstructionSpec>::Dialect>();
    let value = parameter_names::ConstI64::parser()
        .parse("consti64 -9")
        .into_result()
        .unwrap();
    assert_eq!(value.0, -9);
}

#[dialect]
mod operand_identity {
    #[derive(Clone, Debug, PartialEq)]
    pub struct Value(pub u32);
    impl<'src> vihaco_runtime::Parse<'src> for Value {
        fn parser() -> impl vihaco_runtime::chumsky::Parser<
            'src,
            &'src str,
            Self,
            vihaco_runtime::chumsky::extra::Err<vihaco_runtime::chumsky::error::Simple<'src, char>>,
        > {
            use vihaco_runtime::chumsky::Parser as _;
            <u32 as vihaco_runtime::Parse>::parser().map(Self)
        }
    }
    impl vihaco_runtime::Print for Value {
        fn print(&self, out: &mut dyn std::fmt::Write) -> std::fmt::Result {
            vihaco_runtime::Print::print(&self.0, out)
        }
    }
    #[instruction]
    pub struct Read(pub self::Value, pub super::Operand);
}

#[test]
fn direct_parsing_preserves_runtime_operand_identity() {
    let value: operand_identity::Read = operand_identity::Read::parser()
        .parse("read 4, 5")
        .into_result()
        .unwrap();
    assert_eq!(value, operand_identity::Read(operand_identity::Value(4), 5));
    let surface_operand = operand_identity::Value(4);
    assert_eq!(surface_operand.0, value.0.0);
}

#[dialect]
mod converted_operands {
    // Former generated surface names and namespaces remain ordinary Rust items.
    pub mod syntax {}
    pub struct __ConstantSurface;

    #[derive(Clone, Debug, PartialEq)]
    pub struct Bits(pub u64);

    #[derive(vihaco_runtime::Parse, Clone, Debug, PartialEq)]
    #[syntax_class(value)]
    pub struct Literal(pub i64);
    impl From<Literal> for Bits {
        fn from(value: Literal) -> Self {
            Self(value.0 as u64)
        }
    }

    #[instruction]
    #[pattern = "'constant $0:self::Literal"]
    pub struct Constant(pub Bits);

    #[instruction]
    #[pattern = "'call $0 `,` $1:u64"]
    pub struct Call(pub u32, pub u32);
}

impl<C: ?Sized> vihaco_runtime::Lower<C> for converted_operands::Constant<vihaco_runtime::Syntax> {
    type Runtime = converted_operands::Constant;
    fn lower(self, _: &mut C) -> eyre::Result<Self::Runtime> {
        Ok(converted_operands::Constant(self.0.into()))
    }
}
impl<C: ?Sized> vihaco_runtime::Lower<C> for converted_operands::Call<vihaco_runtime::Syntax> {
    type Runtime = converted_operands::Call;
    fn lower(self, _: &mut C) -> eyre::Result<Self::Runtime> {
        Ok(converted_operands::Call(self.0, self.1.try_into()?))
    }
}

#[test]
fn typed_bindings_retain_syntax_operands_until_explicit_lowering() {
    use vihaco_runtime::{Lower, Syntax};
    let source = converted_operands::Constant::<Syntax>::parser()
        .parse("constant -42")
        .into_result()
        .unwrap();
    assert_eq!(source.0.0, -42);
    let runtime = source.lower(&mut ()).unwrap();
    assert_eq!(
        runtime,
        converted_operands::Constant(converted_operands::Bits((-42_i64) as u64))
    );
    assert_eq!(
        <converted_operands::Constant as InstructionSpec>::MNEMONIC,
        "constant"
    );
    assert_eq!(
        converted_operands::Call::<Syntax>::parser()
            .parse("call 2, 10")
            .into_result()
            .unwrap()
            .lower(&mut ())
            .unwrap(),
        converted_operands::Call(2, 10)
    );
    let source = converted_operands::Call::<Syntax>::parser()
        .parse("call 2, 4294967296")
        .into_result()
        .unwrap();
    assert_eq!(source.1, 4294967296);
    assert!(source.lower(&mut ()).is_err());
}

#[test]
fn registry_construction_uses_retained_syntax_operands() {
    use std::any::Any;
    use vihaco_runtime::{InstructionOperands, Lower, OperandReader, OperandType, Syntax};

    struct Arguments;

    impl OperandReader for Arguments {
        type Error = &'static str;

        fn read<T: 'static>(&mut self, index: usize) -> Result<T, Self::Error> {
            let value: Box<dyn Any> = match index {
                0 => Box::new(2_u32),
                1 => Box::new(10_u64),
                _ => return Err("unexpected operand index"),
            };
            value
                .downcast::<T>()
                .map(|value| *value)
                .map_err(|_| "wrong operand type")
        }
    }

    type Call = converted_operands::Call<Syntax>;
    assert_eq!(
        Call::operand_types(),
        [OperandType::of::<u32>(), OperandType::of::<u64>()]
    );
    let syntax = Call::from_operands(&mut Arguments).unwrap();
    assert_eq!(
        syntax,
        Call::parser().parse("call 2, 10").into_result().unwrap()
    );
    assert_eq!(
        syntax.lower(&mut ()).unwrap(),
        converted_operands::Call(2, 10)
    );
}
