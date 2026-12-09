---
status: accepted
---

# Schedule tasks and device events independently

A task is an independently schedulable future with its own wakeup and
earliest eligible poll tick. The simulator selects a task poll, timer
firing, or individual device delivery as one scheduling decision.
A route stage belongs to the instruction future, while a device request
can produce several events with lifetimes of their own.

In the playback example, the requester and the worker are separate tasks.
Each stream drives one instruction at a time and yields at retirement.
`Play` retires when playback accepts the request. Individual samples
continue to arrive afterward, and the device can drain after both
streams halt. The device supplies the next eligible delivery. A delivery
can wake a reader, and the scheduler then chooses when to poll it.

The stepwise driver considers eligible actions at the earliest virtual
tick. Its default gives device events priority over timers, then polls
tasks in round-robin order. `step_with()` can select a different candidate
at that tick. A wake makes a task runnable, and its earliest poll tick can
still postpone it. The owner supplies device eligibility constraints such
as which work must settle before a sample is visible. The existing driver
for a single combined future remains useful for running to completion.

Virtual time drives deadlines and durations. Per-participant Lamport
clocks provide causal stamps for sends and receives in the trace. Several
events can share one virtual tick, and stamps reflect causal ordering
across participants. A scalar Lamport clock cannot establish causality
from timestamp order alone.

The one-decision boundary gives a debugger a place to stop between
deliveries or polls. An instruction-level debugger would also need explicit
retirement and stop reports from the stream adapter. A stopped invocation
must retain permission to resume the same pinned future and consume a
delivered input exactly once. This debugger integration, persistent replay
identities, and alternative schedule exploration are follow-up work.

[Simulator implementation](https://github.com/QuEraComputing/vihaco/commit/85ea1928) ·
[Stepwise API](../../crates/vihaco-stdlib/src/simulation/stepwise.rs) ·
[Playback integration](../../crates/vihaco-stdlib/examples/async_playback/backend.rs) ·
[Simulator plan](../simulator-plan.md)
