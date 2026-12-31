# ADR-DISK-LAYOUT-20261222 — One disk with three partitions, found by the firmware

**Status:** Accepted by Builder on 22 December 2026 for virtual machines. The loader and the kernel parts are built and have run in QEMU on disposable images; the installer follows (issue 1623).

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
2. **Three answers.** The record in the BootInfo page (offset 480, 56 bytes) says that the store is on a separate drive, or gives both ranges with the size of the disk and its place on the PCI bus, or says that the layout is rejected. The answer "separate drive" makes the kernel use absolute sectors of the disk at PCI address 00:05.0. The loader therefore gives it only when the store lies outside every partition and the firmware shows no partition on the disk of the store or on the disk at 00:05.0. Doubt is always a rejection. An absent record means separate drives, because older loaders and test loaders leave the bytes zero.
3. **Rejected means no volume and no write to a disk.** The kernel grants no sector, so nothing is read, written or formatted. The loader does not install or erase a recovery image either. The selected release or recovery image still starts when its signature and version are accepted, and the version floor in the firmware and the TPM can still change.
4. **The kernel checks again.** Ranges that overlap, reach one of the two copies of the partition table, are too short, or belong to another device or a disk of another size than the one it drives are rejected. After a reset of the device, the kernel uses it again only with the same size and features.
5. **What is formatted.** At the first save, the volume service formats a range in which its first four sectors and every sector that it uses are zero. On an installed disk that range is the data partition; the confirmed installation, which wrote the partition with this type, is the request for it. With separate drives it is the whole disk at 00:05.0, and there is no such request: a blank disk at that address is formatted.
6. **A false table runs no other code.** The store is verified by signature. The volume has no keys and no authentication yet, so a changed table can show another or an older volume, and whoever can write to the disk can read and change the documents.
7. **A volume with a used head is refused.** The first four sectors of the range hold no data of a volume. When one of them is not zero, the volume service refuses the range, also when it finds a valid copy of its own table, because a partition table may have come later. Every request then gets the answer that the disk holds other data; the file list shows this and is never empty. When one of the four sectors cannot be read, every request gets the answer that reading failed, and an update on trial is not confirmed in that start. A disk that gives no answer at all is a failed volume, not a refused one. Nothing is written, and there is no function yet that makes such a volume usable again.

## Limits

- Connecting all drives lets the firmware look at each of them. Some firmware then repairs a damaged copy of a partition table by itself; the loader cannot prevent that.
- Only the disk at PCI address 00:05.0 works, because the kernel drives no other one. It must be a virtual disk that is itself a PCI function on the first bus, with 512-byte sectors. Drivers for real disks, sectors of 4,096 bytes and firmware without partition information are open.
- With two installed disks in one computer, the loader takes the first store that the firmware offers. When that is not the disk it was read from, the layout is rejected.
- No second operating system on the disk and no change of size of a partition.
- How an interrupted installation is recognised and continued is not decided. The installer writes the table last, so an interrupted disk has none.
- The write right of the installer is not designed yet.

**Rollback:** Revert the loader and kernel parts together. Separate drives keep working with either version; a disk that was installed with this layout then does not open its volume.

## Amendment of 24 December 2026: size of the update store

Source: Builder's answer on [issue #1755](https://github.com/BaryonOS/BaryonOS/issues/1755#issuecomment-8028175208). It replaces the size of the update store in the table under Layout.

The update store has 196,672 sectors of 512 bytes instead of 196,652, because it now has layout version 3 with the magic `BOSSLOT1`. Rounded up to 1 MiB, the partition keeps its size, and the data volume keeps its place. Every range in the store now starts and ends on 4,096 bytes, so on a disk that our installer made, a power cut during a write to one range does not reach its neighbour when the disk writes 4,096 bytes at a time. This follows from the layout; no power cut was tried on a disk with blocks of 4,096 bytes. The loader also accepts a store that starts at another sector, from sector 34 on, and there it does not hold. The reason and the other numbers are in the amendment of the same date in ADR-B03-RECOVERY-SLOTS-20261222.

A disk that was installed with the older store does not start with the new loader. The installer recognises only its own layout of the store, so it also refuses such a disk as not empty, even when that installation never ran. The disk must be erased with another tool first. No release with the older store was published. Disks with logical sectors of 4,096 bytes stay unsupported.

## Amendment of 31 December 2026: size of the update store

The update store has 196,680 sectors of 512 bytes, because layout version 4 adds one block of 4,096 bytes for the request for a recovery start (amendment of the same date in ADR-B03-RECOVERY-SLOTS-20261222). Rounded up to 1 MiB, the partition keeps its size, and the data volume keeps its place.

## Amendment of 31 December 2026: record of the accepted licence

Source: Builder's six conditions on [issue #1255](https://github.com/BaryonOS/BaryonOS/issues/1255#issuecomment-8254023486), and the [other place](https://github.com/BaryonOS/BaryonOS/issues/1255#issuecomment-8256759524) that a later installation beside another system asks for (#2460).

The installer shows the whole licence before it shows a disk, and the person accepts or declines. The first sector behind the store, in the same partition, names the text that was accepted. Its place follows from the size of the store, so it moves when the store grows. The other sectors up to the end of the partition stay zero, and so do sectors 34 to 2047 of the disk: that space belongs to no partition, and on a disk with another system it is not ours. On the installation medium the record is absent.

The sector holds:

| Bytes | Content |
|---|---|
| 0–15 | `BARYON-LICENCE-1` |
| 16–31 | version of the text, padded with zero bytes |
| 32–63 | SHA-256 of the text |
| 64–511 | zero |

1. **It names a text, not a person.** The record has no date, name, account or number of the computer. The version and the hash come from the same constant as the text on the screen, and the installer has no way to the write right that does not pass Accept.
2. **Before the table.** The record is part of the copy: the installer clears an older one together with the older copy, writes the new one behind the store, flushes it, and compares it with the disk before it writes the table. The new table therefore never stands without the new record, also after a power cut. During a repeated installation the older record is gone before the older table is.
3. **A repeated installation.** On a disk that this installer completed and that never started, the older copy may be of any version, and the older record with it, or absent. The installer does not read either; it recognises such a disk by its table and token. Anything in the space before the firmware volume makes the disk not empty, and it is refused.
4. **No start reads it.** The loader and the kernel do not look at the sector, and the system does not refuse to start without it. It is no proof of who accepted, and whoever can write to the disk can change it.

The text itself is the draft of the public preview licence. The final text is a decision of the project owner; it gets a new version and hash, and the layout stays.

## Amendment of 31 December 2026: the format of a disk that is kept

[ADR-KEPT-DISK-FORMAT-20261231](ADR-KEPT-DISK-FORMAT-20261231.md) replaces the size of the store with 786,752 sectors (layout version 5, partition of 385 MiB), so that an image may have 64 MiB. The data partition starts at 450 MiB and the smallest disk grows to about 515 MiB. The first block behind the store holds the accepted licence. Not built yet. The format stays fit for a later installation beside another system ([#2460](https://github.com/BaryonOS/BaryonOS/issues/2460)).
