# AArch64 xHCI keyboard and mouse experiment

This freestanding guest runs the PCI inventory, xHCI controller and input queue
in QEMU TCG. It uses no operating system, drives, network or passthrough.
Use only the supplied virtual machine and the trusted guest built below.
The fixed machine map and lack of an IOMMU make this unsuitable for hardware.

From the repository root with Rust 1.101.0, its aarch64-unknown-none target,
Python and qemu-system-aarch64 (tested with 10.2.1), run:

```sh
d=experiments/hardware/arm64-xhci
export CARGO_TARGET_DIR="$PWD/build/arm64-xhci"
flags=$(PYTHONPATH="$PWD/tools" python3 -B -c 'from build_users import path_remaps; import os; print(chr(31).join(path_remaps(os.environ)))') &&
CARGO_ENCODED_RUSTFLAGS="$flags" cargo +1.101.0 rustc --manifest-path drivers/xhci/Cargo.toml --features arm64-guest --example arm64-xhci --locked --offline --release --target aarch64-unknown-none -- -C link-arg=-T"$PWD/$d/start.ld" -C link-arg=--oformat=binary
python3 -B "$d/run.py" "$CARGO_TARGET_DIR/aarch64-unknown-none/release/examples/arm64-xhci"
python3 -B "$d/run.py" --unplug-held "$CARGO_TARGET_DIR/aarch64-unknown-none/release/examples/arm64-xhci"
python3 -B -m unittest discover -s "$d" -p test_run.py
```

The opt-in example reuses the xHCI workspace and its locked local dependencies. Build in a
fresh target directory after changing the linker script. The build command
uses the project path remappings for the guest and its dependencies to
keep local checkout paths out of the binary. The virtual machine
starts with zeroed RAM at 0x40000000, a raw image at 0x40080000, a descending
stack below 0x41000000 and private DMA pages starting at 0x42000000.

The runner prints the evidence directory under the build tree. Expect
`OWNED PREPARED READY PRESS RELEASE DETACH READY2 PRESS2 RELEASE2 DETACH2 MOUSE MOVE DOWN UP GONE STOP` on separate serial lines,
a successful QMP trace and QEMU exit 0. By default the host waits for each edge before
the next action so removal cannot supply the expected release. After A, a
replacement keyboard on the same port must produce B under a newer device
generation. A mouse must then reuse the same port under a third generation,
report relative motion (-7, +5) and a left button press and release before
removal. The controller and input queue stay live throughout. STOP requires
a halted controller and verified PCI bus mastering disabled. A failure during
DMA requests bus mastering off before reporting FAIL. The entire guest is
discarded on timeout. No kernel boot, platform isolation or physical device
acceptance is inferred.

With `--unplug-held`, the host removes the first keyboard while A is down
and the mouse while its left button is down. It sends neither release.
The same guest must still see both releases before the respective removal
events. The replacement keyboard still receives a normal press and release.

Use `--via-hub` to connect a virtual USB hub to root port 1. Both keyboards
and the mouse use downstream port 2 in turn. The final removal disconnects
the hub with the mouse still attached. Combine both options to check that
the guest releases the held button when the upstream link disappears.

```sh
python3 -B "$d/run.py" --via-hub --unplug-held "$CARGO_TARGET_DIR/aarch64-unknown-none/release/examples/arm64-xhci"
```
