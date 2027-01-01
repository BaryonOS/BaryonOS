# arm64-early-boot

A generic AArch64 early-boot "sign of life" for the QEMU `virt` machine. It is a standalone
Rust crate: a small host-testable library plus a `#![no_std]` / `#![no_main]` bare-metal
AArch64 Linux Image that boots, proves it is alive on the serial console, and powers the
machine off cleanly.

It lives under `experiments/hardware/` (not in `kernel/`) so it never enters the x86 source
fingerprint computed by `tools/common.py`. The flat image is built out-of-tree into `target/`.

## What it does

1. Carries the AArch64 Linux Image header (flags `0xa`) so QEMU loads it with `-kernel` and
   passes the device tree pointer in `x0`.
2. Masks interrupts, installs exception vectors that PSCI-reset on any fault, sets up a stack,
   and runs from either EL1 or EL2.
3. Parses the flattened device tree (`x0`) with a bounds-checked reader (`src/fdt.rs`) to find
   the PL011 UART (`arm,pl011`) and the PSCI call conduit (`smc` / `hvc`). It skips
   `status="disabled"` nodes, validates each candidate register base (aligned, its `0x1000`
   window inside no RAM range from the tree's `/memory` nodes and clear of the image and the
   tree blob), and only a validated base can reach a `Uart`. There is no hardcoded fallback: if
   the tree names no usable PL011 the program stops silently, writing to no address, because a
   guessed base only ever fits the emulator. The PSCI conduit is taken from `/psci` when present,
   else from `CurrentEL` (EL2 -> `smc`, otherwise `hvc`).
4. Writes exactly one line to the UART when one was found: `Baryon OS AArch64 boot: OK`.
5. Draws a dark ground with one light line when the tree names exactly one enabled
   `simple-framebuffer` (`src/screen.rs`) in `a8r8g8b8` or `x8r8g8b8`. The buffer must lie wholly
   inside RAM and one `/reserved-memory` region, and clear of the image and the tree; anything else draws
   nothing. Only pixels are written: no frame is started and no display register is touched.
   Before drawing, the caches go on with an identity map (`src/map.rs`) of this image and the
   picture only: code read-only, everything else not executable, all other addresses unmapped. At
   EL2 in host mode, or when the map does not fit, drawing goes on with translation off.
6. Performs PSCI `SYSTEM_OFF` so QEMU exits cleanly. On any fault or panic the vectors perform
   PSCI `SYSTEM_RESET` instead, advancing `hvc` -> `smc` -> stop so a refused conduit cannot
   loop forever.

It is generic and brand-free: it targets only the emulated `virt` board and touches no device
state beyond the UART. The only memory written is the program's own stack and translation tables, the UART registers
and the visible pixels of that validated framebuffer; the linker script asserts there are no writable globals and no absolute pointers.

## Build

The crate builds itself; it is not wired into `tools/build.py` (which fingerprints the x86
source tree and must stay untouched by this out-of-tree experiment). `emulator.py` builds it
before running, or build it directly:

```
rustup target add --toolchain 1.101.0 aarch64-unknown-none-softfloat   # one-time, needs network
cargo +1.101.0 build --release --locked --offline \
    --target aarch64-unknown-none-softfloat --target-dir target/arm64-early-boot
llvm-objcopy -O binary \
    target/arm64-early-boot/aarch64-unknown-none-softfloat/release/arm64_early_boot \
    target/arm64-early-boot/arm64_early_boot.bin
```

Built with the repo-pinned toolchain `1.101.0` and rustup's precompiled `core` for the target
`aarch64-unknown-none-softfloat` (no `-Zbuild-std`, no nightly). `cargo +1.101.0` does not read
targets from `rust-toolchain.toml`, so the target must be added once with `rustup target add`
(one network fetch); after that the build runs offline. The link args come from the crate's
`.cargo/config.toml`, so run `cargo` from the crate directory. `llvm-objcopy` flattens the ELF
to `target/arm64-early-boot/arm64_early_boot.bin`, never next to the source.

## Host tests

```
cargo +1.101.0 test --lib
```

Exercises the device-tree reader and UART validation on the host with crafted device trees:
malformed trees return errors without panicking, the correct UART node is chosen, disabled
nodes are skipped, and bad or in-RAM addresses are rejected. The screen tests cover sizes that
do not fit, memory that is unreserved or outside RAM, overlap with the program or the tree, and the drawn pixels. The map tests walk
the tables as the processor does and compare every page of 3 GiB with what was asked for.

## Run

```
python3 -B experiments/hardware/arm64-early-boot/emulator.py
```

Builds the image (as above) and boots it in `qemu-system-aarch64 -M virt`: it checks that the
marker prints and that QEMU exits via `SYSTEM_OFF`, injects a fault to exercise the reset path,
runs a crafted `-dtb` whose first pl011 node is disabled so the marker appears only when the
tree is read and the disabled node skipped, and runs a `-dtb` with no serial node at all to
confirm the program then stops silently without a marker. The disabled-decoy case needs the
second `virt` PL011 (serial1), which exists only in QEMU >= 9.1.0; on an older QEMU that one
case is skipped with an explicit message and the others still run. Two more cases read the
framebuffer back after the power-off: the exact picture in reserved memory, and no write at all
when the reservation is missing. They show memory contents, not what a physical panel displays.
At EL1 and EL2 the emulator is also asked how the guest translates addresses: the picture to
itself, its neighbours and the UART not at all. It does not model caches, so it shows no speed.

Equivalent manual command (`-monitor none` lets `-nographic` and `-serial stdio` coexist,
which QEMU otherwise refuses because it would mux the monitor onto stdio too):

```
qemu-system-aarch64 -M virt -cpu cortex-a57 -m 256 -nographic -no-reboot \
    -kernel target/arm64-early-boot/arm64_early_boot.bin -serial stdio -monitor none
```
