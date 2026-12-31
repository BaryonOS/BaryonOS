#!/usr/bin/env bash
# Builds baryon_os_aarch64.bin fully offline. `core` is compiled from the installed rust-src
# (-Zbuild-std), so no crates are downloaded. The image is a flat AArch64 Linux Image.
#
# Note: the repository standard build path is tools/build.py (see kernel/AGENTS.md); this
# standalone crate is a separate workspace targeting the QEMU `virt` board, so it uses its own
# invocation here. The repo rust-toolchain.toml pins 1.101.0; the +1.100.0 override below (the
# toolchain that is installed) takes precedence over it for this crate only.
set -Eeuo pipefail
cd "$(dirname "$0")"; ulimit -v 16000000
export RUSTC_BOOTSTRAP=1 RUSTFLAGS="-C link-arg=-T$PWD/link.ld -C relocation-model=static -D warnings"
nice cargo +1.100.0 build --offline --release --locked -j 4 --target-dir target \
    -Zbuild-std=core --target aarch64-unknown-none-softfloat
llvm-objcopy -O binary target/aarch64-unknown-none-softfloat/release/baryon_os_aarch64 baryon_os_aarch64.bin
sha256sum baryon_os_aarch64.bin; stat -c '%s bytes' baryon_os_aarch64.bin
