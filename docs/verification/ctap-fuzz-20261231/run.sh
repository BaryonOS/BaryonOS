#!/bin/sh
# Build the target in $1 (an empty directory outside the repository) and run it
# for $2 seconds. It needs the libFuzzer runtime of clang; the pinned toolchain is enough.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
crate=$here/../../../crates/ctap-core
work=$1
mkdir -p "$work/src" "$work/new" "$work/found"
cp "$here/reader.rs" "$work/src/main.rs"
python3 -B "$here/seeds.py" "$crate/tests/message.rs" "$work/seeds"
cat > "$work/Cargo.toml" <<T
[package]
name = "reader"
version = "0.0.0"
edition = "2021"
[dependencies]
ctap-core = { path = "$crate" }
[workspace]
T
cd "$work"
RUSTFLAGS="-Cpasses=sancov-module -Cllvm-args=-sanitizer-coverage-level=4 \
-Cllvm-args=-sanitizer-coverage-inline-8bit-counters -Cllvm-args=-sanitizer-coverage-pc-table \
-Cllvm-args=-sanitizer-coverage-trace-compares -Cdebug-assertions=on -Coverflow-checks=on \
-Ccodegen-units=1 -Clink-arg=${FUZZER:-/usr/lib/llvm-18/lib/clang/18/lib/linux/libclang_rt.fuzzer-x86_64.a} \
-Clink-arg=-lstdc++" \
    cargo +1.101.0 build --offline --release --target x86_64-unknown-linux-gnu
exec target/x86_64-unknown-linux-gnu/release/reader new seeds \
    -max_total_time="$2" -max_len=4096 -artifact_prefix=found/
