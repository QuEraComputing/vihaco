// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use super::instruction_out_of_bounds;
use super::{ExecutionState, RunState};
use std::ops::ControlFlow;
use vihaco_abi::{Type, Value, word::Word};
use vihaco_module::module::{LocalModule, NoInfo};
use vihaco_runtime::{Dispatch, HasInstructionSet, HasProgram};

/// Enter main and execute through the composite's authored Steps.
///
/// Devices remain in place. Instructions borrow the caller-owned module; there
/// is no instruction clone, generated Step, or imposed effect-application policy.
///
/// # Errors
/// Returns entry, checked-fetch, or authored Dispatch/Step errors. Operand and
/// component mutations made before an error are retained.
pub fn execute<M, I, V, Ty, Info, S>(
    module: &LocalModule<I, V, Ty, Info>,
    machine: &mut M,
    arguments: &[Word],
) -> eyre::Result<()>
where
    M: HasProgram<Program = ExecutionState<S>>
        + Dispatch<LocalModule<I, V, Ty, Info>, Instruction = I>,
{
    machine.program_mut().start(module, arguments)?;
    resume(module, machine)
}

/// Continue a runnable invocation until halt, root return, suspension, or error.
///
/// Fetch establishes the sequential continuation before the Step runs. Program
/// instructions can replace that continuation. A fault or terminal instruction
/// leaves its original position available through [`ExecutionState::pc()`].
///
/// The caller must supply the same unchanged module used to start the active
/// invocation. This checked API validates accesses, but does not enforce module
/// identity. After an error, earlier operand consumption and effects remain;
/// the caller is responsible for deciding whether the invocation can resume.
///
/// A halted or suspended invocation returns successfully without executing any
/// instructions. For a debugger breakpoint, use
/// [`crate::debugger::resume_with_breaks`] to resume the suspended invocation.
///
/// # Errors
/// Rejects reentrant execution, invalid running state, invalid fetches, PC
/// overflow, or a failure returned by the authored Dispatch/Step.
pub fn resume<M, I, V, Ty, Info, S>(
    module: &LocalModule<I, V, Ty, Info>,
    machine: &mut M,
) -> eyre::Result<()>
where
    M: HasProgram<Program = ExecutionState<S>>
        + Dispatch<LocalModule<I, V, Ty, Info>, Instruction = I>,
{
    run(
        machine,
        |_| Ok(()),
        |machine, ()| {
            execute_instruction(module, machine, None)?;
            Ok(ControlFlow::Continue(()))
        },
    )
}

/// Drive an invocation with caller-defined initialization and iteration policy.
///
/// After rejecting reentrant execution, calls `initialize` once, including for
/// halted or suspended invocations. The returned state is passed to `step` on
/// each iteration while the program is [`RunState::Runnable`]. Returning
/// [`ControlFlow::Break`] ends this call without changing the program's run
/// state. Use [`execute_instruction`] inside `step` for checked fetch/dispatch.
///
/// Call [`ExecutionState::start`] before running a new invocation. Initialization
/// can inspect a suspended invocation and call [`ExecutionState::resume_at`] to
/// continue it. The execution guard is released on both success and returned
/// errors; unwinding through a panic does not release it. Device mutations are
/// retained, so the caller chooses whether an error can be retried.
///
/// # Errors
/// Rejects reentrant execution and propagates initialization or step errors.
pub fn run<M, S, State>(
    machine: &mut M,
    initialize: impl FnOnce(&mut M) -> eyre::Result<State>,
    mut step: impl FnMut(&mut M, &mut State) -> eyre::Result<ControlFlow<()>>,
) -> eyre::Result<()>
where
    M: HasProgram<Program = ExecutionState<S>>,
{
    let program = machine.program_mut();
    eyre::ensure!(
        !program.executing,
        "program execution is already in progress"
    );
    program.executing = true;
    let result = (|| {
        let mut state = initialize(machine)?;
        while matches!(machine.program().run_state, RunState::Runnable) {
            if step(machine, &mut state)?.is_break() {
                break;
            }
        }
        Ok(())
    })();
    machine.program_mut().executing = false;
    result
}

