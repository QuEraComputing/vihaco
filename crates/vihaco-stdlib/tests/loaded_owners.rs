// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use std::ops::ControlFlow;
use vihaco_abi::{Type, Value, traits::FromText};
use vihaco_bytecode::{NoContext, SSTFile, SSTHeader, SSTSectionView};
use vihaco_cpu::CPU;
use vihaco_module::{
    loader::MetadataLoweringContext,
    module::{
        FunctionInfo, LocalModule, NoInfo, ProgramDirective, ProgramHeader, ProgramMetadata,
        Signature,
    },
};
use vihaco_runtime::{
    Apply, BuildMessage, Composite, Dispatch, Execute, HasInstructionSet, HasProgram, Lower,
    NoMessage, Parse, ReusableMessageRecipe, Step, composite, field,
};
use vihaco_stdlib::{ExecutionState, Image, Loadable, execution_state, program::program};

type Module<M> = LocalModule<<M as HasInstructionSet>::Runtime, Value, Type>;
type MachineImage<M> = Image<<M as HasInstructionSet>::Runtime>;

impl vihaco_stdlib::InstructionAdmission<()> for ControllerMachine {}

fn controller_routes()
-> impl for<'p> vihaco_stdlib::route_builder::AsyncRoutes<'p, ControllerMachine, (), ()> {
    use controller_machine_routes::execution::program;
    use vihaco_stdlib::route_builder::BuildRoutes;
    ControllerMachine::routes()
        .add_context::<()>()
        .control_sync(program::Branch, controller_step)
        .control_sync(program::ConditionalBranch, controller_step)
        .control_sync(program::Return, controller_step)
        .control_sync(program::IndirectCall, controller_step)
        .control_sync(program::Call, controller_step)
        .control_sync(program::Halt, controller_step)
        .control_sync(program::LoadI32, controller_step)
        .control_sync(program::LoadI64, controller_step)
        .control_sync(program::LoadU32, controller_step)
        .control_sync(program::LoadU64, controller_step)
        .control_sync(program::LoadF32, controller_step)
        .control_sync(program::LoadF64, controller_step)
        .control_sync(program::LoadBool, controller_step)
        .control_sync(program::StoreI32, controller_step)
        .control_sync(program::StoreI64, controller_step)
        .control_sync(program::StoreU32, controller_step)
        .control_sync(program::StoreU64, controller_step)
        .control_sync(program::StoreF32, controller_step)
        .control_sync(program::StoreF64, controller_step)
        .control_sync(program::StoreBool, controller_step)
        .control_sync(program::Dup, controller_step)
        .control_sync(program::ConstI32, controller_step)
        .control_sync(program::ConstI64, controller_step)
        .control_sync(program::ConstU32, controller_step)
        .control_sync(program::ConstU64, controller_step)
        .control_sync(program::ConstF32, controller_step)
        .control_sync(program::ConstF64, controller_step)
        .control_sync(program::ConstBool, controller_step)
        .control_sync(program::ConstString, controller_step)
        .control_sync(program::ConstFunctionRef, controller_step)
        .finish()
}

fn controller_step<I>(
    machine: &mut ControllerMachine,
    instruction: &I,
    module: &Module<ControllerMachine>,
) -> eyre::Result<()>
where
    ControllerMachine: Step<field!(ControllerMachine::execution), I, Module<ControllerMachine>>,
{
    <ControllerMachine as Step<field!(ControllerMachine::execution), I, _>>::step(
        machine,
        instruction,
        module,
    )
}

#[composite]
struct ControllerMachine {
    #[device(0)]
    #[program]
    execution: vihaco_stdlib::ExecutionState,
    visits: usize,
    fail_once: bool,
}

#[composite]
struct SequencerMachine {
    #[device(0)]
    #[program]
    execution: vihaco_stdlib::ExecutionState,
    #[device(1)]
    cpu: vihaco_cpu::CPU,
}

