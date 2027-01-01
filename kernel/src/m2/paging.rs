//! Only 4-KiB leaves, except the block of the sign-in service (`link_block`). Tables are exclusive PageTable(0) allocations, never freed
//! while active. Mapping changes are bootstrap-only until M3 supplies invalidation.
use super::{zero, FRAME_COUNT};
use core::{
    ptr,
    sync::atomic::{compiler_fence, AtomicU64, Ordering},
};
use kernel_core::{Alias, Frames, Owner, PAGE};
const PRESENT: u64 = 1;
const WRITE: u64 = 2;
const USER: u64 = 4;
const NX: u64 = 1 << 63;
/// In a page directory: this entry is a leaf of 2 MiB, not a table.
const LARGE: u64 = 128;
const ADDRESS: u64 = 0x000f_ffff_ffff_f000;
#[cfg(feature = "native-ai-artifact")]
const ARTIFACT_PDPT_INDEX: usize = 2;
/// L01: first VA of the shared artifact window (PDPT entry 2).
#[cfg(feature = "native-ai-artifact")]
pub const ARTIFACT_BASE: u64 = 0x8000_0000;
/// L01: reserved table owner for the shared artifact directory and its PTs; no
/// process slot (asid = slot + 1) and not the kernel (0) can ever equal it.
#[cfg(feature = "native-ai-artifact")]
pub const ARTIFACT_ASID: u16 = u16::MAX;
/// L01: shared directory for one sealed artifact: a PD and the PTs whose
/// leaves are `PRESENT | USER | NX` (no `WRITE`) over `pages`, in order from
/// `ARTIFACT_BASE`. Each frame gets its single RO/NX user alias here, so
/// linking and unlinking never change alias counts (design 4.1).
#[cfg(feature = "native-ai-artifact")]
pub fn build_artifact_tables(
    frames: &mut Frames<FRAME_COUNT>,
    id: u16,
    generation: u32,
    pages: &[u64],
    tables: &mut [u64],
) -> Result<(u64, usize), kernel_core::Error> {
    kernel_core::user::artifact_pages_preflight(frames, id, generation, pages)?;
    let count = 1 + pages.len().div_ceil(512);
    if count > tables.len() || pages.len() > 512 * 512 {
        return Err(kernel_core::Error::Range);
    }
    let mut built = 0;
    let result = (|| {
        for slot in tables.iter_mut().take(count) {
            *slot = frames.allocate(Owner::PageTable(ARTIFACT_ASID), zero_dynamic)?;
            built += 1;
        }
        let pd = tables[0];
        for (i, &pa) in pages.iter().enumerate() {
            let pt = tables[1 + i / 512];
            if i % 512 == 0 {
                write(pd, i / 512, pt | PRESENT | USER | NX);
            }
            frames.map(pa, false, false, true)?;
            write(pt, i % 512, pa | PRESENT | USER | NX);
        }
        Ok(pd)
    })();
    match result {
        Ok(pd) => Ok((pd, count)),
        Err(e) => {
            free_artifact_tables(frames, &tables[..built], pages);
            Err(e)
        }
    }
}
/// L01: flags of the PDPT link and of every shared directory/table entry.
#[cfg(feature = "native-ai-artifact")]
pub const ARTIFACT_LINK_FLAGS: u64 = PRESENT | USER | NX;
/// Hardware-set bits the audits tolerate (K review of #703): Accessed may be
/// set by any user read; Dirty must stay clear because nothing can write.
#[cfg(feature = "native-ai-artifact")]
pub const ACCESSED: u64 = 1 << 5;
#[cfg(feature = "native-ai-artifact")]
pub const DIRTY: u64 = 1 << 6;
/// L01 audit of the shared artifact directory: every used PD and PT entry is
/// exactly `PRESENT | USER | NX` without `WRITE`, every other entry is zero,
/// every table belongs to `ARTIFACT_ASID`, and every artifact frame is sealed
/// with exactly one read-only, non-executable alias (design 4.1). Reads go
/// through the scratch window; it never nests inside a scratch callback.
#[cfg(feature = "native-ai-artifact")]
pub fn audit_artifact_tables(
    frames: &Frames<FRAME_COUNT>,
    id: u16,
    generation: u32,
    tables: &[u64],
    pages: &[u64],
) {
    let used = pages.len().div_ceil(512);
    assert!(!pages.is_empty() && tables.len() == 1 + used);
    let pd = tables[0];
    assert_eq!(frames.owner(pd), Ok(Owner::PageTable(ARTIFACT_ASID)));
    for index in 0..512 {
        let expected = if index < used {
            tables[1 + index] | ARTIFACT_LINK_FLAGS
        } else {
            0
        };
        let entry = read(pd, index);
        assert_eq!(entry & DIRTY, 0, "L01: artifact PD entry dirty");
        assert_eq!(entry & !ACCESSED, expected, "L01: artifact PD entry");
    }
    let sealed = Owner::Artifact {
        id,
        generation,
        sealed: true,
    };
    let alias = kernel_core::Alias {
        writable: 0,
        executable: 0,
        total: 1,
    };
    for (t, &pt) in tables[1..].iter().enumerate() {
        assert_eq!(frames.owner(pt), Ok(Owner::PageTable(ARTIFACT_ASID)));
        for slot in 0..512 {
            let i = t * 512 + slot;
            let Some(&pa) = pages.get(i) else {
                assert_eq!(read(pt, slot), 0, "L01: artifact PT tail");
                continue;
            };
            let leaf = read(pt, slot);
            assert_eq!(leaf & DIRTY, 0, "L01: artifact leaf dirty");
            assert_eq!(
                leaf & !ACCESSED,
                pa | ARTIFACT_LINK_FLAGS,
                "L01: artifact leaf"
            );
            assert_eq!(frames.owner(pa), Ok(sealed));
            assert_eq!(frames.alias(pa), Ok(alias));
        }
    }
}
/// L01: drop the leaf aliases recorded by `build_artifact_tables` and free its
/// tables. Only valid with zero links (no live translation can remain).
#[cfg(feature = "native-ai-artifact")]
pub fn free_artifact_tables(frames: &mut Frames<FRAME_COUNT>, tables: &[u64], pages: &[u64]) {
    for (i, &pa) in pages.iter().enumerate() {
        let Some(&pt) = tables.get(1 + i / 512) else {
            break;
        };
        if read(pt, i % 512) != 0 {
            write(pt, i % 512, 0);
            frames.unmap(pa, false, false).unwrap();
        }
    }
    for &table in tables {
        frames
            .free(table, Owner::PageTable(ARTIFACT_ASID), zero_dynamic)
            .unwrap();
    }
}
/// The owner of a page table that several processes share; no process has this ASID.
#[cfg(feature = "native-window-session")]
const SHARED_ASID: u16 = u16::MAX;

/// One page table over `count` pages of the kernel image from `first` on, for the user,
/// read-only and never executable. Like the artifact windows these leaves are not in the
/// alias record of `Frames`; `audit_shared_table` checks them instead.
#[cfg(feature = "native-window-session")]
pub fn build_shared_table(frames: &mut Frames<FRAME_COUNT>, first: u64, count: usize) -> u64 {
    assert!(first.is_multiple_of(PAGE) && count <= 512);
    let table = frames
        .allocate(Owner::PageTable(SHARED_ASID), zero_dynamic)
        .unwrap();
    for index in 0..count {
        let pa = first + index as u64 * PAGE;
        write(table, index, pa | PRESENT | USER | NX);
    }
    audit_shared_table(frames, table, first, count);
    table
}
/// Exactly these pages, all of the kernel, without a writable or executable alias.
#[cfg(feature = "native-window-session")]
pub fn audit_shared_table(frames: &Frames<FRAME_COUNT>, table: u64, first: u64, count: usize) {
    assert_eq!(frames.owner(table), Ok(Owner::PageTable(SHARED_ASID)));
    for index in 0..512 {
        let entry = read(table, index);
        if index >= count {
            assert_eq!(entry, 0);
            continue;
        }
        let pa = first + index as u64 * PAGE;
        // Hardware may set Accessed; Dirty would mean that a user wrote.
        assert_eq!(entry & !(1 << 5), pa | PRESENT | USER | NX);
        assert_eq!(frames.owner(pa), Ok(Owner::Kernel));
        let alias = frames.alias(pa).unwrap();
        assert!(alias.writable == 0 && alias.executable == 0);
    }
}

