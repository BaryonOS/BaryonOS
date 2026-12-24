//! Opt-in, single-BSP QEMU fixture for VT-d, and for AMD in `amd`. No userspace
//! authority is issued. The firmware names one of the two; with both there is none.
//!
//! One validated DRHD, one direct bus-zero requester, legacy three-level
//! translation, 4-KiB pages and register invalidation only. IRQ sources remain
//! masked. Tables and failed initialization resources are permanently retained.
//! The caller must stop the controller and clear PCI bus mastering before
//! `deny_all`; this module never turns translation off or releases DMA frames.
//!
//! Register/table encodings: Intel VT-d Architecture Specification, revision
//! 4.0, sections 3.4.2, 6.5, 6.7, 9.1 and 11.4. Native evidence is separate
//! from the ACPI inventory and from the host device-execution model.

mod amd;

use super::{paging, FRAME_COUNT};
use boot_protocol::acpi::Discovery;
use core::{
    arch::{asm, x86_64::__cpuid},
    ptr,
    sync::atomic::{fence, AtomicBool, Ordering},
};
use kernel_core::{
    device_execution::{DeviceLease, DmaDirection, DmaGrant, PciAddress, MAX_DMA_GRANTS},
    Frames, Owner, PAGE,
};

const WINDOW: u64 = super::paging::IOMMU_MMIO;
pub(super) const IOVA_BASE: u64 = 0x10_0000;
/// All grants together. They end where the one leaf table ends.
const MAX_PAGES: usize = 256;
const _: () = assert!(IOVA_BASE as usize / PAGE as usize + MAX_PAGES <= 512);
const LIMIT: usize = 1_000_000;
/// For `deny_all`, which runs in the timer. The device is off by then, so an IOMMU that does
/// not answer in this time costs no containment.
const DENY_LIMIT: usize = 1_000;
const TE: u32 = 1 << 31;
const SRTP: u32 = 1 << 30;
const INVALIDATE: u64 = 1 << 63;
static TAKEN: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Error {
    Inventory,
    Grant,
    Ownership,
    Address,
    Unsupported,
    Busy,
    Frame,
    Mapping,
    Timeout,
    Invalidation,
    Status,
    FaultOverflow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Fault {
    pub requester: u16,
    pub address: u64,
    /// The page is not there or does not have this right.
    pub denied: bool,
    /// None when the IOMMU does not say, as AMD for a page that is not there.
    pub write: Option<bool>,
}

struct Registers {
    bytes: u64,
    iotlb: u64,
    fault_start: u64,
    fault_count: u16,
    limit: usize,
}

enum Hardware {
    Intel {
        registers: Registers,
        context: u64,
        cache_line: usize,
    },
    Amd(amd::Iommu),
}

/// The pages of one grant, which lie next to each other.
#[derive(Clone, Copy)]
struct Granted {
    physical: u64,
    pages: usize,
    /// Place of the first page behind `IOVA_BASE`.
    first: usize,
    /// 1 reads, 2 writes.
    rights: u64,
}

impl Granted {
    const NONE: Self = Self {
        physical: 0,
        pages: 0,
        first: 0,
        rights: 0,
    };
    /// Index in the leaf table and physical address of each page.
    fn entries(self) -> impl Iterator<Item = (usize, u64)> {
        let base = IOVA_BASE as usize / PAGE as usize + self.first;
        (0..self.pages).map(move |page| (base + page, self.physical + page as u64 * PAGE))
    }
}

/// A hardware-established domain, bound to the live lease by its Rust borrow.
/// The private constructor requires actual table installation, invalidation
/// completion and translation-enable readback. Dropping it releases nothing.
pub(super) struct Domain<'a> {
    _lease: &'a DeviceLease,
    requester: PciAddress,
    hardware: Hardware,
    grants: [Granted; MAX_DMA_GRANTS],
    active: bool,
}

