# Checked playback dispatch comparison

Run `sh crates/vihaco-stdlib/examples/async_playback/cost/compare.sh` on Apple Silicon with rustc 1.99.0. The harness builds the same playback backend with the composed builder and a handwritten exhaustive selector. It compares traces, faults, future layouts, allocations, poll counts and paired timings. The printed artifact directory holds the binaries, assembly and raw measurements. Timings include callees. Symbol-local instruction counts depend on inlining.
