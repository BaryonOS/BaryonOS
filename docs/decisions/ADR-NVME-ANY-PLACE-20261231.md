# ADR-NVME-ANY-PLACE-20261231 — One NVMe disk at any place and of any size, in virtual machines only

**Status:** Proposed for virtual machines. Every physical disk remains held.

## Context

The kernel accepted an NVMe disk only from the emulated controller, in one slot, with three exact sizes and a synthetic serial number. Those values selected a test fixture. They did not protect a real disk, and they hid what a real one needs (#1755).

**Decision:** The product kernel opens one NVMe disk by these rules, and only when it runs in a virtual machine.

- **Hold.** Without the hypervisor bit of the processor the kernel opens no NVMe disk. It maps no register, writes no setting and sends no command, and reports `NVME:HELD:NOT_A_VIRTUAL_MACHINE`. The bit can be forged, and it is also set when a physical disk is passed through to a virtual machine: this is a hold, not a protection.
- **Installed system.** The disk is the one that the loader recorded, at any path from bus 0. Namespace 1, sectors of 512 bytes, the size and the GPT identity must equal the record before the disk is used, and again after each reset.
- **Installation.** The target is the only NVMe controller of PCI segment 0. SATA and every other class never become a target, and are not opened. There is no target, and the start ends, when there is a second NVMe controller, a RAID controller (it can hide disks), a bridge that was not followed, or when the only one belongs to another root than bus 0. The disk that the installation runs from is not a target. A virtual machine with a virtio disk in the slot of the kernel uses that one and no other.
- **Size.** Any size passes the kernel. The installer decides whether it is large enough and blank, and asks the person.
- **Name.** The screen shows the model name of the controller in at most 24 plain characters. The serial number is not logged.

This replaces the fixture conditions of ADR-VM-NVME-CAPACITY-20261228: the exact sizes, the virtual endpoint and topology selectors and the synthetic name. Its part on verification reads remains.

## Before the hold may go

The hold goes in a change of its own. The project owner approves it for one named disk, and it counts first for a trial image of one computer. Required before that, each shown in a virtual machine where it can be. [ADR-TRIAL-COMPUTER-20261231](ADR-TRIAL-COMPUTER-20261231.md) answers them for the trial image, with one exception to item 2:

1. An IOMMU contains the disk. Without one the disk stays closed; today a virtual machine without one is accepted.
2. Every port on bus 0 that is not above the disk is closed, and the ports above it check numbers. The first part exists since 31 December 2026 ("The other ports" in ADR-NVME-IOMMU-20261230). When the ports above the disk do not check, only USB stays off today.
3. Memory that the firmware reserved for another device behind the same unit has an agreed answer: see "Memory that the firmware reserved for USB" in ADR-NVME-IOMMU-20261230. It exists since 31 December 2026, for the built-in USB controller only.
4. The picture does not need the unit of the disk, or the disk stays closed. This check exists since 31 December 2026.
5. An orderly shutdown of the controller at power-off and restart, with a report when it fails. It exists since 31 December 2026: see "Stopping the disk".
6. Time limits that fit real controllers. They exist since 31 December 2026: see "Time limits". Two things are open: one physical disk was started, identified and stopped on 1 January 2027, within these limits, but its reads, writes and a start after a loss of power were not measured, and a disk may need up to 60 s for its first start after a loss of power, where the kernel stops at 30 s. Before the hold goes that is decided, or the disk of that computer reports a shorter time.
7. The trials with a SATA disk beside the target, which exist since this change, also with a copy of an installed disk on SATA and for an update.
8. A read-only inventory of that computer that gives the same answer as the rules above, and shows that its SATA controller hides no NVMe disk.

## A first look at one disk

The kernel feature `native-nvme-look` has no hold. It is a kernel of its own, with no product, service or installer in it, and it answers whether the rules above fit one computer before anything is planned that writes. Building it starts nothing: each start on a physical computer needs the approval of the project owner for that exact image.

- **It sends no command that writes.** The driver is built with `look-only`. Then only two commands can be made, Identify and Get Features, and no queue exists that a read or a write could use. No sector is read. Commands such as Format also go through the queue that does exist, so the missing commands carry this rule, and not the missing queue. This is no promise that the disk cannot change: another device inside the computer that is faulty or hacked can replace a command while the disk fetches it, and that can cost all contents. The kernel cannot exclude that, and the project owner has to know it before the first start.
- **One computer.** The build setting `BARYON_LOOK_TARGET` names the place, the vendor and the device number of the port above the disk, of the disk and of the USB controller. The build refuses without it. When one of them differs the kernel stops before its first change. This guards against a mistake and is no protection: another computer of the same model passes. The medium therefore stays with the one computer and is erased afterwards, and `tools/hw_inventory_image.py --look` gives the image names of its own. The values of a real computer stay out of the repository, its logs and public images. Two builds with another setting differ in those bytes only.
- **Look first.** Step 1 only reads: exactly one NVMe disk and one USB controller, both as in the setting, a unit for the disk, and a picture that does not need that unit. Then the kernel takes USB from the firmware, closes the other ports, sets the port above the disk, gives the disk its own pages, starts it, asks what it is, stops it in order and closes it. A failure after the start of the disk still stops and closes it. Not covered: a failure before that leaves a disk that the firmware switched on as it is, and a fault of the kernel itself only halts, without the notice to the disk. USB gets no entry, so a port that does not check does not end this start.
- **What a person sees.** Each step is on the screen before it begins, with its longest time. The last line is `LOOK:COMPLETE` or `LOOK:STOPPED:STEP=n:` with a code: one of those below, `OTHER_COMPUTER`, `PICTURE`, `NO_CLOCK` or `USB_NOT_RELEASED`. The page stays until the person turns the computer off. The model name and the serial number are not shown.

`tools/run_nvme_look.py` tries it with emulated devices. It cannot show a disk that is silent for a long time, a firmware that keeps USB, or memory that is reserved for USB: host tests and `run_nvme.py` do that, with other builds.

## Stopping the disk

At power-off and at a restart that a person asks for, the kernel first ends every process. Then it ends the queues of the disk, at most one second for each of the two, tells the disk that the power goes off and waits for its answer: 5 seconds, or twice what the disk itself says it needs. Together this takes at most 60 seconds. The notice also goes out when the disk does not answer about its queues or still has a request. The page then says `P0 STOPPING THE DISK` and asks the person to wait two minutes, also at a restart. After the answer it takes the registers and the memory away from the disk. The log says `NVME:STOPPED`, or `NVME:NOT_STOPPED` with the reason.

- Without an answer the computer goes on, and the disk is not reset, because it can still be saving its own tables. What was saved had its flush before; the disk counts a loss of power.
- The USB controller stops too, at most one second, and then loses its access to memory. Before, it lost that access while it still worked.
- A restart after a failure of the kernel does none of this: the kernel can no longer rely on its own state then. The disk sees a loss of power and the USB controller loses its access to memory at once, both as before.

## Time limits

A limit that is too short makes a healthy disk fail. The measure is what the [Datacenter NVMe SSD Specification 2.8](https://www.opencompute.org/wp-content/uploads/2026/12/Datacenter-NVMe-SSD-Specification-v2.8-FINAL.pdf) of the Open Compute Project lets a disk take. That is a demand of large buyers and no promise about a disk for consumers. It makes exceptions: CTO-3 holds for one command at a time on a disk that is ready, and some models may need longer than TTR-1 and TTR-2. Linux waits 30 s for a request.

| Wait | A disk may take | The kernel waits |
|---|---|---|
| Controller becomes ready, or stops | what the controller reports (`CAP.TO`, `CRTO`) | that long, within the whole start |
| One command of the start | 10 s (CTO-1) | 30 s, within the whole start |
| The whole start, also after a reset | 20 s until its contents can be read (TTR-2) | 30 s |
| The start after a loss of power, some models | 60 s (DP-CFG-8 and DP-CFG-9, setting B) | 30 s: too short, see below |
| One read or write | 8 s for each command (CTO-3) | 10 s |
| One flush | 8 s (CTO-3) | 30 s |
| Shutdown | what the controller reports | see "Stopping the disk" |

Before this change a read or write had 5 s and the start after a reset 0.1 s, both taken from the emulated virtio disk. That disk keeps them. A read or write that runs out of time resets the disk; with 0.1 s a disk that needs longer to come back stayed closed until the next start of the computer. A save waits long enough for all its flushes and one slow read or write (`tests/test_volume_flush_limit.py`).

A write of a part of a sector of 4,096 bytes takes up to four commands one after the other, and all of them share the 10 s. One slow command fits, two do not. Then the write fails and the disk is reset.

A controller that needs more than 30 s for its start is refused with `NVME_START_TIME`, also when it reports a longer time. So a healthy disk that needs 60 s after a loss of power does not start the first time. Nothing is written then, and the person sees that the disk did not answer in time.

During a reset the volume service holds its next request back. The apps do not count a reset in their own waiting time: a save that arrives during a long one can end there without a known result. The installer waits 10 s for a busy disk and the update service does not wait, so an installation or an update stops with a failure during a long reset. A power-off waits for the reset too, so together with "Stopping the disk" it can take longer than the minute that the page names.

## When the disk does not start

The start ends with `M1:FAIL:` and a code. The screen gives the code and one sentence in English. The computer then restarts as after any other failure, up to its limit. The codes do not change:

| Code | Meaning |
|---|---|
| `NVME_RECORD` | The loader gave no usable description of the disk |
| `NVME_ROUTE` | The installer found no single NVMe disk that it can reach |
| `NVME_MOVED` | The installed disk is not where the loader read it |
| `NVME_ISOLATION` | The IOMMU cannot keep the disk apart |
| `NVME_OPEN` | The registers of the disk cannot be opened safely |
| `NVME_START_TIME` | The disk did not answer in time |
| `NVME_START_OTHER` | Not the disk that the loader recorded |
| `NVME_START_KIND` | A kind of disk that is not supported |
| `NVME_START` | Any other reason while starting, also lost isolation |

A clock that cannot be used gives `NVME_CLOCK`, and a failed erasure of the installation token `INSTALL_TOKEN:FAIL:`.

## Limits

- Several candidates end the start. The person sees the kernel's page with `NVME_ROUTE`, not a page of the installer.
- Other PCI segments are not seen. A second NVMe disk there, or behind a controller of an unknown kind, is not counted.
- Sectors of 4,096 bytes are refused.
- An Intel SATA controller can hide an NVMe disk behind itself ("remapping"), and only its own registers tell; the Linux driver looks there on every Intel controller that it takes, whatever its class ([`ahci_remap_check`](https://github.com/torvalds/linux/blob/v6.12/drivers/ata/ahci.c)). The kernel does not read those registers, so it does not count such a disk.

## Evidence

Host tests cover the choice for every kind of neighbour, another root, a bridge of another kind and failed reads. `run_disk_layouts.py` starts the signed desktop from an NVMe disk in slot 9 and behind a port; `nvme-held` clears the hypervisor bit and finds in a trace of QEMU that nothing reached the controller after the services of the firmware ended. In `nvme-slow` a request of a save waits 7 s and the save succeeds; with the limit of before it failed. The longer reset has no lasting trial, because QEMU resets its controller at once. `run_installer_service.py` installs on a controller with other identification numbers in slot 7, behind a port in slot 12, and on a disk of 300 MiB and 4 KiB. In every start of that run a SATA disk stands beside the target, larger and empty or with foreign bytes; the log of its writes and flushes stays empty from the firmware to the end of the start. That log does not record reads, so this does not show that the disk got no request at all. All of it is emulated; no physical controller was used.

**Rollback:** Revert the change as a whole. Disks that were installed at another place then no longer start. No stored data changes form.