pub(super) fn establish<'a>(
    discovery: &Discovery,
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut paging::Paging,
    lease: &'a DeviceLease,
    grants: &[&DmaGrant],
) -> Result<Domain<'a>, Error> {
    let requester = lease.function_address();
    if requester.segment() != 0 || requester.bus() != 0 {
        return Err(Error::Inventory);
    }
    let (device, function) = (requester.device(), requester.function());
    // At most one of the two exists.
    let intel = discovery.native_dma_unit(device, function);
    let amd = discovery.native_amd_unit(device, function);
    let (register_base, register_bytes, address_width) = match (&intel, &amd) {
        (Some(unit), None) => (
            unit.register_base,
            unit.register_bytes,
            discovery.dmar_host_address_width,
        ),
        (None, Some(unit)) => (
            unit.register_base,
            boot_protocol::ivrs::REGISTER_BYTES,
            discovery
                .ivrs
                .as_ref()
                .map_or(0, |table| table.physical_address_width),
        ),
        _ => return Err(Error::Inventory),
    };
    if grants.is_empty() || grants.len() > MAX_DMA_GRANTS {
        return Err(Error::Grant);
    }
    let mut granted = [Granted::NONE; MAX_DMA_GRANTS];
    let mut count = 0;
    for (index, grant) in grants.iter().enumerate() {
        let range = lease.dma_range(grant).map_err(|_| Error::Grant)?;
        let rights = match lease.dma_direction(grant).map_err(|_| Error::Grant)? {
            DmaDirection::DeviceReads => 1,
            DmaDirection::DeviceWrites => 2,
            DmaDirection::DeviceReadsWrites => 3,
        };
        let pages = ((range.end - range.start) / PAGE) as usize;
        if pages == 0 || pages > MAX_PAGES - count {
            return Err(Error::Grant);
        }
        if granted[..index].iter().any(|other| {
            range.start < other.physical + other.pages as u64 * PAGE && other.physical < range.end
        }) {
            return Err(Error::Address);
        }
        for address in range.clone().step_by(PAGE as usize) {
            if address == 0
                || address >= PAGE * FRAME_COUNT as u64
                || !kernel_core::physical_page_fits(address, address_width)
            {
                return Err(Error::Address);
            }
            if !matches!(frames.owner(address), Ok(Owner::Dma(_))) {
                return Err(Error::Ownership);
            }
        }
        granted[index] = Granted {
            physical: range.start,
            pages,
            first: count,
            rights,
        };
        count += pages;
    }
    // CLFLUSH also supports non-coherent VT-d page walks (QEMU reports C=0).
    // SAFETY: CPUID leaf 1 is present on the supported x86-64 bootstrap CPU;
    // it reads CPU feature registers and does not access memory.
    let cpu = unsafe { __cpuid(1) };
    let cache_line = ((cpu.ebx >> 8) & 0xff) as usize * 8;
    if cpu.edx & (1 << 19) == 0
        || !(16..=256).contains(&cache_line)
        || !cache_line.is_power_of_two()
    {
        return Err(Error::Unsupported);
    }
    if TAKEN
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Err(Error::Busy);
    }
    // Failure from this point deliberately consumes the fixture. Retrying or
    // recycling resources after an uncertain hardware operation is forbidden.
    for offset in (0..register_bytes).step_by(PAGE as usize) {
        paging
            .map_native_device(frames, WINDOW + offset, register_base + offset)
            .map_err(|_| Error::Mapping)?;
    }
    let mut registers = Registers {
        bytes: register_bytes,
        iotlb: 0,
        fault_start: 0,
        fault_count: 0,
        limit: LIMIT,
    };
    let devfn = usize::from(device) * 8 + usize::from(function);
    if let Some(unit) = amd {
        let hardware = amd::Iommu::start(registers, unit, frames, cache_line, devfn, &granted)?;
        return Ok(Domain {
            _lease: lease,
            requester,
            hardware: Hardware::Amd(hardware),
            grants: granted,
            active: true,
        });
    }
    let version = registers.read32(0);
    let cap = registers.read64(8);
    let ecap = registers.read64(16);
    let major = (version >> 4) & 0xf;
    if !(1..=5).contains(&major)
        || cap & (1 << 9) == 0 // 39-bit, three-level second-stage tables.
        || ((cap >> 16) & 0x3f) + 1 < 39
        || cap & ((1 << 54) | (1 << 55)) != (1 << 54) | (1 << 55)
    {
        return Err(Error::Unsupported);
    }
    registers.iotlb = ((ecap >> 8) & 0x3ff) * 16 + 8;
    registers.fault_start = ((cap >> 24) & 0x3ff) * 16;
    registers.fault_count = (((cap >> 40) & 0xff) + 1) as u16;
    let fault_end = registers.fault_start + u64::from(registers.fault_count) * 16;
    if registers.iotlb < 0x88
        || registers.iotlb + 8 > registers.bytes
        || registers.fault_start < 0x80
        || fault_end > registers.bytes
        || registers.fault_count > 16
        || (registers.fault_start < registers.iotlb + 8 && registers.iotlb - 8 < fault_end)
    {
        return Err(Error::Address);
    }
    // No takeover of pre-existing translation, interrupt remapping, queued
    // invalidation or advanced fault logging; all are outside this fixture.
    if registers.read32(0x1c) != 0
        || registers.read64(0x28) & INVALIDATE != 0
        || registers.read64(registers.iotlb) & INVALIDATE != 0
        || registers.read32(0x34) & 0x7f != 0
    {
        return Err(Error::Busy);
    }
    registers.write32(0x38, 1 << 31); // Fault events are polled; MSI stays masked.
    if registers.read32(0x38) & (1 << 31) == 0 {
        return Err(Error::Status);
    }
    for index in 0..registers.fault_count {
        if registers.read64(registers.fault_start + u64::from(index) * 16 + 8) & INVALIDATE != 0 {
            return Err(Error::Busy);
        }
    }
    let mut tables = [0; 5]; // Root, context, level 3, level 2, level 1.
    frames
        .allocate_many(Owner::Kernel, &mut tables, paging::zero_dynamic)
        .map_err(|_| Error::Frame)?;
    table_write(tables[0], 0, tables[1] | 1);
    // Domain 1, AGAW=39; TT=00 selects translation, never pass-through.
    table_write(tables[1], devfn * 2 + 1, (1 << 8) | 1);
    table_write(tables[1], devfn * 2, tables[2] | 1);
    table_write(tables[2], 0, tables[3] | 3);
    table_write(tables[3], 0, tables[4] | 3);
    for grant in granted {
        for (index, page) in grant.entries() {
            table_write(tables[4], index, page | grant.rights);
        }
    }
    for table in tables {
        flush_table(table, cache_line);
    }
    registers.write64(0x20, tables[0]); // Legacy RTADDR, all other requesters absent.
    if registers.read64(0x20) != tables[0] {
        return Err(Error::Status);
    }
    registers.write32(0x18, SRTP);
    registers.wait32(0x1c, SRTP, SRTP)?;
    registers.invalidate()?;
    registers.write32(0x18, TE);
    registers.wait32(0x1c, TE, TE)?;
    if registers.read64(0x20) != tables[0] || registers.read32(0x34) & 0x7f != 0 {
        return Err(Error::Status);
    }
    Ok(Domain {
        _lease: lease,
        requester,
        hardware: Hardware::Intel {
            registers,
            context: tables[1],
            cache_line,
        },
        grants: granted,
        active: true,
    })
}

