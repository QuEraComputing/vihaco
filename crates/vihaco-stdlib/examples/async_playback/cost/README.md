# Playback release comparison

On Apple Silicon, run this command from the checkout.

```sh
sh crates/vihaco-stdlib/examples/async_playback/cost/compare.sh
```

The script prints an artifact directory containing four release builds,
their Rust layouts, assembly, LLVM IR and replay results. It uses rustc
1.99.0 and the aarch64-apple-darwin target. The generated build uses the
example's public mapping. The handwritten build replaces only its bindings.
The two separate-module controls apply the checked-in patch in a temporary
checkout to pass the originating module separately at lookup. All four
use the synchronous fetch-and-bind helper and the same checked PC rules.

The stock SST covers two streams and all five playback instructions.
Branch and fault workloads exercise taken control flow and failure inside
the worker. Each build must reproduce the trace and fault outcome. The
allocation and poll probes run separately from native timing. They count
allocator requests during playback and every poll of an issued invocation.

In the measured build the poll of `InstructionStream::step_with` contains
the instruction match and route polls. The outer stream loop schedules the
next step. The disassembly reports the linked size of the step poll. A separate
executable increments a counter by each executed basic block's instruction
count. A third executable brackets entry and return of that poll with the
hardware counter. Its elapsed time includes called functions. Instruction
counts cover instructions in the measured function itself.

Timing uses 24 paired rounds of 20,000 replays after warm-up, alternating
the order of generated and handwritten runs. Each replay starts fresh
machines against the same preloaded instructions. The report includes the
median time in dispatch and a paired bootstrap interval for the ratio.
`timing.tsv` contains one row per round. Compare layouts and counts first
and use repeated paired runs to investigate any apparent timing regression.
