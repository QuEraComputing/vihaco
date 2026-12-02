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
    NoMessage, Parse, ReusableMessageRecipe, Step, StepContext, composite, field,
};
use vihaco_stdlib::{ExecutionState, Image, Loadable, execution_state, program::program};

type Module<M> = LocalModule<<M as HasInstructionSet>::Runtime, Value, Type>;
type MachineImage<M> = Image<<M as HasInstructionSet>::Runtime>;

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
impl<I> Step<field!(ControllerMachine::execution), I, StepContext<'_, Self, I, Module<Self>>>
    for ControllerMachine
where
    ExecutionState: Execute<I, Effect = (), Error = eyre::Report>,
    Self: BuildMessage<field!(ControllerMachine::execution), I, Module<Self>>,
    <ExecutionState as Execute<I>>::Message: 'static,
{
    fn step(
        &mut self,
        _: &I,
        context: &StepContext<'_, Self, I, Module<Self>>,
    ) -> eyre::Result<()> {
        use vihaco_runtime::route::{build_message_at, execute_instruction_at, step_graph};

        context.start(
            step_graph::<I>()
                .begin(build_message_at::<
                    field!(ControllerMachine::execution),
                    <ExecutionState as Execute<I>>::Message,
                >())
                .then(execute_instruction_at::<field!(ControllerMachine::execution)>()),
        )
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

#[test]
fn routed_issue_restores_the_pc_when_dropped_and_allows_a_reset_run() -> eyre::Result<()> {
    use std::{
        future::{Future, pending},
        pin::Pin,
        task::{Context, Poll, Waker},
    };
    use vihaco_abi::word::Word;
    use vihaco_runtime::route::{RouteInvocation, StageTurn};
    use vihaco_stdlib::execution_state::routed::{
        DriveRoute, RoutedBackend, RoutedProgram, RoutedSession,
    };

    type Instruction = <ControllerMachine as HasInstructionSet>::Runtime;
    struct Driver {
        park_once: bool,
    }

    impl DriveRoute for Driver {
        async fn drive(
            &mut self,
            mut invocation: Pin<&mut impl RouteInvocation<Output = ()>>,
        ) -> eyre::Result<()> {
            loop {
                let mut ready = Vec::new();
                invocation
                    .as_mut()
                    .take_ready(&mut |ticket| ready.push(ticket));
                assert_eq!(ready.len(), 1);
                let outcome = invocation
                    .as_mut()
                    .start_stage(ready[0], &mut Context::from_waker(Waker::noop()))?;
                if std::mem::take(&mut self.park_once) {
                    assert_eq!(outcome, StageTurn::Advanced);
                    pending::<()>().await;
                }
                if outcome == StageTurn::Complete(()) {
                    return Ok(());
                }
                assert_eq!(outcome, StageTurn::Advanced);
            }
        }
    }

    impl RoutedBackend<ControllerMachine, Instruction> for Driver {
        async fn execute(
            &mut self,
            mut session: RoutedSession<'_, ControllerMachine, Instruction>,
            arguments: &[Word],
        ) -> eyre::Result<()> {
            session.start(arguments)?;
            while session.is_runnable() {
                session.issue(self).await?;
            }
            Ok(())
        }
    }

    let loaded = controller();
    let module = &loaded.image().module;
    let origin = module.functions[module.main_function.unwrap() as usize].start_address;
    let mut program = RoutedProgram::new(loaded, Driver { park_once: true });
    let mut task = Context::from_waker(Waker::noop());
    {
        let mut run = std::pin::pin!(program.execute(&[]));
        assert!(run.as_mut().poll(&mut task).is_pending());
    }
    assert_eq!(program.machine().execution.pc(), origin);
    {
        let run = std::pin::pin!(program.execute(&[]));
        let Poll::Ready(Err(error)) = run.poll(&mut task) else {
            panic!("run must require reset")
        };
        assert!(error.to_string().contains("reset required"));
    }

    program.reset();
    {
        let run = std::pin::pin!(program.execute(&[]));
        let Poll::Ready(result) = run.poll(&mut task) else {
            panic!("reset run should complete")
        };
        result?;
    }
    assert_eq!(program.machine().execution.stack(), &[11]);
    assert!(program.machine().execution.is_halted());
    Ok(())
}
