# ADR-VM-NVME-CAPACITY-20261228 — Exact 32 GiB NVMe fixture

**Status:** Proposed for disposable QEMU fixtures; native acceptance pending. Physical use remains held.

## Context

The R127 installation observation on source `8cf0e924f2` stopped at `M1:FAIL:NVME_START` before target acceptance. Two independent synthetic-device predicates exclude its 67,108,864-sector namespace: initial discovery in `kernel/src/m2/nvme.rs` and installed startup in `kernel/src/m2/m3/volume_nvme.rs`. Queue creation alone does not establish that either predicate accepted the device.

The 32 GiB VM-FR profile in `docs/FULL-TEST-RELEASE.md` specifies virtio-blk. It does not establish NVMe acceptance or physical-device support. This record defines a separate, exact NVMe fixture candidate within the existing VM-only disk-layout contract of ADR-DISK-LAYOUT-20261222.

**Decision:** Extend the existing synthetic `native-window-session-net` NVMe route, including its inherited product profiles, to accept exactly 67,108,864 sectors of 512 bytes. Initial discovery retains its existing 131,072- and 524,288-sector fixtures. Installed startup retains 524,288 sectors and additionally accepts 67,108,864; it does not newly accept the smaller initial-discovery fixture.

All other admission conditions remain: unique discovery, skipped-bridge refusal, the existing virtual topology and endpoint selectors, namespace, sector size, write-protection checks, synthetic name, and recorded disk identity, geometry and data range. Reset closure, pinned DMA ownership, installed-token handling, capability enforcement and write authorization remain unchanged. No general capacity threshold or alternate storage implementation is introduced.

## Evidence boundary

PCI IDs, topology and the synthetic name are fixture selectors, not physical-device authentication or a DMA security boundary. This NVMe route has no IOMMU containment. Its pinned pages and close/reset conditions remain necessary; the fixture extension grants no physical access or hardware-release approval.

Host regressions execute the actual admission predicates, with PCI access stubbed, and cover the exact new capacity, adjacent refusals, preserved smaller-size behavior, namespace, sector size, write protection, empty data, rejected routes and recorded GPT identity. They cannot establish controller execution or safe hardware DMA.

Acceptance additionally requires a source-bound disposable TEST installation and independent starts without the medium, with cold saves and the existing outside-region, identity, authorization and durability oracles. Existing deadlines and blank-volume verification remain intact. Passing admission alone establishes neither mount-time compliance nor full VM-FR, installed authentication, arbitrary capacities or physical acceptance. The virtio 32 GiB timeout remains a separate result.

**Rollback:** Remove the new exact-capacity alternative from both predicates together, preserving their earlier fixture sets, other admission checks and retained evidence. No on-disk format migration is introduced.
