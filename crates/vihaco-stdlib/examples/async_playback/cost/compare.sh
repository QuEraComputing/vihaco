#!/bin/sh
# SPDX-FileCopyrightText: 2026 The vihaco Authors
# SPDX-License-Identifier: MIT

# Run from a checkout on Apple Silicon. Preserve binaries, assembly, IR,
# layout reports and replay output in the printed directory for inspection.
set -eu
case "${1:-}" in
    '') variants="builder generated handwritten separate-generated separate-handwritten" ;;
    --traces) variants="builder generated handwritten" ;;
    *) echo "usage: compare.sh [--traces]" >&2; exit 2 ;;
esac
root=$(git rev-parse --show-toplevel)
cd "$root"
out=$(mktemp -d "${TMPDIR:-/tmp}/vihaco-playback-cost.XXXXXXXX")
echo "Playback comparison artifacts in $out"
mkdir "$out/source"
git ls-files -z --cached --others --exclude-standard -- Cargo.toml Cargo.lock crates tests/route-composition .cargo > "$out/files"
tar -cf - --null -T "$out/files" | tar -xf - -C "$out/source"
cd "$out/source"
example=crates/vihaco-stdlib/examples/async_playback
cost=$example/cost
export CARGO_TARGET_DIR="$out/target"
# Stable rustc exposes type layout through its diagnostic -Z option.
export RUSTC_BOOTSTRAP=1
target=aarch64-apple-darwin
toolchain=1.99.0
rustc +"$toolchain" -vV
cp "$cost/mapped.rs" "$out/generated.rs"
cp "$cost/probe-link.pl" "$out/probe-link"
chmod +x "$out/probe-link"
# The timing probe excludes loading SST. Each replay owns fresh machines,
# backend and program images and the optimizer must preserve its trace.
sed '/^fn main() -> Result<()> {/r '"$cost"'/replays.inc' "$example/main.rs" > "$out/main.rs"
cp "$out/main.rs" "$example/main.rs"
driver=crates/vihaco-stdlib/src/instruction_stream.rs
library=crates/vihaco-stdlib/src/lib.rs
cp "$driver" "$out/driver.rs"
cp "$library" "$out/library.rs"
sed '/^    port::playback::read_sample$/d' "$example/playback.sst" > "$out/fault.sst"
sed '/^    port::playback::mark$/i\
    execution::program::br @resume\
    port::playback::mark\
@resume:
' "$example/playback.sst" > "$out/branch.sst"
awk '
    /^\.section worker/ {print "@helper:\n    port::playback::mark\n    execution::program::ret 0\n"; worker=1}
    !worker && /\.entry @main/ {print "    .func @helper() -> (), locals 0"}
    !worker && /port::playback::mark/ {print "    execution::program::call 0, @helper"; next}
    {print}
