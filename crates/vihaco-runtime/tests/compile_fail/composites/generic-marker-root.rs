// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use vihaco_runtime::field;

type Generic = field!(Machine<u8>::cpu);
type Turbofish = field!(Machine::<u8>::cpu);

fn main() {}
