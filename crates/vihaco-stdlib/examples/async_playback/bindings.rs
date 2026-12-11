// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use crate::{
    backend::Backend,
    machine::{
        Machine, execute_control,
        machine_routes::{execution::program, port::playback},
    },
    route,
};
use vihaco_stdlib::route_builder::{AsyncRoutes, BuildRoutes};
pub(crate) fn complete() -> impl for<'p> AsyncRoutes<'p, Machine, Backend, ()> {
    let output = Machine::routes()
        .add_context::<Backend>()
        .at(playback::Play, route::play)
        .at(playback::Mark, route::mark);
    let sample = Machine::routes()
        .add_context::<Backend>()
        .at(playback::ReadSample, route::read_sample)
        .at(playback::ProcessSample, route::process_sample);
    output
        .merge(sample)
        .at(playback::Recv, route::recv)
        .control(program::Branch, execute_control)
        .control(program::ConditionalBranch, execute_control)
        .control(program::Return, execute_control)
        .control(program::IndirectCall, execute_control)
        .control(program::Call, execute_control)
        .control(program::Halt, execute_control)
        .control(program::LoadI32, execute_control)
        .control(program::LoadI64, execute_control)
        .control(program::LoadU32, execute_control)
        .control(program::LoadU64, execute_control)
        .control(program::LoadF32, execute_control)
        .control(program::LoadF64, execute_control)
        .control(program::LoadBool, execute_control)
        .control(program::StoreI32, execute_control)
        .control(program::StoreI64, execute_control)
        .control(program::StoreU32, execute_control)
        .control(program::StoreU64, execute_control)
        .control(program::StoreF32, execute_control)
        .control(program::StoreF64, execute_control)
        .control(program::StoreBool, execute_control)
        .control(program::Dup, execute_control)
        .control(program::ConstI32, execute_control)
        .control(program::ConstI64, execute_control)
        .control(program::ConstU32, execute_control)
        .control(program::ConstU64, execute_control)
        .control(program::ConstF32, execute_control)
        .control(program::ConstF64, execute_control)
        .control(program::ConstBool, execute_control)
        .control(program::ConstString, execute_control)
        .control(program::ConstFunctionRef, execute_control)
        .finish()
}

pub(crate) fn select<'p>(
    fetched: vihaco_stdlib::FetchedInstruction<'p, crate::machine::Instruction>,
) -> impl AsyncFnOnce(&mut Machine, &Backend) -> vihaco_runtime::eyre::Result<()> + use<'p> {
    complete().lookup_async(fetched, ())
}
