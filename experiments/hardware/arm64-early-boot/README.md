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
   tree blob), and only a validated base can reach a `Uart`. Anything missing or malformed
   falls back to the QEMU `virt` default base `0x0900_0000`, and the conduit chosen from
   `CurrentEL` (EL2 -> `smc`, otherwise `hvc`).
4. Writes exactly one line to the UART: `Baryon OS AArch64 boot: OK`.
5. Performs PSCI `SYSTEM_OFF` so QEMU exits cleanly. On any fault or panic the vectors perform
   PSCI `SYSTEM_RESET` instead, advancing `hvc` -> `smc` -> stop so a refused conduit cannot
   loop forever.

It is generic and brand-free: it targets only the emulated `virt` board and touches no device
state beyond the UART. The only memory written is the program's own stack and the UART
registers; the linker script asserts there are no writable globals and no absolute pointers.

## Build

```
python3 -B tools/build.py --aarch64
```

Built with the repo-pinned toolchain `1.101.0` and the rustup-precompiled `core` for the
extra target `aarch64-unknown-none-softfloat` in `rust-toolchain.toml` (no `-Zbuild-std`, no
nightly, so `--offline` works on a clean machine). `llvm-objcopy` flattens the ELF to
`target/arm64-early-boot/arm64_early_boot.bin`, never next to the source.

## Host tests

```
cargo +1.101.0 test --lib
```

Exercises the device-tree reader and UART validation on the host with crafted device trees:
malformed trees return errors without panicking, the correct UART node is chosen, disabled
nodes are skipped, and bad or in-RAM addresses are rejected.

## Run

```
python3 -B experiments/hardware/arm64-early-boot/emulator.py
```

Builds the image through `tools/build.py` and boots it in `qemu-system-aarch64 -M virt`:
it checks that the marker prints and that QEMU exits via `SYSTEM_OFF`, injects a fault to
exercise the reset path, and runs a crafted `-dtb` whose first pl011 node is disabled so the
marker appears only when the tree is read and the disabled node skipped.

Equivalent manual command (`-monitor none` lets `-nographic` and `-serial stdio` coexist,
which QEMU otherwise refuses because it would mux the monitor onto stdio too):

```
qemu-system-aarch64 -M virt -cpu cortex-a57 -m 256 -nographic -no-reboot \
    -kernel target/arm64-early-boot/arm64_early_boot.bin -serial stdio -monitor none
```
