# Preserve the timing of observable effects

**Implementation branch:** `work/route-compiler-simulation`, after checked invocation dispatch. PR 3 owns the hook contract and a small backend conformance example. PR 5 owns the shared virtual timeline, independently schedulable streams, causal stamps and interleaving tests.

## Admission delay

Use two streams and a register whose old and new values are distinguishable. The writer's synchronous device operation has a stage annotation `Validation`. The timing policy returns a timer from `Admit<Validation>`. With a five-tick delay, the required observations are:

| Virtual tick | Writer | Reader |
| --- | --- | --- |
| 10 | Issue the instruction. Admission registers a wakeup for 15. The register and originating PC retain their values. | Runnable independently. |
| 12 | Parked. | Read and record the old register value. |
| 15 | Resume the same invocation, write the new value and retire once. | Subsequent reads observe the new value. |

The event loop advances to its earliest scheduled event. A hook registers a timer and yields, allowing the read at 12. Adding latency only to retirement would expose the new value early; jumping the global clock inside the writer would lose the intervening observation. Preserve the distinction between issuing device work and waiting for its completion.

## Transfer delay

Move the delay to `Deliver<OutputTransfer>` on the edge between compute and publish. Compute may execute at 10. Its output stays owned by the pending invocation. At 12 a reader may see evidence that computation occurred, while the published register still holds the old value. At 15 the consumer receives the payload and publishes once. If the graph permits a sibling prerequisite to run during transfer, start both waits at the eligible boundary; a consumer requiring both may proceed at the later completion. Serializing the waits would change the timeline.

## Acceptance

Use deterministic scheduling and assert the intermediate observations, virtual ticks, causal order and originating PC. Compare unit policy, tracing policy, timed policy with zero delay and timed policy with positive delay. Record a deferral only if the first poll actually parks. Cancel during a stage delay and during a transfer separately. Check timer removal, drop of a retained payload exactly once, absence of downstream publication, and retention of work accepted before cancellation. Verify that an unrelated runnable stream continues. These are correctness tests; wall-clock latency is irrelevant to their outcome.
