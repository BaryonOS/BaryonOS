# baryon-os-aarch64

A generic AArch64 early-boot "sign of life" for the QEMU `virt` machine. It is a standalone
`#![no_std]` / `#![no_main]` crate: a bare-metal AArch64 Linux Image that boots, proves it is
alive on the serial console, and powers the machine off cleanly.

## What it does

1. Carries the AArch64 Linux Image header (flags `0xa`) so QEMU loads it with `-kernel` and
   passes the device tree pointer in `x0`.
2. Masks interrupts, installs exception vectors that PSCI-reset on any fault, sets up a stack,
   and runs from either EL1 or EL2.
3. Parses the flattened device tree (`x0`) with a bounds-checked reader (`src/fdt.rs`) to find
   the PL011 UART (`arm,pl011`) and the PSCI call conduit (`smc` / `hvc`). Anything missing or
   malformed falls back to the QEMU `virt` defaults: UART base `0x0900_0000`, and the conduit
   chosen from `CurrentEL` (EL2 -> `smc`, otherwise `hvc`).
4. Writes exactly one line to the UART: `BaryonOS AArch64 boot: OK`.
5. Performs PSCI `SYSTEM_OFF` so QEMU exits cleanly. On any fault or panic the vectors perform
   PSCI `SYSTEM_RESET` instead.

It is generic and brand-free: it targets only the emulated `virt` board and touches no device
state beyond the UART. The only memory written is the program's own stack and the UART
registers; the linker script asserts there are no writable globals.

## Build

```
./build.sh
```

Offline build with `-Zbuild-std=core` for `aarch64-unknown-none-softfloat`, toolchain
`1.100.0`, warnings denied. Produces the flat image `baryon_os_aarch64.bin`.

## Run

```
python3 emulator.py
```

Boots the image in `qemu-system-aarch64 -M virt`, checks that the marker prints and that QEMU
exits via `SYSTEM_OFF`, and includes a fault-injection self-check for the reset path.

Equivalent manual command. This is the task's literal command plus `-monitor none`: with
`-nographic` and `-serial stdio` together QEMU otherwise refuses stdio to two devices, and
`-monitor none` is the one flag that frees it:

```
qemu-system-aarch64 -M virt -cpu cortex-a57 -m 256 -nographic -no-reboot \
    -kernel baryon_os_aarch64.bin -serial stdio -monitor none
```
