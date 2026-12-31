# ADR-NVME-IOMMU-20261230 — The NVMe disk reaches only its own memory

**Status:** Proposed for virtual machines. A physical disk remains held, and nothing here was tried on hardware.

## Context

The kernel used one IOMMU for one device, the USB controller. An IOMMU refuses every device without an entry, so USB stayed off (U10) on a computer whose NVMe disk could stand behind the same unit, and the disk itself worked without containment.

**Decision:** The kernel starts a unit once, with every device refused, and then adds devices: the USB controller, the NVMe disk, or both in either order. Each has its own tables, its own domain number and its own record of faults.

- The disk reads its submission queues, writes its completion queues, and reads and writes one data page and one list page. There is no pass-through and no identity map.
- A device stays refused until the kernel has seen it stop, and gets its pages just before bus mastering goes on. The disk loses them at a stop, a restart and a close, and gets them back at a restart only when the unit recorded no fault.
- An access outside these pages, or a fault that the kernel cannot assign to a device, closes the disk until the computer restarts. The kernel looks at each step, before it accepts a result, and at every tick while the disk has nothing to do.
- A command that the unit does not confirm in time, or a failure while a device is added, ends the use of the whole unit until the computer restarts. Every device gets that answer, also one that is added later. The kernel still tries to take pages away; a later success does not take the failure back.
- An IOMMU that the kernel cannot use stops the disk (`NVME_ISOLATION`). There is no fallback to a disk without containment.
- Without an IOMMU the disk works as before, because the kernel accepts only the emulated controller. This exception must go before the kernel accepts a physical controller.

## Limits

- Two devices share a unit only on bus 0. Behind a bridge one device could use the name of another. The kernel now lets each port above the disk check the names (ACS Source Validation) before the disk gets its first entry, reads the setting back, and asks again before each new entry, until a port no longer checks. That is reported once, and the ports then count as not checking until the computer restarts. Nothing depends on the answer yet: the disk goes first and USB stays off with U10, whether or not the ports check.
- For that check the kernel maps one page of extended configuration space for each port, and no page of another device. The page must be named by one MCFG region of segment 0 and lie outside the memory that the kernel uses, the fixed devices below 4 GiB and the registers of an IOMMU. Firmware may list it as reserved. The device number and the buses in it must equal those of the usual access before the kernel writes. Without such a page nothing is written.
- The kernel uses one unit. When the disk and USB have different ones, the disk goes first and USB stays off with U10.
- On AMD the disk must be on bus 0.
- On Intel the unit refuses every interrupt of the disk when it can (#1857). A unit that cannot, or that the firmware excludes from it, leaves them open and the start reports `IOMMU:INTERRUPTS:OPEN`: a hostile disk can then send interrupts of its choice.
- The first device turns the unit on, and every other device behind it then loses memory. USB checks that the picture does not need that unit; the disk does not. That check must come before a physical controller.
- Before the kernel opens a physical disk, every port on bus 0 with a device behind it must pass one check of its access control: the setting is written, read back, and read again after a reset. A port where that fails counts as unknown, and the disk stays closed. This is a requirement for a physical disk only. The kernel does it for the ports above the disk, not yet for the other ones, and does not yet refuse the disk for it.
- The record of a fault can appear later than the result of the same request. The result then gets through, and the next look closes the disk.
- Power-off and restart of the computer do not close the disk first.
- A unit is used up when its start fails; the kernel never tries again before a restart.
- A fault record that is lost or unclear, or a command without an answer, closes both devices, so one bad device can stop the other one. It cannot read or change its memory.
- An Intel unit does not record what a device without an entry does.
- An AMD unit does. A device that goes on after the firmware, such as a network card, can fill the record of events, and that closes the system disk. The device entry may have a bit that keeps such a device out of the record; QEMU cannot show its effect, so it is not used yet.
- The containment is about memory. A disk can still return wrong data.

## Evidence

`tools/run_nvme.py` runs the disk and USB together on bus 0, behind the Intel and the AMD IOMMU of QEMU 11.2. USB starts first beside a disk with 512-byte sectors and second beside one with 4,096-byte sectors. The disk reads and writes outside its pages: memory of the kernel, a page of USB, its own read-only page and an address without a page. Each time it is stopped, the guarded page stays unchanged, it does not start again, and the keyboard works. The entry is absent before the first start, during a restart, after an orderly stop and after a fault. That the unit enforces an absent entry is shown with bus mastering on; after an orderly stop only the entry itself is read. In four more cases the disk starts well and only the second page of a later read is not its own; the record of the unit alone then closes it, before any restart. In four cases the kernel stops waiting for a command of the disk while USB works: the disk, USB and a third device are then refused, although the unit answers the next command. Behind a root port the kernel reports that the port checks, that a port without ACS does not, and that a setting was lost before a restart; the disk goes on in all three. QEMU keeps these settings and does not act on them, so no trial shows that a false name is stopped. No trial has a fault while the installed disk has nothing to do, and none has two units. `tools/run_xhci.py` and `tools/run_usb_hid.py` cover USB on the same code. The code comparison with the specifications is in the module comments.

This replaces, for the NVMe route, the sentence "This NVMe route has no IOMMU containment" of ADR-VM-NVME-CAPACITY-20261228. Its other conditions remain.

**Rollback:** Revert the change as a whole. USB then stays off beside an NVMe disk again, and the disk has no containment. No stored data changes form.