impl Domain<'_> {
    pub(super) fn translation_enabled(&self) -> bool {
        self.active
            && match &self.hardware {
                Hardware::Intel { registers, .. } => registers.read32(0x1c) & TE != 0,
                Hardware::Amd(iommu) => iommu.enabled(),
            }
    }

    pub(super) fn iova(&self, grant: usize, page: usize) -> Result<u64, Error> {
        let grant = self.grants.get(grant).ok_or(Error::Grant)?;
        if !self.active || page >= grant.pages {
            return Err(Error::Grant);
        }
        Ok(IOVA_BASE + (grant.first + page) as u64 * PAGE)
    }

    pub(super) fn fault(&self) -> Result<Option<Fault>, Error> {
        let registers = match &self.hardware {
            Hardware::Intel { registers, .. } => registers,
            Hardware::Amd(iommu) => return iommu.fault(),
        };
        let status = registers.read32(0x34);
        if status & 1 != 0 {
            return Err(Error::FaultOverflow);
        }
        for index in 0..registers.fault_count {
            let offset = registers.fault_start + u64::from(index) * 16;
            let high = registers.read64(offset + 8);
            if high & INVALIDATE == 0 {
                continue;
            }
            let low = registers.read64(offset);
            if high != registers.read64(offset + 8) || high & (1 << 28) != 0 {
                return Err(Error::Status);
            }
            return Ok(Some(Fault {
                requester: high as u16,
                address: low & !0xfff,
                denied: (high >> 32) as u8 == 5,
                write: Some(high & (1 << 62) == 0),
            }));
        }
        if status & (1 << 1) != 0 {
            Err(Error::Status)
        } else {
            Ok(None)
        }
    }

    /// Called only after controller halt and PCI bus-master clear/readback.
    /// Failure permanently retains all tables/pins; translation stays enabled.
    pub(super) fn deny_all(&mut self) -> Result<(), Error> {
        self.active = false;
        let devfn =
            usize::from(self.requester.device()) * 8 + usize::from(self.requester.function());
        let (registers, context, cache_line) = match &mut self.hardware {
            Hardware::Intel {
                registers,
                context,
                cache_line,
            } => (registers, *context, *cache_line),
            Hardware::Amd(iommu) => return iommu.deny(devfn),
        };
        registers.limit = DENY_LIMIT;
        table_write(context, devfn * 2, 0);
        flush_table(context, cache_line);
        registers.invalidate()?;
        if registers.read32(0x1c) & TE == 0 {
            return Err(Error::Status);
        }
        Ok(())
    }
}

