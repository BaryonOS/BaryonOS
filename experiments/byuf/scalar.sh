#!/usr/bin/env bash
# Standalone fallback bench after initial fixture generation in verify.sh
set -euo pipefail
umask 077
cd "$(dirname "$0")"
export CARGO_NET_OFFLINE=true
export RUSTFLAGS='--cfg chacha20_backend="soft" --cfg poly1305_backend="soft" --cfg sha2_backend="soft" -C target-cpu=x86-64 -C target-feature=-avx,-avx2,-avx512f,-sse4.1,-sse4.2,-ssse3 -C no-vectorize-loops -C no-vectorize-slp' && export CARGO_TARGET_DIR="$PWD/work/scalar-target" && cargo build --manifest-path host/Cargo.toml --release --features scalar,comparison --locked && cp work/scalar-target/release/byuf work/scalar && cargo tree --locked --manifest-path host/Cargo.toml --features scalar,comparison -e features -i blake3 && rustc -V
export BYUF_TOOL=work/scalar BYUF_LIMIT_MIB=16 BYUF_RESULTS=evidence/measurements-scalar.csv && prlimit --as=16777216:16777216 -- sh -c 'ulimit -v' && python3 -B bench.py
python3 -B snapshot_bench.py
python3 -B transfer.py
