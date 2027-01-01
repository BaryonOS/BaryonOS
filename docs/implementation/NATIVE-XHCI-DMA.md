# DMA containment of the USB controller

The kernel lets the xHCI controller reach memory only through an Intel VT-d or an
AMD IOMMU. What the driver does with the devices is in
[NATIVE-USB-HID.md](NATIVE-USB-HID.md), with the limits of USB. There is QEMU
evidence only.

## Platform and authority

The kernel takes the first xHCI function on PCI segment 0 that an IOMMU contains. After
the start no controller has bus mastering, whatever went wrong; only the contained one
gets it again.

For Intel, `Discovery::intel_unit` (`crates/boot-protocol/src/dmar.rs`) chooses the unit
from the DMAR table of the firmware. The table may name more units and devices behind
bridges. One unit must clearly stand before the controller: the one that names it, or
else the last one, when that takes all other devices. What the table leaves unclear is a
refusal. So is memory that the firmware reserved for another device behind the same unit.
A picture that comes from memory through the same unit is a refusal too, because the unit
would stop it; a card with its own memory is not. The discovery remains inventory only:
`dma_execution_allowed()` still returns `false`. The ordinary `DeviceLease` bus-master
model remains test-only.

For a controller behind bridges, `Discovery::intel_unit_behind` chooses the unit for
everything behind the bridge on bus 0. Only a unit that names that whole bridge counts, or
the last one when nobody names anything there. A name of something deeper, a path from
another bus, and memory that the firmware reserved behind the bridge are refusals, also
when they can be about this controller. The way itself (`pci_core::route`) must be a root
port, then whole switches, then an endpoint, all PCI Express, because an older bridge can
put its own address on the requests of its devices. Each bus on the way holds one device
only. The bus numbers come from configuration space, are bounded by what the loader knows
of root bus 0, and are read again before bus mastering goes on. For an AMD unit the way is
checked in the same manner; the unit is then chosen by the ID that the controller has on its
own bus (`Discovery::native_amd_unit`).

## USB and an NVMe disk behind one unit

The kernel starts a unit once, with every device refused. Each device then gets its own
tables, its own domain number and its own record of faults; the order does not matter. A
device stays refused until its driver has seen it stop, and gets its entry just before bus
mastering goes on. The disk loses it at a stop, a restart, a close and as soon as the kernel
sees a fault. USB loses it when its controller has stopped or the time for that is over.

The disk reads its submission queues, writes its completion queues, and reads and writes its
data page and its list page. Nothing else has an address for it. The page in which the driver keeps
its own copy never gets one. When the unit records an access outside these pages, or cannot
say which device did something, the disk is closed until the computer restarts. The kernel
looks at each step, before it accepts a result, and at every tick while the disk has nothing
to do. A result can still get through when the hardware shows the record later than the
result; the next look then closes the disk. An AMD unit also records what a device without an entry does;
an Intel unit does not, because the kernel turns those records off.

The kernel uses one unit. Two devices share it when both are on bus 0. A device behind a bridge
could use the name of the other one, so with the disk behind ports they share it only when all
of this holds:

1. Every port above the disk checks the source address of each request (ACS Source
   Validation). The kernel stops the disk, turns the check on and reads it back, before USB or
   the disk gets an entry (`kernel/src/m2/ports.rs`).
2. The processor and the USB controller are of Intel, and the controller is on bus 0 without a
   PCI Express capability, or with one that says that it is integrated
   (`Route::built_in_usb`). The project owner lets the kernel rely on the number of such a
   controller, and on nothing else of it (issue 667).
3. One unit clearly stands before both, as above.

Any other answer, also an unreadable one, means that the disk goes first and USB stays off with
U10. So does a USB controller behind a bridge.

The kernel asks the ports again before each new entry of the disk or USB. When a port no longer
checks, both lose their entries and bus mastering, and neither starts again before a restart of
the computer. The log then says `IOMMU:DISK:PORTS:LOST` and `USB:STOPPED:0000000000000017`. A
disk goes on when USB never relied on the ports in this start.

| Machine | Disk | USB |
|---|---|---|
| No IOMMU | Works, not contained. The kernel accepts only the emulated controller there | Off |
| IOMMU, both on bus 0 | Contained | Works |
| Intel IOMMU, disk behind ports that check, USB built into an Intel computer | Contained | Works |
| Intel IOMMU, any other case with a bridge or with two units | Contained | Off, U10 |
| AMD IOMMU, one of them behind a bridge | Contained | Off, U10 |
| IOMMU that the kernel cannot use | Refused, `NVME_ISOLATION` | Off |