impl Registers {
    fn read32(&self, offset: u64) -> u32 {
        assert!(offset.is_multiple_of(4) && offset + 4 <= self.bytes);
        // SAFETY: The exclusive BSP mapped this validated DRHD aperture UC/NX,
        // supervisor-only. The aligned scalar stays inside its retained mapping;
        // volatile access creates no references and IRQs remain disabled.
        unsafe { ptr::read_volatile((WINDOW + offset) as *const u32) }
    }

    fn read64(&self, offset: u64) -> u64 {
        assert!(offset.is_multiple_of(8) && offset + 8 <= self.bytes);
        // SAFETY: Same exclusive, aligned and permanently mapped MMIO aperture
        // as read32; this is a native 64-bit register access with no references.
        unsafe { ptr::read_volatile((WINDOW + offset) as *const u64) }
    }

    fn write32(&self, offset: u64, value: u32) {
        assert!(offset.is_multiple_of(4) && offset + 4 <= self.bytes);
        // SAFETY: The validated UC/NX MMIO range remains owned by this BSP.
        // Only named protocol registers receive aligned volatile scalar writes;
        // no reference or pointer outlives this synchronous access.
        unsafe { ptr::write_volatile((WINDOW + offset) as *mut u32, value) }
        fence(Ordering::SeqCst);
    }

    fn write64(&self, offset: u64, value: u64) {
        assert!(offset.is_multiple_of(8) && offset + 8 <= self.bytes);
        // SAFETY: Same exclusive mapped MMIO contract as write32, with a native
        // aligned 64-bit transaction; the high byte triggers register commands.
        unsafe { ptr::write_volatile((WINDOW + offset) as *mut u64, value) }
        fence(Ordering::SeqCst);
    }

    fn wait32(&self, offset: u64, mask: u32, expected: u32) -> Result<(), Error> {
        for _ in 0..self.limit {
            if self.read32(offset) & mask == expected {
                return Ok(());
            }
            core::hint::spin_loop();
        }
        Err(Error::Timeout)
    }

    fn wait_invalidation(&self, offset: u64, actual: u64) -> Result<(), Error> {
        for _ in 0..self.limit {
            let value = self.read64(offset);
            if value & INVALIDATE == 0 {
                return if value & (actual * 3) == actual {
                    Ok(())
                } else {
                    Err(Error::Invalidation)
                };
            }
            core::hint::spin_loop();
        }
        Err(Error::Timeout)
    }

    fn invalidate(&self) -> Result<(), Error> {
        if self.read64(0x28) & INVALIDATE != 0 || self.read64(self.iotlb) & INVALIDATE != 0 {
            return Err(Error::Busy);
        }
        self.write64(0x28, INVALIDATE | (1 << 61));
        self.wait_invalidation(0x28, 1 << 59)?;
        // CAP.DRD/DWD were required; complete global IOTLB invalidation with
        // both translated reads and writes drained before returning success.
        self.write64(self.iotlb, INVALIDATE | (1 << 60) | (1 << 49) | (1 << 48));
        self.wait_invalidation(self.iotlb, 1 << 57)
    }
}

fn table_write(page: u64, index: usize, value: u64) {
    assert!(index < 512);
    paging::physical(page, |base| {
        // SAFETY: A new, exclusively kernel-owned page is held permanently.
        // The scratch callback exposes one aligned 4-KiB RW/NX mapping only;
        // index was bounded and this volatile scalar creates no aliases.
        unsafe { base.cast::<u64>().add(index).write_volatile(value) }
    });
}

fn flush_table(page: u64, cache_line: usize) {
    fence(Ordering::SeqCst);
    paging::physical(page, |base| {
        for offset in (0..PAGE as usize).step_by(cache_line) {
            // SAFETY: CPUID established CLFLUSH support and cache-line size.
            // Every operand lies within the owned, aligned scratch page; no
            // pointer escapes the callback. The trailing fence orders writeback.
            unsafe {
                asm!("clflush [{}]", in(reg) base.add(offset), options(nostack, preserves_flags))
            }
        }
        fence(Ordering::SeqCst);
    });
}
