// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use inventory::{
    Backend, Machine, RightPort, machine_routes::right::ops::Play as Right, ops::Play,
};
use vihaco_runtime::{NoMessage, eyre::Result, route::*};
use vihaco_stdlib::route_builder::{AsyncHandler, Binding, BuildRoutes};

async fn play(m: &mut Machine, i: &Play, backend: &Backend) -> Result<()> {
    m.right.0 += i.0 * backend.gain;
    Ok(())
}
pub type PlayGroup<F> = Binding<Machine, Backend, Right, AsyncHandler<F>>;

pub fn group() -> PlayGroup<impl AsyncFn(&mut Machine, &Play, &Backend) -> Result<()> + Copy> {
    Machine::routes()
        .add_context::<Backend>()
        .handle_async(Right, play)
}

// Existing compiled factories can also be attached with the same builder.
#[route(compile)]
#[vihaco(crate = ::vihaco_runtime)]
pub fn declared() -> impl RouteDeclaration<Play, Machine, ()> {
    step_graph::<Play>()
        .begin(prepare_message_at::<RightPort, NoMessage>())
        .then(execute_instruction_at::<RightPort>())
}
