#!/bin/sh
# SPDX-FileCopyrightText: 2026 The vihaco Authors
# SPDX-License-Identifier: MIT

# Run from anywhere in the checkout on Apple Silicon. Keep all intermediate
# files so a reviewer can inspect the Rust, LLVM IR and native functions.
set -eu
cd "$(git rev-parse --show-toplevel)"
out=$(mktemp -d "${TMPDIR:-/tmp}/vihaco-route-cost.XXXXXXXX")
echo "Comparison artifacts in $out"
export CARGO_TARGET_DIR="$out/target"
export RUSTFLAGS=''
unset ROUTE_COST_HAND
target=aarch64-apple-darwin
toolchain=1.99.0
rustc +"$toolchain" -vV
cargo +"$toolchain" test --locked --release -p vihaco-runtime-derive profile_route_expansion \
    -- --ignored --nocapture > "$out/expansion.txt"
cat "$out/expansion.txt"
for variant in compiled handwritten; do
    if [ "$variant" = handwritten ]; then export ROUTE_COST_HAND=1; fi
    cargo +"$toolchain" rustc --locked --release --target "$target" -p vihaco-stdlib \
        --example route_cost -- --emit=asm,llvm-ir,link
    exe="$CARGO_TARGET_DIR/$target/release/examples"
    "$exe/route_cost" > "$out/$variant.trace"
    cp "$exe"/route_cost-*.ll "$out/$variant.ll"
    for func in measured_sync measured_issue measured_dispatch; do
        sed -n "/^_${func}:/,/^[[:space:]]*\.cfi_endproc/p" "$exe"/route_cost-*.s > "$out/$variant.$func.s"
        test -s "$out/$variant.$func.s"
        xcrun llvm-objdump --disassemble-symbols="_$func" "$exe/route_cost" > "$out/$variant.$func.dis"
        # AArch64 instructions have a fixed width of four bytes.
        awk -v name="$variant.$func" '/^[0-9a-f]+:/ {n++} END {if (!n) exit 1; print name, n * 4, "bytes"}' "$out/$variant.$func.dis"
    done
done
diff -u "$out/handwritten.trace" "$out/compiled.trace"
diff -u "$out/handwritten.measured_sync.s" "$out/compiled.measured_sync.s"
diff -u "$out/handwritten.measured_issue.s" "$out/compiled.measured_issue.s"
diff -u "$out/handwritten.measured_dispatch.s" "$out/compiled.measured_dispatch.s"
cat "$out/compiled.trace"
unset ROUTE_COST_HAND
# Expansion inspection only. Both measured executables above used stable
# release code generation with identical flags.
RUSTC_BOOTSTRAP=1 cargo +"$toolchain" rustc --locked --release --target "$target" \
    -p vihaco-stdlib --example route_cost -- -Zunpretty=expanded > "$out/compiled.rs"
