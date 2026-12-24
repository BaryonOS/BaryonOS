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
`test-usb-hid-readonly-fault` negative profile). Its module `controller` is a general
driver for keyboards and mice on the root ports; the kernel does not use it yet.
The NVMe driver in `drivers/nvme` runs in the kernel only in the QEMU profile
`native-nvme-probe`. The product loader records an NVMe boot disk with 512-byte
sectors and its path through PCI bridges, but the volume and the installer do
not use this driver yet, so no process can use such a disk. A shared heterogeneous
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
ECAM, segments other than 0 or hotplug.

`pci_core::bridge` finds functions behind PCI-to-PCI bridges, read-only and from
bus 0. `find` gives each function of one class with its path, `resolve` follows a
stored path to the present address. Bridges with wrong or shared bus numbers are
refused, and a path has at most eight functions. No kernel code uses it yet. The
caller gives the last bus number of root bus 0, taken from the firmware description of
the root buses; without it (0) no bridge is followed. The caller still has to open the
memory window and bus mastering of each bridge.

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

### What each driver gives up and keeps

Proposal of 22 December 2026 for the kernel owner, who decides the technical form.
Source: reading of main `d7ece1559`; nothing was run. "Kernel keeps" is the part that
no driver process may do. "Already split" names what the present code offers.

| Driver | Already split | Moves to the driver process | Kernel keeps | Client |
|---|---|---|---|---|
| Network | Kernel broker with send, completion, receive and link state for one owner; parsing is in the network service | Queues, descriptors, link handling | Lease, reset, DMA pool, translation | Network service |
| USB controller | Kernel fixture; the input service already receives raw reports | Controller rings, enumeration, report transfer | As above | Input service; storage and audio over USB later, each with its own channel |
| Audio | Kernel transport fixture; a broker process submits sound in test profiles | Streams, buffers, position | As above | Audio broker, which mixes and holds the permission |
| Block | Kernel broker with a sector range per grant | Queues, requests, flush | As above, and the ranges as far as described below | Volume service |
| Graphics hardware | No driver. The display uses the frame buffer of the firmware | Everything except the lease | As above, and the firmware frame buffer as a fallback where the hardware leaves it usable | Compositor |
| PS/2 | Kernel driver; decoding is in the input service | Nothing, see below | Both ports | Input service |

Two rows differ from the general pattern:

- **PS/2 stays in the kernel.** It has no DMA. Its commands go through two I/O
  ports. The processor can grant a port, not a single command, and a program with
  free access to both can disable input. The driver is a small polled state machine.
  "USB and input" in phase 2 therefore means USB.
- **A block driver is trusted for its whole device.** The kernel checks the sector
  range today. Once a process builds the requests, the kernel cannot see the
  sectors, and an IOMMU limits memory, not sectors. A faulty driver could then
  write to a release slot, a recovery copy or another partition. Phase 4 therefore
  also waits for storage that detects such changes: verified release and recovery
  images at start, and authenticated user data. Until then the range check stays
  in the kernel.

### The interface

One interface serves all drivers. It extends the lease model; it is not a second one.

