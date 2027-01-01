# ADR-NVME-IOMMU-20261230 — The NVMe disk reaches only its own memory

**Status:** Proposed for virtual machines. A physical disk remains held. On 1 January 2027 one physical disk was started, identified and stopped behind an IOMMU on one computer; no sector was read or written. Everything else here was tried in virtual machines only.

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

- Two devices share a unit when both are on bus 0. Behind a bridge one device could use the name of another, so then more is needed: see "USB beside a disk behind ports".
- For that check the kernel maps one page of extended configuration space for each port, and no page of another device. The page must be named by one MCFG region of segment 0 and lie outside the memory that the kernel uses, the fixed devices below 4 GiB, the registers of an IOMMU and the address ranges of every device that is on at that moment. Firmware may list it as reserved. The device number and the buses in it must equal those of the usual access before the kernel writes. Without such a page nothing is written.
- The kernel uses one unit. When the disk and USB have different ones, the disk goes first and USB stays off with U10.
- On AMD the disk may be behind a bridge too (#1823). QEMU 11.2 records a fault there with bus 0, so a fault of such a disk is not tested.
- On Intel the unit refuses every interrupt of the disk when it can (#1857). A unit that cannot, or that the firmware excludes from it, leaves them open and the start reports `IOMMU:INTERRUPTS:OPEN`: a hostile disk can then send interrupts of its choice.
- The first device turns the unit on, and every other device behind it then loses memory. Both check first that the picture does not need that unit, and stay off when it does.
- See "The other ports" for devices behind another port. A device on bus 0 itself has no port, so nothing checks its number.
- The record of a fault can appear later than the result of the same request. The result then gets through, and the next look closes the disk.
- At power-off and an ordinary restart the disk is stopped and closed first: see "Stopping the disk" in ADR-NVME-ANY-PLACE-20261231. A restart after a failure does not do that.
- A unit is used up when its start fails; the kernel never tries again before a restart.
- A fault record that is lost or unclear, or a command without an answer, closes both devices, so one bad device can stop the other one. It cannot read or change its memory.
- An Intel unit does not record what a device without an entry does.
- Firmware of an AMD computer can ask that some memory stays reachable, for every device, for one or for a range of devices (the blocks of type 20h to 22h in its IVRS table). The kernel maps none of it. A device that such a block names stays closed, and so does one below a bridge that it names. What the firmware asks for other devices is no reason to refuse: those get no memory at all, and may stop working. A block that is not clear counts as one for every device. All that memory stays out of reach of the kernel's own drivers, whichever device it is for. On Intel a USB controller with such memory opens after the kernel showed that the firmware gave it away; on AMD it stays closed until that check exists there.
- The kernel never writes the exclusion register of an AMD unit, and a unit in which the firmware set it is refused.
- The entry of a refused device tells an AMD unit to record nothing of it either. QEMU 11.2 does not act on that, so no trial shows its effect.
- The containment is about memory. A disk can still return wrong data.

## USB beside a disk behind ports

Added on 31 December 2026. The project owner decided on 30 December 2026 that on an Intel computer the kernel may rely on the USB controller that is built in to use only its own number (issue 667, comment 8235052278). The design and its conditions are in comments 8235318823 and 8236091777.

- USB stays on beside the disk only when every port above the disk checks numbers (ACS Source Validation, turned on and read back), the processor and the USB controller are of Intel, the controller is on bus 0 and either has no PCI Express capability or says that it is integrated, and one unit clearly stands before both. Every other answer, also an unreadable one, is U10: USB off, the disk alone.
- The ports come first. The kernel stops the disk, checks the ports, decides about USB, and only then gives entries. It compares the way to the disk again before the entry of the disk.
- The kernel asks the ports again before each new entry. When one no longer checks, the disk and USB both close until the computer restarts, because nobody can say which of the two sent a request. The log says why. This also holds when USB stopped after it had relied on the ports. A disk goes on when USB never relied on them in this start.
- The controller keeps its own entry with only its own pages. A device on a USB port gets no trust from this.
- Remaining risk, accepted by the project owner: a built-in controller that has itself been taken over can use the number of the disk. The isolation between the two does not hold then.
- A device behind another port on bus 0 is kept away by that port: see "The other ports".
- Between two entries the kernel does not watch the ports above the disk.
- An old PCI card directly on bus 0 would look built in. The kernel cannot tell the difference, and no such place is known on Intel computers with PCI Express.

## The other ports

Added on 31 December 2026. A device behind another port has no entry in the IOMMU, but could use the number of the disk or of USB. The kernel uses nothing behind these ports beside an NVMe disk. So before the first entry it turns bus mastering of every bridge on bus 0 off that is not above the disk, also when nothing is behind it, and reads that back. The Intel datasheet for 12th generation Core processors (volume 2, Command and Status) says that a root port then refuses memory and I/O requests from below, whatever number they carry; interrupt messages are memory writes. Other makers and generations are not checked. The processor still reaches the devices, so a screen on a card there keeps working when the card does not read its picture from memory.

- A bridge that answers and then does not close keeps the disk and USB off in this start. A header of an unknown kind counts as a bridge. A place that answers nothing counts as empty, and the kernel does not look there again.
- Only bus 0 is covered. A computer with a second root bus is not.
- The kernel reads the ports again before each new entry and at every tick. An open one closes the disk and USB until the computer restarts. Both lose their entry at once, before the USB controller itself has stopped. Firmware that turns a port on again, for example after a dock is connected, also closes both.
- The port still passes completions. A device there can send a false one that names the disk. The disk reads its commands and page lists from memory too, so a false completion can replace a command. The worst case is the loss of what is on the disk: another sector is written, or the disk is erased. The disk still reaches only its own pages, so the memory of the system and other devices stay out of reach. This is accepted for a trial on a disk that holds nothing else, and needs an answer before a release.
- A device there does not work in such a start. Reading a register back shows the setting and not what the port does.
- Without an IOMMU the kernel closes nothing.

## Memory that the firmware reserved for USB

Added on 31 December 2026. On an Intel computer the firmware can reserve memory for the USB controller, for a keyboard before the system starts. When that controller can be behind the unit of the disk, the disk was refused. The kernel still maps that memory for nobody. It now accepts the disk when the kernel itself has seen that the controller no longer needs the memory:

- Before the unit is used, the kernel takes the controller over from the firmware, stops it, and turns its bus mastering off. It does this also when USB then stays off for another reason.
- The proof is the ownership register of the controller: the system owns it, the firmware does not, and the interrupts of the firmware are off. Without that register nothing shows it, and the disk stays closed. Firmware that does not answer within a second keeps the controller, and the disk stays closed.
- The controller then either stands still with bus mastering off, or runs in its own entry with only its own pages.
- The kernel reads all of this again before each new entry and at every tick. Only while the controller is being reset its registers are not asked, because some controllers answer nothing then; bus mastering is off at that time, and the kernel reads that and asks the rest before the entry of USB. When it no longer holds, the disk and USB both close until the computer restarts (`USB:TAKEN_BACK`).
- It holds for exactly one function on bus 0 that is a USB 3 controller built into a computer with an Intel processor. A second function with reserved memory behind the same unit, one behind a bridge or on another bus, another maker or another kind of controller is a refusal as before. The other rules for USB beside a disk do not change.
- USB alone follows the same rule: with reserved memory and without the proof it stays off (U7).

Remaining risk: firmware that says that it gave the controller away and still uses it. Its requests then reach no memory, so it can stop USB but not read or change anything through the unit. When USB did not start, a blocked request of its controller is not reported.

- A USB controller that stops answering while the disk relies on it also closes the disk until the computer restarts.
- On real hardware a reset of the controller could clear the ownership register. The kernel then closes both on a healthy computer. This is not verified, and QEMU cannot show it. So the first start on a physical computer that resets USB must print the ownership and the interrupts of the firmware again after the reset, with the disk still held.
- This also holds for USB without a disk, which the hold does not cover. On a computer that reserves such memory, USB needs the same proof, and loses its keyboard when the proof ends. When the proof ends outside a reset, the log gives the ownership register, the interrupts of the firmware and the status. Those tell a cleared register from firmware that came back.

## Evidence

`tools/run_nvme.py` runs the disk and USB together on bus 0, behind the Intel and the AMD IOMMU of QEMU 11.2. USB starts first beside a disk with 512-byte sectors and second beside one with 4,096-byte sectors. The disk reads and writes outside its pages: memory of the kernel, a page of USB, its own read-only page and an address without a page. Each time it is stopped, the guarded page stays unchanged, it does not start again, and the keyboard works. The entry is absent before the first start, during a restart, after an orderly stop and after a fault. That the unit enforces an absent entry is shown with bus mastering on; after an orderly stop only the entry itself is read. In four more cases the disk starts well and only the second page of a later read is not its own; the record of the unit alone then closes it, before any restart. In four cases the kernel stops waiting for a command of the disk while USB works: the disk, USB and a third device are then refused, although the unit answers the next command. Behind a root port that checks, the disk and USB work together in both orders, and a lost setting closes both. USB stays off behind a port without ACS, with a processor of another maker and with the USB controller on a card; the disk goes on, also after a lost setting. Twelve cases have memory reserved for the USB controller. With a good hand-over the disk and USB work in both orders, on bus 0 and behind a port, although the ownership register does not answer during the reset. When the firmware takes the controller back both close, at a restart of the disk, during the reset of the controller and also when the disk has nothing to do; without USB the disk closes when that controller may reach memory again. The disk stays closed, and unchanged, when the firmware does not answer, when the ownership register is absent and with a processor of another maker. QEMU reserves no such memory and its controller has no ownership register: the image of this trial, and no other, adds both, so nothing here shows how real firmware behaves. With an extra port the disk and USB work, and both close when something opens that port again. QEMU has no USB controller of Intel, so the image of this trial, and no other, counts the maker of the emulated one as Intel. For the product rule the accepting case has host tests only, and a host test shows that it refuses the emulated controller. QEMU keeps these settings and does not act on them, so no trial shows that a false name is stopped. No trial has a fault while the installed disk has nothing to do, and none has two units. `tools/run_xhci.py` and `tools/run_usb_hid.py` cover USB on the same code. The code comparison with the specifications is in the module comments.

This replaces, for the NVMe route, the sentence "This NVMe route has no IOMMU containment" of ADR-VM-NVME-CAPACITY-20261228. Its other conditions remain.

**Rollback:** Revert the change as a whole. USB then stays off beside an NVMe disk again, and the disk has no containment. No stored data changes form.