' "$example/playback.sst" > "$out/call.sst"
for variant in $variants; do
    case "$variant" in
        generated)
            cp "$out/generated.rs" "$example/bindings.rs"
            sed -i.bak 's/step_by(self, crate::bindings::select,/step_with(self,/' "$example/backend.rs" ;;
        separate-generated)
            sed -i.bak '/pub mod route_builder;/d' crates/vihaco-stdlib/src/lib.rs
            patch -s -p1 < "$cost/separate-module.patch"
            cp "$out/generated.rs" "$example/bindings.rs" ;;
        *handwritten) cp "$cost/handwritten.rs" "$example/bindings.rs" ;;
    esac
    # Print rustc's actual layouts from the release compilation. All
    # measured binaries share this command and the same source directory.
    cargo +"$toolchain" rustc --locked --release --target "$target" \
        -p vihaco-stdlib --example async_playback -- -Zprint-type-sizes --emit=asm,llvm-ir,link \
        > "$out/$variant.layout"
    exe="$CARGO_TARGET_DIR/$target/release/examples"
    cp "$exe/async_playback" "$out/$variant"
    for asm in "$exe"/async_playback-*.s; do
        if cmp -s "${asm%.s}" "$exe/async_playback"; then
            cp "$asm" "$out/$variant.s"
            cp "${asm%.s}.ll" "$out/$variant.ll"
        fi
    done
    test -s "$out/$variant.s"
    "$out/$variant" > "$out/$variant.trace"
    awk -f "$cost/layout.awk" "$out/$variant.layout" > "$out/$variant.sizes"
    cat "$out/$variant.sizes"
    diff -u "$out/builder.trace" "$out/$variant.trace"
    "$out/$variant" "$out/branch.sst" > "$out/$variant.branch"
    diff -u "$out/builder.branch" "$out/$variant.branch"
    "$out/$variant" "$out/call.sst" > "$out/$variant.call"
    diff -u "$out/builder.call" "$out/$variant.call"
    if "$out/$variant" "$out/fault.sst" > /dev/null 2> "$out/$variant.fault"; then
        echo "missing playback fault" >&2; exit 1
    fi
    grep -F "processing requires a sample" "$out/$variant.fault" > /dev/null
    if [ "${1:-}" = --traces ]; then continue; fi
    if [ "$variant" = builder ] || [ "$variant" = generated ] || [ "$variant" = handwritten ]; then
        export PLAYBACK_PROBE_BASE="$out/$variant"
        symbol=$(perl "$cost/probe.pl" symbol "$out/$variant.s")
        xcrun llvm-objdump --disassemble-symbols="$symbol" "$out/$variant" > "$out/$variant.dis"
        awk -v sym="$symbol" '/^[0-9a-f]+:/ {n++} END {if (n < 100) exit 1; print sym, n*4}' \
            "$out/$variant.dis" > "$out/$variant.code"
        for mode in count time; do
            perl "$cost/probe.pl" "$mode" "$out/$variant.s" > "$out/$variant.$mode.s"
            cc -arch arm64 -c "$out/$variant.$mode.s" -o "$out/$variant.$mode.o"
        done
        cargo +"$toolchain" rustc --locked --release --target "$target" \
            -p vihaco-stdlib --example async_playback -- --emit=asm,llvm-ir,link -C "linker=$out/probe-link"
        "$out/$variant.count" > "$out/$variant.count.trace" 2> "$out/$variant.count.bin"
        diff -u "$out/$variant.trace" "$out/$variant.count.trace"
        sed '/^mod backend;/a\
#[path = "cost/metrics.rs"] mod metrics;
            /^fn main() -> Result<()> {/a\
    if std::env::var_os("PLAYBACK_COUNT").is_some() { return metrics::replay(); }
        ' "$out/main.rs" > "$example/main.rs"
        sed '/let result = invocation.as_mut().poll(cx);/i\
            crate::PLAYBACK_POLLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        ' "$out/driver.rs" > "$driver"
        echo 'pub static PLAYBACK_POLLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);' >> "$library"
        cargo +"$toolchain" build --locked --release --target "$target" -p vihaco-stdlib --example async_playback
        PLAYBACK_COUNT=1 "$exe/async_playback" > "$out/$variant.metrics"
        cat "$out/$variant.metrics"
        diff -u "$out/builder.metrics" "$out/$variant.metrics"
        cp "$out/main.rs" "$example/main.rs"
        cp "$out/driver.rs" "$driver"
        cp "$out/library.rs" "$library"
    fi
done
if [ "${1:-}" = --traces ]; then
    echo "Generated and handwritten playback match for stock, branch, call and fault workloads."
    exit 0
fi
for pair in "builder generated" "generated handwritten" "separate-generated separate-handwritten" "generated separate-generated"; do
    set -- $pair
    paste "$out/$1.sizes" "$out/$2.sizes" |
        awk -v pair="$pair" '$1 != $3 || (($1 != "fetch" || pair != "generated separate-generated") && $2 > $4) {print pair, $0; exit 1}'
done
perl "$cost/report.pl" "$out"
perl "$cost/report.pl" "$out" builder generated