The native adapter holds the real lease and its opaque DMA grants. Its private
domain constructor derives the requester from that lease, checks live pinned
ownership, installs actual translation tables, waits for hardware completion
and checks translation-enable readback. The xHCI bus-master write additionally
compares the controller requester with that domain. No userspace endpoint,
integer or firmware-table flag independently grants DMA authority.

## Memory, interrupts and lifetime

Initialization runs on the bootstrap processor with interrupts disabled, before
the scheduler and application services. The order is:

1. Every other USB controller loses bus mastering.
2. The firmware gives the controller away and its interrupts for it go off, read back.
   Firmware that does not answer in one second keeps it, and there is no USB.
3. The controller stops. Bus mastering goes off, read back.
4. The Intel unit starts with every device refused. Old fault records are cleared first.
5. Protected memory ranges of the firmware go off, and the kernel waits for that.
6. The controller gets its entry: first the half without the present bit, then the other
   half, then both caches are emptied.
7. The controller is reset, and then gets bus mastering.

The time of step 2 and 3 is on the serial line (`HANDOVER:MS:`). An emulated controller
has no firmware owner, so no case in QEMU covers step 2; the tests of the driver do. No
case covers step 5.

The unit and its devices are separate: a device is added while translation is on. Two
kernel-owned pages hold the root table and one context for all buses. An entry that is not
in use refuses its device without a record, so that another device cannot fill the record
of a fault. A bus gets its own context, with every device refused, when its first device
is added. Each device has three or four pages of tables; three levels are used where the
unit has both. Every table and every page must lie below the address width of the
computer. At most 256 DMA pages in sixteen ranges are mapped from IOVA `0x100000`;
duplicate physical pages and out-of-profile requests are rejected. The driver gets two
ranges: one that the controller only reads, and one that it also writes (`written` in
`drivers/xhci/src/controller.rs`). DMA pinning prevents ordinary free, reallocation, user
aliases and executable aliases while the lease is live.

Register mappings are supervisor-only, uncached and non-executable. Table
updates use bounded scratch mappings, verified `CLFLUSH` support and fences;
the QEMU profile does not advertise coherent translation-table walks. Native
activation uses legacy root/context structures, completed global context-cache
and IOTLB invalidations, and translation-enable readback. Invalidation requests
require and use read/write draining. The corresponding register fields and
ordering requirements are specified by Intel (2022, §§ 3.4.2, 6.5, 6.7, 11.4).
Requests that a device translated itself, and its requests for a translation, are refused
by the type of the entry (§ 9.3).

