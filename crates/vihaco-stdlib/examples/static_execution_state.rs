// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Run borrowed routes with the checked program runner.
//!
//! cargo run -p vihaco-stdlib --example static_execution_state

use eyre::Result;
use vihaco_abi::{Type, Value};
use vihaco_cpu::{CPU, cpu};
use vihaco_module::module::{FunctionInfo, LocalModule, Signature};
use vihaco_runtime::{
    Apply, Execute, HasInstructionSet, ReusableMessageRecipe, Step, composite, field,
    route::{
        RouteDeclaration, SynchronousPath, apply_effect_at, execute_instruction_at,
        prepare_message_at, static_route, step_graph,
    },
};
use vihaco_stdlib::{ExecutionState, Image, Loadable, program::program};

#[composite]
struct Machine {
    #[device(0)]
    #[program]
    execution: vihaco_stdlib::ExecutionState,
    #[device(1)]
    cpu: vihaco_cpu::CPU,
}

type Instruction = <Machine as HasInstructionSet>::Runtime;
type Program = LocalModule<Instruction, Value, Type>;
type ExecutionField = field!(Machine::execution);
type CpuField = field!(Machine::cpu);

#[static_route(sync)]
#[vihaco(crate = ::vihaco_runtime)]
fn control_route<I>()
-> impl RouteDeclaration<I, Machine, Program, Path: SynchronousPath<Machine, I, Program, Output = ()>>
where
    ExecutionState: Execute<I, Effect = (), Error = eyre::Report>,
    <ExecutionState as Execute<I>>::Message:
        ReusableMessageRecipe<Machine, ExecutionField, I, Program>,
{
    step_graph::<I>()
        .begin(prepare_message_at::<
            ExecutionField,
            <ExecutionState as Execute<I>>::Message,
        >())
        .then(execute_instruction_at::<ExecutionField>())
}

#[static_route(sync)]
#[vihaco(crate = ::vihaco_runtime)]
fn cpu_route<I>()
-> impl RouteDeclaration<I, Machine, Program, Path: SynchronousPath<Machine, I, Program, Output = ()>>
where
    CPU: Execute<I, Error = eyre::Report>,
    <CPU as Execute<I>>::Message: ReusableMessageRecipe<Machine, CpuField, I, Program>,
    ExecutionState: Apply<<CPU as Execute<I>>::Effect, Effect = (), Error: Into<eyre::Report>>,
{
    step_graph::<I>()
        .begin(prepare_message_at::<CpuField, <CPU as Execute<I>>::Message>())
        .then(execute_instruction_at::<CpuField>())
        .then(apply_effect_at::<ExecutionField>())
}

// The checked runner lends each Step the current instruction and its module.
impl<I> Step<ExecutionField, I, Program> for Machine
where
    ExecutionState: Execute<I, Effect = (), Error = eyre::Report>,
    <ExecutionState as Execute<I>>::Message:
        ReusableMessageRecipe<Machine, ExecutionField, I, Program>,
{
    fn step(&mut self, instruction: &I, module: &Program) -> Result<()> {
        control_route::<I>()
            .finish()
            .run_sync(self, instruction, module)
    }
}

impl<I> Step<CpuField, I, Program> for Machine
where
    CPU: Execute<I, Error = eyre::Report>,
    <CPU as Execute<I>>::Message: ReusableMessageRecipe<Machine, CpuField, I, Program>,
    ExecutionState: Apply<<CPU as Execute<I>>::Effect, Effect = (), Error: Into<eyre::Report>>,
{
    fn step(&mut self, instruction: &I, module: &Program) -> Result<()> {
        cpu_route::<I>()
            .finish()
            .run_sync(self, instruction, module)
    }
}

fn program() -> Program {
    Program {
        code: vec![
            Instruction::V_execution__program__Branch(program::Branch(2)),
            Instruction::V_execution__program__Halt(program::Halt),
            Instruction::V_execution__program__ConstU64(program::ConstU64(6)),
            Instruction::V_execution__program__ConstU64(program::ConstU64(7)),
            Instruction::V_cpu__cpu__MulU64(cpu::MulU64),
            Instruction::V_execution__program__Return(program::Return(1)),
        ],
        functions: vec![FunctionInfo {
            name: 0,
            signature: Signature {
                params: vec![],
                ret: vec![Type::U64],
            },
            local_count: 0,
            start_address: 0,
            end_address: 6,
            file: 0,
        }],
        strings: vec!["main".into()],
        main_function: Some(0),
        ..Default::default()
    }
}

fn load() -> Loadable<Image<Instruction>, Machine> {
    let machine = Machine {
        execution: ExecutionState::default(),
        cpu: CPU::default(),
    };
    Loadable::new(Image::new(program()), machine)
}

fn main() -> Result<()> {
    let mut loaded = load();
    loaded.execute(&[])?;
    println!("Result stack: {:?}", loaded.machine().execution.stack());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn return_sees_the_cpu_effect_on_the_operand_stack() -> Result<()> {
        let mut loaded = load();
        loaded.execute(&[])?;

        let execution = &loaded.machine().execution;
        assert_eq!(execution.stack(), &[42]);
        assert!(execution.frames().is_empty());
        assert!(execution.is_halted());
        assert_eq!(execution.pc(), 5);
        Ok(())
    }

    #[test]
    fn branch_uses_the_current_image_after_replacement() -> Result<()> {
        let mut loaded = load();
        loaded.execute(&[])?;

        // Address 2 was valid in the previous image.
        let mut shorter = program();
        shorter.code.truncate(2);
        shorter.functions[0].end_address = 2;
        loaded.replace_image(Image::new(shorter))?;

        let error = loaded.execute(&[]).expect_err("branch outside the image");
        assert_eq!(error.to_string(), "branch target out of bounds");
        assert_eq!(loaded.machine().execution.pc(), 0);
        assert!(loaded.machine().execution.stack().is_empty());
        Ok(())
    }
}
