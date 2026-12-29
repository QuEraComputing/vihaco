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
        .control_sync(program::Branch, execute_control)
        .control_sync(program::ConditionalBranch, execute_control)
        .control_sync(program::Return, execute_control)
        .control_sync(program::IndirectCall, execute_control)
        .control_sync(program::Call, execute_control)
        .control_sync(program::Halt, execute_control)
        .control_sync(program::LoadI32, execute_control)
        .control_sync(program::LoadI64, execute_control)
        .control_sync(program::LoadU32, execute_control)
        .control_sync(program::LoadU64, execute_control)
        .control_sync(program::LoadF32, execute_control)
        .control_sync(program::LoadF64, execute_control)
        .control_sync(program::LoadBool, execute_control)
        .control_sync(program::StoreI32, execute_control)
        .control_sync(program::StoreI64, execute_control)
        .control_sync(program::StoreU32, execute_control)
        .control_sync(program::StoreU64, execute_control)
        .control_sync(program::StoreF32, execute_control)
        .control_sync(program::StoreF64, execute_control)
        .control_sync(program::StoreBool, execute_control)
        .control_sync(program::Dup, execute_control)
        .control_sync(program::ConstI32, execute_control)
        .control_sync(program::ConstI64, execute_control)
        .control_sync(program::ConstU32, execute_control)
        .control_sync(program::ConstU64, execute_control)
        .control_sync(program::ConstF32, execute_control)
        .control_sync(program::ConstF64, execute_control)
        .control_sync(program::ConstBool, execute_control)
        .control_sync(program::ConstString, execute_control)
        .control_sync(program::ConstFunctionRef, execute_control)
        .finish()
}

pub(crate) fn select_async<'p>(
    fetched: vihaco_stdlib::FetchedInstruction<'p, crate::machine::Instruction>,
) -> impl AsyncFnOnce(&mut Machine, &Backend) -> vihaco_runtime::eyre::Result<()> + use<'p> {
    complete().lookup_async(fetched, ())
}
