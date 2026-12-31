# Bare AArch64 virtio-net fixture

This opt-in experiment runs one trusted QEMU 10.2.1 virt-10.2 machine with
128 MiB RAM, one Cortex-A57 CPU and only a modern virtio-net endpoint at
00:07.0. The whole bare VM owns its fixed ECAM/BAR mappings and four pinned
normal-RAM pages at 0x42000000..0x42004000 through poweroff. A separate CPU
canary occupies the following page and is never granted for DMA. FDT/RAM
bounds do not establish ownership or IOMMU enforcement. No physical device,
production network, Baryon OS ARM boot or malicious-device claim is made.

The peer uses only a private AF_UNIX socketpair inherited by QEMU through
`pass_fds` and `-netdev socket,fd=...`. No TCP listener, user networking,
TAP, bridge, host NIC or internet destination is used. Deterministic locally
administered MACs and experimental EtherType 0x88b5 carry synthetic payloads.
A separate private Unix QMP socket permits only capabilities and `set_link`.
Peer observation and device TX completion are distinct checks; neither is an
internet delivery guarantee.

From the repository root, with the existing pinned Rust toolchain and a
separate target directory:

```sh
export CARGO_TARGET_DIR="$PWD/build/e234/target"
cargo +1.101.0 rustc --offline --locked -p virtio-net-driver --features arm64-guest --example arm64_net --release --target aarch64-unknown-none -- -C link-arg=-T"$PWD/experiments/hardware/arm64-virtio-net/start.ld" -C link-arg=--oformat=binary
python3 -B -m unittest discover -s experiments/hardware/arm64-virtio-net -p test_run.py
python3 -B experiments/hardware/arm64-virtio-net/run.py "$CARGO_TARGET_DIR/aarch64-unknown-none/release/examples/arm64_net"
```

The runner checks actual FDT RAM, ECAM, PCI windows, UART and PSCI before
boot. Absence and a populated endpoint are separate cases. The guest tests
numeric pool/mapping/snapshot/prior-BME refusals before transport access;
these are not simulated proofs of real unsafe ownership violations. It then
checks negotiated MAC/features/link, invalid lengths without publication,
byte-exact 60/1514-byte TX/RX with output guards, link loss/recovery, actual
reset acknowledgement and BME-off, restart with no stale completion, a fresh
packet and a second reset. All pages remain reserved on any failed or
uncertain reset; unresponsive hardware remains covered by the existing host
model, not fabricated by this guest.

Each isolated run retains the exact serial trace, packet stream, QMP actions,
FDT, source and artifact hashes. Source snapshots bind runtime inputs and do
not alone establish binary provenance. Host counterexamples are separate from
actual QEMU execution. Completed artifact manifests are written only after
all oracles pass. A cleanup failure remains terminal and preserves captured
diagnostics where filesystem writes remain possible. No additional negotiated
Virtio feature bits, queue sizes, driver deadlines, capabilities or kernel/network-stack
policy are introduced.
