# Driver Core and selection

The hardware goal and the choice of drivers for each device family are set out in
[HARDWARE-TARGETS](HARDWARE-TARGETS.md).

Status: generic segment-0 PCI discovery, registration and factory-linked
initialisation are implemented for VirtIO block, network and RNG. All three
select a function through `pci-core` and their own registry, with configuration
space bound to the match. Block, network and RNG receive kernel-owned BAR grants
before mapping; the existing transports retain their own I/O and DMA logic.
A separate `drivers/xhci` crate matches the USB host-controller class and
inspects controller registers; only the opt-in, QEMU-only `native-xhci-probe`
and `native-usb-hid-probe` kernel profiles use it, for one fixture controller,
together with the profiles built on the latter (`native-usb-hid-reattach` and
`native-usb-hid-mouse-reattach`, QEMU-only same-port keyboard and mouse
reattach fixtures, and the
`test-usb-hid-readonly-fault` negative profile).
No NVMe crate exists: earlier revisions of this document described an NVMe
probe crate that is not present in the repository. A shared heterogeneous
registry, interrupt broker and generic DMA/IOMMU resource broker are still
absent.

## Current implementation

`crates/driver-core` is a dependency-free `no_std` crate without `unsafe`.
It defines:

- common `DeviceId`, `DeviceClass`, `DriverId`, `DriverVersion`, `DriverState`
  and `DeviceMetadata` types;
- category identifiers and subsystem traits for block, network, display and
  input devices, plus identifiers for USB host controllers, audio, storage and
  serial devices;
- PCI identity, including BDF, vendor/device, class/subclass/programming
  interface/revision and optional subsystem IDs;
- a bounds-safe decoder for fixed 256-byte type-0 PCI configuration snapshots;
- a fixed-capacity `DriverRegistry` that selects a unique most-specific
  registration result and rejects equally ranked top matches.

`crates/pci-core` enumerates conventional PCI buses on segment 0 using
configuration mechanism 1. It visits functions 1–7 only when function 0
indicates the multifunction bit, ignores absent functions and reports only
type-0 endpoints to the caller. The scanner reads configuration space before
offering the descriptor to the registry. The current scan does not support
ECAM, segments other than 0, bridge topology or hotplug.

**Correction (19 November 2026): no inventory of unmatched PCI functions is
implemented.** Earlier revisions of this section stated that M5 kernel profiles
report unmatched functions on COM1 as `UNSUPPORTED:PCI`. No code emits that
marker; `git log -S'UNSUPPORTED:PCI'` finds documentation changes only. A
separate read-only native inventory profile (`native-hw-inventory`, slice
H06-T3, QEMU-tested only) is specified as protocol `HW-INV` in
[physical-protocols.json](physical-protocols.json), with its `HWINV:`
markers, including a read-only ACPI DMAR table observation
(`HWINV:ACPI:DMAR=...`) that records table presence only and is not evidence of
VT-d containment. `tools/hw_evidence.py` binds the inventory JSON of a record to
that record's own `HWINV:PCI:` lines and `HWINV:PCI:COUNT`, and its DMAR
observation to the kernel's `ACPI:` discovery marker. The profile emits that
inventory on COM1 in QEMU; no physical inventory has been captured. The RNG
driver is now also started through segment-0 enumeration and a registered
factory; the current QEMU fixture uses BDF `00:06.0`, but the driver does not
require that location.

The VirtIO block, network and RNG drivers register their PCI IDs and select
their device using `DriverRegistry::best_match_with_factory`, rather than a
predefined BDF. BAR probing and subsequent access remain restricted to the
selected function. If more than one matching device is present while the kernel
path still supports only one instance, this is rejected as an error.
The activation paths also register a static initialiser function for each
match. `best_match_with_factory` returns metadata and that initialiser; the
value created by discovery stores it privately. After the kernel assigns the
existing BAR mappings and DMA pages, `Device::initialize` calls the selected
factory. Family-specific options and the existing reset/quarantine logic remain
with the concrete initialiser. No driver code is dynamically loaded, no heap
object is created and no additional resource authority is created; resources
remain kernel allocations.

