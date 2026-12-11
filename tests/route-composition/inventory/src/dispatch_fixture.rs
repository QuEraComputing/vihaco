// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use crate::{
    LeftPort, Machine, RightPort,
    machine_routes::{left, right},
    ops::Play,
};
use vihaco_runtime::{NoMessage, route::*};
use vihaco_stdlib::route_builder::{AsyncRoutes, BuildRoutes, SyncRoutes};

#[route(compile)]
#[vihaco(crate = ::vihaco_runtime)]
pub fn left_play() -> impl RouteDeclaration<Play, Machine, ()> {
    step_graph::<Play>()
        .begin(prepare_message_at::<LeftPort, NoMessage>())
        .then(execute_instruction_at::<LeftPort>())
}

#[route(compile)]
#[vihaco(crate = ::vihaco_runtime)]
pub fn right_play() -> impl RouteDeclaration<Play, Machine, ()> {
    step_graph::<Play>()
        .begin(prepare_message_at::<RightPort, NoMessage>())
        .then(execute_instruction_at::<RightPort>())
}

pub fn builder()
-> impl for<'p> AsyncRoutes<'p, Machine, (), ()> + for<'p> SyncRoutes<'p, Machine, (), ()> {
    Machine::routes()
        .add_context::<()>()
        .at(left::ops::Play, left_play)
        .at(right::ops::Play, right_play)
        .finish()
}
