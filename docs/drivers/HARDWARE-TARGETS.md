# Hardware target: from QEMU through VMware to a physical PC

Status as of 5 November 2026; physical protocols, signed evidence and the
inventory correction updated 19 November 2026 (H06-T4); validator hardening
(owner-decision gating, prerequisite records, native report binding) updated
20 November 2026. This document defines
the **end goal** towards which all virtual driver work is directed: Baryon OS
runs locally on a conventional x86-64 desktop or laptop with UEFI. Virtual
testing is the route to that goal, not the endpoint. This document does not
itself award roadmap points.

## Three profiles, in this order

| Profile | Description | Role | Operator |
|---|---|---|---|
| `VM-FR` | QEMU `pc-q35-8.2`, OVMF, see [FULL-TEST-RELEASE](../FULL-TEST-RELEASE.md) | Automated regression testing in CI; negative tests and fault injection | CI and agents |
| `VM-VMW` | VMware Workstation Pro 17 on the project owner's Windows PC, UEFI, a disposable VM containing only the built ISO | A second, independent emulation of **real** device models (xHCI, NVMe, e1000e, HD Audio, SATA). Detects QEMU-specific behaviour | The project owner, with a script and expected COM1 output |
| `HW-FR` | One specifically identified physical desktop or laptop (not yet selected) | Acceptance on real hardware; IOMMU, power and battery | The project owner, with the same image and recovery route |

A criterion that requires "physical" hardware remains open until `HW-FR`
provides the evidence. `VM-VMW` does not replace this, but does demonstrate that
a driver does not depend solely on QEMU. The VMware startup trial is documented in
[VMWARE-WORKSTATION-TRIAL](../implementation/VMWARE-WORKSTATION-TRIAL.md).

## Fewest drivers, broadest coverage

For each device family, first select the standard interface present in **all three**
profiles. One driver then covers QEMU, VMware and most physical PCs.

