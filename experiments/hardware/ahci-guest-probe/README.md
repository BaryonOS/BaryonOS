# Native guest AHCI component fixture

Goal: execute the existing controller-local Reader/Writer APIs inside the existing
M6 UEFI guest with a fresh, synthetic virtual HBA. This is an opt-in TEST fixture.
It grants no product, IOMMU, firmware or physical-device authority. P3 remains held.

Status: **BLOCKED; incomplete experimental source, not a passing native fixture.**
The first QEMU 10.2.1 guest attempt reached ABSENT and READY, paused successfully,
and created the HBA. Adding its `ide-hd` child then failed with
`Bus 'ahci-test-hba.0' does not support hotplugging`, before guest disk commands.
The separate preexisting-controller case passed its refusal oracle with raw exit
35. Both disposable disks remained byte-identical to their initial contents.
The positive READ/WRITE/FLUSH path and composite gate have not passed. A supported
controller-and-disk creation or ownership handoff must be designed and reviewed
before another positive attempt; no firmware-controller or QOM bypass is implied.

The host runner requires Linux with mounted procfs; Windows is not supported by
this fixture. QMP connects through a held `/proc/self/fd/<directory-fd>/qmp.sock`
path to avoid the AF_UNIX pathname limit in long build paths. The directory fd
closes after QMP connects or refuses; the connected socket retains its lifetime.

Invariant: the positive HBA must be absent before the guest-ready phase. The host
pauses QEMU, verifies `query-status` is `paused` with `running=false`, creates the
HBA and its synthetic disk, then resumes. A controller present from boot is refused.
No firmware ownership or BOHC handoff is inferred from BAR metadata or EBS.
The entry contract assumes the trusted, isolated, disposable QEMU configuration
below. Freshness excludes earlier DMA by the new HBA; it does not prove that other
present devices cannot reach the pages. Conventional-memory provenance,
`Owner::Kernel` and CPU page mappings do not provide DMA isolation. This fixture
is not an independent firmware handoff, IOMMU test or hardware-isolation result.

The optional `ahci-guest` dispatch/observer in `tools/run_m6.py` uses the TEST-only
`kernel/src/m2/m3/ahci_guest_probe.rs` module and its `contract.rs` submodule.
Those compiled inputs are covered by the canonical kernel source fingerprint.
The existing M6 ESP, manifest, OVMF, TCG/1CPU/256MiB route and 60-second per-case
bound are preserved. No network, host disks, second platform stack or external
dependency is added; the TEST alias opts into the existing local AHCI crate.
The alias inherits `milestone-m6a`; its ordinary guarded virtio volume remains at
`00:05.0` solely for existing Runtime initialization. It is separate from the AHCI
target and this fixture does not claim complete ordinary M6-case acceptance.

The empty bridge is fixed at root `00:06.0` with a 1 MiB reserved memory window.
The guest validates its actual Type-1 secondary bus and memory window; the new HBA
is at that bus's `01.0`. Missing/invalid aperture or unproven ownership must refuse.
The four pinned DMA pages and driver quiescence/quarantine contracts remain required.
The fixture does not broaden them.

The host creates separate eight MiB disks for positive and preexisting-controller
cases. Initial byte `i` is `(i*37 ^ (i>>9)) & 255`; sector 7 provides the guest's
complete read oracle. Only sector 8 may change, to `(0xa5 ^ (i*13)) & 255` for
sector-local `i`. Full host comparison requires every other byte unchanged.
Positive requires exact ordered markers through IDENTIFY, READ,
WRITE_FLUSH_READBACK, QUIESCED, PASS and M1:PASS plus raw exit 33. Preexisting
requires the exact refusal marker, raw exit 35 and an entirely unchanged disk.
The guest separately checks denied conversion and malformed writes before mutation.

Acceptance commands (from the checkout root):

```sh
python3 -B experiments/hardware/ahci-guest-probe/test_run.py
python3 -B -m unittest discover -s tests -p test_m6_harness.py
python3 -B tools/build.py --kernel-feature test-m6a-ahci-guest
python3 -B tools/run_m6.py --case ahci-guest --smoke
```

Use the required SSD admission wrapper and coordinated heavy-test window for the
build and VM commands. This implementation's host tests use synthetic transcripts,
mocked QMP and a bounded host child. They do not prove guest execution or hardware
compatibility. The native build passed; native execution is limited to the failed
positive setup and passing negative refusal described above. No product or physical
hardware acceptance follows from those results.
Raw serial, stderr, QMP trace, manifest, ESP and firmware/disk hashes are retained
in a fresh `build/**/run/ahci-guest-*` directory for each case.
Each case also retains the runner's before/after SHA256 because this experiment
path is outside the canonical source fingerprint. Both the runner digest and the
canonical source fingerprint must remain unchanged across execution; a change
records `source_unchanged=false` and fails the case despite valid guest/disk output.

QMP protocol references: [QEMU query-status, stop and device_add](https://www.qemu.org/docs/master/interop/qemu-qmp-ref.html).
Context7 supplied v10.2.4 documentation for a v10.2.1 request; topology/property
realization must still be checked with the actual test binary.
