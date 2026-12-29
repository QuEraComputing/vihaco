// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use inventory::{Backend, Machine, machine_routes::left::ops::Play as Left, ops::Play};
use vihaco_runtime::eyre::Result;
use vihaco_stdlib::route_builder::{AsyncHandler, Binding, BuildRoutes};

pub trait PlayHandler: AsyncFn(&mut Machine, &Play, &Backend) -> Result<()> + Copy {}
impl<F: AsyncFn(&mut Machine, &Play, &Backend) -> Result<()> + Copy> PlayHandler for F {}

async fn play(m: &mut Machine, i: &Play, backend: &Backend) -> Result<()> {
    m.left.0 += i.0 * backend.gain;
    Ok(())
}

// The provider exposes the occupied slots, while its handler functions stay private.
type Pair<F, G> = vihaco_stdlib::route_builder::Set<
    Machine,
    Backend,
    inventory::machine_routes::Slots<
        vihaco_runtime::route_inventory::Filled<AsyncHandler<F>>,
        vihaco_runtime::route_inventory::Filled<AsyncHandler<G>>,
    >,
>;

pub fn pair() -> Pair<impl PlayHandler, impl PlayHandler> {
    group().handle_async(
        inventory::machine_routes::right::ops::Play,
        async |machine, leaf, backend| {
            machine.right.0 += leaf.0 * backend.gain;
            Ok(())
        },
    )
}

pub type PlayGroup<F> = Binding<Machine, Backend, Left, AsyncHandler<F>>;

pub fn group() -> PlayGroup<impl PlayHandler> {
    Machine::routes()
        .add_context::<Backend>()
        .handle_async(Left, play)
}
