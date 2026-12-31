# AArch64 RNG transport experiment

This bare component fixture uses the existing virtio RNG transport on one
trusted QEMU virt-10.2 machine: one Cortex-A57 CPU, 128 MiB of RAM, no network
and a sole RNG endpoint at 00:06.0. The runner verifies the RAM, ECAM and PCI
windows before boot. The guest owns the machine, retains exclusive ECAM
access, assigns two validated BARs, and grants the endpoint exactly three
pinned DMA pages at 0x42000000, 0x42001000 and 0x42002000. A fourth pinned
guest page is reserved only for a rejected-pool check. RAM bounds alone do
not grant DMA authority. The MMU is off and no IOMMU enforces this contract.
Never use passthrough or physical devices with this fixture.

The provider reads a synthetic known-byte file. **These bytes are not
production entropy and provide no entropy-quality or cryptographic evidence.**
No kernel entropy broker or production source is replaced. The opt-in
`arm64-guest` feature is restricted to bare AArch64; default x86 APIs and
the x86 DMA limit remain unchanged. The ARM device pool is private and its
getter returns a copy.

Use the project toolchain, QEMU 10.2.1, fdtget and a separate target directory:

```sh
set -e
d=experiments/hardware/arm64-virtio-rng
export CARGO_TARGET_DIR="$PWD/build/arm64-virtio-rng"
flags=$(PYTHONPATH="$PWD/tools" python3 -B -c 'from build_users import path_remaps; import os; print(chr(31).join(path_remaps(os.environ)))')
CARGO_ENCODED_RUSTFLAGS="$flags" cargo +1.101.0 rustc --locked --offline -p virtio-rng-driver --features arm64-guest --example arm64_rng --release --target aarch64-unknown-none -- -C link-arg=-T"$PWD/$d/start.ld" -C link-arg=--oformat=binary
python3 -B -m unittest discover -s "$d" -p test_run.py
python3 -B "$d/run.py" "$CARGO_TARGET_DIR/aarch64-unknown-none/release/examples/arm64_rng"
```

Only execute the trusted guest built above. The first VM checks device absence.
The populated VM rejects an incorrect pool before bus mastering, rejects invalid
request lengths without changing any pool bytes, and verifies 32 requests of
different lengths against the known byte stream. It checks untouched output tails,
bounce-page wiping, busy rejection and ring reuse. After acknowledged reset with
bus mastering disabled, the old handle ends. The guest revalidates the original
function, initializes the same retained pages, verifies another transfer and
acknowledges a second reset. Any failed reset aborts the guest; the pages are never
released or reused on that path.

Each local run retains the exact serial trace, unchanged provider material,
guest binary, device tree, source snapshots and artifact hashes. Source snapshots
describe runtime inputs; they do not prove binary provenance. This is component
execution in a trusted emulator, not full Baryon OS ARM boot, kernel suspend/resume,
production randomness, hardware compatibility or IOMMU acceptance.
