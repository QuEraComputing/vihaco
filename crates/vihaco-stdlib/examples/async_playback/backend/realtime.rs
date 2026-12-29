// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Dedicated Tokio threads for requester and worker, with playback on the caller.

use std::{future::pending, sync::Arc, thread, time::Duration};

use tokio::{
    runtime::{Builder, Runtime},
    sync::{oneshot, watch},
    time::Instant,
};
use vihaco_runtime::eyre::{Result, WrapErr, ensure};
use vihaco_stdlib::Image;

use super::{Backend, Device, Event, Instruction, PlaybackClock, Stream, Trace};

pub(crate) fn run([requester, worker]: [Image<Instruction>; 2]) -> Result<Vec<Trace>> {
    let runtime = new_runtime()?;
    let epoch = Instant::now();
    let device = Arc::new(Device::default());
    let backend = Backend::with_clock(PlaybackClock::Realtime(epoch), device.clone());
    thread::scope(|scope| {
        let (stop, stopped) = watch::channel(false);
        let (requester_done, requester_result) = oneshot::channel();
        let (worker_done, worker_result) = oneshot::channel();
        let mut workers = Vec::with_capacity(2);
        let result = (|| {
            for (stream, image, done, name) in [
                (
                    Stream::Requester,
                    requester,
                    requester_done,
                    "playback-requester",
                ),
                (Stream::Worker, worker, worker_done, "playback-worker"),
            ] {
                let device = device.clone();
                let stopped = stopped.clone();
                workers.push(thread::Builder::new().name(name.into()).spawn_scoped(
                    scope,
                    move || {
                        let result = run_stream(stream, image, epoch, device, stopped);
                        let _ = done.send(result);
                    },
                )?);
            }
            runtime.block_on(run_device(&backend, requester_result, worker_result))
        })();

        // Also stop an already-started worker if starting its peer failed.
        stop.send_replace(true);
        for worker in workers {
            // An unexpected thread exit closes its result channel.
            let _ = worker.join();
        }
        result
    })?;
    Ok(backend.trace())
}

fn new_runtime() -> Result<Runtime> {
    Ok(Builder::new_current_thread().enable_time().build()?)
}

fn run_stream(
    stream: Stream,
    image: Image<Instruction>,
    epoch: Instant,
    device: Arc<Device>,
    mut stopped: watch::Receiver<bool>,
) -> Result<()> {
    let runtime = new_runtime()?;
    let backend = Backend::with_clock(PlaybackClock::Realtime(epoch), device);
    runtime.block_on(async {
        backend.record(Event::Started(stream, thread::current().id()));
        tokio::select! {
            biased;
            _ = stopped.changed() => Ok(()),
            result = backend.run_stream(stream, image) => result,
        }
    })
}

async fn run_device(
    backend: &Backend,
    mut requester_result: oneshot::Receiver<Result<()>>,
    mut worker_result: oneshot::Receiver<Result<()>>,
) -> Result<()> {
    let mut requester_done = false;
    let mut worker_done = false;
    loop {
        let next = {
            // Read the queue and both mailbox waiters in one snapshot.
            let device = backend.device.state();
            let next = device.next_playback();
            let waiting_for_reply = device.replies.waiter.is_some();
            ensure!(
                !(waiting_for_reply && worker_done),
                "requester is waiting for a reply after the worker halted"
            );
            if next.is_none() {
                if requester_done && worker_done {
                    return Ok(());
                }
                ensure!(
                    !(device.samples.waiter.is_some() && (requester_done || waiting_for_reply)),
                    "worker is waiting for a sample with no scheduled playback"
                );
            }
            next
        };

        tokio::select! {
            result = &mut requester_result, if !requester_done => {
                result.wrap_err("requester thread exited without a result")??;
                requester_done = true;
            }
            result = &mut worker_result, if !worker_done => {
                result.wrap_err("worker thread exited without a result")??;
                worker_done = true;
            }
            result = playback_deadline(backend, next) => {
                backend.deliver_playback(result?)?;
            }
            () = backend.device.progress.notified() => {}
        }
    }
}

async fn playback_deadline(backend: &Backend, next: Option<Duration>) -> Result<Duration> {
    let Some(deadline) = next else {
        return pending().await;
    };
    backend.clock.sleep_until(deadline).await?;
    Ok(deadline)
}
