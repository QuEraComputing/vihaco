// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use super::{backend::Backend, machine::execute_control, route::*};
use vihaco_stdlib::instruction_routes;

instruction_routes! {
    for super::machine::Machine {
        context = Backend;
        port::playback::Play => play,
        port::playback::Mark => mark,
        port::playback::ReadSample => read_sample,
        port::playback::ProcessSample => process_sample,
        port::playback::Recv => recv,
        control execution::* => execute_control,
    }
}
