# Primary sources and independent-OS examples

**Checked:** 4 December 2026. A linked landing page is a discovery route;
the applicable revision and exact device must still be recorded in a
[device dossier](README.md#device-dossier-fill-this-before-implementation).
Source code, specifications and firmware have different licences and update
cadences. Do not copy text or implementation into BaryonOS on the strength of
this index alone.

## Source priority and access

1. Device-specific vendor programming manual and errata for the selected ID.
2. Normative bus/class specification and its applicable revision.
3. Manufacturer-maintained reference code and firmware manifest/licence.
4. Other OS drivers as examples of sequencing and failure handling.
5. Community guides, including OSDev, only as navigation or explanation.

The public [PCI-SIG catalogue](https://pcisig.com/specifications) identifies
current revisions, but the complete PCI Express Base document may require
membership or purchase. Do not substitute a guessed register definition for
an inaccessible specification. Vendor portals can also mix public and
restricted documents; record the actual document URL, revision and access.

## Core primary catalogue

| Publisher and document | Use | Access/version note |
| --- | --- | --- |
| [UEFI Forum, UEFI Specification 2.11](https://uefi.org/specs/UEFI/2.11/) | Boot services, memory map, GOP, PCI and device-path handoff. | Public HTML; 2.11 is the version checked here. |
| [UEFI Forum, ACPI Specification 6.6](https://uefi.org/specs/ACPI/6.6/) | Device discovery, power, battery and thermal interfaces. | Public HTML; 6.6 is the version checked here. |
| [PCI-SIG, PCI Express Base](https://pcisig.com/specification-overview/pci-express-base) and [Code/ID Assignment catalogue](https://pcisig.com/specifications) | Configuration, capabilities, class IDs and transport. | Base revision 7.1 and Code/ID revision 1.20 are listed in the 2026 catalogue; full-text access is not assumed. |
| [Intel, xHCI 1.2c](https://cdrdv2-public.intel.com/868295/xHCI__Rev1.2c.pdf) | USB host-controller registers and transfer rings. | Public PDF; October 2025 revision cited by the current project architecture. |
| [USB-IF, document library](https://www.usb.org/documents) | USB base, HID, Audio, Mass Storage and other class specifications. | Select exact revision and class; the library changes over time. |
| [NVM Express, NVMe specification set](https://nvmexpress.org/specifications/) | Base, NVM command set, PCIe transport and management. | 2.4 set ratified July 2026; choose all applicable parts. |
| [Intel, AHCI 1.3.1](https://www.intel.com/content/www/us/en/io/serial-ata/ahci.html) | SATA host-controller register interface. | Public Intel specification landing page. |
| [Intel, High Definition Audio 1.0a](https://www.intel.com/content/dam/www/public/us/en/documents/product-specifications/high-definition-audio-specification.pdf) | HDA controller/codec protocol. | Public PDF; board routing remains device-specific. |
| [Intel, Ethernet controller datasheets](https://www.intel.com/content/www/us/en/support/articles/000093196/ethernet-products.html) | Register-level NIC information. | Select exact product and errata; index last reviewed 2025-02-27. |
| [IEEE 802.11 working group](https://ieee802.org/11/) and [Bluetooth SIG Core 6.2](https://www.bluetooth.com/specifications/specs/core-specification-6-2/) | Wireless MAC/protocol and Bluetooth host/controller layers. | Public standards do not specify every chipset's registers or firmware. |
| [Trusted Computing Group, TPM 2.0 Library](https://www.trustedcomputinggroup.org/resources/documents/tpm-library-specification) | TPM command structures and semantics. | Version 185 listed for March 2026; pair with platform/transport spec. |
| [Intel, 64/IA-32 SDM](https://www.intel.com/content/www/us/en/developer/articles/technical/intel-sdm.html) | x86 CPU, memory, interrupts and system programming. | CPU manual, not a peripheral driver library. |
| [AMD, AMD64 Architecture Programmer's Manual volume 2](https://docs.amd.com/v/u/en-US/24593_3.44_APM_Vol2) and [IOMMU specification](https://docs.amd.com/v/u/en-US/48882_3.10_PUB) | AMD CPU system programming and device DMA translation. | Public AMD document identifiers 24593 and 48882; select a revision for the target platform. |

GPU-specific AMD, NVIDIA and Intel links and their limitations are in
[GPU.md](GPU.md).

## Rust and microkernel reference projects

| Project/source | Relevant pattern | Transfer limit |
| --- | --- | --- |
| [Redox Book: user space](https://github.com/redox-os/book/blob/master/src/user-space.md) and [driver sources](https://gitlab.redox-os.org/redox-os/drivers) | Device services, scheme boundary, Rust driver examples for storage, networking, USB and virtual graphics. | Redox schemes, process model and hardware access are not BaryonOS APIs. Review individual file licences and source revision. |
| [seL4 Microkit manual](https://docs.sel4.systems/projects/microkit/manual/2.4.0/microkit_user_manual.pdf) | Capability/I/O address-space design and IOMMU-backed device isolation. | seL4 APIs and proofs do not transfer to BaryonOS. |
| [Genode components](https://genode.org/documentation/components) and [DDE Kit API](https://genode.org/documentation/api/dde_kit_index) | User-level drivers and a Linux-driver adaptation environment. | A DDE is substantial compatibility work, not a small generic trait or a ready AMD 3D solution. |
| [Theseus design](https://github.com/theseus-os/Theseus/blob/theseus_main/book/src/design/design.md) | Rust OS component ideas. | Its address-space/isolation model differs from a process-isolated microkernel. |
| [Asterinas OSTD soundness model](https://asterinas.github.io/book/ostd/soundness/what-soundness-means.html) | Safe Rust driver abstractions over a reviewed unsafe base. | Drivers execute under a different kernel model. |
| [Hubris](https://github.com/oxidecomputer/hubris) | Small isolated driver tasks for embedded devices. | Embedded MPU hardware and device inventory are not a desktop PC driver catalogue. |

## Reusable Rust pieces: evaluate per device

[`virtio-drivers`](https://docs.rs/virtio-drivers/latest/virtio_drivers/) is
`no_std` guest-device code that needs a HAL for DMA and address translation;
it is not a physical AMD/NVIDIA/Intel driver. BaryonOS already has VirtIO
block, network and RNG transports, so compare before importing a second one.
[`xhci`](https://docs.rs/xhci/latest/xhci/) provides registers and context/ring
types for writing a host controller, not a complete USB stack.
[`usb-device`](https://docs.rs/usb-device/latest/usb_device/) is device-side,
not a PC host controller. [`smoltcp`](https://docs.rs/smoltcp/latest/smoltcp/)
is a `no_std` network protocol stack, not a NIC driver; BaryonOS already uses
it in its network service. [`pc-keyboard`](https://docs.rs/pc-keyboard/latest/pc_keyboard/)
and [`hidparser`](https://docs.rs/hidparser/latest/hidparser/) decode input
formats but do not perform controller I/O. Review exact crate version,
licence, maintenance, `unsafe` and `no_std` feature selection before use.

## Keeping this knowledge current

For a selected device, pin source document revisions, upstream repository
commits or release tags, firmware hashes/licences and tested hardware IDs in
its dossier. Recheck upstream errata and security fixes when updating a
driver. “Latest stable” means a **reviewed and tested compatible set** of
driver, firmware, kernel interface and device revision; an automatic newest
download cannot establish that compatibility. Preserve old known-good
versions and a rollback route. Mark unreachable or undocumented sources as
unknown rather than inferring support from a vendor's marketing page.
