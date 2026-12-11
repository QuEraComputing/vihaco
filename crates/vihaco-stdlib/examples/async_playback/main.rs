// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Two SST streams sharing a playback device with simulated or wall-clock time.
//! Run with cargo run -p vihaco-stdlib --example async_playback -- --realtime.

mod backend;
mod bindings;
mod machine;
mod port;
mod program;
mod route;
#[cfg(test)]
#[path = "../support/synchronous.rs"]
mod synchronous;

use vihaco_runtime::eyre::{Result, ensure};

use backend::{Backend, Trace};

const PLAYBACK: &str = include_str!("playback.sst");

fn run(source: &str) -> Result<Vec<Trace>> {
    let backend = Backend::new();
    backend.run(program::load(source)?)?;
    Ok(backend.trace())
}

fn main() -> Result<()> {
    let mut arguments = std::env::args_os().skip(1).peekable();
    let realtime = arguments
        .next_if(|argument| argument == "--realtime")
        .is_some();
    let file = arguments.next();
    ensure!(
        arguments.next().is_none(),
        "usage: async_playback [--realtime] [FILE.sst]"
    );
    let source = file.map(std::fs::read_to_string).transpose()?;
    let source = source.as_deref().unwrap_or(PLAYBACK);
    let (trace, unit) = if realtime {
        (backend::run_realtime(program::load(source)?)?, " ms")
    } else {
        (run(source)?, "")
    };
    for Trace {
        tick,
        event,
        lamport,
    } in trace
    {
        if let Some(time) = lamport {
            println!("{tick:>2}{unit}  L={:<3} {event:?}", time.0);
        } else {
            println!("{tick:>2}{unit}        {event:?}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use backend::Event;
    use port::Stream;

    #[test]
    fn playback_outlives_play_and_reply_precedes_processing_retirement() -> Result<()> {
        use Event::*;

        let trace = run(PLAYBACK)?;
        let expected = [
            (0, Accepted { start: 0, end: 30 }),
            (0, Retired(Stream::Requester, 0)),
            (0, Deferred(Stream::Worker, 0)),
            (0, Mark),
            (10, Sample(42)),
            (10, Retired(Stream::Worker, 0)),
            (10, Deferred(Stream::Worker, 1)),
            (15, ReplySent(84)),
            (15, Issued(Stream::Requester, 2)),
            (15, ReplyRead(84)),
            (15, Retired(Stream::Requester, 2)),
            (15, Halted(Stream::Requester)),
            (20, Sample(42)),
            (20, Retired(Stream::Worker, 1)),
            (20, Halted(Stream::Worker)),
            (30, PlaybackFinished),
        ];
        let mut trace_iter = trace.iter();
        for (tick, event) in expected {
            assert!(
                trace_iter.any(|entry| entry.tick == tick && entry.event == event),
                "missing or out-of-order event {event:?} at tick {tick} in {trace:?}"
            );
        }
        let parked: Vec<_> = trace
            .iter()
            .filter_map(|entry| match entry.event {
                Deferred(stream, pc) => Some((entry.tick, stream, pc)),
                _ => None,
            })
            .collect();
        assert_eq!(parked, [(0, Stream::Worker, 0), (10, Stream::Worker, 1)]);
        let processing: Vec<_> = trace
            .iter()
            .filter_map(|entry| match entry.event {
                event @ (Issued(Stream::Worker, 1)
                | Deferred(Stream::Worker, 1)
                | Retired(Stream::Worker, 1)) => Some((entry.tick, event)),
                _ => None,
            })
            .collect();
        assert_eq!(
            processing,
            [
                (10, Issued(Stream::Worker, 1)),
                (10, Deferred(Stream::Worker, 1)),
                (20, Retired(Stream::Worker, 1))
            ]
        );
        assert_eq!(trace.last().map(|entry| entry.tick), Some(30));
        Ok(())
    }

    #[test]
    fn simulated_playback_repeats_its_trace_and_preserves_causality() -> Result<()> {
        use Event::*;
        use vihaco_runtime::eyre::eyre;

        let trace = run(PLAYBACK)?;
        assert_eq!(trace, run(PLAYBACK)?);
        let stamp = |event| {
            trace
                .iter()
                .find(|entry| entry.event == event)
                .and_then(|entry| entry.lamport)
                .ok_or_else(|| eyre!("missing Lamport stamp for {event:?}"))
        };
        let chain = [
            stamp(Accepted { start: 0, end: 30 })?,
            stamp(Sample(42))?,
            stamp(SampleRead(42))?,
            stamp(ReplySent(84))?,
            stamp(ReplyRead(84))?,
        ];
        assert!(chain.windows(2).all(|pair| pair[0] < pair[1]));
        Ok(())
    }

    #[test]
    fn a_second_claim_queues_without_advancing_instruction_time() -> Result<()> {
        let source = PLAYBACK.replace(
            "    port::playback::mark",
            "    port::playback::play 20, 99\n    port::playback::mark",
        );
        let trace = run(&source)?;
        let contains = |tick, event| {
            trace
                .iter()
                .any(|entry| entry.tick == tick && entry.event == event)
        };
        assert!(contains(0, Event::Accepted { start: 30, end: 50 }));
        assert!(contains(40, Event::Sample(99)));
        assert_eq!(
            trace.last().map(|entry| (entry.tick, entry.event)),
            Some((50, Event::PlaybackFinished))
        );
        Ok(())
    }

    #[test]
    fn deferred_fault_keeps_the_origin_pc() -> Result<()> {
        use vihaco_runtime::HasProgram;
        use vihaco_stdlib::{
            Loadable, execution_state::fetch_instruction, route_builder::AsyncRoutes,
        };

        let source = PLAYBACK.replace("    port::playback::read_sample\n", "");
        let [_, worker] = program::load(&source)?;
        let mut loaded = Loadable::new(worker, machine::Machine::new(Stream::Worker));
        loaded.start(&[])?;
        let (image, machine) = loaded.parts_mut();
        let fetched = fetch_instruction(&image.module, machine, None)?;
        let run = crate::bindings::complete().lookup_async(fetched, ());
        assert_eq!(machine.program().pc(), 0);
        let backend = Backend::new();
        let result = vihaco_stdlib::simulation::Simulator::default().run(backend.issue(
            Stream::Worker,
            0,
            machine,
            run,
        ))?;
        assert_eq!(
            result.unwrap_err().to_string(),
            "processing requires a sample"
        );
        assert_eq!(machine.program().pc(), 0);
        assert!(!machine.program().is_halted());
        Ok(())
    }

    #[test]
    fn checked_issue_accepts_an_override_then_rejects_the_stale_fetch() -> Result<()> {
        use vihaco_runtime::HasProgram;
        use vihaco_stdlib::{Loadable, fetch_instruction, route_builder::AsyncRoutes};
        let [requester, _] = program::load(PLAYBACK)?;
        let mut loaded = Loadable::new(requester, machine::Machine::new(Stream::Requester));
        loaded.start(&[])?;
        let (image, machine) = loaded.parts_mut();
        let original = fetch_instruction(&image.module, machine, None)?;
        let replacement = fetch_instruction(&image.module, machine, Some(&image.module.code[1]))?;
        let backend = Backend::new();
        synchronous::complete(backend.issue(
            Stream::Requester,
            0,
            machine,
            crate::bindings::complete().lookup_async(replacement, ()),
        ))?;
        assert_eq!(machine.program().pc(), 1);
        assert!(
            backend
                .trace()
                .iter()
                .any(|entry| entry.event == Event::Mark)
        );
        let error = synchronous::complete(backend.issue(
            Stream::Requester,
            0,
            machine,
            crate::bindings::complete().lookup_async(original, ()),
        ))
        .unwrap_err();
        assert!(error.to_string().contains("different PC"));
        assert_eq!(machine.program().pc(), 1);
        assert!(
            !backend
                .trace()
                .iter()
                .any(|entry| matches!(entry.event, Event::Accepted { .. }))
        );
        Ok(())
    }

    #[test]
    fn checked_issue_preserves_branch_call_return_and_halt_pcs() -> Result<()> {
        use vihaco_runtime::HasProgram;
        use vihaco_stdlib::{Loadable, fetch_instruction, route_builder::AsyncRoutes};
        let source = PLAYBACK.replacen("    .entry @main", "    .func @helper() -> (), locals 0\n    .entry @main", 1)
            .replacen("    port::playback::play 30, 42\n    port::playback::mark\n    port::playback::recv", "    execution::program::br @call\n    port::playback::mark\n@call:\n    execution::program::call 0, @helper", 1)
            .replacen(".section worker", "@helper:\n    execution::program::ret 0\n\n.section worker", 1);
        let [requester, _] = program::load(&source)?;
        let mut loaded = Loadable::new(requester, machine::Machine::new(Stream::Requester));
        loaded.start(&[])?;
        let (image, machine) = loaded.parts_mut();
        let backend = Backend::new();
        for (origin, next, halted) in [(0, 2, false), (2, 4, false), (4, 3, false), (3, 3, true)] {
            let fetched = fetch_instruction(&image.module, machine, None)?;
            assert_eq!(fetched.pc(), origin);
            synchronous::complete(backend.issue(
                Stream::Requester,
                origin,
                machine,
                crate::bindings::complete().lookup_async(fetched, ()),
            ))?;
            assert_eq!(
                (machine.program().pc(), machine.program().is_halted()),
                (next, halted)
            );
        }
        Ok(())
    }

    #[test]
    fn fetched_route_borrows_the_image_and_leaves_the_pc_on_cancellation() -> Result<()> {
        use std::{
            pin::pin,
            task::{Context, Waker},
        };
        use vihaco_runtime::HasProgram;
        use vihaco_stdlib::{
            Loadable, execution_state::fetch_instruction, route_builder::AsyncRoutes,
        };

        let [_, worker] = program::load(PLAYBACK)?;
        let mut loaded = Loadable::new(worker, machine::Machine::new(Stream::Worker));
        loaded.start(&[])?;
        let (image, machine) = loaded.parts_mut();
        let fetched = fetch_instruction(&image.module, machine, None)?;
        assert!(std::ptr::eq(fetched.instruction(), &image.module.code[0]));
        {
            let backend = Backend::new();
            let run = crate::bindings::complete().lookup_async(fetched, ());
            let mut invocation = pin!(run(machine, &backend));
            let mut cx = Context::from_waker(Waker::noop());
            assert!(invocation.as_mut().poll(&mut cx).is_pending());
        }
        assert_eq!(machine.program().pc(), 0);
        Ok(())
    }

    #[test]
    fn parked_streams_without_a_producer_report_an_error() {
        let source = PLAYBACK.replace("    port::playback::play 30, 42\n", "");
        let error = run(&source).expect_err("both streams need playback to make progress");
        assert!(error.to_string().contains("no scheduled event"));
    }

    #[test]
    fn realtime_uses_dedicated_threads_and_drains_playback() -> Result<()> {
        use Event::*;
        use std::time::{Duration, Instant};
        use vihaco_runtime::eyre::eyre;

        let images = program::load(PLAYBACK)?;
        let start = Instant::now();
        let trace = backend::run_realtime(images)?;
        assert!(start.elapsed() >= Duration::from_millis(30));

        let position = |event| {
            trace
                .iter()
                .position(|entry| entry.event == event)
                .ok_or_else(|| eyre!("missing event {event:?} in {trace:?}"))
        };
        assert!(position(Retired(Stream::Requester, 0))? < position(Mark)?);
        assert!(position(Mark)? < position(ReplyRead(84))?);
        assert!(position(Sample(42))? < position(ReplySent(84))?);
        assert!(position(ReplySent(84))? < position(Retired(Stream::Worker, 1))?);
        assert_eq!(
            trace
                .iter()
                .filter(|entry| entry.event == Sample(42))
                .count(),
            2
        );

        let (start, end) = trace
            .iter()
            .find_map(|entry| match entry.event {
                Accepted { start, end } => Some((start, end)),
                _ => None,
            })
            .ok_or_else(|| eyre!("missing playback claim"))?;
        let worker = |stream| {
            trace
                .iter()
                .find_map(|entry| match entry.event {
                    Started(actual, thread) if actual == stream => Some(thread),
                    _ => None,
                })
                .ok_or_else(|| eyre!("missing {stream:?} worker"))
        };
        assert_ne!(worker(Stream::Requester)?, worker(Stream::Worker)?);
        for stream in [Stream::Requester, Stream::Worker] {
            assert_ne!(worker(stream)?, std::thread::current().id());
        }
        assert_eq!(end - start, 30);
        assert!(trace[position(Sample(42))?].tick >= start + 10);
        assert!(trace[position(PlaybackFinished)?].tick >= end);
        Ok(())
    }

    #[test]
    fn realtime_reports_a_missing_producer() -> Result<()> {
        let source = PLAYBACK.replace("    port::playback::play 30, 42\n", "");
        let error = backend::run_realtime(program::load(&source)?)
            .expect_err("both streams need playback to make progress");
        assert!(error.to_string().contains("no scheduled playback"));
        Ok(())
    }

    #[test]
    fn realtime_cancels_the_run_on_a_worker_error() -> Result<()> {
        let source = PLAYBACK.replace("    port::playback::read_sample\n", "");
        let error = backend::run_realtime(program::load(&source)?)
            .expect_err("processing requires an input sample");
        assert_eq!(error.to_string(), "processing requires a sample");
        Ok(())
    }
}