| Family | Driver (standard) | VM-FR | VM-VMW | HW-FR | Status |
|---|---|---|---|---|---|
| Display | UEFI GOP framebuffer | yes | yes | yes | present (G0/U01) |
| Input | PS/2 (i8042) | yes | yes | often (laptop keyboard) | present, polled |
| Input/USB | xHCI + USB-HID boot protocol | `qemu-xhci` | yes | yes | native QEMU fixture only (`qemu-xhci` `1b36:000d`); physical controllers rejected (H02). A general driver (`drivers/xhci`, `controller`) is a library that the kernel does not use yet, tested against a model and the emulated QEMU controllers |
| Storage | NVMe | `nvme` | yes | yes | `drivers/nvme`, host-tested and tested against the emulated QEMU device; the volume and the installer use it on the emulated controller only, in one fixed slot ([#1950](https://github.com/BaryonOS/BaryonOS/pull/1950) reports installation and restart); physical controllers rejected |
| Storage | AHCI/SATA | `ich9-ahci` | yes | older PCs | `drivers/ahci` reads and writes in tests against a model and the emulated QEMU controller; no kernel uses it yet |
| Storage | USB mass storage, Bulk-Only Transport, reading only | `usb-storage` | not tried | most sticks | `drivers/usb/src/storage.rs` is a library with host tests against a model; the USB driver uses it only with the feature `usb-storage`, which no build profile has, and then reads the emulated stick of QEMU. The kernel does not use it. USB 3 ports are not supported |
| Networking | Intel e1000e (82574/I219 family) | `e1000e` | `e1000e` | Intel Ethernet | next step (H04): `drivers/e1000e` is a library for the 82574L, tested against a model and the emulated card; no kernel or process uses it. The I219 needs its own data sheet and trial |
| Networking | USB network adapters of the open class (CDC-NCM and CDC-ECM) | `usb-net`, ECM only | not tried | adapters that offer this class, often in a later configuration | `drivers/usb/src/network.rs` is a library with host tests; the USB driver does not use it and refuses every adapter. No traffic was tried, also not in QEMU. USB 3 ports are not supported |
| Audio | Intel HD Audio | `intel-hda` | `hdaudio` | yes | next step (H03) |
| Power | ACPI (FADT/DSDT, S5, later S3, `_BST`) | yes | yes | yes | S5 and S3 native on QEMU (S3 woken by QMP `system_wakeup` under the QEMU/OVMF extended-vector policy); trial desktops also turned one physical computer off ([record](#first-start-on-a-physical-computer)), no signed record (H05) |
| Entropy | RDSEED and TPM 2.0 together; virtio-rng in a virtual machine | virtio-rng | not demonstrated | yes, both required | virtio-rng present; the other two run with an emulated processor and swtpm only, no physical evidence |
| DMA boundary | Intel VT-d (DMAR) | QEMU `intel-iommu` optional; guest isolation not demonstrated | vIOMMU depends on the VM configuration; not demonstrated | only with suitable VT-d hardware | open (H06) |

VirtIO (blk/net/rng/snd) remains the fast CI route, but does not count as coverage
for real hardware.

Deliberately **excluded** from the first round: Wi-Fi and Bluetooth (require chip-specific
firmware blobs and a licensing decision), GPU acceleration (GOP is the baseline;
"required GPU functionality" in H03 still needs to be defined), Realtek
Ethernet, USB hubs and isochronous USB. These choices are for the project owner
to decide once `HW-FR` has been selected.

## How drivers can be added without kernel changes

The kernel will receive one generic driver interface bounded by capabilities
(BAR mapping, DMA pages, release on a crash; see branch `hw/driver-grant`).
Each driver above will then run as a userspace service. Without a configured
guest IOMMU and explicit DMA allocation, guest DMA isolation is not proven;
the emulator boundary does not automatically restrict DMA to a driver's buffers.
On `HW-FR`, this isolation requires suitable VT-d hardware and implementation (H06).

Reuse before writing new code: register/type crates from rust-osdev (`xhci`,
`pci_types`, `acpi`) after the review in [DEPENDENCIES](../DEPENDENCIES.md);
see the [driver research](../research/2026-11-03/os-repos-and-hardware-drivers.md).

## What the project owner must provide for HW-FR

Physical operations are not authorised (see
[FULL-TEST-RELEASE](../FULL-TEST-RELEASE.md)). Under its rule "if
authorization is missing, prepare the concrete package", the physical test
packages are prepared in [physical-protocols.json](physical-protocols.json)
and wait for the following open project-owner decisions. They are also
recorded, machine-checked, as `owner_decisions` in the
[hardware matrix](hardware-matrix.json):

| Decision | Question | Blocks |
|---|---|---|
| `OD-HW-TARGETS` | Number, make and model of the reference PC(s); sets the HW-FR target identity (HW-AI remains separate) | all protocols |
| `OD-HW-BOOT` | Authorization to boot a removable medium through the one-time boot menu, and the Secure Boot policy for the unsigned test image | all protocols |
| `OD-HW-DISKS` | Internal disks physically disconnected, or left untouched in place | all protocols |
| `OD-HW-CAPTURE` | Output capture route: COM1 null-modem cable to a second computer, or the on-screen route of `HW-INV`, which is demonstrated in an emulator only | all protocols |
| `OD-HW-SIGNERS` | Owner signing key(s) in [hw-allowed-signers](hw-allowed-signers) and the operators allowed to attest evidence | all protocols |
| `OD-HW-FAMILIES` | Required device families, including Wi-Fi, Bluetooth and GPU acceleration, and the install-target transport `R03-INSTALL` must exercise (USB mass storage, removable SATA/eSATA for AHCI, an external NVMe enclosure, or none) | H02-USB, H03-AV, H04-NET, R03-INSTALL |
| `OD-HW-PUBLISH` | Whether inventories and serial logs (PCI IDs, MAC addresses, firmware strings) may be published or must be redacted | all protocols |
| `OD-HW-INV-ROUTE` | Whether the native `HW-INV` inventory replaces the Linux live-USB `lspci -nn` step requested in earlier revisions of this document | HW-INV |
| `OD-HW-POWER` | Physical power profile: S3 wake source (power button, RTC alarm or keyboard/USB), battery and thermal scope | H05-S3 |

The "Blocks" column is also the minimum that `tools/hw_evidence.py` enforces:
the matrix may list more protocols for a decision, never fewer. A protocol can
only be `ready` while every decision that blocks it is recorded as `decided`
with a reference; `tools/hw_evidence.py --check` and
`tools/hw_matrix.py --check` both reject a `ready` protocol with an open
blocking decision, even when no record references it.

Output capture: except for `HW-INV`, markers are written to COM1 only. A physical COM1 port must be
connected to a second computer with a null-modem cable or a USB-to-serial
adapter attached to that second computer. A USB-to-serial adapter on the target
machine itself does not receive COM1 output, and no USB serial driver exists.
**On-screen route: `HW-INV` only, demonstrated in an emulator only.** Its kernel also
draws every line on the picture that the firmware shows, so a computer without a
serial port gives a result that a person can photograph (issue #2286).

The COM1 `UNSUPPORTED:PCI` inventory described in earlier revisions of this
document and of [DRIVER-ARCHITECTURE](DRIVER-ARCHITECTURE.md) was never
implemented; no code emits that marker. Its replacement is the read-only
`native-hw-inventory` profile (slice H06-T3), specified as protocol `HW-INV`
with `HWINV:` markers. The profile exists and is tested in QEMU only; see
[HW-INV measurement package](#hw-inv-measurement-package).

## Physical isolation and publication (ADR-HW-PRIVACY-ISOLATION-20261202, part B)

These binding conditions apply to every physical hardware test, specialist, agent
and workflow. The ADR text prevails over this summary; no schedule or privacy
choice relaxes them, and they are part of the Security Floor's protection of
unshared data. Nothing below authorises a physical action: every physical
action still needs the project owner.

### Isolation

- **Target.** Only a dedicated test computer is a reference configuration (RC-1,
  RC-2). The project owner's daily personal computer is never one. It may serve
  only as an additional, local, isolated test configuration after separate
  permission for that test, never as an official configuration and never with
  published results.
- **Storage and firmware.** No access to personal disks, partitions, EFI system
  partitions, TPM keys or user data. No change to BIOS or firmware settings,
  Secure Boot, a bootloader or an existing operating system without explicit
  permission (this is the `no-firmware-settings-save`, `no-bootorder-change`,
  `no-secure-boot-key-change`, `removable-media-only`, `no-internal-disk-access`
  and `no-personal-data` baseline of every protocol).
- **Network and CI.** No self-hosted GitHub Actions runner on the owner's personal
  computer or home server. No inbound connection, port forwarding, SSH exposure,
  tunnel, remote execution or external management interface on the test machine,
  the logging machine or any test rig. No automatic connection between public CI
  workflows and private infrastructure. Physical tests run locally on isolated
  hardware, preferably on a separate network segment (the existing
  `isolated-test-network` forbidden action). Test results are never uploaded
  automatically.

### Evidence pipeline

The order is fixed and every stage is manual or owner-gated today:

| Stage | Rule | Where the data lives |
|---|---|---|
| 1. Local isolated execution | Only on the isolated test hardware, by the owner as the only operator | Test machine and the isolated logging computer |
| 2. Private evidence storage | Raw serial logs, inventories, rig and power logs, photographs | Private storage outside the repository, never in a branch, artifact or issue |
| 3. Sanitisation | Default-deny: a sanitiser emits only the allowlisted fields below and drops everything else; it does not redact raw logs | Local |
| 4. Secret and privacy scan | A scan of the sanitised files for the excluded classes below | Local, then CI on the diff |
| 5. Owner approval | The owner approves each publication | Owner |
| 6. Signed public evidence | The owner signs the sanitised record with the separate hardware-evidence key | New `docs/verification/<new-directory>/` |

The earlier raw-inventory and raw-serial-log publication format is not a
publication route. The signed sanitised-record format, default-deny sanitiser
and privacy scan landed in #716; R02 protocol registration landed in #804.
These tools do not authorise a physical run or publication. Every physical
protocol remains blocked until its own prerequisites and owner decisions pass.

### Publication allowlist

Only these may be published: sanitised, non-personal test results (run-relative
timings, counts, pass or fail per step, calibration statistics); model-level
technical specifications of the dedicated test hardware (CPU model, firmware
vendor and version, display model, refresh rate, resolution, memory size,
PCI vendor and device identifiers of the families under test); image and source
hashes; hashes of public vendor firmware releases or explicitly published,
non-device-specific firmware images; and verification data signed with the
separate project key.

Never published, in text, commits, issues, pull requests, artifacts or logs:
serial numbers; hardware UUIDs; MAC and IP addresses; hostnames; personal
usernames, file paths and network configurations; raw hardware inventories,
system logs, firmware dumps and memory dumps, including hashes of private or
device-specific firmware state; private keys, TPM identities and traceable
hardware fingerprints (including display EDID serial number and
manufacture date); identifiable photographs, metadata or data of personal
equipment.

### Sanitised copies of existing evidence (PROVENANCE)

Where an existing evidence directory under `docs/verification/` or a driver
directory must be sanitised, the preferred route is a new child directory
regenerated in an isolated, sanitised environment. Otherwise a sanitised copy
carries a `PROVENANCE` record in the same directory:

- the file name and the SHA-256 of the original before sanitisation, and the
  SHA-256 after;
- the classes of removed values, each replaced by a fixed placeholder
  (`<MAC>`, `<IPV4>`, `<IPV6>`, `<HOSTNAME>`, `<USER>`, `<PATH>`, `<SERIAL>`,
  `<UUID>`), never the removed values themselves;
- the date, the person or tool that made the copy and the reviewer (B reviews
  protected files beforehand);
- the statement that the copy is a removal-only redaction and is not the
  original.

A `SHA256SUMS` or manifest in the same directory is regenerated only with the
official tool, and the old and new digests are recorded in the `PROVENANCE`
record. History is neither rewritten nor force-pushed.

### Owner decisions after 2 December 2026

`OD-HW-POWER` (power button as the S3 wake source; battery and thermal stay in
H05 scope, so a battery-powered second configuration is required) is decided.
The signer policy (owner only, separate key) is decided, but `OD-HW-SIGNERS`
stays open until the owner registers the key.
The install transport of `OD-HW-FAMILIES` is USB mass storage; the Wi-Fi,
Bluetooth and GPU scope follow Specialist H's proposal and the owner's approval,
so the entry stays open. `OD-HW-TARGETS` is direction-only (an Intel RC-1 first)
and stays open until a concrete configuration is approved. `OD-HW-PUBLISH` is
tightened to the allowlist above.

## HW-INV measurement package

`python3 -B tools/build.py --kernel-feature native-hw-inventory` builds the
paired kernel and the `hw-inventory` loader; one without the other is refused.
The loader records the UEFI `SecureBoot` variable in a 16-byte firmware-facts
extension at BootInfo offset 256 (`crates/boot-protocol/src/firmware.rs`);
`EFI_NOT_FOUND` is reported as `ABSENT`, never as disabled. The kernel runs the
normal IF0 M2 discovery, prints `M2:PASS`/`M1:PASS`, then the `HWINV:` block,
and stops in a `CLI`/`HLT` loop. PCI identity is read only from configuration
offsets `0x00`, `0x08` and `0x0C` of every present segment-0 function, through
legacy mechanism 1; no command register or bus master is touched, and no BAR
except the pixels of the picture described below. Since
H06-T5 every terminal path of the pair (panic, M1/M2 failure, M2 exception,
`HWINV:FAIL`, serial timeout, loader `M1:FAIL` and the loader handoff return)
halts without writing port `0xF4`; QEMU fixtures in
[h06-halt-terminals-20261124](../verification/h06-halt-terminals-20261124/README.md).
H06-T7 adds the serial-timeout fixture (a labelled injection makes the UART
report busy, so the bounded wait expires and the kernel halts silently; the
truncated block is rejected) and checks `HLT=1` for every terminal fixture:
[h06-serial-timeout-20261124](../verification/h06-serial-timeout-20261124/README.md).

The loader first says through the firmware that the inventory runs, and that the start
failed when that text stays longer than two minutes. It never asks for a display mode. It records the first picture that
allows direct drawing in a 32-byte extension at BootInfo offset 272
(`crates/boot-protocol/src/picture.rs`): any size with four bytes for each pixel and a
base of 1 GiB or higher, of which the kernel maps at most 64 MiB. The kernel refuses it
when the memory map gives any of its pages to something other than devices or a reserved
range. Every line for COM1 then also goes to the screen (`kernel/src/screen.rs`). At the
end the screen shows whether the inventory is complete or stopped early, with the whole
log in columns and in the largest text that fits. With a picture, a serial port that
never gets ready no longer ends the run; without one it still does. Limits: the text on
the screen has capitals only, and `hw_inventory.py` reads a serial log, not a photo. When
no picture can be used, or the screen is too small for all rows, the screen says so. The
result comes on one screen only; with several, the loader says to look at each. A stop of
the loader has its reason on the screen until it first asks the firmware to leave. From
there until the kernel has checked the memory map, a stop leaves the text of the loader
as it was. It is assumed that the page tables of the firmware map the picture at its own
address, which the kernel uses until it has its own tables.

A complete result shows the maker of the processor, the Secure Boot state, whether there
is an IOMMU, the form of the TPM and its address in memory, whether the kernel could refuse the
interrupts of devices, and the address, model numbers and class of each PCI function. It shows no
serial number, UUID, MAC address, disk name or memory size; the emulated cases refuse any
line of another form. The list of models can still help to recognise a computer, so a
photo is raw evidence and stays private (stage 2 of the table in part B). Before the kernel starts, the
screen can still show text of the firmware itself, such as the name of a disk.

`python3 -B tools/hw_inventory.py --log <serial> --out <inventory.json>` turns
one complete, passing `HWINV:` block into the schema-2 inventory JSON consumed
by `tools/hw_evidence.py`; it rejects failure markers, reordered or duplicated
lines, count mismatches and an absent DMAR table with units.

QEMU reference configurations (`python3 -B tools/run_hw_inventory.py --case all`,
`pc-q35-8.2`, TCG, one CPU, 256 MiB, OVMF without enrolled keys):

| Case | CPU | Devices | Expected |
|---|---|---|---|
| `plain` | `qemu64,vendor=AuthenticAMD,-hypervisor` | default q35 | `VENDOR=AuthenticAMD:HYPERVISOR=0`, `DMAR=ABSENT:DRHD=0`, kernel `ACPI:UNAVAILABLE:NO_DMAR` |
| `iommu` | `qemu64,vendor=GenuineIntel` | `intel-iommu`, `pcie-root-port` at `00:06.0`, `qemu-xhci` behind it, a `TPM2` table without a TPM | `VENDOR=GenuineIntel:HYPERVISOR=1`, `DMAR=PRESENT:DRHD=1`, `TPM2=7:00000001fd210040`, `INTERRUPTS=CLOSABLE`, kernel `ACPI:DISCOVERY:MCFG_DMAR` |
| `image` | as `plain` | as `plain`; boots the removable-media image as a raw virtio disk instead of the virtual FAT directory | as `plain`, and the image SHA-256 equals its record before and after the run |
| `screen` | as `iommu` | as `iommu`, and a display of 1280x800 | as `iommu`, and the text read back from the pixels equals the serial log |
| `screen-only` | as `iommu` | as `iommu`, a display of 1920x1080, and a COM1 that never gets ready; its IOMMU has no table for interrupts | the serial log is empty; the text read back from the pixels has every marker, and its PCI set equals `query-pci`; `INTERRUPTS=HARDWARE` |

Each case passes only when the `HWINV:` PCI set equals QMP `query-pci` (address,
vendor, device, class, subclass, including functions behind bridges), QEMU is
still running one second after `HWINV:PASS` (no exit-port write), no failure
marker appears, `SECUREBOOT` is not `1`, the inventory binds to its own log, and
`hw_evidence` rejects it as a virtual capture. Evidence limits: QEMU/TCG only;
no physical PC or signed record, and the removable-media image has booted only
in QEMU; `SECUREBOOT=0`/`1` is
host-tested only; QEMU's `query-pci` is an oracle for QEMU, not for firmware on
real hardware. A physical run still requires the owner decisions listed in
[hardware-matrix.json](hardware-matrix.json) and the protocol in
[physical-protocols.json](physical-protocols.json).

## First start on a physical computer

On 31 December 2026 the `HW-INV` image of commit `68d96eae35` (SHA-256 `42854c3a8d6ab4853f39794cd96aa5d6f570bcac8bc02ba32b8024c64a53bb14`)
started from a USB stick on one laptop with an Intel processor. It ran to `HWINV:PASS`:

- the loader, the kernel and its first checks (`KS-01` to `KS-03`, `M1`, `M2`) work there;
- the result is readable on the picture that the firmware left;
- the firmware names two Intel IOMMUs, and both can refuse interrupts of devices;
- the TPM 2.0 has the form and place that the kernel driver knows (#2325);
- there are an NVMe disk behind a root port, a SATA controller in AHCI mode and an Intel USB controller on bus 0.

This shows only that the read-only image runs. No disk, TPM, USB device or network was used, and
no driver started. It is no signed `HW-INV` record: that still needs the open owner decisions.

That laptop, described by its class only (Intel, TPM 2.0, NVMe, AHCI), is the reference computer for
criterion H02. The next steps on it, each with its own review and the owner's agreement:

1. The inventory again, with the added lines on ports, disks and reserved memory. Done on 31 December 2026.
2. The desktop that keeps nothing. Done once on the same day, with an image of commit `504599fcf4`: the
   picture, the time, the pointer, typing, Calculator, the menu and Settings worked. Shut down closed the
   desktop, but the computer stayed on ([#2464](https://github.com/BaryonOS/BaryonOS/pull/2464)). The input
   was the built-in keyboard and touchpad, which are not on USB, so this says nothing about the USB driver.
3. The same desktop with that repair. Done on 1 January 2027, with an image of commit `e3d42ba667`: the
   computer turned itself off after Shut down. No USB mouse was tried, so this says nothing about USB
   input.
4. The same desktop with USB taken from the firmware and kept off, as a trial installation needs it. Done
   on 1 January 2027, with an image of commit `69c17d8310`: Settings gave code `U10` (kept off as intended),
   the built-in keyboard and touchpad worked, and the computer turned itself off and stayed off.
5. A first look at the NVMe disk ([ADR-NVME-ANY-PLACE-20261231](../decisions/ADR-NVME-ANY-PLACE-20261231.md)).
   Done once on 1 January 2027, with an image of commit `7becae96ce`. It ended with `LOOK:COMPLETE`: USB was
   released, the other ports closed, the port above the disk was set to check the source of requests
   (it does not offer Upstream Forwarding), and the disk was put behind the IOMMU. No forbidden access was tried. The disk started, said what it is and stopped. The program has no read or write
   command, so this says nothing about reading, writing or an installation. The system that was
   already on that disk started normally afterwards.
6. A USB start (`H02-USB`): keyboard and mouse, then unplug and plug in again. It writes to no disk.

Found in step 3 and not repaired yet ([#2378](https://github.com/BaryonOS/BaryonOS/issues/2378)): the desktop showed the local time of the computer's clock as UTC. That
clock probably holds local time, as some other systems set it; this was not checked.

## Physical test protocols

The cross-track [physical test package](../implementation/PHYSICAL-TEST-PACKAGE.md)
collects every deferred physical step, separates required acceptance measurements
from optional diagnostic experiments, and orders them in phases.

[physical-protocols.json](physical-protocols.json) defines one versioned
protocol per physical test. Each lists its criterion and FULL-TEST-RELEASE rows,
preconditions, exact operator, serial and host steps with time limits, required
and failure serial markers, forbidden actions, a recovery route, the evidence
fields, the accepted records it requires (`prerequisites`), the transport
markers that identify each listed device (`device_markers`) and a status. No
protocol has been executed; all eight are **blocked**:

| Protocol | Criterion / rows | Concrete blocking reasons |
|---|---|---|
| `HW-INV` v3 | H06 / FR-H03, FR-R03 | `native-hw-inventory` profile present and QEMU-tested (H06-T3); every terminal path halts without `0xF4` (H06-T5, QEMU fixtures); removable-media image built and QEMU-booted (H06-T6) and started once on one physical computer ([first start](#first-start-on-a-physical-computer)), which is no signed record; result also on the screen (issue #2286); owner decisions |
| `H05-S5` v1 | H05 / FR-S04 | no physical image; rejection paths exit through `0xF4`; `SMI_CMD`/`ACPI_ENABLE` tried only in QEMU, no `_PTS`/`_TTS`; owner decisions |
| `H05-S3` v1 | H05 / FR-S05 | QEMU-native S3 entry/resume exists (`native-acpi-s3`, [h05-native-s3-20261119](../verification/h05-native-s3-20261119/README.md)) but is woken only by QMP `system_wakeup` under the QEMU/OVMF `Edk2Version0Extended` vector policy; physical firmware path (FACS version, real-mode or extended vector, `_PTS`/`_WAK`) unverified; no physical wake source (`OD-HW-POWER`); protocol markers not yet emitted in the specified form; must not rely on `0xF4`; owner decisions |
| `H02-USB` v3 | H02 / FR-H01 | QEMU evidence only; a controller on PCI bus 0 or behind PCI Express ports, and only behind an IOMMU whose firmware tables the kernel understands, which is unknown for a target until `HW-INV` has run; polling, no interrupts; `0xF4` exit |
| `H03-AV` v2 | H03 / FR-H02 | no HD Audio driver; GOP evidence is QEMU-only; GPU scope undefined; `0xF4` exit |
| `H04-NET` v1 | H04 / FR-H03 | no e1000e driver; Wi-Fi/Bluetooth excluded pending `OD-HW-FAMILIES`; `0xF4` exit |
| `R03-INSTALL` v2 | R01 / FR-R03 | the installer runs in an emulator only and accepts only its emulated disks (issue #1755); no AHCI or USB mass-storage driver in the product kernel; install-target transport undecided (`OD-HW-DISKS`, `OD-HW-FAMILIES`); physical disk writes not authorised |
| `R02-PERF` v1 | R02 / FR-R02 | rig firmware and host tests not written; RC-1 identity, display, resolution and refresh undecided; parts not purchased; idle-CPU and memory reporting not implemented; energy budget open; no signed final image |

Version 3 of `HW-INV` adds the `M2:FAIL*` failure marker (H06-T5: the M2 kernel
exception path of the profile). Version 2 of `HW-INV` adds the read-only `HWINV:ACPI:DMAR=<PRESENT|ABSENT>:DRHD=<n>`
observation and inventory schema 2 (`acpi.dmar`, `acpi.drhd_units`); version 2
of `H02-USB` requires that observation (DMAR present, at least one DRHD unit)
and an xHCI function (`0c/03/30`) in the bound inventory. A DMAR table is never
evidence of VT-d containment; only a run's own `*:BUS_MASTER:CONTAINED` marker
is. The image also shows `HWINV:ACPI:TPM2=<start method>:<control area>`, `ABSENT` or
`UNCLEAR` (#2325): the form and the place that the firmware gives for the TPM. Method 6 is
the FIFO interface and 7 the command/response buffer. The kernel driver knows only method 7
at `00000000fed40040`. Nothing asks the TPM itself, so the line does not show that it works.
`HWINV:ACPI:INTERRUPTS=` says whether the kernel could refuse every interrupt of a device on
this computer (#1857). `CLOSABLE`: every Intel IOMMU can. `NO_UNIT`: no such unit, as on AMD.
`FIRMWARE`: every unit can, but the firmware does not allow it. `HARDWARE`: a unit has no table for interrupts or no queue. `IN_USE`: the
firmware left a unit on. `UNUSABLE`: the kernel cannot use a unit at all. For this answer the
image reads four registers of each unit, and writes none. The product looks only at the unit that it uses.
After the PCI count come lines with facts that the disk and USB drivers need. All are reads:

- `HWINV:UNIT:<n>:CAP=` and `:ECAP=`: what each Intel IOMMU says it can do. A unit after one that
  the kernel cannot use has no lines.
- `HWINV:DMAR:<offset>:<bytes>`: the DMAR table without its common header, which names the maker.
  It holds the units, their devices and the memory that the firmware reserved.
- `HWINV:IVRS:<offset>:<bytes>`: the same of the IVRS table of an AMD computer. A block of type 20, 21 or 22 (hexadecimal)
  asks that some memory stays reachable, for every device, one device or a range of devices.
- `HWINV:CFG:<bb>:<dd>.<f>:<header>:<status and command>`: every function on bus 0, every disk
  controller and every xHCI controller.
- `HWINV:PORT:<place>:<highest, second and first bus>:<kind and slot>:<filled>`: each bridge on
  bus 0. In the kind, `04` is a root port and `10` is added for a slot.
- `HWINV:ERRORS:<place>:<bridge>:<device>:<root>`: the control registers that say what a port does with
  an error. A port that reports system errors can stop the computer when it refuses a request.
- `HWINV:ACS:<place>:<offered>:<on>`, `ABSENT` or `UNCLEAR`: which checks a port can make on
  requests. This is in the extended configuration space, so the kernel maps the page of that port.
  There is room for 16 ports; any after those are `UNCLEAR`.
- `HWINV:IOMMU:<place>:`: what the Intel table says of that disk or USB controller: `OK`, or why
  the kernel refuses it. After `OK` a driver still checks more. Without an Intel table, as on AMD, it is `TABLE`.
  `RESERVED`: the firmware reserved memory for another device behind the same IOMMU.
- `HWINV:LEGACY:<place>:<owner>:<interrupts>`, `ABSENT` or `UNCLEAR`: whether the firmware uses a
  USB controller (xHCI 7.1.1 and 7.1.2). In the first value `00010000` means the firmware owns it. For this
  the kernel maps and reads a few registers of the controller, and writes none. It does so after all other
  lines, and only for a controller on bus 0 that is awake; else the answer is `UNCLEAR`. QEMU has no such register, so
  only host tests show the two values.
- `HWINV:MSIX:` and `HWINV:BAR:`: as the firmware left them. The size of a BAR needs a write, so
  it is not asked. The registers of a disk controller are not mapped or read.
- `HWINV:MORE`: there were more than 64 such functions, and the rest is left out.

The inventory JSON and the sanitised transcript leave all these lines out. Version 2 of `H03-AV` starts listening before playback and requires an
`HDA:PLAYBACK:START:*` marker that reports the tone duration. Version 2 of
`R03-INSTALL` lists `nvme` or `ahci` only with that controller's own
`INSTALL:TARGET:NVME:*` or `INSTALL:TARGET:AHCI:*` marker; until the owner
decides the transport, an install to a USB or other removable target lists no
storage device. No marker pattern of one device may match a line that another
device's pattern of the same protocol also matches (exact or wildcard overlap).
A protocol with prerequisites is accepted only when an accepted, passing record
of each prerequisite exists with the same target, `source_sha256`,
`source_commit` and inventory SHA-256 as the dependent record.

Common to every protocol:

- The image is a **removable-media** image whose SHA-256 is recorded and
  re-read from the medium. `tools/hw_inventory_image.py` builds one for
  `HW-INV` (and, only with `--look`, one with other names for the first look at a disk): a fixed 64 MiB raw GPT disk with one FAT32 EFI system partition
  (8.3 upper-case names, timestamps fixed at 1980-01-01, GUIDs and volume
  serial derived from the payload), so the same ESP payload yields the same
  bytes. It writes a regular file in the build directory and records
  `image_sha256` and `image_bytes`; on a larger medium step S1 compares the
  first `image_bytes` bytes. The GPT backup header then sits inside the medium
  rather than at its end. The layout is an assumption until `OD-HW-BOOT` is
  decided, and the loader is not yet bit-reproducible (B04), so a rebuild from
  a clean checkout can produce a different image hash. The other protocols'
  kernel features still have no image.
- The loader and the kernel write QEMU's `isa-debug-exit` port `0xF4` at the end only when
  the processor names a hypervisor (CPUID leaf 1, ECX bit 31). On a physical PC that port is
  undefined, so there they restart or halt. Without a hypervisor a serial port that never gets
  ready ends only the serial output, because a PC need not have one.
- Forbidden: firmware flashing, saving firmware settings, `BootOrder` or other
  persistent UEFI variable changes, Secure Boot key or state changes, internal
  disk access, and personal data. Boot only through the firmware one-time boot
  menu from the removable medium; internal disks are disconnected or untouched.
- Recovery: hold the power button for at least 10 seconds, remove the medium,
  power on normally; the previous system starts unchanged because nothing
  persistent was modified. If it does not, stop and escalate; no firmware
  repair is attempted.

## Signed physical evidence

A physical run is recorded as
`docs/verification/<new-directory>/hw-evidence*.json`, with the inventory and
serial log in the same directory and a detached OpenSSH signature
`<record>.sig`:

```bash
ssh-keygen -Y sign -f <owner-private-key> -n baryonos-hw-evidence <record>
python3 -B tools/hw_evidence.py --check
```

`tools/hw_evidence.py` verifies the signature only through the standard
`ssh-keygen -Y verify -f docs/drivers/hw-allowed-signers -n baryonos-hw-evidence`
tool; it implements no cryptography. It rejects a record that is unsigned, is
signed by an unknown signer, with another key or in another namespace, or was
modified after signing; that binds another protocol id or version, a blocked
protocol, another matrix target or devices outside the protocol; whose
inventory or serial-log SHA-256 does not match; whose image, source or commit
identity is malformed; whose Secure Boot state contradicts the inventory; that
lacks a confirmation for any forbidden action; that is a virtual capture (CPUID
hypervisor bit, or PCI vendor `1af4`, `1b36`, `1234`, `15ad` or `80ee`, in the
inventory or `HWINV:` lines); whose inventory is not schema 2 or lists a PCI
address twice; whose inventory PCI functions differ from the serial log's
`HWINV:PCI:` lines (each function exactly once, lowercase hex) or from its
single `HWINV:PCI:COUNT` (required for every `HW-INV` record and for any log
that names `HWINV:PCI`); whose `HWINV:ACPI:DMAR` line, or kernel ACPI marker
(`ACPI:UNAVAILABLE:NO_DMAR` needs no DMAR table, `ACPI:UNAVAILABLE:NO_DMAR_UNITS`
a DMAR table with no DRHD unit, `ACPI:DISCOVERY:MCFG_DMAR` at least one DRHD
unit), contradicts the inventory; that claims `VT-d contained` without a
protocol `*:BUS_MASTER:CONTAINED` marker, or runs such a protocol on an
inventory without a DMAR table and DRHD unit; that lists a device whose
transport markers are absent from the serial log; that claims `passed` while a
step failed, a required marker is missing or out of order, a failure marker
appears, or `BOOT:EBS_OK` occurs more or fewer times anywhere in the log,
including after firmware output on the same line, than the protocol requires
(an unexpected restart); that is reached through a symlink or another
aliased path; or for which no accepted, passing record of each prerequisite
protocol exists for the same target, source hash, source commit and inventory
digest (`precondition unmet`). Allowed-signers entries must carry a public-key
blob with exactly the layout of their key type.

[hw-allowed-signers](hw-allowed-signers) deliberately lists **no key**.
The signer policy is decided (the project owner is the only operator and signer,
with a separate hardware-evidence key; ADR-HW-PRIVACY-ISOLATION-20261202), but
`OD-HW-SIGNERS` stays open in the matrix until the owner registers that key: the
checker refuses a decided entry while no signer is listed. Until then every record
is rejected (fail closed) and the check output says so. A signature binds the record to a
key holder; it does not prove that the described physical run took place.

## Machine-checked inventory

The [hardware matrix](hardware-matrix.json) (schema 2) records the three
profiles without selecting a physical machine; the HW-FR target stays `null`
(`OD-HW-TARGETS`). Run `python3 -B tools/hw_matrix.py --check`.

Each device row carries an explicit `evidence_level`: `none`, `host`,
`native-qemu`, `vmware` or `physical`. A QEMU row may use only `none`, `host` or
`native-qemu`; a VMware row only `none`, `host` or `vmware`; an HW-FR row only
`none`, `host` or `physical`. Any level other than `none` needs references, and
`none` needs none.

- `implemented` means source is present for a virtual-first transport, not that
  every device/profile combination has passed. `pending` and `unsupported`
  retain missing acceptance or absent drivers; a null driver path explicitly
  means absent.
- `native-verified` applies only to QEMU rows. It requires `native-qemu`
  evidence under `docs/verification/` that includes a JSON harness report with
  a passing run set: the report (or one entry of its `profiles` object) and
  every run and guest passed, no guest timed out, each raw QEMU exit equals the
  expected exit, every guest ran with `-machine <profile machine>` (for
  example `pc-q35-8.2`) and the report's lowercase source SHA-256, and the run
  set is the device family's positive case. Bindings exist only for `xhci`
  (the no-op command case: every guest requires and every run observed
  `XHCI:BUS_MASTER:CONTAINED`, `XHCI:NOOP_COMPLETION:PASS` and `XHCI:PASS`)
  and `acpi` (kernel feature `native-acpi-s5`, every run observed
  `POWER:S5:WRITE`); other families stay at most `implemented` or `pending`.
  Passing negative profiles, such as the xHCI DMA fault-injection and
  missing-DMAR runs that also end with `XHCI:PASS`, never bind. A related run
  set that failed rejects the row, and so does a positive xHCI run set that
  also carries an `XHCI:NO_DMAR:`, `XHCI:DMA_FAULT:` or `XHCI:FAIL` marker.
  Prose files (README, notes) are supporting context only and never bind.
  VMware rows cannot reach `native-verified` until a VMware report format is
  defined in code. It is neither criterion acceptance nor physical support, and
  a regression reopens it. Current rows: VM-FR `acpi`
  ([h05-acpi-s5](../verification/h05-acpi-s5/README.md); the QEMU S3 report
  [h05-native-s3-20261119](../verification/h05-native-s3-20261119/README.md) is
  cited as context) and VM-FR `xhci`
  ([issue42-native-input-20261114](../verification/issue42-native-input-20261114/README.md)).
- QEMU and VMware rows can never be `supported`. An HW-FR row can be
  `supported` only with a selected target, level `physical` and a passing
  record that `tools/hw_evidence.py` validates for that target and device.
  Every referenced `hw-evidence` record, on any row and at any level, must
  validate and bind that row's profile, target and device, otherwise the
  matrix check fails. References must name the file itself; a symlink or a
  path through a symlinked directory is rejected. Unsigned legacy JSON records
  no longer qualify, and a schema-1 matrix cannot express `supported`.
- xHCI stays `pending` outside the QEMU profile because
  `kernel/src/m2/xhci.rs` accepts only QEMU's `qemu-xhci` (`1b36:000d`). It
  maps the discovered BAR0 (at most 1 MiB, at or above `0x80000000`, not
  overlapping the register window of the DMAR unit that native DMA would use,
  when one qualifies) at the fixed kernel virtual address `0x3f300000`.

`trusted kernel transport` does not establish isolated userspace DMA.
`unsupported` makes no DMA-containment claim. `VT-d contained` requires
target/device-bound evidence for that explicit posture: on HW-FR a validated,
passing signed physical record with that posture; on a QEMU row `native-qemu`
evidence with a passing, machine- and device-bound native report (the same
binding as `native-verified`) for a family whose binding requires and observes
a `*:BUS_MASTER:CONTAINED` marker, which today is only `xhci`. Hand-written
JSON records no longer qualify, and VMware rows cannot claim it. No current row
claims it.

These checks do not establish owner authorization or hardware acceptance.
Physical selection and execution remain with the project owner; H06 remains
open.
