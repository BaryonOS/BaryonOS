# GPU driver research: AMD, NVIDIA and Intel

**Status:** source map and proposed investigation order, 4 December 2026. No
native AMD, NVIDIA or Intel GPU driver is implemented by this document. The
current BaryonOS graphics baseline is the [UEFI GOP framebuffer](../implementation/GRAPHICS-G0.md),
not accelerated graphics. The native compositor does not receive a raw
framebuffer or DMA grant; see [NATIVE-COMPOSITOR](../implementation/NATIVE-COMPOSITOR.md).

## Separate the layers

| Layer | Information required | GOP provides it? |
| --- | --- | --- |
| Boot scanout | A mode selected before `ExitBootServices`, framebuffer address, pitch and pixel format. | Yes, when firmware exposes a usable mode. |
| Native display | Connector detection, EDID, mode validation, scanout buffers, hotplug and timing. | No runtime modesetting service. |
| GPU kernel/device service | Firmware handoff, VRAM and GPU virtual memory, DMA/IOMMU, queues, command submission, fences, recovery and power. | No. |
| 3D/compute userspace | API implementation, compiler, shader ISA, resource management and submission protocol. | No. |

The [UEFI 2.11 GOP specification](https://uefi.org/specs/UEFI/2.11/12_Protocols_Console_Support.html)
describes the boot graphics contract. It does not imply that every GPU exposes
the desired resolution or that a firmware mode can be changed after boot.
Likewise, a VirtIO-GPU 2D driver and Virgl 3D are separate efforts. The
[QEMU VirtIO-GPU documentation](https://www.qemu.org/docs/master/system/devices/virtio/virtio-gpu.html)
describes both modes and their guest/host requirements. BaryonOS has neither
VirtIO-GPU mode implemented at this snapshot.

## AMD

### Primary source route

| Source | What it provides | Limit for an independent OS |
| --- | --- | --- |
| [AMD GPUOpen GPU architecture programming documentation](https://gpuopen.com/amd-gpu-architecture-programming-documentation/), AMD, accessed 2026-12-04 | Links to RDNA/CDNA ISA PDFs, machine-readable ISA descriptions and an RDNA 3 MES scheduling overview. | The page says the MES document is an overview, not a programming guide. ISA alone does not specify complete display, VRAM, reset or firmware sequencing. |
| [AMD developer documentation catalogue](https://www.amd.com/en/developer/browse-by-resource-type/documentation.html) and [Developer Central](https://www.amd.com/en/developer.html), AMD, accessed 2026-12-04 | Entry points for processor, graphics, accelerator and firmware-adjacent documentation. | A catalogue is not a guarantee of public register-level documentation for every GPU SKU. |
| [Linux `amdgpu` driver documentation](https://docs.kernel.org/gpu/amdgpu/index.html) and [source](https://github.com/torvalds/linux/tree/master/drivers/gpu/drm/amd), Linux kernel project, moving mainline | Reference for IP-block detection, Display Core, firmware, memory and command submission. | It is Linux code with DRM/TTM/KMS and other kernel dependencies, not a BaryonOS driver binary or a complete vendor specification. Pin a kernel tag before studying code. |
| [Mesa RADV](https://docs.mesa3d.org/drivers/radv.html), Mesa project, accessed 2026-12-04 | Open userspace Vulkan implementation for supported AMD GCN/RDNA devices; documents division between kernel-mode driver and userspace driver. | RADV expects Linux `amdgpu`, DRM uAPI and `libdrm`. Its presence does not provide BaryonOS 3D. |
| [AMDVLK discontinuation notice](https://github.com/GPUOpen-Drivers/AMDVLK/discussions/416), AMD GPUOpen-Drivers, 2025-09-15 | AMD says open AMDVLK development ended and RADV is its supported open-source Linux Vulkan route. | Historical AMDVLK source may be research material, not the current maintained route. |

For a selected RDNA target, the GPUOpen catalogue points to the
[RDNA 2 ISA reference](https://gpuopen.com/download/rdna2-shader-instruction-set-architecture.pdf),
[RDNA 3 ISA reference](https://gpuopen.com/download/rdna3-shader-instruction-set-architecture-feb-2023.pdf)
and [RDNA 3 MES overview](https://gpuopen.com/download/micro_engine_scheduler.pdf).
These are useful for shader and scheduling research, not a complete native
display-driver recipe. The PDFs carry AMD's own terms; link to them and review
those terms before using or redistributing material rather than vendoring the
documents into BaryonOS.

Before a native AMD attempt, choose **one exact PCI ID and ASIC/IP generation**.
Record VBIOS/ATOM data, the relevant Display Core generation, connector and
power path, firmware image names and licences, VRAM/GTT layout, reset and
interrupt paths, and whether required register information is publicly
available. Start with a read-only identity and firmware inventory, then a
single-output modeset under a bounded resource grant. Command rings,
scheduling, GPU memory protection and RADV integration are later, distinct
milestones. The [Linux firmware repository's AMD licence](https://gitlab.com/kernel-firmware/linux-firmware/-/blob/main/LICENSE.amdgpu)
must be checked separately from driver source licences. Linux source files
have their own SPDX identifiers; the [Linux licence rules](https://docs.kernel.org/process/license-rules.html)
do not permit treating a whole subtree as uniformly relicensable.

**Open information:** a selected ASIC's complete publicly usable display,
memory-management and firmware protocol documentation; exact redistribution
rights; BaryonOS DMA/IOMMU driver interface; QEMU and physical test targets.

## NVIDIA

| Source | What it provides | Limit for BaryonOS |
| --- | --- | --- |
| [NVIDIA open GPU kernel modules](https://github.com/NVIDIA/open-gpu-kernel-modules), NVIDIA, moving release branch | Linux kernel-mode source, supported GPU IDs and a visible OS-agnostic/Linux-specific split; Turing and later hardware is listed. | The README requires matching GSP firmware and NVIDIA userspace components from the same driver release. It is not a complete open, portable driver stack. |
| [Module licence](https://github.com/NVIDIA/open-gpu-kernel-modules/blob/main/COPYING), NVIDIA | MIT/GPL-2.0 dual-licence terms for the published module source. | Check the exact release and every proposed imported file, dependency and firmware licence. |
| [Mesa NVK](https://docs.mesa3d.org/drivers/nvk.html), Mesa project, accessed 2026-12-04 | Open Vulkan userspace implementation and published hardware/kernel requirements. | NVK requires Linux 6.6 or newer; it cannot be loaded on BaryonOS unchanged. |
| [Nouveau source](https://github.com/torvalds/linux/tree/master/drivers/gpu/drm/nouveau), Linux kernel project | Independently developed Linux kernel driver reference. | Still Linux-coupled; coverage and firmware needs vary by GPU generation. |

The first research question is whether a **specific** NVIDIA GPU can be
initialised with publicly distributable firmware and an independently defined
BaryonOS interface. The open kernel module is useful for studying device
sequences, but its official user stack and firmware coupling make a quick full
3D port unsupported by the sources above. Keep GOP as the display fallback.
Record the exact GPU ID, generation, GSP firmware version, source release and
which essential calls remain in closed userspace components. Do not assume
that Turing-and-newer source coverage applies to older NVIDIA devices.

## Intel

| Source | What it provides | Limit for BaryonOS |
| --- | --- | --- |
| [Intel Graphics Programmer's Reference Manuals](https://www.intel.com/content/www/us/en/docs/graphics-for-linux/developer-reference/1-0/overview.html), Intel, catalogue version 1.0, 2022-04-12 | Generation-specific hardware manuals, including display, media, command streams and the OpRegion route. | Select the manual by exact GPU/platform generation; the catalogue alone is not one universal Intel GPU specification. |
| [Linux i915](https://github.com/torvalds/linux/tree/master/drivers/gpu/drm/i915) and [Xe documentation](https://docs.kernel.org/gpu/xe/index.html), Linux kernel project | Reference implementations for different Intel GPU generations and firmware interfaces. | Both depend on Linux facilities; neither is a BaryonOS driver. |
| [Mesa ANV](https://docs.mesa3d.org/drivers/anv.html), Mesa project, accessed 2026-12-04 | Intel userspace Vulkan driver and runtime dependencies. | Modern platforms can require GuC firmware; ANV is not a display or kernel-mode driver. |

For an Intel target, record the platform and graphics generation, PCI/subsystem
IDs, OpRegion/VBT use, display engine, required GuC/HuC/GSC firmware,
redistribution licence and chosen i915/Xe reference revision. A single
"Intel GPU driver" is too broad a first unit of work. Distinguish integrated
graphics from discrete Arc hardware and modesetting from 3D.

## Proposed GPU investigation order

1. Preserve GOP as a bounded boot/fallback path. Its framebuffer can be
   filled by CPU rendering, but firmware-selected hardware performs scanout.
   This does not promise a refresh rate, multiple monitors or acceleration.
2. In disposable QEMU, study VirtIO-GPU **2D** as a separate virtual-device
   driver; establish display-resource and driver-process boundaries.
3. Choose an exact physical GPU and complete its source/firmware/licence
   dossier. AMD has especially useful public ISA and open reference code,
   but source availability must be checked per selected generation.
4. Specify native display and GPU memory/command interfaces with safe DMA,
   interrupts, reset and revocation. Test negative paths before acceleration.
5. Evaluate userspace 3D (RADV, NVK or ANV) only against an actual BaryonOS
   device-service contract. A Mesa port is not a substitute for that contract.

These are research steps, not an assignment to implement drivers or a claim
that any selected physical GPU is supported.
