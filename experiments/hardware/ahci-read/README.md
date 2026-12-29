# AHCI read descriptors

The `command` API constructs owned bytes only. It never accesses registers,
changes input buffers, maps memory or grants device/DMA access. Its caller must
independently own the exact PCI function/ECAM/BAR mapping and exclusive pinned
DMA aperture. Numeric containment, firmware windows and RAM bounds do not prove
those rights. Command-list and received-FIS memory must be disjoint from table
and data ranges, and all memory retained until DMA has stopped.

Only IDENTIFY DEVICE and READ DMA EXT are supported: W=0, one PRDT, at most
4096 bytes. Geometry exposes sector count and logical size only. Missing/invalid
IDENTIFY word 106 is deliberately refused instead of assuming legacy 512-byte sectors.
ATAPI, non-LBA48, unsupported sizes and malformed checksummed responses are
refused. Serial, model and firmware fields are never returned.

The ignored Linux-host Rust qtest uses a new Q35 virtual machine with its sole ICH9 AHCI
at 00:1f.2, CPU stopped, no network/host devices and a fresh synthetic eight MiB
disk. BAR5 sizing occurs with decoding disabled. Dedicated guest RAM pages at
0x100000–0x103fff hold command list, received FIS, table and data. The host submits
API-built descriptors and checks IDENTIFY, first/last sector and 4096-byte transfer,
exact PRDBC, taskfile/HBA/FIS status, expected bytes and the untouched buffer tail.
After killing and waiting for QEMU, the entire disk is compared with the original.
Both protocol and command waits are bounded. Artifacts remain in build/ahci-read.

From repository root, using Rust 1.100.0 and local QEMU:

```sh
export CARGO_TARGET_DIR="$PWD/build/ahci-read-target"
cargo +1.100.0 test --locked --offline -p baryon-os-ahci
AHCI_TEST_QEMU=/path/to/qemu-system-x86_64 cargo +1.100.0 test --locked --offline -p baryon-os-ahci --test qemu -- --ignored --nocapture
```

The runtime test passed with 512-byte logical sectors on QEMU 10.2.1 and 11.2.0.
QEMU 11.2.0 ide-hd refuses 4096:
its required discard granularity must both be 512 and a multiple of logical size.
4096-byte logical-sector execution is therefore **NOT RUN**; host parser/encoding
tests cover that geometry. The synthetic backend is writable because ide-hd
refuses a read-only node. Only read opcodes are issued; full comparison detects
any disk change.

This is host-prepared descriptor execution in a virtual HBA, **not** a native
guest driver, Baryon OS boot, IOMMU enforcement, hardware compatibility or physical
authorization. P3 remains held.

Sources consulted:

- [Intel AHCI 1.3.1](https://www.intel.com/content/dam/www/public/us/en/documents/technical-specifications/serial-ata-ahci-spec-rev1-3-1.pdf), sections 4.2.2–4.2.3: header/table layout, PRDT direction, alignment and byte counts; CFIS is Register H2D.
- [T13/1699-D ATA8-ACS rev4a, 21 May 2007 (draft mirror)](https://crs.s3lab.io/cs4348/2024/fall/_static/read/hardware/ATA8-ACS.pdf), sections 7.16/7.25: IDENTIFY and READ DMA EXT. Maximum words 100–103 is 0000_FFFF_FFFF_FFFFh; zero command count is never emitted.

- [Serial ATA revision 2.5 Gold](https://sata-io.org/system/files/specifications/SerialATA_Revision_2_5_Gold.pdf), section 10.3.4: Register H2D FIS layout and command/address/count fields.


## Controller-local read engine

`reader::Reader` consumes an independently authorized `Access` adapter owning
the exact function/BAR and four pinned pages. Entry pages must be unreachable
by prior DMA, including stale descriptors, or independently quarantined.
`Refused` guarantees only no new mutation; it does not quiesce prior state.

Preflight checks firmware ownership, BME off and every implemented port's
engines/CI/SACT stopped. The selected port must be connected and active. For the
specified cold reset state, FIS reception precedes bounded validation of actual
ATA readiness; ST and commands follow only then. `identify` establishes geometry;
`read` validates requests before DMA and checks status, FIS and exact PRDBC.
A fixed 4096-byte staging buffer preserves caller output on incomplete loads.

`finish` stops ST/CR then FRE/FR, disables BME, and rechecks PCI decoding, GHC
and empty CI/SACT before returning the adapter. Errors retain ownership. Drop
intentionally retains an unfinished adapter; recovery/poweroff belongs to the
platform owner. The 1024-poll budget bounds callback attempts, not physical time;
callbacks must themselves be bounded and provide full DMA ordering. Hardware
timing, kernel call-stack integration and IOMMU enforcement remain unverified.

The Linux qtest also exercises cold reader startup, first/last/eight-sector reads,
invalid-request pool/output preservation and quiescence. An active second port
must be refused before BME or pool mutation. Independent fixture power ownership
allows VM teardown even with a retained adapter. This remains host execution
against a virtual HBA, not native guest or physical acceptance; P3 HOLD remains.

The qtest socket uses Linux procfs to keep its address short; the fixture is
compiled only on Linux. No macOS, BSD or Windows qtest support is claimed.