const MAX_TABLES: usize = 256;
/// CPUs (BSP plus APs) with a scratch slot; smp.rs starts at most this many.
pub const MAX_CPUS: usize = 8;
/// K-2 (ADR-075): CPU i maps its temporary page only at SCRATCH + i*4096. All
/// slots share one PT (the one FIRMWARE_SCRATCH uses), so one CPU keeps the
/// same table count as the old single slot.
pub const SCRATCH: u64 = 0x3fff0000;
const FIRMWARE_SCRATCH: u64 = 0x3fffd000;
const _: () = assert!(
    SCRATCH >> 21 == FIRMWARE_SCRATCH >> 21 && SCRATCH + MAX_CPUS as u64 * PAGE <= FIRMWARE_SCRATCH
);
/// PTE address of each CPU's slot, written once by `begin_scratch` before any
/// AP starts (published by the AP start protocol), then read-only.
static SCRATCH_ENTRY: [AtomicU64; MAX_CPUS] = [const { AtomicU64::new(0) }; MAX_CPUS];
/// The FACS extent (address, length) whose ACPI NVS type-10 proof S3
/// discovery returned; `write_firmware` refuses every store outside it.
/// Recorded once on the single BSP before the first store; 0 length = none.
#[cfg(feature = "acpi-s3-core")]
static FIRMWARE_WRITE_EXTENT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Records the proven FACS extent once. Returns false (recording nothing new)
/// for an empty extent or a second, different extent.
#[cfg(feature = "acpi-s3-core")]
pub(super) fn record_firmware_write_extent(address: u64, length: usize) -> bool {
    let [start, len] = &FIRMWARE_WRITE_EXTENT;
    match len.load(Ordering::Acquire) {
        0 if length != 0 => {
            start.store(address, Ordering::Relaxed);
            len.store(length as u64, Ordering::Release);
            true
        }
        recorded => {
            recorded != 0 && recorded == length as u64 && start.load(Ordering::Relaxed) == address
        }
    }
}
static mut EXECUTABLE: [bool; FRAME_COUNT] = [false; FRAME_COUNT];
static mut OBSERVED: [Alias; FRAME_COUNT] = [Alias {
    writable: 0,
    executable: 0,
    total: 0,
}; FRAME_COUNT];
/// Read-only plan for strictly increasing RW/NX mappings. Keys identify absent
/// intermediate table paths, not frames or authority. One IF=0 transaction owns
/// each plan until commit/rollback; no user pointer is retained here.
#[cfg(feature = "process-memory")]
pub(super) struct MapPlan {
    keys: [u64; MAX_TABLES],
    count: usize,
    last_va: u64,
}
#[cfg(feature = "process-memory")]
impl MapPlan {
    pub const fn new() -> Self {
        Self {
            keys: [0; MAX_TABLES],
            count: 0,
            last_va: 0,
        }
    }
    pub fn clear(&mut self) {
        self.keys[..self.count].fill(0);
        self.count = 0;
        self.last_va = 0;
    }
    pub fn tables(&self) -> usize {
        self.count
    }
    pub fn is_clear(&self) -> bool {
        self.count == 0 && self.last_va == 0 && self.keys.iter().all(|key| *key == 0)
    }
    fn add(&mut self, va: u64, shift: u8) -> Result<(), kernel_core::Error> {
        let key = (va & !((1u64 << shift) - 1)) | u64::from(shift);
        if self.keys[..self.count].contains(&key) {
            return Ok(());
        }
        if self.count == MAX_TABLES {
            return Err(kernel_core::Error::Quota);
        }
        self.keys[self.count] = key;
        self.count += 1;
        Ok(())
    }
}
pub struct Paging {
    pub root: u64,
    tables: [u64; MAX_TABLES],
    count: usize,
    asid: u16,
    #[cfg(any(feature = "framebuffer", feature = "firmware-screen"))]
    framebuffer: Option<(u64, u64)>,
    #[cfg(feature = "native-smp")]
    lapic: Option<u64>,
}
/// Fixed supervisor UC/NX window for the xAPIC register page (native-smp only).
#[cfg(feature = "native-smp")]
pub const LAPIC_WINDOW: u64 = 0x3f1c0000;
/// Supervisor RW/NX RAM window whose frame the native-smp shootdown proof
/// replaces while other CPUs may still cache the old translation.
#[cfg(feature = "native-smp")]
pub const SHOOTDOWN_WINDOW: u64 = 0x3f1d0000;
#[cfg(feature = "automatic-reset")]
pub const SESSION_WINDOW: u64 = 0x3f1e0000;
#[cfg(feature = "automatic-reset")]
pub const WATCHDOG_WINDOW: u64 = SESSION_WINDOW + PAGE;
/// IF0 fixture MMIO window: one page table, disjoint per-device sub-windows.
#[cfg(feature = "if0-device-window")]
pub(super) const DEVICE_WINDOW: u64 = 0x3f200000;
#[cfg(feature = "if0-device-window")]
const DEVICE_PAGES: usize = 512;
/// Physical page behind each page of the window, for the audit; 0 is not mapped. The
/// kernel part of every address space shares the window, so there is one list.
#[cfg(feature = "if0-device-window")]
static NATIVE_DEVICES: [AtomicU64; DEVICE_PAGES] = [const { AtomicU64::new(0) }; DEVICE_PAGES];
/// Registers of the IOMMU in use, at most `IOMMU_BYTES`.
#[cfg(feature = "if0-device-window")]
pub(super) const IOMMU_MMIO: u64 = DEVICE_WINDOW;
#[cfg(feature = "if0-device-window")]
pub(super) const IOMMU_BYTES: u64 = 4 * PAGE;
/// Configuration registers of the ports above the disk, at most `PORT_PAGES` pages.
#[cfg(feature = "nvme-disk")]
pub(super) const PORT_CONFIG: u64 = DEVICE_WINDOW + 0x8000;
#[cfg(feature = "nvme-disk")]
pub(super) const PORT_PAGES: usize = pci_core::bridge::MAX_PATH / 2;
#[cfg(feature = "nvme-disk")]
const _: () = assert!(
    IOMMU_MMIO + IOMMU_BYTES <= PORT_CONFIG && PORT_CONFIG + PORT_PAGES as u64 * PAGE <= SND_MMIO
);
/// xHCI BAR0, at most `XHCI_BYTES`.
#[cfg(feature = "if0-device-window")]
pub(super) const XHCI_MMIO: u64 = DEVICE_WINDOW + 0x100000;
#[cfg(feature = "if0-device-window")]
pub(super) const XHCI_BYTES: u64 = 0x100000;
/// Registers of the NVMe disk, at most `NVME_BYTES`.
#[cfg(feature = "if0-device-window")]
pub(super) const NVME_MMIO: u64 = DEVICE_WINDOW + 0x50000;
#[cfg(feature = "if0-device-window")]
pub(super) const NVME_BYTES: u64 = 0x10000;
/// Memory that the NVMe disk shares with the kernel. Ordinary cached RAM, so the audit counts
/// it as such.
#[cfg(feature = "if0-device-window")]
pub(super) const NVME_MEMORY: core::ops::Range<u64> =
    NVME_MMIO + NVME_BYTES..NVME_MMIO + NVME_BYTES + 7 * PAGE;
/// virtio-snd BAR, at most `SND_PAGES` pages.
#[cfg(feature = "if0-device-window")]
pub(super) const SND_MMIO: u64 = DEVICE_WINDOW + 0x10000;
#[cfg(feature = "if0-device-window")]
pub(super) const SND_PAGES: u64 = 64;
/// Registers of the HD Audio controller, one page, and the memory that it shares with the kernel.
/// In the place of virtio-snd: a computer has one of the two.
#[cfg(feature = "native-hda")]
pub(super) const HDA_MMIO: u64 = SND_MMIO;
#[cfg(feature = "native-hda")]
pub(super) const HDA_MEMORY: core::ops::Range<u64> = HDA_MMIO + PAGE..HDA_MMIO + 8 * PAGE;
#[cfg(feature = "native-hda")]
const _: () = assert!(HDA_MEMORY.end <= SND_MMIO + SND_PAGES * PAGE);
/// Pages of the window that are ordinary memory and not registers.
#[cfg(feature = "if0-device-window")]
fn shared_memory(va: u64) -> bool {
    #[cfg(feature = "native-hda")]
    if HDA_MEMORY.contains(&va) {
        return true;
    }
    NVME_MEMORY.contains(&va)
}
/// Registers of this processor's own interrupt controller, one page.
#[cfg(feature = "if0-device-window")]
pub(super) const LOCAL_MMIO: u64 = NVME_MEMORY.end;
/// Memory of the disk for a long range, in an installer start: the page of the list and then the
/// data pages. Ordinary cached RAM, like [`NVME_MEMORY`].
#[cfg(feature = "if0-device-window")]
pub(super) const NVME_RANGE: core::ops::Range<u64> =
    LOCAL_MMIO + PAGE..LOCAL_MMIO + PAGE + 33 * PAGE;