`drivers/xhci` uses a local single-entry PCI registry and a device-bound BAR
grant for a limited probe with read-only controller MMIO.
PCI BAR sizing temporarily writes the configuration BARs and attempts to restore
their original values. A failed restoration write causes PCI-core to fail with
`PciBarError::Restore` (the xHCI adapter returns `Error::InvalidBar` for this).
PCI decoding and bus mastering remain disabled after a successful disable
write; if an earlier command read/write fails, the original command state may
still apply.
The xHCI crate matches the USB host-controller class according to PCI-SIG PCI
Code and ID Assignment Specification 1.10, §1.2, and checks the revision and
register offsets according to the Intel xHCI Requirements Specification 1.2c,
§§5.2–5.3. The crate itself enables no bus mastering and allocates no DMA. The
opt-in kernel fixture in `kernel/src/m2/xhci.rs` accepts only QEMU's
`qemu-xhci` controller (PCI `1b36:000d`) at segment 0, bus 0, function 0. It
uses the BAR0 address that PCI discovery reports (at most 64 KiB, at or above
`0x80000000`, not overlapping the register window of the DMAR unit that native DMA would
use, when one qualifies) and maps that BAR at the fixed
kernel virtual address `0x3f210000`; the virtual address is a kernel mapping
choice, not a property of the controller. The fixture enables bus mastering only
inside an established native VT-d domain. Physical xHCI controllers are therefore rejected; the
[hardware matrix](hardware-matrix.json) keeps xHCI pending outside the QEMU
profile. The USB descriptor core matches interface class/subclass/protocol
according to USB 2.0 Specification §9.6.5; within that QEMU fixture it selects
boot keyboard and mouse interfaces, and no general USB class-driver framework
exists.

Primary sources: PCI-SIG, *PCI Code and ID Assignment Specification*, revision 1.10,
28 November 2017, <https://pcisig.com/PCIExpress/Specs/Base/CodeandIDAssignment_1.10>;
Intel, *eXtensible Host Controller Interface for Universal Serial Bus (xHCI)
Requirements Specification*, revision 1.2c, October 2025,
<https://cdrdv2-public.intel.com/868295/xHCI__Rev1.2c.pdf>; USB Implementers
Forum, *USB 2.0 Specification*, descriptor description §9.6.5,
<https://www.usb.org/document-library/usb-20-specification>.

`MatchedPciFunction` binds configuration-space access to a revalidated descriptor
and `DriverMatch`. Reads and writes to another BDF are rejected; stale
descriptors and registrations that do not match the device are not bound. This
is a concrete device boundary for PCI configuration.
`MatchedPciFunction` can probe memory BARs after matching. I/O decoding, memory
decoding and bus mastering remain disabled after the successful disable write;
the probe attempts to restore BAR registers even on errors and reports a failed
restoration write. A `PciBarGrant` binds the selected BDF, driver ID, BAR index
and validated base/length. Block, network and RNG receive such a grant before
mapping. `Paging::map_pci_bar` rejects a different device, driver or BAR index
and permits only complete 4-KiB pages within that BAR to be mapped. Existing
PAT-UC, CPU-MAXPHYADDR and supervisor-NX checks remain active. This is a bounded
internal kernel grant, not a userspace capability or driver isolation. IRQ
allocation, bus-master permission as a separate grant and DMA buffer management
remain outside this broker. Block and RNG kernel profiles allocate their DMA
pool only after successful discovery and a registry match; the network path
already followed this order.

```text
PCI segment-0 scan
    -> type-0 DeviceDescriptor
    -> DriverRegistry::best_match_with_factory
    -> device-bound configuration adapter and BAR grants
    -> kernel validates grant and creates restricted UC/NX mapping
    -> selected VirtIO factory
    -> kernel validates device-bound BAR grants and DMA ownership
    -> existing block, network or RNG I/O
```

ArceOS's category-oriented traits and `DriverProbe`/`init_drivers` structure
served as architectural references; no ArceOS code was incorporated. The Baryon
OS kernel separates matching, resource authorisation and activation: a PCI
match alone grants no access to BARs, interrupts or DMA.

## Architecture still required

1. Extend the kernel-owned resource boundary to explicit BAR subregions for
   the remaining PCI drivers. The block/network paths now have a matched BAR
   grant, but the mapping code and device initialisation do not yet form one
   general resource broker. Integrate interrupt lifecycle and DMA with the
   maturity-branch semantics; do not create competing capability or IOMMU
   models.
2. Consolidate the per-family factories into a shared registry with a typed
   resource context, and connect activation state/cleanup to the lifecycle.
   The current static factory functions activate only the existing block,
   network and RNG initialisers; they do not yet form a general heterogeneous
   plug-and-play registry.
3. Preserve the existing VirtIO policy, DMA, timeout, reset and quarantine
   logic when moving to that resource boundary.
4. Add only the subsystem interfaces required by concrete drivers. USB requires
   a separate enumeration, class-matching and resource boundary; the current
   PCI registry does not claim USB support.
5. Extend discovery in a controlled manner to bridge topology, ACPI/ECAM,
   additional segments and subsequently hotplug, with tests for every new
   access path.

