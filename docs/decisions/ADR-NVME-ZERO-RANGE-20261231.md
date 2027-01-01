# ADR-NVME-ZERO-RANGE-20261231 — Ask the target of an installation whether a range is zero

**Status:** Accepted by the Builder for virtual machines (review of #2515 at `f2e2d4239`, 1 January 2027, an AI reading). Evidence concerns disposable virtual disks only. The hold on physical disks stays.

## Context

Before its first write the installer reads the whole target. That is the only proof that nothing lies between the first and the last MiB, so it stays. A disk with content is refused at its first foreign byte, so only an empty disk is read to the end, in requests of 8 KiB (ADR-NVME-READ-PAIR-20261228).

**Decision:** One call answers whether a range of at most 128 KiB holds only zero. The bytes stay in the kernel.

**Call 0x46 `block_zero`**: capability, first sector within its scope, 0, length in bytes, 0, 0. It gives a ticket as 0x40 does. The poll 0x41 with the 320-byte message gives length 1 and one byte: 1 for "all zero", 0 for "not". A failure is the error of the poll.

- It exists only in an installer start, needs `BLOCK_READ`, and opens no right that the read did not have. Only the NVMe target takes it. The medium and a virtio disk refuse it.
- The length is a multiple of 4 KiB, at most 128 KiB and at most what the controller takes (MDTS). Start page word 480 of the installer gives that limit in bytes; 0 means that there is no such call. The word gives no right.
- The request is not a write. It is bound to its process and object, has the 10 seconds of a read of an NVMe disk, and is dropped at a reset like a read.

**Memory.** In an installer start the disk gets 33 more pages: one with the PRP list, which it can only read, and 32 for data, which it can only write. An IOMMU enforces that where there is one. The addresses in the list never change, and the kernel never reads the list back. An installed system does not take these pages. When the disk closes and its access is gone, the data pages are overwritten.

**A short transfer is never zero.** The kernel fills all 32 pages with 0xff before each request. A disk that reports success and transfers nothing, or leaves out the last page, therefore gives "not".

**Isolation.** The check that the disk stayed within its own memory runs before the request and again before the answer, as for a read.

**The installer.** "Zero" only leaves out the read of that range. Zeros never change the outcome of the examination, also not in a copy that an earlier installation completed. On "not" it reads the range as before, and only those bytes decide. A failed question ends the installation, as a failed read does. Progress and cancel work for each range.

## Limits

- A disk that lies about its contents is not detected, as with a read.
- A controller that takes at most 8 KiB keeps the reads of before.
- The kernel fills and compares up to 128 KiB inside one step, with interrupts off.

## Evidence

Host tests cover the list, the three forms of the second address, MDTS of 0 and of small, large and impossible values, sectors of 512 and 4,096 bytes, one foreign byte at the first, a middle and the last place, both short transfers, a refusal, silence, and a controller that reaches for other memory before the answer. The installer is compared both ways on the same disks: empty, after a power cut at every point of an installation, complete, and with one foreign byte in every 4 KiB of an empty, a half and a complete copy. `run_installer_kernel.py` asks before the process has a right to write: an NVMe target answers for one range and refuses a wrong length, a range past its end and the medium, and a virtio target refuses everything. `run_installer_service.py` requires on an NVMe target that the empty disk was asked in ranges of 128 KiB, which a trace of QEMU shows.

**Measurement**, one installation on an empty virtual disk of 256 MiB, QEMU 8.2.2 without KVM, in cycles of the emulated processor. The kernel counted them in a build only for this; that build is not in the repository.

| Request | Count | Send | Wait for the disk | Answer | Until the next | Longest send | Longest answer | For each MiB |
|---|---|---|---|---|---|---|---|---|
| 8 KiB read, before | 32,768 | 57,287 | 300,519 | 36,152 | 815,147 | 1,020,562 | 6,625,804 | 154,765,667 |
| 128 KiB question, now | 2,048 | 113,653 | 668,789 | 142,448 | 1,936,079 | 611,742 | 943,630 | 22,887,762 |

That is 6.8 times less for each MiB. Sending and answering run with interrupts off. Together they take 2.7 times as long for a request on average, for 16 times as much data. The longest values also contain pauses of the host. Emulation says nothing about the speed of a computer or a physical disk.

**The same with KVM**, QEMU 11.2.0, three installations each, in cycles of the processor (#2515, comment 8278425279). Each cell has the lowest and the highest of the three runs.

| Request | Send | Wait for the disk | Answer | Longest send | Longest answer | For each MiB |
|---|---|---|---|---|---|---|
| 8 KiB read, before | 183,594 to 190,804 | 12,333 to 21,583 | 170,701 to 186,794 | 391,945 to 13,240,646 | 7,574,149 to 8,986,011 | 95,135,901 to 101,750,736 |
| 128 KiB question, now | 189,446 to 192,135 | 92,419 to 107,824 | 179,105 to 186,753 | 375,734 to 508,045 | 455,714 to 8,679,077 | 9,017,477 to 9,289,539 |

That is 10.2 to 11.3 times less for each MiB. One send and one answer, with interrupts off, take about as long as before. Their longest values were 0.5 and 8.7 million cycles, or 0.1 and 2.0 ms at 4.3 GHz. Other work ran on the host; whether its pauses cause the values in the millions was not examined. The disk was a sparse file, so this says nothing about a physical disk.

**Rollback:** Set word 480 to 0. The installer then reads as before. No stored data changes form.
