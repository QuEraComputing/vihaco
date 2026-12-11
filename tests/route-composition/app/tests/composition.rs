// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use inventory::{
    Backend, Instruction, Machine,
    machine_routes::{left, right},
    ops::Play,
};
use std::{
    pin::pin,
    task::{Context, Poll, Waker},
};
use vihaco_module::module::{FunctionInfo, LocalModule, Signature};
use vihaco_runtime::eyre::Result;
use vihaco_stdlib::fetch_instruction;
use vihaco_stdlib::route_builder::{AsyncRoutes, BuildRoutes, SyncRoutes};

fn replay<C>(
    routes: impl for<'p> AsyncRoutes<'p, Machine, C, ()>,
    context: &C,
) -> Result<(u32, u32)> {
    let program: LocalModule<Instruction, vihaco_abi::Value, vihaco_abi::Type> = LocalModule {
        code: vec![
            Instruction::V_left__ops__Play(Play(3)),
            Instruction::V_right__ops__Play(Play(7)),
        ],
        functions: vec![FunctionInfo {
            name: 0,
            signature: Signature {
                params: vec![],
                ret: vec![],
            },
            local_count: 0,
            start_address: 0,
            end_address: 2,
            file: 0,
        }],
        strings: vec!["main".into()],
        main_function: Some(0),
        ..Default::default()
    };
    let mut machine = Machine::default();
    machine.state.start(&program, &[])?;
    for pc in 0..2 {
        let fetched = fetch_instruction(&program, &machine, None)?;
        let bound = routes.lookup_async(fetched, ());
        // These test handlers finish immediately. A pending first poll
        // would fail the fixture instead of being hidden by a busy executor.
        let mut invocation = pin!(bound(&mut machine, context));
        match invocation
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(result) => result?,
            Poll::Pending => panic!("unexpected suspension at pc {pc}"),
        }
    }
    assert_eq!(machine.state.pc(), 2);
    Ok((machine.left.0, machine.right.0))
}

#[test]
fn downstream_groups_use_the_context_supplied_at_issue() -> Result<()> {
    let policy = left_routes::group().merge(right_routes::group()).finish();
    assert_eq!(std::mem::size_of_val(&policy), 0);
    assert_eq!(replay(policy, &Backend { gain: 2 })?, (6, 14));
    assert_eq!(
        replay(left_routes::pair().finish(), &Backend { gain: 2 })?,
        (6, 14)
    );
    let reversed = right_routes::group().merge(left_routes::group()).finish();
    assert_eq!(replay(reversed, &Backend { gain: 3 })?, (9, 21));
    Ok(())
}

#[test]
fn another_context_on_the_same_inventory_accepts_a_compiled_factory() -> Result<()> {
    let policy = Machine::routes()
        .add_context::<()>()
        .handle_async(left::ops::Play, async |m, leaf, _| {
            m.left.0 += leaf.0;
            Ok(())
        })
        .at(right::ops::Play, right_routes::declared)
        .finish();
    assert_eq!(replay(policy, &())?, (3, 7));
    Ok(())
}

#[test]
fn control_handler_gets_checked_module_and_sequential_pc() -> Result<()> {
    let policy = left_routes::group()
        .control_sync(right::ops::Play, |m, leaf, module| {
            assert_eq!(m.state.pc(), 2);
            assert_eq!(module.code.len(), 2);
            m.right.0 += leaf.0;
            Ok(())
        })
        .finish();
    assert_eq!(replay(policy, &Backend { gain: 2 })?, (6, 7));
    Ok(())
}

#[test]
fn synchronous_lookup_owns_fetch_and_rejects_second_issue() -> Result<()> {
    let program: LocalModule<Instruction, vihaco_abi::Value, vihaco_abi::Type> = LocalModule {
        code: vec![Instruction::V_right__ops__Play(Play(4))],
        functions: vec![FunctionInfo {
            name: 0,
            signature: Signature {
                params: vec![],
                ret: vec![],
            },
            local_count: 0,
            start_address: 0,
            end_address: 1,
            file: 0,
        }],
        strings: vec!["main".into()],
        main_function: Some(0),
        ..Default::default()
    };
    let mut machine = Machine::default();
    machine.state.start(&program, &[])?;
    let fetched = fetch_instruction(&program, &machine, None)?;
    let routes = Machine::routes()
        .add_context::<()>()
        .handle_sync(left::ops::Play, |_, _, _| Ok(()))
        .at(right::ops::Play, right_routes::declared)
        .finish();
    let first = routes.lookup_sync(fetched, ());
    let stale = routes.lookup_sync(fetch_instruction(&program, &machine, None)?, ());
    first(&mut machine, &())?;
    assert_eq!(machine.right.0, 4);
    assert!(
        stale(&mut machine, &())
            .unwrap_err()
            .to_string()
            .contains("different PC")
    );
    assert_eq!(machine.right.0, 4);
    Ok(())
}
