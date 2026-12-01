// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use vihaco_runtime::{Step, composite, field};
#[composite] struct Leaf {}
#[composite] struct Expected { #[device(100)] leaf: Leaf }
#[composite] struct Actual { #[device(101)] other: Leaf }
type AliasChild = Actual;
pub use __vihaco_fields_Expected as __vihaco_fields_AliasChild;
pub use __vihaco_inventory_Actual as __vihaco_inventory_AliasChild;
#[composite] struct Machine { #[device(102)] child: AliasChild }
impl Step<field!(Machine::child::leaf), ()> for Machine {
    fn step(&mut self, _: &(), _: &()) -> vihaco_runtime::eyre::Result<()> { Ok(()) }
}
fn main() {}
