# ADR-NVME-READ-PAIR-20261228 — Bounded paired metadata reads

**Status:** Proposed. Native evidence concerns disposable QEMU TEST images, not physical hardware or full release acceptance.

**Decision:** Extend the existing scoped block ABI with an exact 8192-byte NVMe READ. Keep the existing WRITE and virtio limits at 4096 bytes. No new syscall, block authority, scope, IPC envelope or userspace DMA mapping is introduced.

The native adapter reserves two adjacent kernel frames for Data and ReadTail before allocating the other five required frames. Kept remains separate. All seven frames remain reserved through controller errors, resets and shutdown until restart. The mapped driver validates the CPU and device addresses, adjacency and non-overlap. This bounds requested DMA; it provides no IOMMU containment of a malicious controller.

The kernel validates every output page before copying. An unaligned 8192-byte userspace output can span three pages; each must belong to the caller and be user-accessible and writable. Ticket binding, capacity checks, deadlines and reset accounting remain mandatory.

Startup word 464 of the window volume service is a batching hint. A value of 8192 opts that instance into paired reads only when the running NVMe namespace has 512-byte logical sectors. Zero, older manifests, virtio and 4096-byte namespaces retain 4096-byte batches. The hint confers no authority. Scope selection retains it when replacing the service's initial handle. No error-code fallback guesses whether an older kernel supports larger reads.

The SDK emits only complete 8192-byte batches; shorter remainders use at most 4096 bytes. The volume Disk trait reports the available batch size, with a compatible 4096-byte default. On an eligible disk, the v7 page reader reads its two existing adjacent copies together, then applies the existing integrity, volume identity, generation and copy-selection checks to each copy before use. A combined I/O failure discards the scratch data and uses the existing individual-copy retries. Other errors remain terminal. Writes and durability barriers are unchanged.

Host tests cover allocation exhaustion and fragmentation, three-page output denial, request limits, short remainders and equivalent page recovery. Native gates cover virtual 512/4096-byte namespaces, paired output canaries, reset and refusals. Ordinary product installation and cold reopening provide separate consumer evidence. Static stack reports retain their indirect-call and recursion limitations. No wall-clock speedup, physical-device compatibility or full recovery acceptance follows from a lower request count alone.

**Rollback:** Stop advertising paired reads and use the original 4096-byte batches. The on-disk format and stored data are unchanged; both metadata copies must still be read and validated. Preserve the existing controller shutdown and DMA-page retention contract.
