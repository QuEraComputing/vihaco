# Dispatch cost and verification

**Implementation branches:** `work/route-compiler-futures` owns the body-versus-handwritten comparison. `work/route-compiler-policy` owns the cost of immediate and timed hooks. `work/route-compiler-invocations` owns the builder-versus-macro comparison. Repeat the whole-stream comparison on `work/route-compiler-stream-driver` after integration.

## What the prototypes measured

On Apple Silicon with rustc 1.99.0, a two-leaf release fixture ran the same compiled factories through the macro and the builder. It prepared tickets outside the timed loop, timed lookup through checked retirement, and verified both device counters and the PC after each batch. Across three processes, the paired mean builder overhead was about 0.08 ns for one repeated leaf, 0.04 ns alternating, and 0.10 ns shuffled. Both implementations selected the leaf with one conditional branch. The builder emitted extra future-state accesses after the selected route's poll.

A fixed-layout experiment on the successful first-poll path replaced that bookkeeping block with a branch. Across 12 paired processes, the relative builder time fell by 0.12, 0.13 and 0.27 ns per issue respectively. In a separate ThinLTO build the bookkeeping remained and the builder ran faster than the macro. These are observations about particular binaries. They neither establish an intrinsic lookup penalty nor justify bypassing generated lifetime handling in Rust.

A second prototype ran the same message preparation and device operation through a synchronous checked handler. A `Ready` adapter took 0.91–1.21 ns per issue across the three sequences, versus 3.16–4.31 ns for compiled async factories in that build. A separate build wrapping the synchronous work in an async block with no await measured 0.45–0.74 ns. Direct compilation of synchronous work is the optimization to test. `Ready<()>` on policy hooks supplies a static proof; it carries no general speed guarantee.

In the full playback prototype, both implementations produced the same tested traces, 13 allocations and 14 polls. The callable, invocation, issue and stream occupied 24, 344, 456 and 928 bytes respectively in both builds. The stream-poll median was 1,015 ns for the builder and 1,002 ns for the macro. The paired ratio interval extended from 0.993 to 1.066. Counts within one poll symbol exclude out-of-line callees. These exploratory measurements came from temporary workspaces and do not certify the proposed API.

## Required comparisons

| Owner | Pair | What to inspect |
| --- | --- | --- |
| Futures | Synchronous compiled body and equivalent direct Rust; genuinely suspending compiled body and handwritten async Rust | Same operations, outcomes, errors and drop order. Inspect optimized code and future layout. Record expansion cost for growing routes and repeated fragments. |
| Policy | Unannotated, immediate annotated, tracing and timed versions of one graph | Check exact hook counts and positions. Inspect the fully synchronous path for poll machinery and the timed path for real suspension and correct resumption. |
| Invocations | A handwritten selector and the composed builder with identical factories | Use repeated, alternating and shuffled tickets. Keep fetch and construction outside timing. Compare PC, results, callable size, code paths and allocations. Separately report ordinary synchronous handler measurements. |
| Stream driver | Identical playback images, scheduler, backend and policy through both lookup implementations | Compare deterministic traces, first-poll and retirement counts, faults, allocations and layout. Include pending routes and account for callees when interpreting assembly counts. |

Use the stack's paired release harnesses, matching compiler, target, features, flags and route bodies. Alternate measurement order and report uncertainty. Preserve raw samples, disassembly and reproduction commands with the implementation evidence. An added runtime lookup, allocation, suspension dispatch or larger retained future requires investigation under the original stack's performance criteria. No particular nanosecond figure above is a portable threshold.
