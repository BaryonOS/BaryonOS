# ADR-AHCI-FIRMWARE-METADATA-20261228 — Optional firmware BAR5 metadata

**Status:** Proposed, 28 December 2026.

This decision covers the UEFI loader and the stable BootInfo page. It provides no kernel device access.

## Context

The AHCI driver requires the complete, device-bound BAR5 extent. A PCI BAR address or MCFG configuration window alone cannot establish that extent. UEFI PCI I/O provides a firmware resource description, but the result must remain optional and must not grant authority to access a controller.

**Decision:**

Reserve bytes 656..688 of the stable BootInfo page for one 32-byte `ABR1` record. Bytes 640..656 remain reserved for the volume UUID. The SMP legacy wire has no record. The loader zeroes the BootInfo page before filling extensions. Exactly 32 zero bytes mean absence; a malformed nonzero record is invalid.

The record uses little-endian integers. Offsets in this layout are relative to byte 656.

| Bytes | Field |
| --- | --- |
| 0..4 | ASCII `ABR1` |
| 4..6 | PCI segment, u16 |
| 6 | PCI bus, u8 |
| 7 | PCI device/function: device in the high five bits, function in the low three |
| 8..10 | Vendor ID, u16 |
| 10..12 | Device ID, u16 |
| 12..16 | Reserved, zero |
| 16..24 | BAR5 base in PCI bus addresses, u64 |
| 24..32 | Exact BAR5 length in bytes, u64 |

The producer uses `GetBarAttributes(5)` on the same live PCI I/O instance used to obtain the function location and type-zero AHCI configuration. Memory decoding must already be enabled. It validates BAR width relationships, rejects an upper BAR half or unsupported BAR5 encoding, compares the descriptor base with configuration, and rechecks the protocol instance, location and configuration before recording it. More than one AHCI candidate, failed observations or an unsupported resource form produce absence.

The supported resource list is exactly one QWORD memory descriptor followed by an End Tag. The 48-byte list uses descriptor tag `0x8a`, payload length 43, 32-bit granularity, non-cacheable attributes and zero translation. Supported consumer flags are zero or fixed consumer `0x0d`; only the write-status bit is accepted in the memory-specific flags. A nonzero End Tag checksum must validate. The extent is computed from the declared length with checked arithmetic, never from an alignment mask. The parser accepts an inclusive maximum matching that extent, or the explicitly supported EDK II alignment-mask form with zero flags. A sub-4-KiB extent with a 4095 alignment mask also requires a 4-KiB-aligned base. The base is nonzero, the length is a power of two of at least 512 bytes, the base is aligned to that length, and the exclusive end is at most 2^32.

Only `EFI_SUCCESS` with a nonnull resource buffer transfers pool ownership. The loader copies the supported description and calls `FreePool` on every such result, including parse rejection. Error status never permits reading or freeing the returned pointer because firmware may already have released a nonnull result. Failed `FreePool` prevents publication. Handle-buffer ownership follows the same success-only rule, with checked slice arithmetic and alignment.

The record is an observation, with identity host translation for its supported descriptor subset. It grants no MMIO mapping, PCI configuration writes, controller reset, DMA, storage target selection or installation authority. A future consumer must independently bind the function to its current inventory, validate configuration and ownership, prove resource bounds and host translation, and obtain an authorised mapping before use. This decision adds no such consumer.

## Verification and limits

Host checks cover round trips, zero absence, malformed and ambiguous descriptors, arithmetic and alignment limits, configuration rejection and success-only firmware allocation ownership. The loader module is compiled unchanged in the host ownership harness. The legacy wire remains separately checked.

The source-bound QEMU observation at the pre-integration commit confirms the record at kernel entry against QMP for one ICH9 AHCI controller, and confirms zero absence with two controllers. This demonstrates firmware metadata handoff only. After integration with main, a fresh ordinary signed-desktop release check also passed on Q35 KVM with the current source hash. The current release check did not repeat the debugger metadata observation. Host tests alone do not establish native acceptance.

No kernel mapping, SATA disk access, physical firmware compatibility or physical installation acceptance follows from this record. Unsupported firmware resource descriptions remain absent. Physical execution holds are unchanged.

## Consequences

The kernel can ignore this optional record. Future supported descriptor forms or a kernel consumer require their own bounded implementation and validation. Removing the producer restores absence without changing the existing boot fields.

**Rollback:**
 Remove the producer and public parser module together with their dedicated tests; leave the zeroed optional bytes uninterpreted.

## Primary references

- UEFI Forum, [UEFI Specification 2.10 Errata A](https://uefi.org/sites/default/files/resources/UEFI_Spec_2_10_A_Aug8.pdf), PCI I/O GetBarAttributes and resource descriptor tables 14.37–14.38.
- TianoCore EDK II, [PciBusDxe/PciIo.c](https://github.com/tianocore/edk2/blob/master/MdeModulePkg/Bus/Pci/PciBusDxe/PciIo.c), GetBarAttributes resource ownership and alignment representation, consulted 28 December 2026.
- TianoCore EDK II, [PciBusDxe/PciEnumeratorSupport.c](https://github.com/tianocore/edk2/blob/master/MdeModulePkg/Bus/Pci/PciBusDxe/PciEnumeratorSupport.c), Mem32 sub-page alignment handling, consulted 28 December 2026.