impl<I, M> BuildMessage<field!(ControllerMachine::execution), I, Module<Self>, M>
    for ControllerMachine
where
    ExecutionState: Execute<I, Message = M>,
    M: ReusableMessageRecipe<Self, field!(ControllerMachine::execution), I, Module<Self>>,
{
    fn build_message(&mut self, instruction: &I, context: &Module<Self>) -> eyre::Result<M> {
        <M as ReusableMessageRecipe<Self, field!(ControllerMachine::execution), I, Module<Self>>>::prepare(
            self, instruction, context,
        )
    }
}

impl<I, M> BuildMessage<field!(SequencerMachine::execution), I, Module<Self>, M>
    for SequencerMachine
where
    ExecutionState: Execute<I, Message = M>,
    M: ReusableMessageRecipe<Self, field!(SequencerMachine::execution), I, Module<Self>>,
{
    fn build_message(&mut self, instruction: &I, context: &Module<Self>) -> eyre::Result<M> {
        <M as ReusableMessageRecipe<Self, field!(SequencerMachine::execution), I, Module<Self>>>::prepare(
            self, instruction, context,
        )
    }
}

impl<I, M> BuildMessage<field!(SequencerMachine::cpu), I, Module<Self>, M> for SequencerMachine
where
    CPU: Execute<I, Message = M>,
    M: ReusableMessageRecipe<Self, field!(SequencerMachine::cpu), I, Module<Self>>,
{
    fn build_message(&mut self, instruction: &I, context: &Module<Self>) -> eyre::Result<M> {
        <M as ReusableMessageRecipe<Self, field!(SequencerMachine::cpu), I, Module<Self>>>::prepare(
            self,
            instruction,
            context,
        )
    }
}

impl<I> Step<field!(ControllerMachine::execution), I, Module<ControllerMachine>>
    for ControllerMachine
where
    ExecutionState: Execute<I, Effect = (), Error = eyre::Report>,
    Self: BuildMessage<field!(ControllerMachine::execution), I, Module<Self>>,
{
    fn step(&mut self, instruction: &I, module: &Module<Self>) -> eyre::Result<()> {
        self.visits += 1;
        if std::mem::take(&mut self.fail_once) {
            eyre::bail!("injected step failure");
        }
        let message = <Self as BuildMessage<
            field!(ControllerMachine::execution),
            I,
            Module<Self>,
        >>::build_message(self, instruction, module)?;
        self.execution.execute(instruction, message)
    }
}

impl<I> Step<field!(SequencerMachine::execution), I, Module<SequencerMachine>> for SequencerMachine
where
    ExecutionState: Execute<I, Effect = (), Error = eyre::Report>,
    Self: BuildMessage<field!(SequencerMachine::execution), I, Module<Self>>,
{
    fn step(&mut self, instruction: &I, module: &Module<Self>) -> eyre::Result<()> {
        let message = <Self as BuildMessage<
            field!(SequencerMachine::execution),
            I,
            Module<Self>,
        >>::build_message(self, instruction, module)?;
        self.execution.execute(instruction, message)
    }
}

impl<I> Step<field!(SequencerMachine::cpu), I, Module<SequencerMachine>> for SequencerMachine
where
    CPU: Execute<I, Error = eyre::Report>,
    Self: BuildMessage<field!(SequencerMachine::cpu), I, Module<Self>>,
    ExecutionState: Apply<<CPU as Execute<I>>::Effect, Effect = (), Error: Into<eyre::Report>>,
{
    fn step(&mut self, instruction: &I, module: &Module<Self>) -> eyre::Result<()> {
        let message =
            <Self as BuildMessage<field!(SequencerMachine::cpu), I, Module<Self>>>::build_message(
                self,
                instruction,
                module,
            )?;
        let effect = self.cpu.execute(instruction, message)?;
        self.execution.apply(effect).map_err(Into::into)
    }
}