/// Fetch and dispatch one instruction with the standard PC and error semantics.
///
/// Requires a runnable invocation with an active frame. Fetch checks the PC
/// against `module.code`, then advances it before calling the authored dispatch.
/// On a dispatch error, halt, or suspension, the PC is restored to the fetched
/// position. Other stack, frame, and device mutations are retained.
///
/// `instruction_override` replaces the fetched instruction for this dispatch
/// only. The PC must still address a valid module instruction. The debugger
/// uses this to execute a gutter breakpoint's displaced instruction without
/// removing the installed trap. Pass `None` for ordinary instruction fetching.
///
/// This helper does not acquire the execution guard itself. Custom runners
/// should call it inside [`run`] and supply the invocation's original module.
///
/// # Errors
/// Rejects a non-runnable invocation, missing frame, invalid PC, or PC overflow,
/// and propagates dispatch errors.
pub fn execute_instruction<M, I, V, Ty, Info, S>(
    module: &LocalModule<I, V, Ty, Info>,
    machine: &mut M,
    instruction_override: Option<&I>,
) -> eyre::Result<()>
where
    M: HasProgram<Program = ExecutionState<S>>
        + Dispatch<LocalModule<I, V, Ty, Info>, Instruction = I>,
{
    execute_instruction_with_context(module, machine, instruction_override, module)
}

/// Fetch a borrowed instruction with the standard PC semantics, then dispatch
/// it with a caller-supplied context.
pub fn execute_instruction_with_context<M, I, V, Ty, Info, S, C: ?Sized>(
    module: &LocalModule<I, V, Ty, Info>,
    machine: &mut M,
    instruction_override: Option<&I>,
    context: &C,
) -> eyre::Result<()>
where
    M: HasProgram<Program = ExecutionState<S>> + Dispatch<C, Instruction = I>,
{
    let fetched = fetch_instruction(module, machine, instruction_override)?;
    let instruction = fetched.instruction();
    fetched.control_current(machine, |m, _| m.dispatch(instruction, context))
}

/// Select the invocation associated with a checked instruction. The driver
/// can retain this callable across admission before borrowing the machine.
pub trait GetRouteFor<Context: ?Sized, V = Value, Ty = Type, Info = NoInfo>:
    HasInstructionSet
{
    fn get_route_for<'a>(
        fetched: FetchedInstruction<'a, Self::Runtime, V, Ty, Info>,
    ) -> impl AsyncFnOnce(&mut Self, &Context) -> eyre::Result<()> + 'a;
}

/// A checked borrow of an instruction and its originating module. An override
/// replaces only the instruction. Both PCs and the module still describe the
/// original fetch, so a delayed call or branch uses the correct metadata.
#[must_use]
pub struct FetchedInstruction<'a, I, V = Value, Ty = Type, Info = NoInfo> {
    pc: u32,
    next_pc: u32,
    instruction: &'a I,
    module: &'a LocalModule<I, V, Ty, Info>,
}

