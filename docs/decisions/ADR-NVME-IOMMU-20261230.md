# ADR-NVME-IOMMU-20261230 — The NVMe disk reaches only its own memory

**Status:** Proposed for virtual machines. A physical disk remains held, and nothing here was tried on hardware.

## Context

The kernel used one IOMMU for one device, the USB controller. An IOMMU refuses every device without an entry, so USB stayed off (U10) on a computer whose NVMe disk could stand behind the same unit, and the disk itself worked without containment.

**Decision:** The kernel starts a unit once, with every device refused, and then adds devices: the USB controller, the NVMe disk, or both in either order. Each has its own tables, its own domain number and its own record of faults.

- The disk reads its submission queues, writes its completion queues, and reads and writes one data page and one list page. There is no pass-through and no identity map.
- The access exists only while the driver works. It ends before a stop, a restart, a fault or a close goes on, and comes back at a restart only when the unit recorded no fault.
- An access outside these pages, or a fault that the kernel cannot assign to a device, closes the disk until the computer restarts. The request that was with it gets no result.
- An IOMMU that the kernel cannot use stops the disk (`NVME_ISOLATION`). There is no fallback to a disk without containment.
- Without an IOMMU the disk works as before, because the kernel accepts only the emulated controller. This exception must go before the kernel accepts a physical controller.

## Limits

- Two devices share a unit only on bus 0. Behind a bridge one device could use the name of another, and the kernel cannot reach the registers that turn on the check in the bridge. The disk then goes first and USB stays off with U10. Access to extended configuration space (ECAM) can lift this later.
- On AMD the disk must be on bus 0.
- A unit is used up when its start fails; the kernel never tries again before a restart.
- A fault record that is lost or unclear closes both devices, so one bad device can stop the other one. It cannot read or change its memory.
- An Intel unit does not record what a device without an entry does.
- The containment is about memory. A disk can still return wrong data.

## Evidence

`tools/run_nvme.py` runs the disk and USB together in both starting orders, with 512-byte and 4,096-byte sectors, behind the Intel and the AMD IOMMU of QEMU 11.2. A disk that gets an address outside its pages is stopped, the guarded pages stay unchanged, and it does not start again. The access is absent after a stop, during a restart and after a fault. `tools/run_xhci.py` and `tools/run_usb_hid.py` cover USB on the same code. The code comparison with the specifications is in the module comments.

This replaces, for the NVMe route, the sentence "This NVMe route has no IOMMU containment" of ADR-VM-NVME-CAPACITY-20261228. Its other conditions remain.

**Rollback:** Revert the change as a whole. USB then stays off beside an NVMe disk again, and the disk has no containment. No stored data changes form.
