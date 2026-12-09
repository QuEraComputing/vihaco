# A simulator backend for compiled routes

## Timing model

Use a virtual timeline for deadlines and independent Lamport clocks for
causal ordering. Playback durations and processing delays use `GlobalTick`.
Each participant advances its Lamport clock on a modeled send or local event.
A receiver advances to `max(local, sent) + 1`. A lower Lamport stamp alone
does not establish causality, and differences between stamps have no
duration semantics. [Lamport's original paper](https://www.microsoft.com/en-us/research/publication/time-clocks-ordering-events-distributed-system/)

DFIR's built-in ticks are local to a process. Applications can layer a
distributed clock model on top. Hydro's simulator also lets tests script
decisions and explore alternative schedules. For Vihaco, the backend is the
place to control release of simulated external events. [DFIR distributed time](https://hydro.run/docs/dfir/concepts/distributed_time/) ·
[Hydro deterministic simulation](https://hydro.run/docs/hydro/reference/simulation/deterministic/)

## Prototype

1. Promote the examples' future driver and cancellable timers to
   `vihaco_stdlib::simulation`. The driver accepts any concrete future.
   The application supplies the next external deadline and a callback to
   deliver the event. This keeps machine ownership, checked dispatch, and
   device behavior in the application.
2. Give the stepwise driver separate wake notifications for each pinned task.
   Each step selects one action at the earliest eligible tick. The default
   gives device events priority over timers, then polls runnable tasks in
   round-robin order. A custom policy can choose another eligible action
   at that tick. A task can advertise a lower bound on its next poll.
3. Adapt the playback backend. The requester stamps accepted requests,
   the playback device merges that stamp and sends stamped samples,
   the worker merges samples and stamps replies, and the requester
   merges replies. Keep the duration-based playback timeline and
   record the causal stamps on these events.
4. Run the same built-in SST repeatedly and compare the complete virtual
   trace. Check that send stamps precede the corresponding receive stamps,
   that the reply is 84, and that playback drains after the instruction
   streams halt.

The playback adapter yields after each instruction retires. The simulator can
then reconsider its choices before the stream fetches again. Each playback
delivery exposes the next event from the active request. A timer firing only
wakes its own task, even when other timers share its deadline. The original
run-to-quiescence driver remains available for single-future workloads.

## Follow-up stages

- Record stable event identities across decisions so a test can replay its
  choices. In replay, fail at the first decision whose chosen event is
  ineligible. Preserve the initial state and input data with the schedule.
- Explore bounded combinations of equal-time releases and delivery
  delays. Compare reply values, required causal edges, and per-stream
  retirement order across schedules. A deterministic default run exercises
  one schedule.
- Add fault injection once device hooks have explicit policies for what
  can be delayed, duplicated, or dropped. Consider the existing
  `GlobalClock` event queue as an internal calendar once it can support
  cancellable timer registrations.
