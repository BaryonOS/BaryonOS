# Device families beyond graphics

**Research scope:** conventional x86-64/UEFI desktops and laptops, with QEMU
as the first test platform. The following is a **source map**, not a list of
implemented BaryonOS drivers or a claim that one standard covers every device.
Read the current [hardware targets](../drivers/HARDWARE-TARGETS.md) for project
status and the [dossier template](README.md#device-dossier-fill-this-before-implementation)
before working on a selected model.

| Family and boundary | Starting primary source | What remains device-specific |
| --- | --- | --- |
| CPU and interrupts | [Intel 64/IA-32 SDM](https://www.intel.com/content/www/us/en/developer/articles/technical/intel-sdm.html) and [AMD64 Architecture Programmer's Manual, volume 2](https://docs.amd.com/v/u/en-US/24593_3.44_APM_Vol2) | Kernel CPU features, APIC, topology, microcode and platform errata; a separate "RAM driver" is not the normal abstraction. |
| UEFI boot and basic display | [UEFI 2.11](https://uefi.org/specs/UEFI/2.11/) | Firmware mode and framebuffer details, ownership at `ExitBootServices`, actual display capability. |
| PCI/PCIe discovery | [PCI-SIG Base Specification](https://pcisig.com/specification-overview/pci-express-base) and [Code and ID Assignment catalogue](https://pcisig.com/specifications) (revision 1.20 listed in 2026) | Exact BDF/vendor/device/subsystem/revision, BARs, MSI/MSI-X, ECAM/bridges, errata; full Base text may require membership or purchase. |
| ACPI platform, battery, fan and thermal | [UEFI Forum ACPI 6.6](https://uefi.org/specs/ACPI/6.6/) | Firmware tables/methods, embedded controller and board-specific sensors or fan controls. Standard ACPI methods do not imply every fan exposes a safe writable control. |
| IOMMU and DMA | [Intel VT-d specification](https://www.intel.com/content/www/us/en/content-details/774206/intel-virtualization-technology-for-directed-i-o-architecture-specification.html) and [AMD I/O Virtualization Technology specification](https://docs.amd.com/v/u/en-US/48882_3.10_PUB) | Platform IOMMU discovery, device groups, DMA address width, isolation policy and fault handling. A CPU page table does not constrain device DMA. |
| NVMe over PCIe | [NVMe 2.4 specification set](https://nvmexpress.org/specifications/) | Controller capabilities, namespaces, queue depth, interrupts, power states and firmware revision. The Base, NVM command set and PCIe transport are separate documents. |
| SATA/AHCI | [Intel AHCI 1.3.1](https://www.intel.com/content/www/us/en/io/serial-ata/ahci.html) | Controller PCI identity, port topology, DMA descriptors, command timeout and drive error behaviour. |
| USB host and hubs | [Intel xHCI 1.2c](https://cdrdv2-public.intel.com/868295/xHCI__Rev1.2c.pdf) and [USB-IF document library](https://www.usb.org/documents) | Controller revision, port power/reset, device enumeration, transfer rings and hub topology. USB hub class support is distinct from an xHCI host driver. |
| USB keyboard, mouse and touch input | [USB HID class](https://www.usb.org/document-library/device-class-definition-hid-111) and [HID Usage Tables](https://www.usb.org/documents) | Report descriptors and quirks; laptop touchpads may use I2C-HID, USB or vendor protocols. Decoding HID alone does not operate a USB controller. |
| Ethernet NIC | [Intel Ethernet datasheet index](https://www.intel.com/content/www/us/en/support/articles/000093196/ethernet-products.html) and [IEEE 802.3](https://www.ieee802.org/3/) | Exact controller/PHY, DMA rings, link negotiation, EEPROM and errata. A TCP/IP stack is not a NIC driver. |
| Wi-Fi | [IEEE 802.11 working-group standards](https://ieee802.org/11/) | Chipset bus protocol, radio firmware, regulatory domain, authentication integration, power and roaming; 802.11 does not specify a vendor's PCI register interface. |
| Bluetooth | [Bluetooth Core 6.2](https://www.bluetooth.com/specifications/specs/core-specification-6-2/) | USB/UART controller transport, vendor firmware, pairing and radio policy; profile support is a separate software layer. |
| Onboard audio | [Intel High Definition Audio 1.0a](https://www.intel.com/content/dam/www/public/us/en/documents/product-specifications/high-definition-audio-specification.pdf) | Codec topology, pin configuration, DMA/interrupts, amplifier and board routing. USB audio uses a separate [USB Audio class specification](https://www.usb.org/documents). |
| TPM 2.0 | [TCG TPM 2.0 Library v185](https://www.trustedcomputinggroup.org/resources/documents/tpm-library-specification) and [TCG ACPI specification](https://www.trustedcomputinggroup.org/resources/documents/tcg-acpi-specification) | CRB/FIFO transport, firmware table, localities, command bounds and device provisioning; do not infer security from mere discovery. |
| Displays/monitors | [UEFI GOP and EDID protocols](https://uefi.org/specs/UEFI/2.11/12_Protocols_Console_Support.html) | Monitor EDID, connector and link training through the GPU/display driver. A monitor normally does not require an independent BaryonOS driver. |
| RAM modules and storage media | [UEFI memory map](https://uefi.org/specs/UEFI/2.11/07_Services_Boot_Services.html) and selected controller specification | The memory manager handles RAM; firmware normally trains DIMMs. SSD access uses the controller protocol (NVMe/AHCI/USB), with vendor features evaluated separately. |
| Cameras, printers and other USB peripherals | [USB-IF class specification library](https://www.usb.org/documents) | Identify the exact class/subclass/protocol first (for example UVC or printing), then vendor extensions, privacy permissions, bandwidth and alternate settings. |

## Practical coverage rule

For each target computer, build an inventory with exact PCI IDs, USB IDs,
ACPI hardware IDs, GPU generation, controller revisions and firmware versions.
Map every enumerated function to one of: supported with tested driver,
standard-class candidate, vendor-specific research, firmware-managed component,
or unknown. Record **which product function is lost** if an item is unsupported;
an unrecognised sensor is different from an unrecognised boot-storage controller.
Names from `pci.ids` or `usb.ids` are discovery aids, not proof of protocol or
driver compatibility. Physical inventory and testing require the project's
separate hardware authorisation process.

## Shared unsafe boundary checklist

- MMIO and port ranges must be derived from a matched device grant, validated
  for length/overflow and mapped with suitable memory attributes.
- DMA buffers need explicit ownership, alignment, address translation, cache
  coherence and IOMMU mapping lifetime. Unmap before reuse; quiesce hardware
  before release.
- Interrupt sources need device binding, bounded acknowledgement and handling
  for shared, stale and lost interrupts. Polling is an explicit fallback, not
  an unbounded busy loop.
- Device-provided lengths, indices, descriptors and firmware metadata are
  untrusted; reject malformed values before dereferencing or allocating.
- Timeouts, reset, hot-unplug and driver crash must revoke authority and leave
  the rest of the OS in a defined state.
- Firmware blobs are separately versioned and licensed. Loading device
  firmware is distinct from flashing persistent firmware; the latter needs a
  separate operation and approval.

The [Linux DMA mapping guide](https://docs.kernel.org/core-api/dma-api-howto.html)
is useful for the address-space distinction, but it does not define BaryonOS
syscalls or authorise copying Linux's API wholesale.