struct Header(ProgramMetadata);

impl FromText for Header {
    fn from_text(text: &str) -> eyre::Result<Self> {
        vihaco_syntax::HeaderDeclarations::<ProgramDirective>::from_text(text)?
            .into_iter()
            .collect::<ProgramHeader>()
            .finish(NoInfo)
            .map(Self)
    }
}

impl SSTHeader for Header {}

fn construct_image<'src, M>(
    section: SSTSectionView<'src, NoContext>,
) -> eyre::Result<MachineImage<M>>
where
    M: HasInstructionSet,
    M::Syntax: Parse<'src> + 'src + Lower<MetadataLoweringContext, Runtime = M::Runtime>,
{
    let vihaco_syntax::ParsedModule {
        header,
        code,
        symbols,
    } = vihaco_syntax::ParsedModule::<M::Syntax, Header>::parse_section(section)?;
    let metadata = header.0;
    let mut context = MetadataLoweringContext::new(&metadata, &symbols)?;
    let module = vihaco_syntax::ParsedModule {
        header: (),
        code,
        symbols,
    }
    .lower_with_metadata(metadata, &mut context)?;
    Ok(Image::new(module))
}

fn section_source(name: &str, main: &str, helper: &str) -> String {
    // Table order intentionally differs from executable function order.
    format!(
        r#".section {name}
.header
.file "source.sst"
.func @helper() -> u64, locals 0
.func @main() -> u64, locals 0
.entry @main
.text
@main:
{main}
@helper:
{helper}
"#
    )
}

fn controller_image(value: u64) -> MachineImage<ControllerMachine> {
    let source = format!(
        "sst v{}\n{}",
        vihaco_bytecode::SST_VERSION,
        section_source(
            "controller",
            "execution::program::call 0, @helper\nexecution::program::ret 1",
            &format!("execution::program::const_u64 {value}\nexecution::program::ret 1"),
        )
    );
    let file = SSTFile::<NoContext>::from_text(&source).unwrap();
    construct_image::<ControllerMachine>(file.section("controller").unwrap()).unwrap()
}

fn controller() -> Loadable<MachineImage<ControllerMachine>, ControllerMachine> {
    Loadable::new(
        controller_image(11),
        ControllerMachine {
            execution: ExecutionState::new(),
            visits: 0,
            fail_once: false,
        },
    )
}

#[test]
fn sibling_loadables_construct_and_execute_independent_programs() {
    struct Runtime {
        controller: Loadable<MachineImage<ControllerMachine>, ControllerMachine>,
        sequencer: Loadable<MachineImage<SequencerMachine>, SequencerMachine>,
    }
    let child = section_source(
        "sequencer",
        "execution::program::call 0, @helper\nexecution::program::const_u64 2\ncpu::cpu::mul_u64\nexecution::program::ret 1",
        "execution::program::const_u64 21\nexecution::program::ret 1",
    );
    let controller = section_source(
        "controller",
        "execution::program::call 0, @helper\nexecution::program::ret 1",
        "execution::program::const_u64 11\nexecution::program::ret 1",
    );
    let source = format!(
        "sst v{}\n{controller}\n{child}",
        vihaco_bytecode::SST_VERSION,
    );
    let file = SSTFile::<NoContext>::from_text(&source).unwrap();
    let controller_program =
        construct_image::<ControllerMachine>(file.section("controller").unwrap()).unwrap();
    let sequencer_image =
        construct_image::<SequencerMachine>(file.section("sequencer").unwrap()).unwrap();
    let mut runtime = Runtime {
        controller: Loadable::new(
            controller_program,
            ControllerMachine {
                execution: ExecutionState::new(),
                visits: 0,
                fail_once: false,
            },
        ),
        sequencer: Loadable::new(
            sequencer_image,
            SequencerMachine {
                execution: ExecutionState::new(),
                cpu: CPU::default(),
            },
        ),
    };
    drop(file);
    drop(source);
    assert_eq!(runtime.controller.image().module.main_function, Some(1));
    runtime.controller.execute(&[]).unwrap();
    runtime.sequencer.execute(&[]).unwrap();
    assert_eq!(runtime.controller.machine().execution.stack(), &[11]);
    assert_eq!(runtime.sequencer.machine().execution.stack(), &[42]);
    runtime
        .controller
        .replace_image(controller_image(17))
        .unwrap();
    runtime.controller.execute(&[]).unwrap();
    assert_eq!(runtime.controller.machine().execution.stack(), &[17]);
    assert_eq!(runtime.sequencer.machine().execution.stack(), &[42]);
}

