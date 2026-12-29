# AArch64 virtio block experiment

Run only the trusted guest built below. The bare guest uses QEMU TCG, one CPU,
128 MiB of RAM and an exclusive modern virtio block endpoint at 00:05.0.
The experiment assumes a conforming emulator and identity mappings with the
MMU off. The runner verifies the RAM, ECAM and PCI windows from the machine
device tree. Five dedicated pages starting at 0x42000000 remain pinned through
poweroff. The guest owns the machine and grants the endpoint those pages.
No IOMMU enforces this contract. Do not use passthrough or physical devices.

From the repository root with the project toolchain, QEMU 10.2.1 and fdtget,
use a dedicated target directory. Use a fresh directory after linker script edits.

```sh
set -e
d=experiments/hardware/arm64-virtio-blk
export CARGO_TARGET_DIR="$PWD/build/arm64-virtio-blk"
flags=$(PYTHONPATH="$PWD/tools" python3 -B -c 'from build_users import path_remaps; import os; print(chr(31).join(path_remaps(os.environ)))')
CARGO_ENCODED_RUSTFLAGS="$flags" cargo +1.100.0 rustc --locked --offline -p virtio-blk-driver --features arm64-guest --example arm64_blk --release --target aarch64-unknown-none -- -C link-arg=-T"$PWD/$d/start.ld" -C link-arg=--oformat=binary
python3 -B -m unittest discover -s "$d" -p test_run.py
python3 -B "$d/run.py" "$CARGO_TARGET_DIR/aarch64-unknown-none/release/examples/arm64_blk"
```

The runner tests absence first, then a read-only endpoint and a writable endpoint.
On the read-only endpoint, writable initialization is refused before bus mastering.
Read-only initialization and a sector read succeed. Preparing a write or an
unnegotiated flush is refused without changing any of the five DMA pages or
queue indices; neither refusal can be published. Reset is acknowledged and the
whole synthetic disk remains unchanged.
In both populated VMs the guest rejects a pool
outside its five dedicated pages before enabling bus mastering. The writable case reads
sector 7, writes sector 8, flushes and reads it back. Another 64 reads cycle
through sectors 7, 8 and 9. Each of the eight queue slots therefore receives
different data on its next use. The guest checks every sector and all three
queue indices.

After reset acknowledgement and confirmation that bus mastering is off, the
guest releases the old driver instance and revalidates the PCI function.
It reinitializes the same pinned pool, compares the negotiated state, checks
for empty queues, reads sector 8 again and confirms a second reset. This
fixture tests rediscovery after reset. Kernel suspend and resume ordering
requires separate evidence.

Each case checks every byte of its own 8 MiB
image and the complete serial trace. Keep the printed run directories local.
They include artifact hashes and snapshots of source hashes at run time.
These checks cover driver execution in this fixture only. They do not establish
a Baryon OS boot, power-loss durability or hardware compatibility.