#[cfg(feature = "if0-device-window")]
fn disk_memory(va: u64) -> bool {
    NVME_MEMORY.contains(&va) || NVME_RANGE.contains(&va)
}
// The session keeps VT-d, xHCI and virtio-snd mapped at once; a disk comes with them.
#[cfg(feature = "if0-device-window")]
const _: () = assert!(
    IOMMU_MMIO + IOMMU_BYTES <= SND_MMIO
        && SND_MMIO + SND_PAGES * PAGE <= NVME_MMIO
        && NVME_MEMORY.end <= LOCAL_MMIO
        && LOCAL_MMIO + PAGE <= NVME_RANGE.start
        && NVME_RANGE.end <= XHCI_MMIO
        && XHCI_MMIO + XHCI_BYTES <= DEVICE_WINDOW + DEVICE_PAGES as u64 * PAGE
        && (DEVICE_WINDOW + DEVICE_PAGES as u64 * PAGE - 1) >> 21 == DEVICE_WINDOW >> 21
);
impl Paging {
    /// Reserve the entire fixture MMIO page-table path before CR3 activation.
    /// Later device mappings cannot require an unmapped CPU page-table frame.
    #[cfg(feature = "if0-device-window")]
    pub(super) fn prepare_native_devices(&mut self, frames: &mut Frames<FRAME_COUNT>) {
        let mut table = self.root;
        for shift in [39, 30, 21] {
            let index = ((DEVICE_WINDOW >> shift) & 511) as usize;
            let mut entry = read(table, index);
            if entry == 0 {
                entry = self.table(frames) | PRESENT | WRITE;
                write(table, index, entry);
            }
            assert_eq!(entry & (USER | 128 | NX), 0);
            table = entry & ADDRESS;
        }
    }
    /// Dedicated IF0 fixture MMIO, independent of service mappings. Every leaf
    /// has an exact physical binding for the page-table audit below.
    #[cfg(feature = "if0-device-window")]
    pub(super) fn map_native_device(
        &mut self,
        frames: &mut Frames<FRAME_COUNT>,
        va: u64,
        pa: u64,
    ) -> Result<(), kernel_core::Error> {
        if !(DEVICE_WINDOW..DEVICE_WINDOW + DEVICE_PAGES as u64 * PAGE).contains(&va)
            || shared_memory(va)
            || disk_memory(va)
            || !va.is_multiple_of(PAGE)
            || pa < 0x80000000
            || !pa.is_multiple_of(PAGE)
        {
            return Err(kernel_core::Error::Range);
        }
        let index = ((va - DEVICE_WINDOW) / PAGE) as usize;
        if NATIVE_DEVICES[index].load(Ordering::Relaxed) != 0
            || NATIVE_DEVICES
                .iter()
                .any(|page| page.load(Ordering::Relaxed) == pa)
        {
            return Err(kernel_core::Error::Overlap);
        }
        self.map_device_page(frames, va, pa)?;
        NATIVE_DEVICES[index].store(pa, Ordering::Relaxed);
        Ok(())
    }
    /// Fallible read-only seam before existing scalar map commit. The caller
    /// supplies fresh owned data frames, ordered unique VAs and one exclusive
    /// plan. Every missing path is deduplicated across the complete batch.
    #[cfg(feature = "process-memory")]
    pub(super) fn preflight_private_rw(
        &self,
        frames: &Frames<FRAME_COUNT>,
        plan: &mut MapPlan,
        va: u64,
        pa: u64,
        user: bool,
    ) -> Result<(), kernel_core::Error> {
        use kernel_core::Error;
        if va == 0
            || va >= 0x80000000
            || !va.is_multiple_of(PAGE)
            || pa == 0
            || !pa.is_multiple_of(PAGE)
            || pa >= PAGE * FRAME_COUNT as u64
            || va <= plan.last_va
            || user != (self.asid != 0)
            || user && va < 0x40000000
            || !user && va >= 0x40000000
        {
            return Err(Error::Range);
        }
        if !matches!(frames.owner(pa)?, Owner::User(_, kernel_core::Kind::Data))
            || frames.alias(pa)?
                != (Alias {
                    writable: 0,
                    executable: 0,
                    total: 0,
                })
        {
            return Err(Error::Owner);
        }
        let mut table = self.root;
        let mut missing = false;
        for shift in [39u8, 30, 21] {
            if missing {
                plan.add(va, shift)?;
                continue;
            }
            if frames.owner(table)? != Owner::PageTable(self.asid)
                || !self.tables[..self.count].contains(&table)
            {
                return Err(Error::Owner);
            }
            let entry = read(table, ((va >> shift) & 511) as usize);
            if entry & PRESENT == 0 {
                if entry != 0 {
                    return Err(Error::Overlap);
                }
                missing = true;
                plan.add(va, shift)?;
            } else if entry & (128 | NX) == 0 && entry & WRITE != 0 && (!user || entry & USER != 0)
            {
                table = entry & ADDRESS;
            } else {
                return Err(Error::Permission);
            }
        }
        if !missing {
            if frames.owner(table)? != Owner::PageTable(self.asid)
                || !self.tables[..self.count].contains(&table)
            {
                return Err(Error::Owner);
            }
            if read(table, ((va >> 12) & 511) as usize) != 0 {
                return Err(Error::Overlap);
            }
        }
        if self
            .count
            .checked_add(plan.count)
            .is_none_or(|count| count > MAX_TABLES)
        {
            return Err(Error::Quota);
        }
        plan.last_va = va;
        Ok(())
    }
    #[cfg(any(
        feature = "milestone-m5",
        feature = "native-keyring",
        feature = "native-ai-artifact-load"
    ))]
    pub fn map_mmio(
        &mut self,
        frames: &mut Frames<FRAME_COUNT>,
        va: u64,
        pa: u64,
    ) -> Result<(), kernel_core::Error> {
        let end = if cfg!(feature = "native-system-net") {
            0x3f160000
        } else {
            0x3f100000
        };
        if !(0x3f000000..end).contains(&va) || va % PAGE != 0 || pa % PAGE != 0 || pa < 0x80000000 {
            return Err(kernel_core::Error::Range);
        }
        self.map_device_page(frames, va, pa)
    }
    /// The reserved RAM page of `session`: kernel only, uncached.
    #[cfg(feature = "automatic-reset")]
    pub fn map_session(
        &mut self,
        frames: &mut Frames<FRAME_COUNT>,
        pa: u64,
    ) -> Result<(), kernel_core::Error> {
        self.map_device_page(frames, SESSION_WINDOW, pa)
    }
    /// The checked register page of the firmware's watchdog.
    #[cfg(feature = "automatic-reset")]
    pub fn map_watchdog(
        &mut self,
        frames: &mut Frames<FRAME_COUNT>,
        pa: u64,
    ) -> Result<(), kernel_core::Error> {
        self.map_device_page(frames, WATCHDOG_WINDOW, pa)
    }
    #[cfg(feature = "tpm-crb-core")]
    pub fn map_tpm_crb(
        &mut self,
        frames: &mut Frames<FRAME_COUNT>,
    ) -> Result<(), kernel_core::Error> {
        self.map_device_page(frames, 0x3f180000, nieuw_os_tpm_crb::transport::BASE)
    }
    #[cfg(feature = "framebuffer")]
    pub fn map_framebuffer(
        &mut self,
        frames: &mut Frames<FRAME_COUNT>,
        framebuffer: &boot_protocol::graphics::FramebufferInfo,
        map: &boot_protocol::MemoryMap<'_>,
    ) -> Result<(), kernel_core::Error> {
        framebuffer
            .validate_memory_map(map)
            .map_err(|_| kernel_core::Error::Range)?;
        let length = framebuffer
            .mapped_len()
            .map_err(|_| kernel_core::Error::Range)?;
        self.map_pixels(frames, framebuffer.base, length)
    }
    /// The picture of the firmware in HW-INV. The caller compared it with the memory map.
    #[cfg(feature = "firmware-screen")]
    pub fn map_picture(
        &mut self,
        frames: &mut Frames<FRAME_COUNT>,
        picture: &boot_protocol::picture::Picture,
    ) -> Result<(), kernel_core::Error> {
        self.map_pixels(frames, picture.base, picture.mapped_len())
    }
    #[cfg(any(feature = "framebuffer", feature = "firmware-screen"))]
    fn map_pixels(
        &mut self,
        frames: &mut Frames<FRAME_COUNT>,
        base: u64,
        length: u64,
    ) -> Result<(), kernel_core::Error> {
        if self.framebuffer.is_some() {
            return Err(kernel_core::Error::Overlap);
        }
        let start = boot_protocol::graphics::FRAMEBUFFER_WINDOW;
        // Entire range is checked before any PTE; no user-selected physical
        // address reaches this bootstrap-only, exact framebuffer mapping API.
        for offset in (0..length).step_by(PAGE as usize) {
            if self.leaf(start + offset) != 0 {
                return Err(kernel_core::Error::Overlap);
            }
        }
        for offset in (0..length).step_by(PAGE as usize) {
            self.map_device_page(frames, start + offset, base + offset)?;
        }
        self.framebuffer = Some((base, length));
        Ok(())
    }
    /// Bootstrap-only exact mapping of the IA32_APIC_BASE register page. Must
    /// run before `map_tables` because a new PT is zeroed through firmware
    /// identity mappings. The base is never taken from ACPI or any request.
    #[cfg(feature = "native-smp")]
    pub fn map_lapic(
        &mut self,
        frames: &mut Frames<FRAME_COUNT>,
        base: u64,
    ) -> Result<(), kernel_core::Error> {
        if self.lapic.is_some() || self.leaf(LAPIC_WINDOW) != 0 {
            return Err(kernel_core::Error::Overlap);
        }
        if base == 0 || !base.is_multiple_of(PAGE) || base < PAGE * FRAME_COUNT as u64 {
            return Err(kernel_core::Error::Range);
        }
        self.map_device_page(frames, LAPIC_WINDOW, base)?;
        self.lapic = Some(base);
        Ok(())
    }
    /// Leaf slot of an existing supervisor 4-KiB mapping; never allocates.
    #[cfg(feature = "native-smp")]
    fn existing_leaf(&self, va: u64) -> Result<(u64, usize, u64), kernel_core::Error> {
        let mut table = self.root;
        for shift in [39, 30, 21] {
            let entry = read(table, ((va >> shift) & 511) as usize);
            if entry & PRESENT == 0 || entry & (USER | 128) != 0 {
                return Err(kernel_core::Error::Range);
            }
            table = entry & ADDRESS;
        }
        let index = ((va >> 12) & 511) as usize;
        let leaf = read(table, index);
        if leaf & (PRESENT | WRITE | USER | NX) != PRESENT | WRITE | NX {
            return Err(kernel_core::Error::Permission);
        }
        Ok((table, index, leaf & ADDRESS))
    }
    /// Point SHOOTDOWN_WINDOW at `new_pa` and invalidate it on THIS CPU only.
    /// The old frame's alias metadata is deliberately NOT released: other CPUs
    /// may still cache it. Call `release_stale_alias` only after every CPU that
    /// may hold the translation has acknowledged its invalidation.
    #[cfg(feature = "native-smp")]
    pub fn remap_window(
        &mut self,
        frames: &mut Frames<FRAME_COUNT>,
        new_pa: u64,
    ) -> Result<u64, kernel_core::Error> {
        let (table, index, old_pa) = self.existing_leaf(SHOOTDOWN_WINDOW)?;
        if new_pa == old_pa {
            return Err(kernel_core::Error::Overlap);
        }
        frames.map(new_pa, true, false, false)?;
        write(table, index, new_pa | PRESENT | WRITE | NX);
        invalidate(SHOOTDOWN_WINDOW);
        Ok(old_pa)
    }
    /// Release one RW/NX alias of `old_pa` after the GLOBAL invalidation of
    /// that alias completed (its PTE is already cleared or replaced).
    #[cfg(feature = "native-smp")]
    pub fn release_stale_alias(
        &mut self,
        frames: &mut Frames<FRAME_COUNT>,
        old_pa: u64,
    ) -> Result<(), kernel_core::Error> {
        frames.unmap(old_pa, true, false)
    }
    /// Clear a bootstrap identity RW/NX alias (va == pa) and invalidate it on
    /// THIS CPU. As with `remap_window`, the alias metadata is kept: with one
    /// shared CR3 another CPU may hold (even speculatively) this translation,
    /// so `release_stale_alias` must wait for the shootdown acknowledgements.
    #[cfg(feature = "native-smp")]
    pub fn clear_identity(&mut self, pa: u64) -> Result<(), kernel_core::Error> {
        let (table, index, mapped) = self.existing_leaf(pa)?;
        if mapped != pa {
            return Err(kernel_core::Error::Range);
        }
        write(table, index, 0);
        invalidate(pa);
        Ok(())
    }
    #[cfg(any(
        feature = "milestone-m5",
        feature = "framebuffer",
        feature = "firmware-screen",
        feature = "native-keyring",
        feature = "tpm-crb-core",
        feature = "native-smp",
        feature = "if0-device-window",
        feature = "native-ai-artifact-load",
        feature = "automatic-reset"
    ))]
    fn map_device_page(
        &mut self,
        frames: &mut Frames<FRAME_COUNT>,
        va: u64,
        pa: u64,
    ) -> Result<(), kernel_core::Error> {
        // CPUID queries integer CPU capabilities only. Do not install a
        // PTE whose physical bits exceed this CPU's MAXPHYADDR, even if PCI
        // metadata itself permits a wider BAR; missing/unknown widths fail closed.
        // CPUID is available in long mode and the leaf is checked before
        // querying the physical-address-width field.
        let width = {
            if core::arch::x86_64::__cpuid(0x80000000).eax < 0x80000008 {
                return Err(kernel_core::Error::Range);
            }
            core::arch::x86_64::__cpuid(0x80000008).eax as u8
        };
        if !kernel_core::physical_page_fits(pa, width) {
            return Err(kernel_core::Error::Range);
        }
        let (lo, hi): (u32, u32);
        // SAFETY: CPL0 read-only PAT query; require index3=UC rather than changing
        // global cache attributes inherited from firmware.
        unsafe {
            core::arch::asm!("rdmsr",in("ecx") 0x277u32,out("eax") lo,out("edx") hi,options(nostack));
        }
        if ((u64::from(hi) << 32 | u64::from(lo)) >> 24) & 255 != 0 {
            return Err(kernel_core::Error::Permission);
        }
        let mut table = self.root;
        for shift in [39, 30, 21] {
            let index = ((va >> shift) & 511) as usize;
            let mut e = read(table, index);
            if e & PRESENT == 0 {
                e = self.table(frames) | PRESENT | WRITE;
                write(table, index, e);
            }
            if e & (USER | 128 | NX) != 0 {
                return Err(kernel_core::Error::Permission);
            }
            table = e & ADDRESS;
        }
        let index = ((va >> 12) & 511) as usize;
        if read(table, index) != 0 {
            return Err(kernel_core::Error::Overlap);
        }
        // Separate MMIO class: never RAM/user frames. PCD|PWT selects checked UC.
        write(table, index, pa | PRESENT | WRITE | NX | 8 | 16);
        invalidate(va);
        Ok(())
    }
    pub fn new(frames: &mut Frames<FRAME_COUNT>) -> Self {
        let root = frames
            .allocate(Owner::PageTable(0), zero)
            .expect("root table");
        let mut result = Self {
            root,
            tables: [0; MAX_TABLES],
            count: 1,
            asid: 0,
            #[cfg(any(feature = "framebuffer", feature = "firmware-screen"))]
            framebuffer: None,
            #[cfg(feature = "native-smp")]
            lapic: None,
        };
        result.tables[0] = root;
        result
    }
    fn table(&mut self, frames: &mut Frames<FRAME_COUNT>) -> u64 {
        assert!(self.count < MAX_TABLES);
        let address = frames
            .allocate(Owner::PageTable(self.asid), zero_page)
            .expect("table capacity");
        self.tables[self.count] = address;
        self.count += 1;
        address
    }
    pub fn map(
        &mut self,
        frames: &mut Frames<FRAME_COUNT>,
        va: u64,
        pa: u64,
        writable: bool,
        executable: bool,
    ) {
        self.map_kind(frames, va, pa, writable, executable, false);
    }

    /// Reserve the temporary firmware mapping's page-table path before installing
    /// the new root, while newly allocated tables are still identity-accessible.
    pub(super) fn prepare_firmware_scratch(&mut self, frames: &mut Frames<FRAME_COUNT>) {
        let mut table = self.root;
        for shift in [39, 30, 21] {
            let index = ((FIRMWARE_SCRATCH >> shift) & 511) as usize;
            let mut entry = read(table, index);
            if entry & PRESENT == 0 {
                assert_eq!(entry, 0);
                entry = self.table(frames) | PRESENT | WRITE;
                write(table, index, entry);
            }
            assert_eq!(entry & (USER | 128 | NX), 0);
            assert_ne!(entry & WRITE, 0);
            table = entry & ADDRESS;
        }
        assert_eq!(read(table, ((FIRMWARE_SCRATCH >> 12) & 511) as usize), 0);
    }

    /// Read firmware-owned ACPI bytes through one temporary supervisor RO/NX
    /// mapping. The caller must first validate the whole span against the UEFI
    /// ACPI reclaim/NVS descriptors; no allocator ownership or alias is created.
    ///
    /// # Safety
    /// `address..address + output.len()` must lie entirely inside UEFI ACPI
    /// reclaim/NVS memory; reading other physical ranges (e.g. MMIO) can have
    /// side effects or raise machine checks.
    pub(super) unsafe fn read_firmware(
        &mut self,
        address: u64,
        output: &mut [u8],
    ) -> Result<(), kernel_core::Error> {
        let length = output.len();
        let destination = output.as_mut_ptr();
        // SAFETY: The caller's contract covers the span; `destination` is the
        // exclusive kernel slice of exactly that length.
        unsafe {
            self.firmware_span(address, length, false, |window, copied, chunk| {
                ptr::copy_nonoverlapping(window as *const u8, destination.add(copied), chunk);
            })
        }
    }

    /// Store bytes into firmware-owned ACPI NVS through one temporary
    /// supervisor RW/NX mapping, removed again before returning. Used only for
    /// the FACS waking-vector fields of the validated S3 plan.
    ///
    /// Fails closed (`Permission`, nothing mapped or written) unless the whole
    /// span lies inside the extent `record_firmware_write_extent` recorded.
    ///
    /// # Safety
    /// `address..address + input.len()` must lie entirely inside UEFI ACPI NVS
    /// memory that the OS is specified to update (the FACS), never MMIO,
    /// reclaimable table memory or RAM owned by the frame allocator.
    #[cfg(feature = "acpi-s3-core")]
    pub(super) unsafe fn write_firmware(
        &mut self,
        address: u64,
        input: &[u8],
    ) -> Result<(), kernel_core::Error> {
        let [start, length] = &FIRMWARE_WRITE_EXTENT;
        // Length first: its Acquire pairs with the recorder's Release, so the
        // start read after it is the one published with that length.
        let extent_length = length.load(Ordering::Acquire) as usize;
        let extent_start = start.load(Ordering::Relaxed);
        if !nieuw_os_acpi_power::store_within_extent(
            extent_start,
            extent_length,
            address,
            input.len(),
        ) {
            return Err(kernel_core::Error::Permission);
        }
        let source = input.as_ptr();
        // SAFETY: As above; `source` is a readable kernel slice of that length.
        unsafe {
            self.firmware_span(address, input.len(), true, |window, copied, chunk| {
                ptr::copy_nonoverlapping(source.add(copied), window, chunk);
                core::sync::atomic::fence(Ordering::SeqCst);
            })
        }
    }

    /// Visits `address..address+length` one physical page at a time through
    /// the single FIRMWARE_SCRATCH leaf (supervisor, NX, writable only when
    /// asked), calling `access(window, offset_done, chunk_len)` per page.
    ///
    /// # Safety
    /// The caller validated the span against the UEFI ACPI descriptors and
    /// `access` touches at most `chunk_len` bytes at `window`.
    unsafe fn firmware_span(
        &mut self,
        address: u64,
        length: usize,
        writable: bool,
        mut access: impl FnMut(*mut u8, usize, usize),
    ) -> Result<(), kernel_core::Error> {
        let end = address
            .checked_add(length as u64)
            .filter(|end| *end <= (1 << 52))
            .ok_or(kernel_core::Error::Range)?;
        if length == 0 {
            return Ok(());
        }
        // CPUID is available in long mode and the leaf is checked before
        // querying the physical-address-width field.
        let width = {
            if core::arch::x86_64::__cpuid(0x80000000).eax < 0x80000008 {
                return Err(kernel_core::Error::Range);
            }
            core::arch::x86_64::__cpuid(0x80000008).eax as u8
        };
        let mut current = address;
        let mut copied = 0usize;
        while current < end {
            let page = current & !(PAGE - 1);
            if !kernel_core::physical_page_fits(page, width) {
                return Err(kernel_core::Error::Range);
            }
            let offset = (current - page) as usize;
            let chunk = core::cmp::min(PAGE as usize - offset, length - copied);
            let mut table = self.root;
            for shift in [39, 30, 21] {
                let index = ((FIRMWARE_SCRATCH >> shift) & 511) as usize;
                let entry = read(table, index);
                if entry & PRESENT == 0 || entry & (USER | 128 | NX) != 0 {
                    return Err(kernel_core::Error::Permission);
                }
                if entry & WRITE == 0 {
                    return Err(kernel_core::Error::Permission);
                }
                table = entry & ADDRESS;
            }
            let index = ((FIRMWARE_SCRATCH >> 12) & 511) as usize;
            if read(table, index) != 0 {
                return Err(kernel_core::Error::Overlap);
            }
            let rights = if writable { WRITE } else { 0 };
            write(table, index, page | PRESENT | rights | NX);
            invalidate(FIRMWARE_SCRATCH);
            // The caller validated this ACPI memory span against the UEFI map.
            // The temporary leaf is supervisor, NX, writable only for the NVS
            // store path, and removed before returning.
            access((FIRMWARE_SCRATCH + offset as u64) as *mut u8, copied, chunk);
            write(table, index, 0);
            invalidate(FIRMWARE_SCRATCH);
            copied += chunk;
            current += chunk as u64;
        }
        Ok(())
    }
    #[cfg(any(feature = "milestone-m3", feature = "native-smp"))]
    pub fn map_user(
        &mut self,
        frames: &mut Frames<FRAME_COUNT>,
        va: u64,
        pa: u64,
        writable: bool,
        executable: bool,
    ) {
        assert!((0x40000000..0x80000000).contains(&va));
        self.map_kind(frames, va, pa, writable, executable, true);
    }
    fn map_kind(
        &mut self,
        frames: &mut Frames<FRAME_COUNT>,
        va: u64,
        pa: u64,
        writable: bool,
        executable: bool,
        user: bool,
    ) {
        assert!(va != 0 && va < 0x80000000 && va.is_multiple_of(PAGE) && pa.is_multiple_of(PAGE));
        // PS-4 (step 5e): the kernel half is exactly PDPT entry 0, which every
        // fixture space shares by pointer; it never gains an entry a space misses.
        #[cfg(feature = "native-smp")]
        assert!(user || va < 1 << 30, "kernel mapping outside the shared PD");
        let mut table = self.root;
        for shift in [39, 30, 21] {
            let index = ((va >> shift) & 511) as usize;
            let mut entry = read(table, index);
            if entry & PRESENT == 0 {
                let next = self.table(frames);
                entry = next | PRESENT | WRITE | if user { USER } else { 0 };
                write(table, index, entry);
            }
            assert_eq!(entry & (128 | NX), 0);
            if user {
                assert_ne!(entry & USER, 0);
            }
            table = entry & ADDRESS;
        }
        let index = ((va >> 12) & 511) as usize;
        assert_eq!(read(table, index) & PRESENT, 0);
        frames
            .map(pa, writable, executable, user)
            .expect("physical alias W^X");
        if executable {
            // SAFETY: Exclusive single-CPU mapper, IF=0; this deny bitmap covers
            // every executable alias before a hardware executable leaf exists.
            unsafe {
                ptr::addr_of_mut!(EXECUTABLE)
                    .cast::<bool>()
                    .add((pa / PAGE) as usize)
                    .write(true);
            }
        }
        write(
            table,
            index,
            pa | PRESENT
                | if writable { WRITE } else { 0 }
                | if user { USER } else { 0 }
                | if executable { 0 } else { NX },
        );
    }
    #[cfg(any(feature = "milestone-m3", feature = "native-smp"))]
    pub fn new_user(frames: &mut Frames<FRAME_COUNT>, kernel: &Self, asid: u16) -> Self {
        let root = frames
            .allocate(Owner::PageTable(asid), zero_dynamic)
            .unwrap();
        let pdpt = frames
            .allocate(Owner::PageTable(asid), zero_dynamic)
            .unwrap();
        let kernel_pdpt = read(kernel.root, 0) & ADDRESS;
        #[cfg(feature = "native-smp")]
        assert!(
            (1..512).all(|i| read(kernel.root, i) == 0 && read(kernel_pdpt, i) == 0),
            "PS-4: kernel half must be PDPT entry 0 alone"
        );
        write(root, 0, pdpt | PRESENT | WRITE | USER);
        write(pdpt, 0, read(kernel_pdpt, 0));
        let mut result = Self {
            root,
            tables: [0; MAX_TABLES],
            count: 2,
            asid,
            #[cfg(any(feature = "framebuffer", feature = "firmware-screen"))]
            framebuffer: kernel.framebuffer,
            #[cfg(feature = "native-smp")]
            lapic: kernel.lapic,
        };
        result.tables[0] = root;
        result.tables[1] = pdpt;
        result
    }
    #[cfg(any(
        feature = "milestone-m3",
        feature = "native-smp",
        feature = "if0-device-window"
    ))]
    pub fn unmap(&mut self, frames: &mut Frames<FRAME_COUNT>, va: u64) {
        let entry = self.clear_leaf(va);
        release_leaf(frames, entry);
    }
    /// Step 5e (PS-3): unmap one page of fixture space `space`, with its
    /// ASPACE held by the caller. The PTE is cleared, the space's active CPUs
    /// get a round, and only after every ack is the alias metadata released.
    /// A missing ack keeps the metadata (the frame stays in quarantine).
    #[cfg(feature = "native-smp")]
    pub fn unmap_shot(
        &mut self,
        frames: &mut Frames<FRAME_COUNT>,
        va: u64,
        space: usize,
    ) -> Result<u64, super::smp::Quarantined> {
        let entry = self.clear_leaf(va);
        super::smp::shootdown_process(space, va, 1)?;
        release_leaf(frames, entry);
        Ok(entry & ADDRESS)
    }
    /// M3 process variant: the caller holds KERNEL and this space's ASPACE,
    /// and supplies its current active-CPU snapshot from process metadata.
    #[cfg(feature = "native-smp-m3-unmap")]
    pub fn unmap_m3_shot(
        &mut self,
        frames: &mut Frames<FRAME_COUNT>,
        va: u64,
        active: u64,
    ) -> Result<u64, super::smp::Quarantined> {
        let entry = self.clear_leaf(va);
        super::smp::shootdown_m3(self.root, va, 1, active)?;
        release_leaf(frames, entry);
        Ok(entry & ADDRESS)
    }
    /// Clear the leaf at `va` and invalidate it on THIS CPU only; returns the
    /// old entry. Its alias metadata stays until `release_leaf`.
    #[cfg(any(
        feature = "milestone-m3",
        feature = "native-smp",
        feature = "if0-device-window"
    ))]
    pub(super) fn clear_leaf(&mut self, va: u64) -> u64 {
        let (table, index) = self.location(va);
        let entry = read(table, index);
        assert_ne!(entry & PRESENT, 0);
        write(table, index, 0);
        invalidate(va);
        entry
    }
    #[cfg(feature = "milestone-m3")]
    pub fn identity_readonly(&mut self, frames: &mut Frames<FRAME_COUNT>, pa: u64) {
        self.unmap(frames, pa);
        self.map(frames, pa, pa, false, false);
        invalidate(pa);
    }
    #[cfg(any(
        feature = "milestone-m3",
        feature = "native-smp",
        feature = "if0-device-window"
    ))]
    fn location(&self, va: u64) -> (u64, usize) {
        let mut table = self.root;
        for shift in [39, 30, 21] {
            let e = read(table, ((va >> shift) & 511) as usize);
            assert_ne!(e & PRESENT, 0);
            assert_eq!(e & 128, 0);
            table = e & ADDRESS;
        }
        (table, ((va >> 12) & 511) as usize)
    }
    /// Record every CPU's slot PTE (K-2). Slot 0 was mapped only to create
    /// the shared PT; the other slots' PTEs must be absent.
    #[cfg(any(
        feature = "milestone-m3",
        feature = "native-smp",
        feature = "if0-device-window"
    ))]
    pub fn begin_scratch(&mut self, frames: &mut Frames<FRAME_COUNT>) {
        // usb-input activates the slots before M3 does; they are permanent.
        #[cfg(feature = "usb-input")]
        if scratch_active() {
            return;
        }
        let (table, index) = self.location(SCRATCH);
        self.unmap(frames, SCRATCH);
        for cpu in 0..MAX_CPUS {
            assert_eq!(read(table, index + cpu), 0);
        }
        // The scratch PT is identity-mapped, permanent and exclusive.
        for (cpu, entry) in SCRATCH_ENTRY.iter().enumerate() {
            entry.store(table + (index + cpu) as u64 * 8, Ordering::Release);
        }
    }
    #[cfg(any(feature = "milestone-m3", feature = "native-smp"))]
    pub fn destroy(&mut self, frames: &mut Frames<FRAME_COUNT>) {
        let active: u64;
        // SAFETY: CPL0 register read validates that no active root is released.
        unsafe {
            core::arch::asm!("mov {}, cr3",out(reg) active,options(nomem,nostack));
        }
        assert_ne!(self.root, active);
        // L01: a live artifact link is dropped only by unlink_artifact, never
        // silently with the PDPT frame (design 4.2).
        #[cfg(feature = "native-ai-artifact")]
        assert!(
            self.count < 2 || self.artifact_entry() == 0,
            "L01: artifact window still linked at destroy"
        );
        TABLE_WRITES.fetch_add(1, Ordering::Relaxed);
        for &table in &self.tables[..self.count] {
            frames
                .free(table, Owner::PageTable(self.asid), zero_dynamic)
                .unwrap();
        }
        // A destroyed space owns no tables any more.
        self.count = 0;
    }
    #[cfg(feature = "milestone-m3")]
    pub fn owned_table_count(&self) -> usize {
        self.count
    }
    /// L01: PDPT entry 2 of this space (VA `0x80000000..0xC0000000`).
    #[cfg(feature = "native-ai-artifact")]
    pub fn artifact_entry(&self) -> u64 {
        read(read(self.root, 0) & ADDRESS, ARTIFACT_PDPT_INDEX)
    }
    /// L01: link the shared artifact directory read-only/NX into this space.
    /// Refused if the entry is in use. The shared tables are not owned by this
    /// space and never enter `tables`. Callers run on the kernel CR3, so the
    /// return CR3 load flushes this space's translations (PCID/PGE off, K-2).
    #[cfg(feature = "native-ai-artifact")]
    pub fn link_artifact(&mut self, pd: u64) -> bool {
        assert!(pd != 0 && pd & !ADDRESS == 0);
        if self.artifact_entry() != 0 {
            return false;
        }
        write(
            read(self.root, 0) & ADDRESS,
            ARTIFACT_PDPT_INDEX,
            pd | PRESENT | USER | NX,
        );
        true
    }
    /// L01: clear PDPT entry 2; false if nothing was linked.
    #[cfg(feature = "native-ai-artifact")]
    pub fn unlink_artifact(&mut self) -> bool {
        if self.artifact_entry() == 0 {
            return false;
        }
        write(read(self.root, 0) & ADDRESS, ARTIFACT_PDPT_INDEX, 0);
        true
    }
    /// The page directory entry that covers `va` in the user half.
    #[cfg(any(feature = "native-window-session", feature = "native-auth-tpm"))]
    fn directory_entry(&self, va: u64) -> (u64, usize) {
        assert!((0x40000000..0x80000000).contains(&va) && va.is_multiple_of(512 * PAGE));
        let mut table = self.root;
        for shift in [39, 30] {
            let entry = read(table, ((va >> shift) & 511) as usize);
            assert_ne!(entry & PRESENT, 0);
            table = entry & ADDRESS;
        }
        (table, ((va >> 21) & 511) as usize)
    }
    /// Puts a shared table at `va`, read-only for everything below it. This space does not
    /// own it, so `destroy` does not free it.
    #[cfg(feature = "native-window-session")]
    pub fn link_shared_table(&mut self, va: u64, shared: u64) {
        assert!(shared != 0 && shared & !ADDRESS == 0);
        let (table, index) = self.directory_entry(va);
        assert_eq!(read(table, index), 0, "shared window in use");
        write(table, index, shared | PRESENT | USER | NX);
    }
    /// Whether `va` has exactly this shared table, or nothing at all for 0.
    #[cfg(feature = "native-window-session")]
    pub fn has_shared_table(&self, va: u64, shared: u64) -> bool {
        let (table, index) = self.directory_entry(va);
        let expected = if shared == 0 {
            0
        } else {
            shared | PRESENT | USER | NX
        };
        read(table, index) & !(1 << 5) == expected
    }
    /// Puts the physical range at `first` at `va`, `count` leaves of 2 MiB that the process can
    /// write and never execute. This space does not own the memory, so `destroy` leaves it.
    /// The kernel accepts no pointer into it: every lookup here answers that nothing is there.
    #[cfg(feature = "native-auth-tpm")]
    pub fn link_block(&mut self, va: u64, first: u64, count: usize) {
        for index in 0..count as u64 {
            let (table, at) = self.directory_entry(va + index * BLOCK_LEAF);
            assert_eq!(read(table, at), 0, "block window in use");
            write(table, at, block_leaf(first, index));
        }
    }
    /// Whether `va` has exactly this range, or nothing for 0, between two empty entries.
    #[cfg(feature = "native-auth-tpm")]
    pub fn has_block(&self, va: u64, first: u64, count: usize) -> bool {
        let entry = |va| {
            let (table, at) = self.directory_entry(va);
            read(table, at)
        };
        entry(va - BLOCK_LEAF) == 0
            && entry(va + count as u64 * BLOCK_LEAF) == 0
            && (0..count as u64).all(|index| {
                let expected = if first == 0 {
                    0
                } else {
                    block_leaf(first, index)
                };
                // The processor sets Accessed and Dirty.
                entry(va + index * BLOCK_LEAF) & !(1 << 5 | 1 << 6) == expected
            })
    }
    pub fn map_tables(&mut self, frames: &mut Frames<FRAME_COUNT>) {
        // Newly needed PTs can themselves require identity mappings. The fixed
        // table bound makes this a bounded bootstrap fixed point.
        let mut i = 0;
        while i < self.count {
            let address = self.tables[i];
            self.map(frames, address, address, true, false);
            i += 1;
        }
    }
    /// Whether a present `entry` is a leaf of 2 MiB. Only the block of the sign-in service has
    /// those, in its own space. Everywhere else, and in every other image, one is a fault of
    /// the tables; in a page table the same bit would change the memory type.
    fn large(&self, entry: u64, va: u64, shift: u8) -> bool {
        let large = entry & LARGE != 0;
        #[cfg(feature = "native-auth-tpm")]
        let allowed = shift == 21 && super::m3::derivation::covers(self.asid, va);
        #[cfg(not(feature = "native-auth-tpm"))]
        let allowed = {
            let _ = (va, shift);
            false
        };
        assert!(!large || allowed, "large page");
        large
    }
    pub fn leaf(&self, va: u64) -> u64 {
        let mut table = self.root;
        for shift in [39, 30, 21] {
            let entry = read(table, ((va >> shift) & 511) as usize);
            if entry & PRESENT == 0 || self.large(entry, va, shift) {
                return 0;
            }
            table = entry & ADDRESS;
        }
        read(table, ((va >> 12) & 511) as usize)
    }
    #[cfg(feature = "milestone-m3")]
    pub fn permissions(&self, va: u64) -> Option<(u64, bool, bool, bool)> {
        let mut table = self.root;
        let mut writable = true;
        let mut executable = true;
        let mut user = true;
        for shift in [39, 30, 21, 12] {
            let entry = read(table, ((va >> shift) & 511) as usize);
            if entry & PRESENT == 0 || self.large(entry, va, shift) {
                return None;
            }
            writable &= entry & WRITE != 0;
            executable &= entry & NX == 0;
            user &= entry & USER != 0;
            table = entry & ADDRESS;
        }
        Some((table + (va & (PAGE - 1)), writable, executable, user))
    }
    pub(super) fn block_read_plan(
        &self,
        frames: &Frames<FRAME_COUNT>,
        pointer: u64,
        length: u64,
        pid: u64,
    ) -> Result<kernel_core::user::ChunkPlan<3>, kernel_core::Error> {
        use kernel_core::user;
        // IF=0 and KERNEL exclude table/owner changes during this synchronous
        // validation. Only upper PTE values survive between lookups, never a
        // scratch pointer. The cache dies before this call can return or yield.
        let mut upper = [None; 3];
        user::block_read_plan(pointer, length, pid, |va| {
            let (physical, writable, _, user) = self.block_permissions(va, &mut upper)?;
            let page = physical & !(PAGE - 1);
            let Owner::User(owner, _) = frames.owner(page).ok()? else {
                return None;
            };
            Some(user::PageAccess {
                physical: page,
                owner,
                user,
                writable,
            })
        })
    }
    fn block_permissions(
        &self,
        va: u64,
        upper: &mut [Option<(u64, usize, u64)>; 3],
    ) -> Option<(u64, bool, bool, bool)> {
        let mut table = self.root;
        let mut writable = true;
        let mut executable = true;
        let mut user = true;
        for (level, shift) in [39, 30, 21, 12].into_iter().enumerate() {
            let index = ((va >> shift) & 511) as usize;
            let entry = if level < 3 {
                match upper[level] {
                    Some((saved_table, saved_index, entry))
                        if saved_table == table && saved_index == index =>
                    {
                        entry
                    }
                    _ => {
                        upper[level..].fill(None);
                        let entry = read(table, index);
                        upper[level] = Some((table, index, entry));
                        entry
                    }
                }
            } else {
                // Every output page gets a fresh leaf and frame-owner check.
                read(table, index)
            };
            if entry & PRESENT == 0 || self.large(entry, va, shift) {
                return None;
            }
            writable &= entry & WRITE != 0;
            executable &= entry & NX == 0;
            user &= entry & USER != 0;
            table = entry & ADDRESS;
        }
        Some((table + (va & (PAGE - 1)), writable, executable, user))
    }
    pub fn audit(&self, frames: &Frames<FRAME_COUNT>) {
        assert_eq!(self.leaf(0), 0);
        // SAFETY: Exclusive single-CPU bootstrap, IF=0. Static scratch is distinct
        // from frame metadata and page tables, initialized before every audit.
        let observed = unsafe { &mut *ptr::addr_of_mut!(OBSERVED) };
        observed.fill(Alias {
            writable: 0,
            executable: 0,
            total: 0,
        });
        self.walk(frames, observed, self.root, 4, false, true, false, 0);
        for (i, actual) in observed.iter().enumerate() {
            let expected = frames.alias(i as u64 * PAGE).unwrap();
            assert_eq!(
                *actual, expected,
                "physical alias index differs from actual tables"
            );
            assert!(actual.executable == 0 || actual.writable == 0);
        }
        for &table in &self.tables[..self.count] {
            assert_eq!(frames.owner(table), Ok(Owner::PageTable(0)));
            assert_eq!(
                self.leaf(table) & (PRESENT | WRITE | USER | NX),
                PRESENT | WRITE | NX
            );
        }
    }
    fn walk(
        &self,
        frames: &Frames<FRAME_COUNT>,
        observed: &mut [Alias; FRAME_COUNT],
        table: u64,
        level: u8,
        parent_user: bool,
        parent_write: bool,
        parent_nx: bool,
        virtual_base: u64,
    ) {
        assert!(self.tables[..self.count].contains(&table));
        assert_eq!(frames.owner(table), Ok(Owner::PageTable(0)));
        for i in 0..512 {
            let entry = read(table, i);
            if entry & PRESENT == 0 {
                assert_eq!(entry, 0);
                continue;
            }
            assert_eq!(entry & 128, 0, "huge pages forbidden");
            let user = (level == 4 || parent_user) && entry & USER != 0;
            let writable = parent_write && entry & WRITE != 0;
            let nx = parent_nx || entry & NX != 0;
            let pa = entry & ADDRESS;
            let va = virtual_base | ((i as u64) << (12 + (u64::from(level) - 1) * 9));
            if level > 1 {
                self.walk(frames, observed, pa, level - 1, user, writable, nx, va);
            } else {
                assert!(!user, "M2 has no user mappings");
                if (SCRATCH..SCRATCH + MAX_CPUS as u64 * PAGE).contains(&va)
                    && scratch_active()
                    && va == scratch_slot().0
                {
                    // This CPU's slot maps the table being read right now (the
                    // walk's own transient alias); every other slot must be empty.
                    continue;
                }
                #[cfg(feature = "if0-device-window")]
                if (DEVICE_WINDOW..DEVICE_WINDOW + DEVICE_PAGES as u64 * PAGE).contains(&va)
                    && !shared_memory(va)
                    && !disk_memory(va)
                {
                    let index = ((va - DEVICE_WINDOW) / PAGE) as usize;
                    assert_eq!(
                        pa,
                        NATIVE_DEVICES[index].load(Ordering::Relaxed),
                        "native MMIO physical binding"
                    );
                    assert!(pa >= 0x80000000 && writable && nx);
                    assert_eq!(entry & !(ADDRESS | 32 | 64), PRESENT | WRITE | NX | 8 | 16);
                    continue;
                }
                #[cfg(feature = "native-smp")]
                if va == LAPIC_WINDOW {
                    // MMIO is outside the RAM ownership table; check its exact class.
                    assert_eq!(Some(pa), self.lapic, "LAPIC physical binding");
                    assert!(writable && nx);
                    assert_eq!(entry & !(ADDRESS | 32 | 64), PRESENT | WRITE | NX | 8 | 16);
                    continue;
                }
                #[cfg(any(feature = "framebuffer", feature = "firmware-screen"))]
                if let Some((base, length)) = self.framebuffer {
                    let start = boot_protocol::graphics::FRAMEBUFFER_WINDOW;
                    if (start..start + length).contains(&va) {
                        assert_eq!(pa, base + va - start, "framebuffer physical binding");
                        assert!(writable && nx);
                        assert_eq!(
                            entry & (PRESENT | WRITE | USER | NX | 8 | 16),
                            PRESENT | WRITE | NX | 8 | 16
                        );
                        assert_eq!(
                            entry & !(ADDRESS | PRESENT | WRITE | NX | 8 | 16 | 32 | 64),
                            0
                        );
                        continue;
                    }
                }
                assert!(!matches!(frames.owner(pa).unwrap(), Owner::Free));
                let a = &mut observed[(pa / PAGE) as usize];
                a.total = a.total.checked_add(1).unwrap();
                a.writable += u16::from(writable);
                a.executable += u16::from(!nx);
            }
        }
    }
}
#[cfg(feature = "native-auth-tpm")]
const BLOCK_LEAF: u64 = 512 * PAGE;
#[cfg(feature = "native-auth-tpm")]
fn block_leaf(first: u64, index: u64) -> u64 {
    let pa = first + index * BLOCK_LEAF;
    assert!(pa.is_multiple_of(BLOCK_LEAF) && pa & !ADDRESS == 0);
    pa | PRESENT | WRITE | USER | LARGE | NX
}
fn read(table: u64, index: usize) -> u64 {
    assert_eq!(table % PAGE, 0);
    assert!(index < 512);
    // SAFETY: Callers only follow validated owned PageTable(0) pages. All pages
    // are identity mapped by firmware during building and by our CR3 afterwards.
    // u64 accesses are naturally aligned, no concurrent hardware table writers
    // except CPU A/D bits; volatile observes those and stores preserve ownership.
    unsafe {
        if scratch_active() {
            physical(table, |p| p.cast::<u64>().add(index).read_volatile())
        } else {
            (table as *const u64).add(index).read_volatile()
        }
    }
}
/// How often an entry of a page table was set or cleared. Every entry except the scratch slots
/// is set by `write`, and `destroy` counts the tables of a process that it wipes. So with an
/// equal number every process still has the same pages with the same rights; the accessed and
/// dirty bits of the processor do not count. It rises before the entry changes, so only the
/// holder of KERNEL may read it.
static TABLE_WRITES: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
#[cfg(feature = "milestone-m3")]
pub fn table_writes() -> u64 {
    TABLE_WRITES.load(Ordering::Relaxed)
}
fn write(table: u64, index: usize, value: u64) {
    assert_eq!(table % PAGE, 0);
    assert!(index < 512);
    TABLE_WRITES.fetch_add(1, Ordering::Relaxed);
    // SAFETY: Callers pass validated, exclusively owned PageTable pages; the
    // u64 slot is aligned and in bounds (asserted). Before the CR3 switch tables
    // are identity mapped by firmware, afterwards reached via our identity map or
    // the scratch alias. No Rust references to entries exist and the CPU holding
    // KERNEL (M3) or the BSP (native-smp, ADR-070) is the only software writer.
    // If the table is live under the active CR3
    // (e.g. unmap, read_firmware), the caller invalidates the VA before relying
    // on the new entry.
    unsafe {
        if scratch_active() {
            physical(table, |p| p.cast::<u64>().add(index).write_volatile(value));
        } else {
            (table as *mut u64).add(index).write_volatile(value);
        }
    }
}
/// Release the alias metadata of a cleared leaf `entry`, once every CPU that
/// may cache it has invalidated it (locally on one CPU; a round under SMP).
#[cfg(any(
    feature = "milestone-m3",
    feature = "native-smp",
    feature = "if0-device-window"
))]
pub(super) fn release_leaf(frames: &mut Frames<FRAME_COUNT>, entry: u64) {
    let pa = entry & ADDRESS;
    frames
        .unmap(pa, entry & WRITE != 0, entry & NX == 0)
        .unwrap();
    if frames.alias(pa).unwrap().executable == 0 {
        // SAFETY: All executable leaves were removed and TLB invalidated
        // before the writable scratch prohibition may be released.
        unsafe {
            ptr::addr_of_mut!(EXECUTABLE)
                .cast::<bool>()
                .add((pa / PAGE) as usize)
                .write(false);
        }
    }
}
fn invalidate(va: u64) {
    // SAFETY: CPL0, PCID/PGE disabled; invalidates only THIS CPU's TLB. All
    // profiles but native-smp have one CPU; under native-smp a translation
    // other CPUs may hold additionally needs the smp.rs shootdown before any
    // alias metadata is released or the frame reused.
    unsafe {
        core::arch::asm!("invlpg [{}]",in(reg) va,options(nostack));
    }
}
/// Scratch slots exist (after `begin_scratch`); before that, firmware or our
/// identity map reaches tables and frames directly.
fn scratch_active() -> bool {
    SCRATCH_ENTRY[0].load(Ordering::Acquire) != 0
}
#[cfg(not(feature = "native-smp"))]
fn cpu_index() -> usize {
    0
}
#[cfg(feature = "native-smp")]
fn cpu_index() -> usize {
    // The negative control shares slot 0 on every CPU (the old global slot).
    if cfg!(feature = "test-smp-shared-scratch") {
        0
    } else {
        super::smp::cpu_index()
    }
}
/// This CPU's scratch slot (K-2): its VA and PTE address, nobody else's. The
/// index bound is the assert that no CPU reaches outside the slot table.
fn scratch_slot() -> (u64, *mut u64) {
    let cpu = cpu_index();
    let entry = SCRATCH_ENTRY[cpu].load(Ordering::Acquire) as *mut u64;
    assert!(!entry.is_null());
    (SCRATCH + cpu as u64 * PAGE, entry)
}
/// A slot found in use: a nested scratch operation, or (native-smp) another
/// CPU in the same slot.
fn scratch_busy() -> ! {
    #[cfg(feature = "native-smp")]
    super::smp::scratch_cross();
    #[cfg(not(feature = "native-smp"))]
    panic!("scratch slot busy");
}
fn zero_page(pa: u64) {
    if !scratch_active() {
        zero(pa);
    } else {
        zero_dynamic(pa);
    }
}
pub fn zero_dynamic(pa: u64) {
    physical(pa, |p| {
        // SAFETY: Exclusive zeroing window; callback touches exactly one page.
        unsafe {
            ptr::write_bytes(p, 0, PAGE as usize);
        }
    });
}
/// One temporary supervisor RW/NX page in this CPU's slot. IF=0 and no nested
/// callbacks. The caller owns the frame (or the allocator's unpublished zeroing
/// transition). The PTE is removed and locally invalidated before ownership can
/// be published or freed; no other CPU ever uses this slot's VA (K-2).
///
/// Writing the PTE needs no invalidation, here and in the readers below: the slot was
/// empty and invalidated after its last use, and a processor never caches an entry whose
/// present bit is 0 (Intel SDM vol. 3A, 4.10.4.3; AMD APM vol. 2, 5.5.3). The fence keeps
/// the compiler from moving an access to the page before that write.
pub fn physical<R>(pa: u64, operation: impl FnOnce(*mut u8) -> R) -> R {
    assert_eq!(pa % PAGE, 0);
    assert!(pa != 0 && pa < PAGE * FRAME_COUNT as u64);
    // SAFETY: Scratch PT permanently retained/identitymapped; the slot and its
    // PTE belong to this CPU alone (K-2), IF=0 so nothing on this CPU nests a
    // scratch operation (a busy PTE stops), and the caller has exclusive access
    // to the frame. Raw pointer exists only for this synchronous callback.
    unsafe {
        assert!(
            !ptr::addr_of!(EXECUTABLE)
                .cast::<bool>()
                .add((pa / PAGE) as usize)
                .read(),
            "scratch cannot alias executable frame writable"
        );
        let (va, entry) = scratch_slot();
        if entry.read_volatile() != 0 {
            scratch_busy();
        }
        entry.write_volatile(pa | PRESENT | WRITE | NX);
        compiler_fence(Ordering::SeqCst);
        let result = operation(va as *mut u8);
        entry.write_volatile(0);
        invalidate(va);
        result
    }
}
/// `physical` for one page above the frame pool. The pool has no owner, alias or executable
/// record of it, so the caller must know that it is memory and that nobody uses it now.
#[cfg(feature = "native-auth-tpm")]
pub fn physical_above<R>(pa: u64, operation: impl FnOnce(*mut u8) -> R) -> R {
    assert_eq!(pa & !ADDRESS, 0);
    assert!(pa >= PAGE * FRAME_COUNT as u64);
    // SAFETY: As in `physical`: this CPU's slot and PTE alone, IF=0 and a busy PTE stops. The
    // caller has exclusive access to the page, and the pointer lives only for this callback.
    unsafe {
        let (va, entry) = scratch_slot();
        if entry.read_volatile() != 0 {
            scratch_busy();
        }
        entry.write_volatile(pa | PRESENT | WRITE | NX);
        compiler_fence(Ordering::SeqCst);
        let result = operation(va as *mut u8);
        entry.write_volatile(0);
        invalidate(va);
        result
    }
}
#[cfg(any(feature = "milestone-m4", feature = "if0-device-window"))]
pub fn physical_read<R>(pa: u64, operation: impl FnOnce(*const u8) -> R) -> R {
    assert_eq!(pa % PAGE, 0);
    assert!(pa != 0 && pa < PAGE * FRAME_COUNT as u64);
    // SAFETY: Same serialized scratch lifetime as physical(), but a supervisor
    // RO/NX alias cannot violate W^X even when reading executable input pages.
    unsafe {
        let (va, entry) = scratch_slot();
        if entry.read_volatile() != 0 {
            scratch_busy();
        }
        entry.write_volatile(pa | PRESENT | NX);
        compiler_fence(Ordering::SeqCst);
        let result = operation(va as *const u8);
        entry.write_volatile(0);
        invalidate(va);
        result
    }
}
/// `physical_read` for one page of the copy of the installation medium, which can lie above
/// every frame of the pool.
#[cfg(feature = "native-window-session-installer")]
pub fn medium_read<R>(pa: u64, operation: impl FnOnce(*const u8) -> R) -> R {
    assert_eq!(pa % PAGE, 0);
    let pages = super::medium().unwrap().pages();
    assert!((pages.start..pages.end).contains(&pa) && pa & !ADDRESS == 0);
    // SAFETY: Same serialized scratch lifetime as physical(). The RO/NX alias is of a page
    // that stays reserved until the restart, so nothing else in the kernel owns or writes it.
    unsafe {
        let (va, entry) = scratch_slot();
        if entry.read_volatile() != 0 {
            scratch_busy();
        }
        entry.write_volatile(pa | PRESENT | NX);
        compiler_fence(Ordering::SeqCst);
        let result = operation(va as *const u8);
        entry.write_volatile(0);
        invalidate(va);
        result
    }
}
// ---- L01 R4c weight pool (`native-ai-artifact-weights`), appended so that
// every other image stays byte-identical (K-R4-5; K answers on #534). ----
#[cfg(feature = "native-ai-artifact-weights")]
use kernel_core::weights::WeightPool;
/// First physical page of the weight pool: the page right above the general
/// pool, which never admits a page at or above `FRAME_COUNT`.
#[cfg(feature = "native-ai-artifact-weights")]
pub const WEIGHT_BASE: u64 = FRAME_COUNT as u64;
/// Weight-pool pages, 256 MiB to 1,280 MiB physical; inner index 0 (page
/// `WEIGHT_BASE`) is never admitted, so frames lie in
/// `[(WEIGHT_BASE + 1) * PAGE, (WEIGHT_BASE + WEIGHT_FRAMES) * PAGE)`.
#[cfg(feature = "native-ai-artifact-weights")]
pub const WEIGHT_FRAMES: usize = 262_144;
#[cfg(feature = "native-ai-artifact-weights")]
pub type Weights = WeightPool<WEIGHT_FRAMES>;
#[cfg(feature = "native-ai-artifact-weights")]
fn weight_frame(pa: u64) {
    assert_eq!(pa % PAGE, 0);
    assert!(
        ((WEIGHT_BASE + 1) * PAGE..(WEIGHT_BASE + WEIGHT_FRAMES as u64) * PAGE).contains(&pa),
        "L01: address outside the weight pool"
    );
}
/// K answer Q2: `physical` for one weight frame. Bounded to the weight range;
/// no `EXECUTABLE` lookup, because the pool admits only artifact owners and
/// their only leaves are RO/NX, so a weight frame is never executable. Call
/// it only for a frame in `Filling` or during the allocator's unpublished
/// zeroing/release transition.
#[cfg(feature = "native-ai-artifact-weights")]
pub fn weight_physical<R>(pa: u64, operation: impl FnOnce(*mut u8) -> R) -> R {
    weight_frame(pa);
    // SAFETY: Same serialized scratch protocol as `physical`: this CPU's slot
    // and PTE only (K-2), IF=0 so nothing nests (a busy PTE stops), the PTE is
    // cleared and invalidated before return. The caller owns the frame in
    // `Filling` or in the allocator's unpublished transition, so no other
    // alias writes it; the raw pointer lives only for this callback.
    unsafe {
        let (va, entry) = scratch_slot();
        if entry.read_volatile() != 0 {
            scratch_busy();
        }
        entry.write_volatile(pa | PRESENT | WRITE | NX);
        compiler_fence(Ordering::SeqCst);
        let result = operation(va as *mut u8);
        entry.write_volatile(0);
        invalidate(va);
        result
    }
}
/// K answer Q2: supervisor RO/NX view of one weight frame (fill check,
/// `artifact_read` copy-out, zero proof).
#[cfg(feature = "native-ai-artifact-weights")]
pub fn weight_physical_read<R>(pa: u64, operation: impl FnOnce(*const u8) -> R) -> R {
    weight_frame(pa);
    // SAFETY: Same serialized scratch lifetime as `weight_physical`; a
    // supervisor RO/NX alias cannot write the frame or violate W^X.
    unsafe {
        let (va, entry) = scratch_slot();
        if entry.read_volatile() != 0 {
            scratch_busy();
        }
        entry.write_volatile(pa | PRESENT | NX);
        compiler_fence(Ordering::SeqCst);
        let result = operation(va as *const u8);
        entry.write_volatile(0);
        invalidate(va);
        result
    }
}
/// `zero` callback of `WeightPool::allocate`/`release`.
#[cfg(feature = "native-ai-artifact-weights")]
pub fn zero_weight(pa: u64) {
    weight_physical(pa, |p| {
        // SAFETY: Unpublished or released weight frame; exactly one page.
        unsafe { ptr::write_bytes(p, 0, PAGE as usize) };
    });
}
#[cfg(feature = "native-ai-artifact-weights")]
impl Paging {
    /// K-R4-4 (amended): `pa` has no identity alias in this space, i.e. no
    /// present leaf at `va == pa` that maps `pa`. A present leaf there mapping
    /// another frame is no alias: the M3 per-process kernel stacks sit at
    /// virtual 0x3000_0000+, physical weight frames from 1 GiB of RAM up.
    pub fn identity_absent(&self, pa: u64) -> bool {
        let leaf = self.leaf(pa);
        leaf & PRESENT == 0 || leaf & ADDRESS != pa
    }
}
/// K answer Q4 (K-R4-2): the shared RO/NX directory of the sealed weight
/// artifact. Tables come from the general pool as `PageTable(ARTIFACT_ASID)`;
/// every leaf is recorded only in the weight pool. Layout and flags equal
/// `build_artifact_tables`, which stays unchanged.
#[cfg(feature = "native-ai-artifact-weights")]
pub fn build_weight_tables(
    frames: &mut Frames<FRAME_COUNT>,
    weights: &mut Weights,
    id: u16,
    generation: u32,
    pages: &[u64],
    tables: &mut [u64],
) -> Result<(u64, usize), kernel_core::Error> {
    weights.leaf_preflight(id, generation, pages)?;
    let count = 1 + pages.len().div_ceil(512);
    if count > tables.len() || pages.len() > 512 * 512 {
        return Err(kernel_core::Error::Range);
    }
    let mut built = 0;
    let result = (|| {
        for slot in tables.iter_mut().take(count) {
            *slot = frames.allocate(Owner::PageTable(ARTIFACT_ASID), zero_dynamic)?;
            built += 1;
        }
        let pd = tables[0];
        for (i, &pa) in pages.iter().enumerate() {
            let pt = tables[1 + i / 512];
            if i % 512 == 0 {
                write(pd, i / 512, pt | PRESENT | USER | NX);
            }
            weights.map_leaf(pa)?;
            write(pt, i % 512, pa | PRESENT | USER | NX);
        }
        Ok(pd)
    })();
    match result {
        Ok(pd) => Ok((pd, count)),
        Err(e) => {
            free_weight_tables(frames, weights, &tables[..built], pages);
            Err(e)
        }
    }
}
/// `audit_artifact_tables` for the weight directory, plus: the general pool
/// knows no leaf frame (`Range`), and the kernel space has no `va == pa`
/// leaf for any of them (K-R4-4 c). Reads go through the scratch window.
#[cfg(feature = "native-ai-artifact-weights")]
pub fn audit_weight_tables(
    frames: &Frames<FRAME_COUNT>,
    weights: &Weights,
    kernel: &Paging,
    id: u16,
    generation: u32,
    tables: &[u64],
    pages: &[u64],
) {
    let used = pages.len().div_ceil(512);
    assert!(!pages.is_empty() && tables.len() == 1 + used);
    let pd = tables[0];
    assert_eq!(frames.owner(pd), Ok(Owner::PageTable(ARTIFACT_ASID)));
    for index in 0..512 {
        let expected = if index < used {
            tables[1 + index] | ARTIFACT_LINK_FLAGS
        } else {
            0
        };
        let entry = read(pd, index);
        assert_eq!(entry & DIRTY, 0, "L01: weight PD entry dirty");
        assert_eq!(entry & !ACCESSED, expected, "L01: weight PD entry");
    }
    let sealed = Owner::Artifact {
        id,
        generation,
        sealed: true,
    };
    let alias = Alias {
        writable: 0,
        executable: 0,
        total: 1,
    };
    for (t, &pt) in tables[1..].iter().enumerate() {
        assert_eq!(frames.owner(pt), Ok(Owner::PageTable(ARTIFACT_ASID)));
        for slot in 0..512 {
            let i = t * 512 + slot;
            let Some(&pa) = pages.get(i) else {
                assert_eq!(read(pt, slot), 0, "L01: weight PT tail");
                continue;
            };
            let leaf = read(pt, slot);
            assert_eq!(leaf & DIRTY, 0, "L01: weight leaf dirty");
            assert_eq!(
                leaf & !ACCESSED,
                pa | ARTIFACT_LINK_FLAGS,
                "L01: weight leaf"
            );
            assert_eq!(weights.leaf(pa), Ok((sealed, alias)));
            assert_eq!(frames.owner(pa), Err(kernel_core::Error::Range));
            assert!(kernel.identity_absent(pa), "L01: weight identity alias");
        }
    }
}
/// Drop the leaves recorded by `build_weight_tables` (weight pool) and free
/// its tables (general pool). Only valid with zero links. Single-CPU profile
/// only: the kernel-CR3 flush (K-2) is local, so an SMP caller must first
/// complete a shootdown round before any frame is released.
#[cfg(feature = "native-ai-artifact-weights")]
pub fn free_weight_tables(
    frames: &mut Frames<FRAME_COUNT>,
    weights: &mut Weights,
    tables: &[u64],
    pages: &[u64],
) {
    for (i, &pa) in pages.iter().enumerate() {
        let Some(&pt) = tables.get(1 + i / 512) else {
            break;
        };
        if read(pt, i % 512) != 0 {
            write(pt, i % 512, 0);
            weights.unmap_leaf(pa).unwrap();
        }
    }
    for &table in tables {
        frames
            .free(table, Owner::PageTable(ARTIFACT_ASID), zero_dynamic)
            .unwrap();
    }
}
