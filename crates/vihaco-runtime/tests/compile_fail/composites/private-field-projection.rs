// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use vihaco_runtime::{Field, field};

mod owner {
    #[vihaco_runtime::composite]
    pub struct Machine {
        secret: u16,
        pub(self) local: u32,
        pub(in crate::owner) restricted: u64,
    }
}

use owner::{Machine, __vihaco_fields_Machine};

fn unreachable(machine: &mut Machine) {
    let _ = <Machine as Field<field!(Machine::secret)>>::get_mut(machine);
    let _: Option<__vihaco_fields_Machine::__markers::local> = None;
    let _: Option<field!(Machine::restricted)> = None;
}

fn main() {}
