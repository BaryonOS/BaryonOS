#!/bin/sh
# Rebuild the native-system-materiaal profile at the CI checkout path twice:
# VARIANT=map (link maps only) and VARIANT=dbgmap (JDBG=1). Inputs:
#   SRC     a clean checkout of 7c42143e63d06b5487a0a48542f97f59f6082bb0
#   RUSTBIN directory with `cargo` and `rustc` resolving to Rust 1.100.0
#   WRAPPER absolute path of rustc-wrapper.sh
# The CI path matters: the absolute checkout path enters Cargo metadata and
# therefore the published bytes (see j-repro-path-2026-12-04).
set -eu
CI=/home/runner/work/BaryonOS/BaryonOS
for VARIANT in map dbgmap; do
  JDBG=0; [ "$VARIANT" = dbgmap ] && JDBG=1
  bwrap --bind / / --dev /dev --proc /proc --tmpfs /home --bind "$HOME" "$HOME" --bind "$SRC" "$CI" \
    env PATH="$RUSTBIN:/usr/bin:/bin" RUSTC="$RUSTBIN/rustc" RUSTC_WRAPPER="$WRAPPER" \
        CARGO_HOME="$HOME/.cargo" RUSTUP_HOME="$HOME/.rustup" JDBG=$JDBG JMAPS="$CI/target/windows-qemu-$VARIANT/maps" \
        NOS_QEMU_MACHINE=pc-q35-8.2 NOS_BUILD_DIR="$CI/build/windows-qemu-$VARIANT" \
        NOS_TARGET_DIR="$CI/target/windows-qemu-$VARIANT" CARGO_TARGET_DIR="$CI/target/windows-qemu-$VARIANT" \
    sh -c "cd $CI && python3 -B -u tools/build.py --kernel-feature native-system-materiaal"
done
