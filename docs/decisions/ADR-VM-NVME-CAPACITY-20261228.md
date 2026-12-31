# ADR-VM-NVME-CAPACITY-20261228 — Exact 32 GiB NVMe fixture

**Status:** Proposed for disposable QEMU fixtures; native acceptance pending. Physical use remains held. The fixture conditions (exact sizes, virtual selectors, synthetic name) are replaced by [ADR-NVME-ANY-PLACE-20261231](ADR-NVME-ANY-PLACE-20261231.md); the verification reads remain.

## Context

The R127 installation observation on source `8cf0e924f2` stopped at `M1:FAIL:NVME_START` before target acceptance. Two independent synthetic-device predicates exclude its 67,108,864-sector namespace: initial discovery in `kernel/src/m2/nvme.rs` and installed startup in `kernel/src/m2/m3/volume_nvme.rs`. Queue creation alone does not establish that either predicate accepted the device.

The 32 GiB VM-FR profile in `docs/FULL-TEST-RELEASE.md` specifies virtio-blk. It does not establish NVMe acceptance or physical-device support. This record defines a separate, exact NVMe fixture candidate within the existing VM-only disk-layout contract of ADR-DISK-LAYOUT-20261222.

**Decision:** Extend the existing synthetic `native-window-session-net` NVMe route, including its inherited product profiles, to accept exactly 67,108,864 sectors of 512 bytes. Initial discovery retains its existing 131,072- and 524,288-sector fixtures. Installed startup retains 524,288 sectors and additionally accepts 67,108,864; it does not newly accept the smaller initial-discovery fixture.

All other admission conditions remain: unique discovery, skipped-bridge refusal, the existing virtual topology and endpoint selectors, namespace, sector size, write-protection checks, synthetic name, and recorded disk identity, geometry and data range. Reset closure, pinned DMA ownership, installed-token handling, capability enforcement and write authorization remain unchanged. No general capacity threshold or alternate storage implementation is introduced.

## Evidence boundary

PCI IDs, topology and the synthetic name are fixture selectors, not physical-device authentication or a DMA security boundary. This NVMe route has no IOMMU containment. Its pinned pages and close/reset conditions remain necessary; the fixture extension grants no physical access or hardware-release approval.

Host regressions execute the actual admission predicates, with PCI access stubbed, and cover the exact new capacity, adjacent refusals, preserved smaller-size behavior, namespace, sector size, write protection, empty data, rejected routes and recorded GPT identity. They cannot establish controller execution or safe hardware DMA.

Acceptance additionally requires a source-bound disposable TEST installation and independent starts without the medium, with cold saves and the existing outside-region, identity, authorization and durability oracles. Existing deadlines and blank-volume verification remain intact. Passing admission alone establishes neither mount-time compliance nor full VM-FR, installed authentication, arbitrary capacities or physical acceptance. The virtio 32 GiB timeout remains a separate result.

## Bounded target verification reads

Accepting the namespace does not make installation meet its existing deadline. R131 on source `2352f118751fa4684f4733c950f3cabb0ca6b28bed881cd5dd30ae5cc82aced0` reached the accepted target but timed out in STEP1 after 300 seconds, with no target writes. It is not installation acceptance.

The follow-up implementation uses the existing broker read limit as an advisory in the installer's private bootstrap word 464. Only the exact value 8192 selects two-page target reads; zero and every other value retain 4096-byte reads. The advisory grants no capability, scope or mapping. The block broker continues to validate each request against its admitted device and pinned DMA resources.

`ReadOnlyTarget::read_limit()` defaults to 4096. Classification caps bulk target reads at 8192, uses the larger request only when the backend supports it and enough sectors remain, and keeps shorter requests within the original 4096-byte limit. Every required byte and final tail remains checked with sentinel fill and exact completion lengths. Expected-copy comparisons still use the original chunks. Reads stop at the existing complete-copy firmware boundaries, so batching does not read a region the previous classifier deliberately skipped. A read failure remains terminal; there is no smaller-read retry that could hide it. Medium reads and target writes retain `CHUNK = 8` sectors.

Host regressions compare both read limits on blank, interrupted and unexpected content, including differences in the second page, incomplete reads, tails, cancellation and a complete old firmware copy whose boundary splits a bulk request. The latter is also tested with firmware reads refused. Producer/consumer tests exercise the actual advisory expressions with stubbed device access; they do not prove native authorization. The classifier scratch grows by one page even for default reads. The retained x86 installer ELF has an 18,296-byte local `run` frame including pushes, which is not a maximum call-chain measurement or ARM runtime evidence.

The frozen follow-up source is `76f095f60071d5e469624d0175e782eaaddfbe248c704fd243030d1f684a69ba` at code commit `f74839f50cacf52f27592ab724199a95d6ab9f00`. A fresh source-bound native installation under the original deadline, independent starts and cold-save oracles remains required. No throughput improvement, 32 GiB installation or full VM-FR acceptance is claimed by the host tests.

**Rollback:** Remove the new exact-capacity alternative from both predicates together, preserving their earlier fixture sets, other admission checks and retained evidence. The read-batching change can independently return to the default 4096-byte target reads; neither change introduces an on-disk format migration.