fn struct_program(main_body: &str) -> String {
    format!(
        r#"sst v{version}
.section root
.header
.file "points.sst"
.struct @Point(x: u64, y: u64)
.func @main() -> u64, locals 0
.func @make_point() -> struct 0, locals 0
.entry @main
.text
@main:
{main_body}
@make_point:
execution::program::const_u64 7
execution::program::const_u64 9
cpu::cpu::struct_new @Point
execution::program::ret 1
"#,
        version = vihaco_bytecode::SST_VERSION,
    )
}

fn load_struct_program(main_body: &str) -> eyre::Result<MachineImage<SequencerMachine>> {
    let source = struct_program(main_body);
    let file = SSTFile::<NoContext>::from_text(&source)?;
    construct_image::<SequencerMachine>(file.section("root").expect("root section"))
}

#[test]
fn struct_fields_resolve_by_name_through_the_metadata_struct_table() {
    // let p = make_point(); p.y = 4; return p.y
    let image = load_struct_program(
        "execution::program::call 0, @make_point
execution::program::dup
execution::program::const_u64 4
cpu::cpu::set_field @Point.y
cpu::cpu::get_field @Point.y
execution::program::ret 1",
    )
    .unwrap();
    assert_eq!(image.module.structs.len(), 1);
    assert_eq!(image.module.functions[1].signature.ret, [Type::Struct(0)]);
    let source = vihaco_sst::Emitter::new()
        .section::<SequencerMachine>("root", &image.module)
        .finish(vihaco_sst::FormatOptions::without_generated_comments())
        .unwrap();
    let file = SSTFile::<NoContext>::from_text(&source).unwrap();
    let image = construct_image::<SequencerMachine>(file.section("root").unwrap()).unwrap();

    let mut loaded = Loadable::new(
        image,
        SequencerMachine {
            execution: ExecutionState::new(),
            cpu: CPU::default(),
        },
    );
    loaded.execute(&[]).unwrap();
    assert_eq!(loaded.machine().execution.stack(), &[4]);
}

fn run_struct_program(main_body: &str) -> eyre::Result<Vec<u64>> {
    let mut loaded = Loadable::new(
        load_struct_program(main_body)?,
        SequencerMachine {
            execution: ExecutionState::new(),
            cpu: CPU::default(),
        },
    );
    loaded.execute(&[])?;
    Ok(loaded.machine().execution.stack().to_vec())
}

#[test]
fn arrays_of_named_structs_are_built_indexed_and_type_checked() {
    // let points = [make_point()]; return points[0].y
    let stack = run_struct_program(
        "execution::program::call 0, @make_point
cpu::cpu::array_new struct @Point, 1
execution::program::const_u64 0
cpu::cpu::array_get struct @Point
cpu::cpu::get_field @Point.y
execution::program::ret 1",
    )
    .unwrap();
    assert_eq!(stack, [9]);

    // Reading the same array as `array u64` is a runtime type error.
    let error = run_struct_program(
        "execution::program::call 0, @make_point
cpu::cpu::array_new struct @Point, 1
execution::program::const_u64 0
cpu::cpu::array_get u64
cpu::cpu::get_field @Point.y
execution::program::ret 1",
    )
    .unwrap_err();
    assert!(
        format!("{error:#}").contains("is array struct 0, expected array u64"),
        "{error:#}"
    );

    // An element type naming an undeclared struct fails at load time.
    let error = load_struct_program(
        "execution::program::call 0, @make_point
cpu::cpu::array_new struct @Line, 1
execution::program::const_u64 0
cpu::cpu::array_get struct @Point
cpu::cpu::get_field @Point.y
execution::program::ret 1",
    )
    .unwrap_err();
    assert!(
        format!("{error:#}").contains("undefined struct `Line`"),
        "{error:#}"
    );
}

