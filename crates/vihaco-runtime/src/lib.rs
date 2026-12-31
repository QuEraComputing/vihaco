// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Component execution, composite metadata, and observation machinery.
//!
//! Declaration macros provide typed instruction sets for components and
//! composites. A `#[program]` device supplies program access and operand
//! storage. Composites implement Steps and choose how to handle effects.
//! The standard execution loop lives in `vihaco-stdlib`.
//!
//! The `#[dialect]` macro gives public runtime instruction structs syntax parsers. Operand types retain their authored scope. Only
//! immediate marked nongeneric unit/tuple structs belong to a dialect. Differing
//! annotated operands generate a phase parameter defaulting to [`Runtime`].
//! Composite syntax aggregates lower through instruction-owned [`Lower`]
//! implementations; unchanged instructions receive identity lowering.
//!
//! ```
//! # #[cfg(feature = "derive")]
//! # {
//! use vihaco_runtime::{dialect, Parse, chumsky::Parser};
//!
//! #[dialect]
//! # #[vihaco(crate = ::vihaco_runtime)]
//! pub mod arithmetic {
//!     #[instruction]
//!     pub struct Add(pub i64);
//!
//!     #[instruction]
//!     #[pattern = "'stop"]
//!     pub struct Halt;
//! }
//!
//! let source = arithmetic::Add::parser().parse("add -3")
//!     .into_result().unwrap();
//! assert_eq!(source, arithmetic::Add(-3));
//! let runtime = source;
//! assert_eq!(runtime.0, -3);
//! # }
//! ```
//!
//! The attribute consumes `instruction` and `pattern` helpers, preserves module
//! and field visibility, and supplies Clone/Debug/PartialEq without duplicating
//! those authored derives. Named fields, generic or raw leaf names, conditional
//! membership, and generated-name collisions are rejected. Gate the entire
//! module with `cfg`/`cfg_attr`. Unannotated pattern bindings use their runtime
//! field's parser. A binding such as `$0:u64` retains that syntax operand type;
//! differing runtime types require explicit lowering. Parser annotations retain
//! ordinary Rust type scope.

extern crate self as vihaco_runtime;

mod generated;

mod marker;

mod member_of;

mod no_message;

mod observe;

mod apply;

pub use apply::{Apply, AsyncApply};

mod build_message;

mod capability;

mod dispatch;

mod execute;

mod field;

mod handle_effect;

mod step;

pub mod route;

/// Generated declaration contracts. Manual implementations are unsupported.
#[doc(hidden)]
#[path = "declarations.rs"]
pub mod __private;

pub use build_message::{
    AsyncBuildMessage, AsyncReusableMessageRecipe, BuildMessage, ReusableMessageRecipe,
};

pub use dispatch::Dispatch;

pub use execute::{AsyncExecute, Execute, ExecutionCapability};

pub use field::{Field, FieldPath};

pub use handle_effect::{AsyncHandleEffect, HandleEffect};

pub use step::Step;

// Re-export the sub-paths the runtime derive (`vihaco-runtime-derive`) emits so
// that `vihaco-runtime` is a valid derive root on its own, mirroring the facade
// (see design/crate-split.md §5.3).
pub use chumsky;

#[doc(hidden)]
pub use eyre;
pub use vihaco_abi::traits::{EffectSink, Reset};
pub use vihaco_abi::{Effects, Lower, Raise, Runtime, Syntax, metadata};
pub use vihaco_module::loader;
#[doc(hidden)]
pub use vihaco_parser::trivia;
pub use vihaco_parser::{Parse, Print, SurfaceInstruction};

pub use generated::{
    Component, Composite, CompositeMetadata, HasInstructionSet, InstructionBuilder,
    IntoInstruction, expect_exactly_one_effect,
};

pub use marker::Message;
pub use member_of::MemberOf;

mod inspection;
pub use inspection::{InspectInstruction, InstructionOperand, InstructionView};
pub use no_message::NoMessage;
pub use observe::Observe;

