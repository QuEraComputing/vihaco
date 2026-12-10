// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Paired reference implementation for the playback release comparison.
//! Every arm uses the same checked retirement and device hooks as playback.

use super::{backend::Backend, machine::{execute_control, Instruction, Machine}};
use vihaco_runtime::{Apply, Execute, HandleEffect, NoMessage, eyre::Result, instruction_pat, route::WorkHandle};
use vihaco_stdlib::{FetchedInstruction, GetRouteFor};

// Expand the completed match so all control leaves have the same retirement
// boundary as the generated mapping. Rust checks exhaustiveness when a new
// instruction is added to either family.
macro_rules! playback_match {
    ($fetched:ident, $machine:ident, $backend:ident; $($control:ident),+) => {
        match $fetched.instruction() {
            instruction_pat!(port::playback::Play(i) in Instruction) => {
                $fetched.run_route($machine, async |m| {
                    let request = m.port.execute(i, NoMessage::new())?;
                    m.handle_effect(request, $backend)
                }).await
            }
            instruction_pat!(port::playback::Mark(i) in Instruction) => {
                $fetched.run_route($machine, async |m| {
                    let mark = m.port.execute(i, NoMessage::new())?;
                    m.handle_effect(mark, $backend)
                }).await
            }
            instruction_pat!(port::playback::ReadSample(i) in Instruction) => {
                $fetched.run_route($machine, async |m| {
                    let request = m.port.execute(i, NoMessage::new())?;
                    let sample = m.handle_effect(request, $backend)?.wait().await?;
                    Ok(m.port.apply(sample)?)
                }).await
            }
            instruction_pat!(port::playback::ProcessSample(i) in Instruction) => {
                $fetched.run_route($machine, async |m| {
                    let request = m.port.execute(i, NoMessage::new())?;
                    let sample = m.handle_effect(request, $backend)?.wait().await?;
                    m.handle_effect(sample, $backend)?.wait().await
                }).await
            }
            instruction_pat!(port::playback::Recv(i) in Instruction) => {
                $fetched.run_route($machine, async |m| {
                    let request = m.port.execute(i, NoMessage::new())?;
                    let reply = m.handle_effect(request, $backend)?.wait().await?;
                    m.handle_effect(reply, $backend)
                }).await
            }
            $(instruction_pat!(execution::program::$control(i) in Instruction) =>
                $fetched.run_control($machine, |m, program| execute_control(m, i, program)),
            )+
        }
    };
}

impl GetRouteFor<Backend> for Machine {
    fn get_route_for<'a>(fetched: FetchedInstruction<'a, Instruction>)
        -> impl AsyncFnOnce(&mut Self, &Backend) -> Result<()> + 'a
    {
        async move |machine: &mut Self, backend: &Backend| {
            playback_match!(fetched, machine, backend;
                Branch, ConditionalBranch, Return, IndirectCall, Call, Halt,
                LoadI32, LoadI64, LoadU32, LoadU64, LoadF32, LoadF64, LoadBool,
                StoreI32, StoreI64, StoreU32, StoreU64, StoreF32, StoreF64, StoreBool,
                Dup, ConstI32, ConstI64, ConstU32, ConstU64, ConstF32, ConstF64,
                ConstBool, ConstString, ConstFunctionRef)
        }
    }
}