PCI BAR grants and statically linked initialisers for block, network and RNG
paths are integrated; no general BAR/MMIO, interrupt or DMA resource broker yet
exists. The current PCI code is not yet a complete plug-and-play chain. This
status makes no claim of physical hardware support, DMA isolation, hotplug,
USB, GPU acceleration or recovery from a crashed driver.

## Driver isolation boundary

Binding under [ADR-SERVICE-RECOVERY-20261222](../decisions/ADR-SERVICE-RECOVERY-20261222.md),
22 December 2026. Drivers move out of the kernel in phases. The boundary below
applies to each new driver now, also while it still runs in the kernel. Nothing in
this section is implemented unless it says so.

### Rules for each driver

1. **Logic apart from access.** The protocol and state machine live in a `no_std`
   crate without kernel imports, as the present driver crates do. Registers,
   configuration space, DMA memory and interrupts come in through an interface.
2. **One owner of hardware access.** The kernel issues a device lease with bounded
   BAR ranges, DMA pages and one interrupt. `kernel_core::device_execution`
   (`LeaseRegistry`, `DeviceLease`, `DmaGrant`, `InterruptGrant`) is the model to
   use. It is policy only: it enforces nothing by itself and only xHCI and the
   VT-d fixture use it today.
3. **No physical addresses in the driver interface.** The driver names a granted
   buffer and an offset. The kernel or the IOMMU translates.
4. **A service interface that can be a message.** Requests and answers are bounded
   values without shared pointers or callbacks into the kernel, so that the same
   interface works across a process boundary.
5. **Restartable.** The driver can start on a device in an unknown state, resets it
   with a deadline, and reports the result. No DMA memory is reused before the
   reset is acknowledged; otherwise the device stays in quarantine.
6. **Device input is untrusted.** Lengths, indices and descriptors from the device
   are checked, also for a virtual device.
7. **Least authority.** A driver process gets its device, its memory and its client
   channel, and no file, key, network or process rights.

### What isolation may be claimed

| Situation | Result |
|---|---|
| Driver in the kernel | No isolation |
| Driver in a process, device can reach all memory | A software fault is contained. A wrong or malicious DMA address is not. |
| Driver in a process, IOMMU limits the device to its granted pages | Fault and DMA are contained within the limits of the IOMMU, its set-up and the device group |
| IOMMU absent, off or not understood | The system reports it. The driver runs only under the policy of the hardware profile and no DMA isolation is claimed. |

IOMMU rules: deny by default before a device may use the bus; a separate domain per
driver; no fallback that turns translation off; a removed mapping counts as removed
only after the invalidation has completed; devices that cannot be separated share
one domain and one trust level; an IOMMU fault stops the device and is recorded.
Interrupts need remapping before a device outside the kernel's trust may send them.
Prefer a fixed pool of DMA buffers that stays mapped for the life of the lease over
a mapping per request. Published measurements show that waiting for each
invalidation is expensive under load and that a pool avoids most of it
([K05, section 9.4](../implementation/K05-PROCESS-MANAGEMENT.md#94-published-evidence-and-its-limits)).
The pool holds only driver buffers. User and key memory is copied in or out and is
never mapped for a device.
Today only an opt-in Intel VT-d test exists. AMD support is
[#886](https://github.com/BaryonOS/BaryonOS/issues/886).

Processor protection is a condition for this boundary: the kernel does not execute
user memory and reads it only through the checked copy path, user code has no
direct hardware or port access, and pages are never writable and executable at the
same time. The kernel checks the required processor functions at start and does not
silently continue without them in the product profile.

### Order

The order follows security risk, chance of faults, recoverability, hardware support
and measured cost. The table is a judgement from the source, not a
measurement.

| Phase | Driver | Exposure | State to recover | Reason |
|---|---|---|---|---|
| 1 | Network | High: data from outside | Little | Best ratio of risk to effort; the network service is already a process |
| 2 | USB and input | High: any connected device | Little, but input is needed for recovery | Needs a kernel-side path for the recovery key combination |
| 3 | Audio | Medium | Little | Low consequence if it fails |
| 4 | Block | Medium | Requests in flight | Highest consequence; needs the volume contract and proven unknown-result handling first |
| 5 | Graphics hardware | High, large code | Much | No hardware driver yet; design it outside the kernel from the start |
| Stay for now | Entropy, TPM, clock, interrupt and power control | Low or part of the trust base | Small | Moving them gives little and adds trust paths |

A phase starts when its measured cost is known: messages per operation, processor
time, latency at p95 and p99, throughput and energy, with and without the IOMMU.
A driver that is new, such as a physical network or storage driver, follows the
rules from its first version and is not first built into the kernel structure.