// `#[derive(Message)]` emits `#root::runtime::Message`; keep a `runtime` segment
// available on this crate too (the facade exposes it via `pub use vihaco_runtime
// as runtime;`) so direct dependents resolve the marker identically.
pub use crate as runtime;

// The `Instruction` derive lives in `vihaco-abi(-derive)`; re-export it here so
// `#[composite]`'s generated `#root::Instruction` derive resolves through the
// runtime root as well.
#[cfg(feature = "derive")]
pub use vihaco_abi::Instruction;

// Re-export the runtime derives behind the `derive` feature (serde convention).
#[cfg(feature = "derive")]
pub use vihaco_runtime_derive::{Message, observe};

/// Declare device fields and complete child capabilities.
///
/// Named devices contribute every leaf from their declared dialects to a
/// runtime enum exposed through [`HasInstructionSet`]. The syntax parser uses
/// `field::nested_field::dialect::instruction` prefixes and accepts device aliases.
/// Implement `Step` for each instruction on a direct component. A child
/// composite runs its own steps for its lifted instructions, including
/// instructions on its private device fields. A `#[program]` device
/// selects program access and operand storage.
/// The generated `Dispatch` implementation requires complete `Step` coverage
/// for the selected context when a `Dispatch<Context>` bound is required or dispatch
/// is called. Declaring a composite alone does not check Step coverage.
/// Generic declarations retain their original bounds.
/// Every device needs an explicit u8 code, unique within its parent. Ordinary
/// state is excluded from parent instruction sets.
/// Select a file section by name, construct an image, and pair it with the
/// machine using `vihaco_stdlib::Loadable`.
/// `Field::get` and `Field::get_mut` borrow named fields through direct or
/// nested field routes. Generated markers follow each field's visibility.
/// Named generic children are supported; bare type parameters and associated
/// child types cannot supply an inferred inventory companion. Renamed child
/// imports/type aliases require matching `__vihaco_inventory_Name` and field
/// companion reexports. Inventory slots and variant names are not bytecode IDs.
///
/// ```
/// # mod example {
/// use vihaco_runtime::{Execute, NoMessage, Step, field, component, composite, dialect};
/// #[dialect]
/// # #[vihaco(crate = ::vihaco_runtime)]
/// mod control { #[instruction] pub struct Halt; }
/// #[component]
/// # #[vihaco(crate = ::vihaco_runtime)]
/// #[instructions { control }]
/// struct Cpu;
/// impl Execute<control::Halt> for Cpu {
///     type Message = NoMessage;
///     type Effect = ();
///     type Error = std::convert::Infallible;
///     fn execute(&mut self, _: &control::Halt, _: NoMessage) -> Result<(), Self::Error> {
///         Ok(())
///     }
/// }
/// #[composite]
/// # #[vihaco(crate = ::vihaco_runtime)]
/// struct Machine { #[device(7, alias = "host")] cpu: Cpu }
/// impl Step<field!(Machine::cpu), control::Halt> for Machine {
///     fn step(&mut self, instruction: &control::Halt, _: &()) -> vihaco_runtime::eyre::Result<()> {
///         self.cpu.execute(instruction, NoMessage::new())?;
///         Ok(())
///     }
/// }
/// # }
/// # fn main() {}
/// ```
#[cfg(feature = "derive")]
pub use vihaco_runtime_derive::composite;

#[cfg(feature = "derive")]
pub use vihaco_parser_derive::Parse;

