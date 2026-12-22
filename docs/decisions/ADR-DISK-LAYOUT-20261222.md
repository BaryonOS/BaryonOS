# ADR-DISK-LAYOUT-20261222 — One disk with three partitions, found by the firmware

**Status:** Accepted by Builder on 22 December 2026 for virtual machines. The loader part is built and tested on the host; the kernel part and the installer follow (issue 1623).

**Decision:** An installed system uses one disk with a GUID partition table and three partitions: the EFI system partition, the update store and the data volume. The firmware reads the table. The loader takes the two ranges from the firmware and hands them to the kernel, which grants its services sectors inside those ranges only.

## Problem

The loader, the update store and the data volume each had a drive of their own in a virtual machine. The kernel used absolute sectors from the start of a drive. On a shared disk the first save would write over the partition table.

## Layout

| Partition | Type | Size |
|---|---|---|
| EFI system partition | `c12a7328-f81f-11d2-ba4b-00a0c93ec93b` | 64 MiB |
| Update store | `631a289b-50fb-4104-9a79-1d4ccc867fd9` | 196,652 sectors of 512 bytes, rounded up to 1 MiB |
| Data volume | `15348463-c8c8-4571-8db1-66969b99edfd` | the rest of the disk, at least 4,096 sectors |

The contents of the store and of the volume do not change; their first sector is the first sector of the partition.

## Rules

1. **Nobody but the firmware parses the table.** The loader finds the store by its content, as before, and takes the range from the partition that the firmware offers for it. The data partition is the only one of its type on the same disk, and the loader itself was read from that disk.
2. **Three answers.** The record in the BootInfo page (offset 480, 56 bytes) says that the store is on a separate drive, or gives both ranges with the size of the disk and its place on the PCI bus, or says that the layout is rejected. A store that lies outside every partition of a partitioned disk is rejected too. Doubt is always a rejection. An absent record means separate drives, because older loaders and test loaders leave the bytes zero.
3. **Rejected means no volume.** The system may start, but no sector is granted, written or formatted.
4. **The kernel checks again.** Ranges that overlap, reach one of the two copies of the partition table, are too short, or belong to another device or a disk of another size than the one it drives are rejected.
5. **Formatting needs the installation.** A blank data partition is formatted at the first save. The confirmed installation, which wrote the partition with this type, is the request for it. A disk without such a partition is never formatted by the release image.
6. **A false table gains nothing.** The store is verified by signature and the volume by its own keys. A changed table can make the system refuse, not run other code or read other data.

## Limits

- One virtual disk that is itself a PCI function on the first bus, with 512-byte sectors only. Drivers for real disks, sectors of 4,096 bytes and firmware without partition information are open.
- With two installed disks in one computer, the loader takes the first store that the firmware offers. When that is not the disk it was read from, the layout is rejected.
- No second operating system on the disk and no change of size of a partition.
- How an interrupted installation is recognised and continued is not decided. The installer writes the table last, so an interrupted disk has none.
- The write right of the installer is not designed yet.

**Rollback:** Revert the loader and kernel parts together. Separate drives keep working with either version; a disk that was installed with this layout then does not open its volume.
