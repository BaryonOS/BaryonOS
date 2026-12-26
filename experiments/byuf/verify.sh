#!/usr/bin/env bash
# Run in a fresh disposable source tree with the locked dependencies already cached.
set -euo pipefail
umask 077
cd "$(dirname "$0")"
export CARGO_NET_OFFLINE=true
test "$(rustc --version | cut -d' ' -f2)" = 1.100.0
root=$(cd ../.. && pwd)
unset CARGO_TARGET_DIR
test ! -e work || { echo 'Use a fresh extraction' >&2; exit 1; }
mkdir work
cp evidence/inputs.b3 work/
# Preserve the original benchmark evidence. Write only to an empty staging directory.
mkdir -p work/host
cp -R host/src host/Cargo.toml host/Cargo.lock work/host/
sed -i 's|path="../../../|path="../../../../|g' work/host/Cargo.toml
cp ./*.py scalar.sh measure.sh work/
mkdir work/evidence
mv work/inputs.b3 work/evidence/
cd work
mkdir work inputs
(
 cd "$root/sdk"
 cargo fmt --check
 cargo test --locked -p baryon-format
 cargo clippy --locked -p baryon-format --all-targets -- -D warnings
 RUSTFLAGS='--cfg chacha20_backend="soft" --cfg poly1305_backend="soft" --cfg sha2_backend="soft"' cargo build --locked -p baryon-format --lib --release --target x86_64-unknown-none
)
(
 cd host
 cargo fmt --check
 cargo test --locked
 cargo clippy --locked --all-targets -- -D warnings
 cargo clippy --locked --all-targets --features comparison -- -D warnings
 cargo build --release --locked --features comparison
 cp target/release/byuf ../work/compare
 cargo build --release --locked
)
python3 -B fixtures.py
b3sum --check evidence/inputs.b3
python3 -B check.py
if command -v baryon-formats >/dev/null; then
    baryon-formats -B independent.py work/small.byuf
else
    python3 -B independent.py work/small.byuf
fi
python3 -B restart.py
python3 -B transfer.py
python3 -B bench.py
python3 -B snapshot_bench.py
bash scalar.sh
b3sum --check evidence/inputs.b3
