# Driver development knowledge base

**Research snapshot:** 4 December 2026. **BaryonOS source baseline:**
`9a681be655218ac7cc89c4ff89c2227fb7a0b325`. This directory is a source
guide for future, independently developed BaryonOS drivers. It is not a driver
implementation, a hardware support claim, or a new architecture decision.

## Reading route

1. Read the current [driver architecture](../drivers/DRIVER-ARCHITECTURE.md)
   and [hardware targets](../drivers/HARDWARE-TARGETS.md) for what BaryonOS
   actually implements and plans. These files, not this guide, own project status.
2. Use [device families](DEVICE-FAMILIES.md) to identify the relevant bus,
   device class, normative specification, firmware and likely vendor extension.
3. For a graphics device, read [GPU research](GPU.md) before choosing a vendor
   or generation. ISA manuals and graphics APIs are different from display,
   memory-management and device-initialisation specifications.
4. Open the exact primary document from [sources and examples](SOURCES.md).
   Record its revision, access conditions and applicable device revision.
5. Complete one device dossier below. Only then specify or implement a driver.

The repository's [OS development skill](../../.agents/skills/os-dev/SKILL.md)
provides general OS research practice. This focused folder can later be used
as source material for a driver-development skill; no skill is installed here.

## What “a driver for every component” means

A PC needs support for the **interfaces actually used by its components**, not
one bespoke driver per RAM module, monitor, fan or USB hub. CPUs require kernel
architecture support and platform discovery; ordinary RAM is managed by the
memory subsystem. A monitor normally supplies identification data to a display
driver. A standard USB class can cover many products, while a Wi-Fi chipset or
modern GPU may require a device-specific driver and separately licensed device
firmware. A PCI or USB identifier names a device; it does not supply a driver.

No finite source list can establish support for all hardware. A selected
machine's PCI/USB/ACPI identities, revision, firmware requirements and errata
are needed to turn this guide into an implementable driver dossier. The current
project has not selected or tested a physical reference PC.

## BaryonOS boundary to preserve

The current x86-64/UEFI route has a GOP framebuffer, PS/2 input and QEMU-first
VirtIO drivers. PCI discovery and internal BAR grants exist, but there is no
general userspace MMIO/IRQ/DMA driver service, shared IOMMU resource broker,
dynamic driver loading or general physical-device support. A Rust crate cannot
create those kernel authorities by implementing a trait. A future driver
interface must bind a device identity to explicit rights and revoke them on
failure. Device DMA can bypass CPU page tables; user-process isolation alone
does not contain it. See [the current architecture](../drivers/DRIVER-ARCHITECTURE.md)
and the [seL4 Microkit I/O address-space description](https://docs.sel4.systems/projects/microkit/manual/2.4.0/microkit_user_manual.pdf).

## Device dossier: fill this before implementation

| Field | Required record |
| --- | --- |
| Identity | Exact vendor/device/subsystem IDs, revision, bus path, machine model and whether a shared class standard applies. |
| Goal | Minimum observable function: discovery, read-only probe, boot display, block I/O, network link, audio, modesetting or acceleration. State exclusions. |
| Sources | Normative specification and revision; vendor programming manual, errata, firmware interface and reference code at fixed versions. Mark inaccessible or missing documents. |
| Resources | Configuration registers, BARs or ports, sizes, cache attributes, interrupts, DMA address width/alignment, IOMMU group and clock/reset/power dependencies. |
| Firmware | Device firmware or microcode name, version and supported IDs; provenance, authenticity, redistribution licence, update/rollback method and behaviour when absent. Never conflate this with the OS driver. |
| Trust boundary | Which process may use each resource; buffer ownership, DMA mappings, interrupt acknowledgement, capability revocation and cleanup after crash or hot-unplug. |
| Protocol | Initialisation sequence, feature negotiation, queues/descriptors, ordering, timeouts, resets, suspend/resume and error status. |
| Interface | BaryonOS service contract, versioning, bounded messages, cancellation and effects on existing clients. Avoid copying a Linux ABI by accident. |
| Validation | Spec-conformant negative cases, emulator model and version, independent second model if available, exact physical device and signed evidence when authorised. |
| Exit condition | Observable success, failure and recovery markers; performance budget; evidence level and remaining untested paths. |

## Reusable development sequence

1. Enumerate without enabling bus mastering or writing device registers.
2. Verify identity, resource ranges and the applicable specification/errata.
3. Define the smallest function and its failure states. Keep an existing safe
   fallback, such as GOP for initial display.
4. Review the exact Rust crate or source port for licence, maintenance,
   `no_std` support, unsafe assumptions, DMA ownership and kernel coupling.
5. Design kernel-granted MMIO, interrupt and DMA interfaces before giving a
   driver process direct access. Do not equate physical, CPU virtual and device
   DMA addresses.
6. Exercise malformed descriptors, stale interrupts, timeout, reset, device
   disappearance, memory exhaustion and denied authority. Keep raw logs tied
   to source commit and device identity.
7. Test on disposable QEMU devices first. A host test or simulated controller
   proves neither native runtime nor physical-hardware compatibility.

**Not performed for this knowledge snapshot:** driver coding, builds, emulator
runs, firmware loading, device flashing and physical-machine tests.