impl<'a, I, V, Ty, Info> FetchedInstruction<'a, I, V, Ty, Info> {
    /// Borrow the instruction from the program image or its override.
    pub fn instruction(&self) -> &'a I {
        self.instruction
    }

    pub fn module(&self) -> &'a LocalModule<I, V, Ty, Info> {
        self.module
    }

    pub fn pc(&self) -> u32 {
        self.pc
    }

    /// Execute via generated dispatch. Program instructions see the next PC and
    /// can replace it with their own control flow.
    ///
    /// # Errors
    /// Rejects a stale fetch and propagates dispatch errors.
    pub fn dispatch<M, S, C: ?Sized>(self, machine: &mut M, context: &C) -> eyre::Result<()>
    where
        M: HasProgram<Program = ExecutionState<S>> + Dispatch<C, Instruction = I>,
    {
        let instruction = self.instruction;
        self.run_control(machine, |m, _| m.dispatch(instruction, context))
    }

    /// Install the sequential PC before control execution. On runnable
    /// success preserve the callback's branch target. On halt or fault
    /// retain the originating PC for inspection.
    pub fn run_control<M, S>(
        self,
        machine: &mut M,
        run: impl FnOnce(&mut M, &'a LocalModule<I, V, Ty, Info>) -> eyre::Result<()>,
    ) -> eyre::Result<()>
    where
        M: HasProgram<Program = ExecutionState<S>>,
    {
        ensure_current(self.pc, machine)?;
        self.control_current(machine, run)
    }

    fn control_current<M, S>(
        self,
        machine: &mut M,
        run: impl FnOnce(&mut M, &'a LocalModule<I, V, Ty, Info>) -> eyre::Result<()>,
    ) -> eyre::Result<()>
    where
        M: HasProgram<Program = ExecutionState<S>>,
    {
        machine.program_mut().pc = self.next_pc;
        let result = run(machine, self.module);
        let program = machine.program_mut();
        if result.is_err() || !matches!(program.run_state, RunState::Runnable) {
            program.pc = self.pc;
        }
        result
    }

    /// Execute a synchronous route against this fetch and retire its PC.
    pub fn run_sync_route<M, S>(
        self,
        machine: &mut M,
        run: impl FnOnce(&mut M) -> eyre::Result<()>,
    ) -> eyre::Result<()>
    where
        M: HasProgram<Program = ExecutionState<S>>,
    {
        ensure_current(self.pc, machine)?;
        let result = run(machine);
        retire_sequential(self.pc, self.next_pc, machine, result)
    }

    /// Run an instruction route and install the sequential PC on success.
    ///
    /// The route must preserve the PC and runnable state. The original PC stays
    /// visible while the future is pending.
    ///
    /// # Errors
    /// Rejects a stale fetch or changes to the program control state and
    /// propagates errors from the route.
    pub fn run_route<M, S>(
        self,
        machine: &mut M,
        run: impl AsyncFnOnce(&mut M) -> eyre::Result<()>,
    ) -> impl Future<Output = eyre::Result<()>>
    where
        M: HasProgram<Program = ExecutionState<S>>,
    {
        // Only the two PCs participate in retirement. Extract them before
        // creating the future so neither the instruction nor its module
        // occupies a second slot across a device wait.
        run_sequential(self.pc, self.next_pc, machine, run)
    }
}

async fn run_sequential<M, S>(
    pc: u32,
    next_pc: u32,
    machine: &mut M,
    run: impl AsyncFnOnce(&mut M) -> eyre::Result<()>,
) -> eyre::Result<()>
where
    M: HasProgram<Program = ExecutionState<S>>,
{
    ensure_current(pc, machine)?;
    let result = run(machine).await;
    retire_sequential(pc, next_pc, machine, result)
}

fn retire_sequential<M, S>(
    pc: u32,
    next_pc: u32,
    machine: &mut M,
    result: eyre::Result<()>,
) -> eyre::Result<()>
where
    M: HasProgram<Program = ExecutionState<S>>,
{
    let program = machine.program_mut();
    let unchanged = program.pc == pc && matches!(program.run_state, RunState::Runnable);
    program.pc = pc;
    result?;
    eyre::ensure!(unchanged, "instruction route changed program control state");
    program.pc = next_pc;
    Ok(())
}

fn ensure_current<M, S>(pc: u32, machine: &M) -> eyre::Result<()>
where
    M: HasProgram<Program = ExecutionState<S>>,
{
    let program = machine.program();
    program.ensure_running()?;
    eyre::ensure!(program.pc == pc, "fetched instruction is at a different PC");
    Ok(())
}

/// Borrow the instruction at the current PC and compute its sequential PC.
/// An optional override replaces the payload at that position.
///
/// # Errors
/// Rejects a non-runnable invocation, missing frame, invalid fetch, or PC overflow.
pub fn fetch_instruction<'a, M, I, V, Ty, Info, S>(
    module: &'a LocalModule<I, V, Ty, Info>,
    machine: &M,
    instruction_override: Option<&'a I>,
) -> eyre::Result<FetchedInstruction<'a, I, V, Ty, Info>>
where
    M: HasProgram<Program = ExecutionState<S>>,
{
    let program = machine.program();
    program.ensure_running()?;
    let pc = program.pc;
    let instruction = module
        .code
        .get(pc as usize)
        .ok_or_else(|| instruction_out_of_bounds(pc, module.code.len()))?;
    let next_pc = pc
        .checked_add(1)
        .ok_or_else(|| eyre::eyre!("program counter overflow"))?;
    Ok(FetchedInstruction {
        module,
        pc,
        next_pc,
        instruction: instruction_override.unwrap_or(instruction),
    })
}
