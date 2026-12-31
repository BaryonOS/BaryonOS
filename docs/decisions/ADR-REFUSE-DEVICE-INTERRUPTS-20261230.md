# ADR-REFUSE-DEVICE-INTERRUPTS-20261230 — On Intel computers the system may refuse every interrupt from a device

**Status:** Accepted by the project owner on 30 December 2026, under the conditions below. The code is on a branch (#1857) and is not on `main`.

**Decision:** The kernel may turn on interrupt remapping in an Intel IOMMU for one purpose: to refuse all interrupts from the devices behind it. This lifts the earlier hold on activating interrupt remapping for that purpose only. Letting any device interrupt through stays on hold and needs its own design and decision.

## Why

The IOMMU limits which memory a device reaches. A write to the range `0xFEEx_xxxx` is not a memory access but an interrupt, and it does not pass the page tables. Without remapping the device itself chooses the vector and the kind of interrupt. In a start with one processor an unexpected vector no longer ends the system (#1866), but a non-maskable interrupt, a system management interrupt or an INIT from a hostile controller is not covered by that.

The kernel polls every device and gives no device an interrupt, so refusing all of them costs no function of a driver. On AMD the entry of each device already refuses them, with two exceptions: a system management interrupt, which only a filter of the firmware can stop, and the interrupts of an interrupt controller, which are let through.

## Security design

1. **Nothing is present.** The unit gets one table of 256 entries, all absent. The kernel has no function that makes an entry present.
2. **The old form stays blocked.** The control bit that lets interrupts of the compatibility format pass is never set. The firmware can have left it on, so its status bit must read as off before remapping goes on.
3. **Order.** The table is active before translation goes on, and so before a contained device may reach memory. The queue of the unit is used for one command, which empties its cache of entries. The kernel waits for the answer, checks the error bits and turns the queue off.
4. **Only two answers count as "cannot":** the unit does not offer remapping with a queue, or the firmware forbids its use. Then USB and the disk may run as they do today, without this protection. The log says `IOMMU:INTERRUPTS:OPEN`, and the hardware report on the screen gives the reason.
5. **Every other failure keeps the devices closed.** That covers a table, queue, command or readback that fails on a unit that does offer remapping. It also covers a unit that the firmware left in use, with translation, remapping, the queue or the old form on: the kernel does not take it over, as today.
6. **A refused interrupt is a fault of its sender.** The device loses its access to memory, as after an access outside its pages. Without a known sender no other device is blamed. There is one exception: when the fault log of the unit overflows or a record in it cannot be read, that fault can have been of any device, so every contained device loses its access.
7. **It must stay on.** The regular check of the unit covers this bit as well as translation, and that the old form is still off.
8. **A device of ours starts with its own interrupts off.** The interrupt line, MSI and MSI-X are turned off and read back as off before the device gets access to memory. A healthy controller then sends nothing that item 6 would count against it.

## Conditions before it lands

- This record is on `main`.
- #2225 is on `main`; the branch builds on it.
- The trials pass: a message from a device that names an entry of the table is refused and reported; the existing USB, disk and clock cases still pass; refused interrupts from devices that are not ours leave USB and the disk running while no record is lost, and stop both when one is; and a unit without remapping, firmware that forbids it, and a failing command each give the result of items 4 and 5.
- Someone other than the author reads the code independently.

## What this does not allow

- No interrupt from any device is let through.
- It gives no permission for an installation on a physical disk. It applies to virtual machines and to the start that only tries the desktop.
- The holds on AHCI, on Documents and on physical work (P3) do not change.
- Whether a computer that stays open may hold personal data is a separate decision of the project owner. Until then the answer is no.

## Remaining risk

- A computer that cannot refuse interrupts keeps the gap. On such a computer USB and NVMe must not be presented as safe against a hostile device.
- The change is in the start of every Intel computer with such a unit. A mistake can take away USB, the disk or the clock there. If the old clock reaches the processor through the unit, that way closes. The check of #2289 notices missing ticks, and the timer of the processor takes over (#2302).
- Devices behind a unit that the kernel does not turn on are not covered.
- From power-on until the unit is on, every device can still send any interrupt.
- Every refused interrupt takes a record in the fault log, and a unit can have as little as one. A device that is not ours, for example one that the firmware left with its interrupts on, can fill the log and so take away USB and the disk. That is the safe side, and this decision makes it more likely.

## What only a real computer can prove

QEMU lets interrupts of the old form pass, whatever the kernel sets. Item 2 is therefore checked in the source only. The behaviour of real units, of their firmware and of the clock on them is not proven either. No result in an emulator may be presented as evidence for these points.

**Rollback:** Leave the unit's interrupt remapping off, as on `main` today. Nothing is stored on a disk, so no data changes. The gap for hostile devices on Intel is then open again, and the text about USB and NVMe has to say so.
