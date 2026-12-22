#!/bin/sh
# Build the target in $1 (an empty directory outside the repository) and run it
# for $2 seconds. It needs a nightly toolchain and the libFuzzer runtime of clang.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
format=$here/../../../sdk/baryon-format
work=$1
mkdir -p "$work/format" "$work/fuzz" "$work/seeds" "$work/new" "$work/found"
cp -r "$format/Cargo.toml" "$format/src" "$work/format/"
python3 -B "$here/without_encryption.py" "$work/format/src"
cp "$here"/*.rs "$work/fuzz/"
cat > "$work/Cargo.toml" <<'T'
[workspace]
members = ["format", "fuzz"]
resolver = "2"
T
cat > "$work/fuzz/Cargo.toml" <<'T'
[package]
name = "fuzz"
version = "0.0.0"
edition = "2021"
[dependencies]
baryon-format = { path = "../format" }
zeroize = "=1.9.2"
[[bin]]
name = "reader"
path = "reader.rs"
[[bin]]
name = "seeds"
path = "seeds.rs"
T
cd "$work"
cargo "+${NIGHTLY:-nightly-2026-08-21}" run --offline --release -p fuzz --bin seeds -- seeds
RUSTFLAGS="-Cpasses=sancov-module -Cllvm-args=-sanitizer-coverage-level=4 \
-Cllvm-args=-sanitizer-coverage-inline-8bit-counters -Cllvm-args=-sanitizer-coverage-pc-table \
-Cllvm-args=-sanitizer-coverage-trace-compares -Cdebug-assertions=on -Coverflow-checks=on \
-Ccodegen-units=1 -Clink-arg=${FUZZER:-/usr/lib/llvm-21/lib/clang/21/lib/linux/libclang_rt.fuzzer-x86_64.a} \
-Clink-arg=-lstdc++" \
    cargo "+${NIGHTLY:-nightly-2026-08-21}" build --offline --release \
    --target x86_64-unknown-linux-gnu -p fuzz --bin reader
exec target/x86_64-unknown-linux-gnu/release/reader new seeds \
    -max_total_time="$2" -max_len=100000 -artifact_prefix=found/