| Operation | Who starts it | Rule |
|---|---|---|
| Map registers | Kernel, from the service table | Only whole pages that hold registers of this device and no interrupt table. If a page holds both, the kernel performs the access |
| Map buffers | Kernel, before the process starts | One fixed pool, visible to the driver and, through the IOMMU, to the device. Addresses in the pool are offsets |
| Start the device | Driver asks, kernel does | Bus mastering goes on only after the domain is active and read back |
| Wait | Driver | One call that ends on a device event, a client message or a deadline |
| Configuration space, bus mastering, interrupt routing | Kernel only | A driver has no call for them |
| Reset | Kernel | Works without help from the driver: bus mastering off and read back, mapping removed and invalidation completed, then the reset of the device family |
| Release | Kernel, at process end | Part of `Engine::exit`, in the order of the [contract](../implementation/SERVICE-STATE-CONTRACT.md#rules) |

The first driver process requires an active domain and does not start without one.
Without a domain the driver stays in the kernel as it is today, under the policy of
the hardware profile. A driver process on a machine without an IOMMU needs its own decision, because its
device would need physical addresses, which rule 3 keeps out of the driver.

The client side keeps the operations that exist now: for the network send,
completion, receive and link state, with a ticket per request. The transport under
them changes from a kernel call to a channel, so the network service keeps its logic.

Open technical choices, for the kernel owner:

| Choice | Why it matters | Proposal |
|---|---|---|
| Moving data between driver and client | A message carries 256 bytes and a network frame up to 1514, so a frame would take six messages | Kernel-checked shared buffers owned by the client, with messages for control only. Measure both forms first |
| Device events | The product kernel polls devices; it routes no device interrupt | Start with a wait that ends at the timer tick. Interrupts come later and need remapping |
| Which driver goes first | The four VirtIO drivers refuse a device that asks for translated addresses (`ACCESS_PLATFORM`), so they cannot show DMA isolation today | Write the e1000e driver, the next physical network step in [HARDWARE-TARGETS](HARDWARE-TARGETS.md), as a process from its first version. VirtIO network stays in the kernel as the test route until the measurements are known |
| VirtIO behind an IOMMU | The specification requires translated addresses when the feature is accepted ([VirtIO 1.3, section 6](https://docs.oasis-open.org/virtio/virtio/v1.3/virtio-v1.3.html)) | Only if a VirtIO driver moves |

### When a driver fails

The driver follows the service contract: same limits, new process, new channels,
nothing copied from old memory. The service above it is not replaced with it.

| Event | Kernel | Client sees |
|---|---|---|
| Driver exits or faults | Resets the device, ends the lease, starts a new driver with a new lease | Requests that could have changed something are `Unknown`, others an error |
| Driver hangs | The same, after the hang signs of the contract. A device that is slow is not a hang of the driver | As above |
| Device reports an error | The driver resets its own queues. If that does not help, it asks for a kernel reset, which counts as an attempt | An error, then service again |
| Reset is not acknowledged | The device goes to quarantine: bus mastering off, buffers never reused, address stays claimed until a restart of the system | "Not available", with the reason |
| Device uses an address outside its pool | The IOMMU blocks it. The kernel stops the device, records the fault and replaces the driver, which counts as an attempt | As above |
| Device disappears | The lease ends without a reset. A device that returns gets a new lease and a new generation | "Disconnected" |
| Limit reached | Driver stays off, system is limited | Function is absent, everything else works |

Without an IOMMU the fifth row does not exist: the fault is not seen, and memory may
already be damaged. The kernel then cannot claim that the rest of the system is
intact, and the [isolation table](#what-isolation-may-be-claimed) applies. Under
[the interface](#the-interface) no driver process starts on such a machine, so this
case concerns a driver that is still in the kernel.

Effect for each client:

| Driver | During the replacement | Kept | Lost |
|---|---|---|---|
| Network | Link down, then link up with a new epoch. The network service withdraws and renews its address on this event today. It stops itself on a device error, which has to become the same event first | Service, settings | Frames in flight and open connections, as at a link loss now |
| USB | Input service releases all held keys and buttons, then enumerates again | Focus, text | Key presses during the gap |
| Audio | Silence, then the stream continues from the reported position | Stream and volume in the broker | Sound that was already queued |
| Block | No new requests. The volume service checks unknown writes by reading, as in the contract | Drafts, durable data | Nothing that was confirmed as durable |
| Graphics hardware | Compositor draws again from its own scene, on the firmware frame buffer if it is still usable | Windows, session | One or more frames |

Input needs one more rule. A driver that carries the keyboard sees passwords. It
gets no storage, network or display right, and its reports go to one receiver.
The key combination for recovery must also work while that driver is being replaced;
a second route that does not depend on USB is needed for that.

### Graphics hardware: what must be fixed before the first driver

There is no graphics driver yet. These rules cost nothing now and are expensive to add
later, because apps and the compositor depend on them (assessed 23 December 2026).

- **An app gets work and memory, not the device.** Its right is a channel with a limit
  on memory and running time. It never sees registers, command queues or physical
  addresses. Without that right it draws in memory, as all apps do now.
- **One address space on the device per app.** Where the hardware cannot separate two
  apps, they do not run on it at the same time.
- **Clear before reuse.** Memory and local storage of the device are cleared before
  another app gets them. Remains of another process could be read on several product
  lines ([CVE-2023-4969](https://kb.cert.org/vuls/id/446598)).
- **Work can be ended.** Each job has a deadline. A device reset can also lose the
  content of other apps, so "surface lost, draw again" is part of the app interface
  from its first version.
- **The desktop does not need it.** The compositor can always draw without acceleration.
- **Apps do not learn the device model** unless the user allows it, because it helps to
  recognise a computer.

Giving the whole card to one closed environment is not chosen. The compositor and all
other apps would lose it, and it needs an extra layer of supervision without a
security gain over the rules above. It remains possible as a test set-up.

### Before a driver moves

1. The lease model is connected to real mapping, bus mastering and reset for that
   device, not only to the test fixture.
2. A driver process can be replaced: network is the first service in the contract
   order, and its driver follows it.
3. The kernel can reset the device without the driver, shown by a test in which the
   driver process is stopped with a request in flight.
4. The costs named above are measured for the old and the new form on the same machine.
5. These cases pass natively: exit, fault and hang with a request in flight; reset
   without acknowledgement; an address outside the pool; use of an old lease; device
   removed; limit reached; and the next driver unable to read data left by the last.