#[test]
fn unknown_struct_fields_fail_at_load_time() {
    let error = load_struct_program(
        "execution::program::call 0, @make_point
execution::program::dup
execution::program::const_u64 4
cpu::cpu::set_field @Point.z
cpu::cpu::get_field @Point.y
execution::program::ret 1",
    )
    .unwrap_err();
    assert!(
        format!("{error:#}").contains("struct `Point` has no field `z`"),
        "{error:#}"
    );
}

#[test]
fn construction_resets_previous_invocation_without_resetting_machine_state() {
    let image = controller_image(11);
    let mut machine = ControllerMachine {
        execution: ExecutionState::new(),
        visits: 7,
        fail_once: false,
    };
    machine.execution.start(&image.module, &[]).unwrap();
    assert!(!machine.execution.is_halted());
    let loaded = Loadable::new(image, machine);
    assert!(loaded.machine().execution.is_halted());
    assert!(loaded.machine().execution.frames().is_empty());
    assert_eq!(loaded.machine().visits, 7);
}

#[test]
fn checked_override_keeps_module_and_rejects_stale_issue() {
    let mut loaded = controller();
    loaded.start(&[]).unwrap();
    let (image, machine) = loaded.parts_mut();
    let replacement = &image.module.code[1];
    let delayed =
        execution_state::fetch_instruction(&image.module, machine, Some(replacement)).unwrap();
    let pc = delayed.pc();
    assert!(std::ptr::eq(delayed.instruction(), replacement));
    assert!(std::ptr::eq(delayed.module(), &image.module));
    execution_state::execute_instruction(&image.module, machine, None).unwrap();
    assert_ne!(machine.execution.pc(), pc);
    let error = delayed
        .run_sync_control(machine, |_, _| unreachable!())
        .unwrap_err();
    assert!(error.to_string().contains("different PC"));
}

#[test]
fn instruction_stream_reports_sequential_branch_and_halt_retirement() -> eyre::Result<()> {
    use vihaco_stdlib::{InstructionStream, Retirement, simulation::Simulator};
    let mut image = controller_image(11);
    let build = ControllerMachine::instruction_at::<field!(ControllerMachine::execution)>();
    image.module.code = vec![
        build.build(program::ConstU64(11)),
        build.build(program::Branch(3)),
        build.build(program::ConstU64(99)),
        build.build(program::Halt),
    ];
    let mut machine = ControllerMachine {
        execution: ExecutionState::new(),
        visits: 0,
        fail_once: true,
    };
    machine.execution.start(&image.module, &[])?;
    use vihaco_stdlib::route_builder::AsyncRoutes;
    let sim = Simulator::default();
    let mut stream = InstructionStream::new(&mut machine, &image.module);
    assert!(
        sim.run(stream.step_async(
            &(),
            |fetch| controller_routes().lookup_async(fetch, ()),
            |_| {}
        ))?
        .unwrap_err()
        .to_string()
        .contains("injected")
    );
    // The caller explicitly retries the failed instruction. Each subsequent
    // call returns exactly one originating PC, including the taken branch.
    for (pc, halted) in [(0, false), (1, false), (3, true)] {
        assert_eq!(
            sim.run(stream.step_async(
                &(),
                |fetch| controller_routes().lookup_async(fetch, ()),
                |_| {}
            ))??,
            Retirement { pc, halted }
        );
    }
    assert_eq!(machine.execution.stack(), &[11]);
    assert_eq!(machine.execution.pc(), 3);
    assert_eq!(machine.visits, 4);
    Ok(())
}