/// Declare instructions with retained syntax operands and capability-based lowering.
///
/// The macro discovers the framework dependency automatically, including
/// renamed dependencies. To use a module reexporting
/// the framework API, apply `#[vihaco(crate = path)]` to the dialect module.
/// The path is resolved in the annotated module's parent scope; `self`, `super`,
/// `crate`, and absolute paths are supported. Operand types retain their
/// authored scope. Unannotated bindings use the corresponding field's parser.
/// `$0:SyntaxType` retains another `Parse` type. If it differs from the field,
/// the generated instruction has a phase parameter defaulting to [`Runtime`],
/// and its [`Syntax`] form requires an instruction-owned [`Lower`] implementation.
/// Unchanged instructions remain nongeneric and receive identity lowering.
/// Write authored lowering implementations outside the dialect module, beside
/// its declaration or in a separate module in the same crate.
///
/// ```
/// use vihaco_runtime::dialect;
///
/// mod framework {
///     pub use vihaco_runtime::*;
/// }
///
/// #[dialect]
/// #[vihaco(crate = crate::framework)]
/// pub mod arithmetic {
///     #[instruction]
///     pub struct Add(pub i64);
/// }
///
/// fn main() {
///     use framework::{Parse, chumsky::Parser};
///     assert_eq!(arithmetic::Add::parser().parse("add 2")
///         .into_result().unwrap().0, 2);
/// }
/// ```
///
/// Differing operand types are retained until explicit lowering, even when
/// Rust already provides a conversion between them:
///
/// ```
/// use vihaco_runtime::{dialect, Lower, Parse, Syntax, chumsky::Parser};
/// #[dialect]
/// # #[vihaco(crate = ::vihaco_runtime)]
/// mod control {
///     #[instruction]
///     #[pattern = "'call $0:u64"]
///     pub struct Call(pub u32);
/// }
/// impl<C: ?Sized> Lower<C> for control::Call<Syntax> {
///     type Runtime = control::Call;
///     fn lower(self, _: &mut C) -> vihaco_runtime::eyre::Result<Self::Runtime> {
///         Ok(control::Call(self.0.try_into()?))
///     }
/// }
/// let source = control::Call::<Syntax>::parser().parse("call 4294967296")
///     .into_result().unwrap();
/// assert_eq!(source.0, 4294967296);
/// assert!(source.lower(&mut ()).is_err());
/// ```
#[cfg(feature = "derive")]
pub use vihaco_runtime_derive::dialect;

/// Declare a component's complete dialect capabilities.
///
/// Apply to any struct with exactly one
/// nonempty `#[instructions { dialect_paths, ... }]` helper. Paths name whole
/// dialect modules, including imported aliases. Implement [`Execute`],
/// [`AsyncExecute`], or both for every instruction in each listed dialect under
/// the struct's original bounds.
/// Each implementation may choose its own message, effect, and error types.
/// The declaration preserves the struct and implements [`Component`] without
/// requiring an aggregate instruction set. Canonical instruction overlaps are
/// rejected even on unused generic components. `#[vihaco(crate = path)]`
/// selects an explicit framework root in the struct's authored scope.
///
/// ```
/// use vihaco_runtime::{component, dialect, Execute, NoMessage};
/// #[dialect]
/// # #[vihaco(crate = ::vihaco_runtime)]
/// mod control {
///     #[instruction]
///     pub struct Halt;
/// }
/// #[component]
/// # #[vihaco(crate = ::vihaco_runtime)]
/// #[instructions { control }]
/// struct Cpu<T = u8>(T);
/// impl<T> Execute<control::Halt> for Cpu<T> {
///     type Message = NoMessage;
///     type Effect = ();
///     type Error = std::convert::Infallible;
///     fn execute(&mut self, _: &control::Halt, _: NoMessage) -> Result<(), Self::Error> {
///         Ok(())
///     }
/// }
/// ```
#[cfg(feature = "derive")]
pub use vihaco_runtime_derive::component;