PCI INTx, MSI, MSI-X, xHCI interrupt generation and remapper fault interrupts stay
masked; the 100 Hz timer polls the controller. No interrupt of a device has a purpose, so
the kernel lets none through where the unit can refuse them (#1857):

- An Intel unit gets a table for interrupts in which nothing is present, before translation
  goes on. The bit that lets the old form of interrupts pass is never set, and a unit in
  which it is on is refused, at the start and at every later change. The unit forgets
  what it knew of that table through its command queue, which is on for that one command.
- An interrupt that the table refuses counts as a fault of the device that sent it. USB or
  the disk then stops, as after an access outside its pages.
- `IOMMU:INTERRUPTS:CLOSED` says that this is on. `IOMMU:INTERRUPTS:OPEN` says that it is
  not, and why: `HARDWARE` when the unit has no such table or no queue, `FIRMWARE` when the
  firmware does not allow it. Any other failure leaves USB and the disk closed. USB and the
  disk still run in the open state. Until it is closed, USB on a real computer must not be
  presented as safe against a hostile device: a device can send any interrupt, also those
  that the processor does not let the kernel refuse (NMI, SMI, INIT).
- The read-only inventory start (`HW-INV`) shows the answer for a computer on its screen, as
  `HWINV:ACPI:INTERRUPTS=`, without turning anything on ([HARDWARE-TARGETS](../drivers/HARDWARE-TARGETS.md)).
- An AMD unit refuses them in the entry of the device, with the exceptions under *AMD IOMMU*.

The clock of the processor and the messages between processors do not pass the unit. The old
timer chip does on a computer that brings it through its I/O APIC, and that way closes when
the table goes on. The check for
a clock tick comes later in the start, and then the timer of the processor takes over.

`tools/run_nvme.py` has the trial: the emulated disk sends an interrupt that names an entry of
the table, on bus 0 and behind a port, and the kernel closes it. The same trial fails when the
kernel leaves the table out. In another trial two devices without a driver send such
interrupts: repeated ones of one device change nothing for the disk and USB, and one of each
before the kernel looks loses a record, which stops both. When a record is lost before USB or the
disk had its first access to memory, that one still starts. Two more trials only pretend, in
the kernel of the trial: firmware that forbids the table leaves the interrupts open and the
devices running, and a queue that does not answer in time leaves both devices closed. QEMU 8.2 and 11.2 let the old form pass whatever the kernel sets,
so no trial shows that half for Intel. On AMD the disk sends an ordinary interrupt, an NMI, an INIT
and one of the old controller, all in that form. The unit of QEMU refuses each because of the
entry of the disk. It keeps no record of that, so the disk goes on and the trial reads the
refusals from the trace of QEMU. With the interrupt bits of the entry off, the same trial
fails. An SMI is not tried. On one physical computer the first look at the disk reported `IOMMU:INTERRUPTS:CLOSED`; no refused interrupt was tried there.

A domain immutably borrows its lease, preventing lease mutation through safe
Rust while translation remains associated with it. Successful termination
halts xHCI, clears and verifies PCI bus mastering, removes the context and waits
for global invalidation. Tables and DMA pages remain retained until the VM
exits. Failed initialization or teardown never returns those pages to the
allocator, disables the IOMMU or retries uncertain hardware state.

## What this does not stop

- Before step 4 only the device itself says that it stopped and that its bus mastering is
  off. From step 4 on the unit enforces it.
- The unit trusts the address in a request. A device behind a bridge that lies can use the
  address of another device with an entry, unless the ports above it check. The kernel turns
  that on above the NVMe disk only. A device behind another port, without an entry of its own,
  can still use the address of the disk or of USB.
- A built-in USB controller that has itself been taken over can use the address of the disk.
- The kernel does not watch the ports between two entries. A port that loses the check is found
  at the next start of the disk or USB, and not before.
- Requests from one device to the registers of another need not pass the unit.
- Devices that fill the fault records can make USB and the disk stop. That is the safe side.
  A refused interrupt also takes a record, so a device that the firmware left with its
  interrupts on can do this without any wrong intent.
- From power-on until the unit is on, a device can send any interrupt, and so can a device
  behind a unit that the kernel does not turn on.
- On an Intel unit that reports `IOMMU:INTERRUPTS:OPEN` a device can still send interrupts of
  its choice, because those writes do not pass the tables (#1857).
- The first device turns the unit on and every other device behind it then loses memory. USB
  checks first that the picture does not need that unit (U3). The disk does not check it.

## AMD IOMMU

The same domain interface has an AMD form (`kernel/src/m2/iommu/amd.rs`). The firmware
names one kind: with an `IVRS` table next to the `DMAR` table there is no unit at all.
The device needs exactly one IOMMU that covers it, and the ID of its requests must be
its own and shared with no other source (`crates/boot-protocol/src/ivrs.rs`).

- The table has an entry for every ID, 65,536 in all, and each is valid from the start and
  refuses memory. It needs 2 MiB in one piece. The loader reserves that, only on a computer
  with an `IVRS` table, and gives the kernel the address and the last bus of root bus 0
  (`crates/boot-protocol/src/pci_root.rs`). Without that memory there is no unit.
- The picture of the screen may not need memory through the unit (U3), as with Intel. Every
  display is behind the one unit. Only USB checks this; the disk does not. Interrupts of a
  function end at its entry, except those of the interrupt controllers and timers that the
  firmware lists. A request for system management mode (SMI) also passes, because an entry
  cannot stop it. Only the SMI filter of the IOMMU can; it stays on when the firmware
  turned it on, and this driver does not set it up itself.
- An IOMMU that already runs, that lets a range of memory through untranslated, or whose
  control register has a bit this driver does not know, is refused; nothing is taken over.
  Bit 41 is known: newer hardware sets it at reset, and it only drops messages of a
  function that stays off. Bits 18 to 21 are read-only and ignored. The driver turns the
  log of the SMI filter off, because its events would count as faults of the device.
- Traffic through a HyperTransport tunnel is translated too when the firmware asks for it.
  When it does not ask, the driver does not check whether there is such a tunnel.
- The registers may lie only where the memory map lists reserved or device memory, or
  nothing, and outside every configuration space of PCI. An address in memory, and so in
  the kernel, is refused before anything is mapped (`Discovery::place_units`).
- Memory that the firmware reserves for a device (an IVMD block) is refused for every
  device, also when the block names another one: with such a block there is no unit.
- Each change invalidates the entries and everything else, and waits until the hardware
  has stored a new number in a page of the kernel.
- The first event stays in the log. A full log, or an event other than a page fault,
  fails the transfer.
- For a page that is not there the hardware does not say whether the access was a read
  or a write, and QEMU never says it. `amd-fault` therefore shows a refused access at the
  right address and an unchanged guard page, not that the access was a write.

Every constant in `amd.rs` and `ivrs.rs` was compared with revision 3.11 (April 2026) of
document 48882; the result is in #886. No case covers a full event
log, an SMI, the exclusion range, the direction of a fault, a picture that needs the unit (U3), or a disk
on bus 0 beside USB behind a bridge (U10).

A dishonest device behind a bridge can use the ID of an interrupt controller or timer. It then
reaches no memory, but its interrupts pass. That must be solved before a physical controller.

QEMU 11.2 stops a device behind a bridge at its own entry, but it records the fault with bus 0
(seen by hand in `amd-port` and `amd-switch`: ID 0 in place of 0x100 and 0x300; no case checks
that). So no case can show that the kernel gives such a fault to the right device. For the disk
behind a bridge only an orderly stop is tested.

Not covered: several IOMMUs, a fault of a device behind a bridge, interrupt remapping, use of
memory that the firmware reserves for a device, and a physical AMD computer. QEMU has no SMI
filter and never sets bit 41, so only checks at build time cover those two.

## Acceptance and evidence limits

The dedicated runner `tools/run_xhci.py` defines separate cases:

- `fault`: the event page of the controller is a guard page that the IOMMU does not
  map. The oracle requires a refused access with the matching requester and address;
  every guard byte must remain unchanged after quiescence.
- `readonly`: the event page is one that the controller may only read. This case uses
  tables of four levels, `fault` those of three.
- `port` and `switch`: `fault` with the controller behind a root port, and behind a root
  port and a switch. The record must name the controller on its own bus.
- `amd-port` and `amd-switch`: the same behind an AMD IOMMU. The controller reports that it was
  stopped and the guard page is unchanged. The kernel has no record of the fault for it; see
  above.
- `old-bridge`, `amd-old-bridge` and `beside`: behind a bridge to the older PCI, with each
  IOMMU, and beside another function of the same device. No controller has bus mastering.
  They give one reason, so they do not show which check refused.
- `no-dmar`: without an IOMMU no controller has bus mastering.
- `amd-fault` and `amd-readonly`: the first two cases on the AMD IOMMU. They need
  QEMU 11 or later. QEMU 8.2 logs other addresses, and without `dma-remap=on` the
  emulated IOMMU lets every device through.

The working path behind both kinds of IOMMU is `reports`, `amd-reports` and, behind a root
port, `amd-port-reports` in `tools/run_usb_hid.py`. In `neighbour` and `amd-neighbour`,
another device behind the same unit writes to memory while USB works. The same write arrives before translation is on.
`native-xhci.yml` runs all cases, with one image for each kernel feature.

Every case with an IOMMU first gives the controller registers over the interrupt controller,
over PCI configuration space and over another device. The driver must refuse all three before
it maps or writes them; then the case goes on with the real address.

Each case must pass its own native serial/exit oracle. Host parser tests and
cross-compilation do not substitute for these runs. The default smoke oracle
retains its existing unavailable-DMA markers. Executed results and exact source
identity belong in the checkpoint evidence, not in claims of general hardware
support. Missing DMAR, malformed inventory and failed hardware transitions are
failures, not a request to bypass isolation.

## References

Intel Corporation. (2022, June). *Intel virtualization technology for directed
I/O architecture specification* (Revision 4.0, Order No. D51397-015).
https://cdrdv2-public.intel.com/671081/vt-directed-io-spec.pdf

QEMU Project. (2025a). *hw/i386/acpi-build.c* (Version 10.0.0) [Source code].
https://github.com/qemu/qemu/blob/v10.0.0/hw/i386/acpi-build.c

QEMU Project. (2025b). *Intel VT-d device implementation and register definitions*
(Version 10.0.0) [Source code].
https://github.com/qemu/qemu/blob/v10.0.0/hw/i386/intel_iommu.c
https://github.com/qemu/qemu/blob/v10.0.0/hw/i386/intel_iommu_internal.h

The reviewed Intel PDF has SHA-256
`e55c50169100cb9a13b719349204c6da92e9d3e75cb24f9e4a23097516b11784`.
