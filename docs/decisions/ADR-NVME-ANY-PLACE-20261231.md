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

The hold goes in a change of its own. The project owner approves it for one named disk, and it counts first for a trial image of one computer. Required before that, each shown in a virtual machine where it can be:

1. An IOMMU contains the disk. Without one the disk stays closed; today a virtual machine without one is accepted.
2. Every port on bus 0 that is not above the disk is closed, and the ports above it check numbers. The first part exists since 31 December 2026 ("The other ports" in ADR-NVME-IOMMU-20261230). When the ports above the disk do not check, only USB stays off today.
3. Memory that the firmware reserved for another device behind the same unit has an agreed answer: see "Memory that the firmware reserved for USB" in ADR-NVME-IOMMU-20261230. It exists since 31 December 2026, for the built-in USB controller only.
4. The picture does not need the unit of the disk, or the disk stays closed. This check exists since 31 December 2026.
5. An orderly shutdown of the controller at power-off and restart, with a report when it fails.
6. Time limits that fit real controllers.
7. The trials with a SATA disk beside the target, which exist since this change, also with a copy of an installed disk on SATA and for an update.
8. A read-only inventory of that computer that gives the same answer as the rules above, and shows that its SATA controller hides no NVMe disk.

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

Host tests cover the choice for every kind of neighbour, another root, a bridge of another kind and failed reads. `run_disk_layouts.py` starts the signed desktop from an NVMe disk in slot 9 and behind a port; `nvme-held` clears the hypervisor bit and finds in a trace of QEMU that nothing reached the controller after the services of the firmware ended. `run_installer_service.py` installs on a controller with other identification numbers in slot 7, behind a port in slot 12, and on a disk of 300 MiB and 4 KiB. In every start of that run a SATA disk stands beside the target, larger and empty or with foreign bytes; the log of its writes and flushes stays empty from the firmware to the end of the start. That log does not record reads, so this does not show that the disk got no request at all. All of it is emulated; no physical controller was used.

**Rollback:** Revert the change as a whole. Disks that were installed at another place then no longer start. No stored data changes form.