/// Name a composite field or nested route as a marker type.
///
/// Write `field!(Machine::controller::cpu)` with the composite declaration name
/// first, followed by Rust field names. The generated namespace must be in scope;
/// renamed composite imports and root type aliases are not discovered automatically.
/// Use the declaration name for generic roots too. The same marker applies to
/// every instantiation, and the macro accepts only declaration and field names.
/// Nested routes compose nominal markers. `Field` checks that a machine type
/// supports the route and exposes the final child. `Field::SOURCE` describes
/// the final field and its aliases.
/// Use Rust field names for both devices and ordinary state. A nested route
/// can traverse device fields. Use [`FieldPath`] to compose a route through
/// an intermediate field that holds ordinary state. Each segment must be
/// visible to the caller.
///
/// Child namespaces follow their authored type paths. Alternate type spellings
/// need matching companion namespace reexports. Inventory generation requires
/// a named child declaration; it cannot infer bare generic or associated children.
///
/// ```
/// use vihaco_runtime::{composite, field};
/// use vihaco_runtime::Field;
/// #[composite]
/// # #[vihaco(crate = ::vihaco_runtime)]
/// struct Leaf { state: u8 }
/// #[composite]
/// # #[vihaco(crate = ::vihaco_runtime)]
/// struct Controller { #[device(1)] cpu: Leaf }
/// #[composite]
/// # #[vihaco(crate = ::vihaco_runtime)]
/// struct Machine {
///     #[device(7)] controller: Controller,
/// }
/// type Route = field!(Machine::controller::cpu);
/// type Child = <Machine as Field<Route>>::Child;
/// fn main() {
///     let _: Child = Leaf { state: 0 };
/// }
/// ```
#[cfg(feature = "derive")]
pub use vihaco_runtime_derive::field;

/// Match a composite instruction by device route, dialect, and leaf.
///
/// Both forms work in pattern position, for example in a `match` arm:
///
/// - `instruction_pat!(Machine::cpu::arithmetic::Add(add))` starts with the
///   composite's declaration name in its defining module.
/// - `instruction_pat!(cpu::arithmetic::Add(add) in Instruction)` uses an
///   instruction enum path directly. Define
///   `type Instruction = <Machine as HasInstructionSet>::Runtime;` to use this
///   form when a library re-exports `Machine` from a private module.
///
/// Both forms use the Rust field names, dialect module name, and leaf struct
/// name. The inner pattern can bind the leaf, ignore it with `_`, or destructure
/// its operands. To give the full path to the declaring module, use a comma,
/// as in `instruction_pat!(crate::machines::Machine, cpu::arithmetic::Add(add))`.
///
/// Rust checks exhaustiveness over all routed variants. Match a borrowed
/// instruction to borrow its leaf, or an owned instruction to move its leaf.
#[cfg(feature = "derive")]
pub use vihaco_runtime_derive::instruction_pat;

/// Generate items from a component or composite's instruction inventory.
///
/// ```text
/// vihaco_runtime::generate!(tools::leaf_types for devices::Bench);
/// vihaco_runtime::generate!(tools::describe for devices::Cpu<u16>);
/// ```
///
/// In `generate!(generator for Target)`, name a function-like procedural
/// macro without its trailing `!`. It receives the completed inventory for
/// `Target`. Both paths resolve at the invocation site.
/// The target must name a declaration with its generated inventory companion
/// in the same namespace. Supply concrete arguments for generic targets.
/// A bare type parameter or associated type cannot identify a companion.
///
/// When re-exporting a declaration under another name, re-export its companion
/// under the corresponding name too. For example, a module can expose
/// `Bench` as `Machine` with these imports.
///
/// ```text
/// pub use devices::Bench as Machine;
/// pub use devices::__vihaco_inventory_Bench as __vihaco_inventory_Machine;
/// ```
///
/// Rust checks that the companion belongs to the target. A consumer that
/// also uses field markers needs the matching field namespace.
/// To override framework discovery, use
/// `generate!(#[vihaco(crate = ::vm)] tools::describe for Machine)`.
///
/// The consumer parses the input as `vihaco_inventory::Inventory` with
/// `syn::parse_macro_input!`. Its output expands at the query site. See the
/// [consumer example](https://docs.rs/vihaco-inventory) for a complete macro.
#[cfg(feature = "derive")]
pub use vihaco_runtime_derive::generate;

mod stack;

pub use stack::{HasOperandStack, InputCount, PopFromStack, PushToStack, StackInputCount};

mod stack_batch;

pub use stack_batch::{StackBatch, StackBatchIntoIter};

pub use vihaco_module::{PopStack, PushStack, StackValue};

mod execution;

pub use execution::HasProgram;
