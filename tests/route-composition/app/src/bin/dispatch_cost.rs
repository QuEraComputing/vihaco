// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use inventory::{Instruction, Machine, dispatch_fixture, ops::Play};
use std::{
    future::Future,
    hint::black_box,
    pin::pin,
    task::{Context, Poll, Waker},
    time::Instant,
};
use vihaco_module::module::{FunctionInfo, LocalModule, Signature};
use vihaco_runtime::eyre::Result;
use vihaco_runtime::route::AsyncCompiledRouteDeclaration;
use vihaco_stdlib::{
    FetchedInstruction, fetch_instruction,
    route_builder::{AsyncRoutes, SyncRoutes},
};

const N: usize = 4096;
const BATCHES: usize = 32;
type Ticket<'a> = FetchedInstruction<'a, Instruction>;

#[inline(always)]
fn ready(f: impl Future<Output = Result<()>>, cx: &mut Context<'_>) {
    match pin!(f).poll(cx) {
        Poll::Ready(r) => r.unwrap(),
        Poll::Pending => panic!("unexpected suspension"),
    }
}

// Drain keeps the backing allocation alive across the timing boundary.
#[inline(never)]
fn by_direct_match(tickets: &mut Vec<Ticket<'_>>, m: &mut Machine, cx: &mut Context<'_>) {
    for t in tickets.drain(..) {
        match t.instruction() {
            Instruction::V_left__ops__Play(i) => ready(
                t.run_async_route(m, dispatch_fixture::left_play().bind_async(i, &(), &())),
                cx,
            ),
            Instruction::V_right__ops__Play(i) => ready(
                t.run_async_route(m, dispatch_fixture::right_play().bind_async(i, &(), &())),
                cx,
            ),
        }
    }
}

#[inline(never)]
fn by_async_builder(
    tickets: &mut Vec<Ticket<'_>>,
    m: &mut Machine,
    cx: &mut Context<'_>,
    policy: &impl for<'p> AsyncRoutes<'p, Machine, (), ()>,
) {
    for t in tickets.drain(..) {
        ready(policy.lookup_async(t, ())(m, &()), cx);
    }
}

#[inline(never)]
fn by_sync_builder(
    tickets: &mut Vec<Ticket<'_>>,
    machine: &mut Machine,
    routes: &impl for<'p> SyncRoutes<'p, Machine, (), ()>,
) {
    for fetched in tickets.drain(..) {
        routes.lookup_sync(fetched, ())(machine, &()).unwrap();
    }
}

fn main() -> Result<()> {
    let policy = dispatch_fixture::builder();
    let mut cx = Context::from_waker(Waker::noop());
    println!("pattern,round,variant,ns_per_issue");
    for pattern in ["repeated", "alternating", "shuffled"] {
        let mut seed = 0x1a2b3c4du32;
        let mut totals = [0u32; 2];
        let code = (0..N)
            .map(|i| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let right = match pattern {
                    "repeated" => false,
                    "alternating" => i % 2 == 1,
                    _ => seed & 1 != 0,
                };
                let value = (i % 13 + 1) as u32;
                totals[right as usize] += value;
                if right {
                    Instruction::V_right__ops__Play(Play(value))
                } else {
                    Instruction::V_left__ops__Play(Play(value))
                }
            })
            .collect();
        let program = LocalModule {
            code,
            functions: vec![FunctionInfo {
                name: 0,
                signature: Signature {
                    params: vec![],
                    ret: vec![],
                },
                local_count: 0,
                start_address: 0,
                end_address: N as u32,
                file: 0,
            }],
            strings: vec!["main".into()],
            main_function: Some(0),
            ..Default::default()
        };
        let mut machine = Machine::default();
        machine.state.start(&program, &[])?;
        let mut tickets = Vec::with_capacity(N);
        // All six permutations give each implementation equal exposure to order effects.
        let orders = [
            [0, 1, 2],
            [2, 1, 0],
            [1, 2, 0],
            [0, 2, 1],
            [2, 0, 1],
            [1, 0, 2],
        ];
        for round in 0..42 {
            for variant in orders[round % 6] {
                let mut duration = std::time::Duration::ZERO;
                for _ in 0..BATCHES {
                    for pc in 0..N {
                        machine.state.resume_at(pc as u32);
                        tickets.push(fetch_instruction(&program, &machine, None)?);
                    }
                    machine.state.resume_at(0);
                    machine.left.0 = 0;
                    machine.right.0 = 0;
                    let inputs = black_box(&mut tickets);
                    let m = black_box(&mut machine);
                    let start = Instant::now();
                    match variant {
                        0 => by_direct_match(inputs, m, &mut cx),
                        1 => by_async_builder(inputs, m, &mut cx, &policy),
                        _ => by_sync_builder(inputs, m, &policy),
                    }
                    duration += start.elapsed();
                    assert_eq!([machine.left.0, machine.right.0], totals);
                    assert_eq!(machine.state.pc(), N as u32);
                }
                if round >= 6 {
                    println!(
                        "{pattern},{round},{},{:.6}",
                        ["direct_match", "builder_async", "builder_sync"][variant],
                        duration.as_secs_f64() * 1e9 / (N * BATCHES) as f64
                    );
                }
            }
        }
    }
    Ok(())
}