#[test]
fn mapped_control_uses_the_fetched_module_for_call_and_return() {
    use std::{
        future::Future,
        pin::pin,
        task::{Context, Poll, Waker},
    };
    use vihaco_stdlib::route_builder::AsyncRoutes;

    let mut loaded = controller();
    loaded.start(&[]).unwrap();
    let (image, machine) = loaded.parts_mut();
    let mut pcs = Vec::new();
    for _ in 0..4 {
        let fetched = execution_state::fetch_instruction(&image.module, machine, None).unwrap();
        pcs.push(fetched.pc());
        let invoke = controller_routes().lookup_async(fetched, ());
        assert!(matches!(
            pin!(invoke(machine, &()))
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop())),
            Poll::Ready(Ok(()))
        ));
    }
    assert_eq!(pcs, [0, 2, 3, 1]);
    assert!(machine.execution.is_halted());
    assert_eq!(machine.execution.pc(), 1);
    assert_eq!(machine.execution.stack(), &[11]);
}

#[test]
fn dropping_a_pending_route_leaves_the_instruction_available_for_retry() {
    use std::{
        future::Future,
        pin::pin,
        task::{Context, Waker},
    };
    let mut loaded = controller();
    loaded.start(&[]).unwrap();
    let (image, machine) = loaded.parts_mut();
    let fetched = execution_state::fetch_instruction(&image.module, machine, None).unwrap();
    let pc = fetched.pc();
    let mut cx = Context::from_waker(Waker::noop());
    {
        let mut pending = pin!(fetched.run_async_route(machine, async |machine| {
            assert_eq!(machine.execution.pc(), pc);
            std::future::pending().await
        }));
        assert!(pending.as_mut().poll(&mut cx).is_pending());
    }
    assert_eq!(machine.execution.pc(), pc);
    let retry = execution_state::fetch_instruction(&image.module, machine, None).unwrap();
    assert!(matches!(
        pin!(retry.run_async_route(machine, async |_| Ok(())))
            .as_mut()
            .poll(&mut cx),
        std::task::Poll::Ready(Ok(()))
    ));
    assert_eq!(machine.execution.pc(), pc + 1);
}

#[test]
fn borrowed_parts_allow_one_step_before_resuming_the_same_loadable() {
    let mut loaded = controller();
    loaded.start(&[]).unwrap();

    let (image, machine) = loaded.parts_mut();
    execution_state::run(
        machine,
        |_| Ok(()),
        |machine, ()| {
            execution_state::execute_instruction(&image.module, machine, None)?;
            Ok(ControlFlow::Break(()))
        },
    )
    .unwrap();

    assert_eq!(loaded.machine().visits, 1);
    loaded.resume().unwrap();
    assert_eq!(loaded.machine().visits, 4);
    assert_eq!(loaded.machine().execution.stack(), &[11]);
}

#[test]
fn active_replacement_is_rejected_and_faulted_invocation_can_resume() {
    let mut loaded = controller();
    loaded.machine_mut().fail_once = true;
    assert!(
        loaded
            .execute(&[])
            .unwrap_err()
            .to_string()
            .contains("injected")
    );
    let image = loaded.image().module.code.as_ptr();
    let pc = loaded.machine().execution.pc();
    let frames = loaded.machine().execution.frames().len();
    let visits = loaded.machine().visits;
    assert!(loaded.replace_image(controller_image(17)).is_err());
    assert_eq!(loaded.image().module.code.as_ptr(), image);
    assert_eq!(loaded.machine().execution.pc(), pc);
    assert_eq!(loaded.machine().execution.frames().len(), frames);
    assert_eq!(loaded.machine().visits, visits);
    loaded.resume().unwrap();
    assert_eq!(loaded.machine().execution.stack(), &[11]);

    loaded.replace_image(controller_image(17)).unwrap();
    assert!(loaded.machine().execution.stack().is_empty());
    assert!(loaded.machine().execution.frames().is_empty());
    assert_eq!(loaded.machine().execution.pc(), 0);
    assert!(loaded.machine().visits > visits);
    loaded.execute(&[]).unwrap();
    assert_eq!(loaded.machine().execution.stack(), &[17]);
}

#[test]
fn explicit_reset_abandons_invocation_and_extraction_preserves_parts() {
    let mut loaded = controller();
    loaded.machine_mut().fail_once = true;
    assert!(loaded.execute(&[]).is_err());
    loaded.reset();
    assert!(loaded.machine().execution.is_halted());
    assert!(loaded.machine().execution.frames().is_empty());
    assert_eq!(loaded.machine().visits, 1);
    loaded.replace_image(controller_image(17)).unwrap();
    loaded.execute(&[]).unwrap();
    let image_pointer = loaded.image().module.code.as_ptr();
    let visits = loaded.machine().visits;
    let (image, machine) = loaded.into_parts();
    assert_eq!(image.module.code.as_ptr(), image_pointer);
    assert_eq!(machine.visits, visits);
    assert_eq!(machine.execution.stack(), &[17]);
}

#[test]
fn failed_image_construction_leaves_installed_program_unchanged() {
    let mut loaded = controller();
    let source = format!(
        "sst v{}\n{}",
        vihaco_bytecode::SST_VERSION,
        section_source(
            "controller",
            "execution::program::call 0, @missing\nexecution::program::ret 1",
            "execution::program::const_u64 17\nexecution::program::ret 1",
        )
    );
    let file = SSTFile::<NoContext>::from_text(&source).unwrap();
    let image_pointer = loaded.image().module.code.as_ptr();
    assert!(construct_image::<ControllerMachine>(file.section("controller").unwrap()).is_err());
    assert_eq!(loaded.image().module.code.as_ptr(), image_pointer);
    assert_eq!(loaded.machine().visits, 0);
    loaded.execute(&[]).unwrap();
    assert_eq!(loaded.machine().execution.stack(), &[11]);
}

#[test]
fn execution_borrows_non_clone_instructions_from_the_paired_image() {
    struct Instruction(Box<u64>);
    type Program = LocalModule<Instruction, Value, Type>;
    struct Machine {
        execution: ExecutionState,
        observed: u64,
    }
    impl Composite for Machine {}
    impl HasProgram for Machine {
        type Program = ExecutionState;
        fn program(&self) -> &ExecutionState {
            &self.execution
        }
        fn program_mut(&mut self) -> &mut ExecutionState {
            &mut self.execution
        }
    }
    impl Dispatch<Program> for Machine {
        type Instruction = Instruction;
        fn dispatch(&mut self, instruction: &Instruction, module: &Program) -> eyre::Result<()> {
            assert!(std::ptr::eq(instruction, &module.code[0]));
            self.observed = *instruction.0;
            self.execution.execute(&program::Halt, NoMessage::new())
        }
    }
    let image = Image::new(Program {
        code: vec![Instruction(Box::new(42))],
        main_function: Some(0),
        functions: vec![FunctionInfo {
            name: 0,
            signature: Signature {
                params: vec![],
                ret: vec![],
            },
            local_count: 0,
            start_address: 0,
            end_address: 1,
            file: 0,
        }],
        ..Default::default()
    });
    let mut loaded = Loadable::new(
        image,
        Machine {
            execution: ExecutionState::new(),
            observed: 0,
        },
    );
    loaded.execute(&[]).unwrap();
    assert_eq!(loaded.machine().observed, 42);
}
