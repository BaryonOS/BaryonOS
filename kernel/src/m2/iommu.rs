//! Opt-in, single-BSP QEMU fixture for VT-d, and for AMD in `amd`. No userspace
//! authority is issued. The firmware names one of the two; with both there is none.
//!
//! One Intel unit, set up once with every device refused; devices are added while translation
//! is on. For one behind bridges the caller has checked that its requests keep their number.
//! Legacy tables of three or four levels, 4-KiB pages and register invalidation only.
//! Tables and failed initialization resources are permanently retained.
//! A device can still send interrupts of its own choice: that needs interrupt remapping.
//! The caller must stop the controller and clear PCI bus mastering before
//! `deny_all`; this module never turns translation off or releases DMA frames.
//!
//! Register/table encodings: Intel VT-d Architecture Specification, revision
//! 4.0, sections 3.4.2, 6.5, 6.7, 9.1, 9.3 and 11.4; the sections 10.4 are those of revision
//! 3.0. Native evidence is separate from the ACPI inventory and from the host
//! device-execution model.

mod amd;

use super::{paging, FRAME_COUNT};
use crate::serial;
use boot_protocol::{
    acpi::Discovery,
    dmar::{Abilities, Unfit},
};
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
/// Status bits that a command must repeat: all but those that work once (10.4.4).
const KEEP: u32 = 0x96ff_ffff;
const INVALIDATE: u64 = 1 << 63;
/// Protected memory enable register: on, and its status (10.4.16).
const PROTECTED: u64 = 0x64;
const PROTECTED_ON: u32 = 1 << 31 | 1;
/// An entry that is not present and whose faults are not recorded (9.3).
const SILENT: u64 = 2;
static TAKEN: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Error {
    Inventory,
    Grant,
    Ownership,
    Address,
    /// The unit cannot do what is needed.
    Unsupported,
    /// The unit is on, or another one is in use.
    Busy,
    /// Memory that the firmware protects stays out of reach of the device.
    Protected,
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

/// The Intel unit in use. It stays on until the computer restarts.
struct Unit {
    base: u64,
    registers: Registers,
    cache_line: usize,
    /// Physical addresses must be below this many bits.
    address_width: u8,
    levels: u8,
    /// One entry for each bus, which names the table with an entry for each device.
    root: u64,
    /// The table of every bus without a device of ours: all of them are refused.
    others: u64,
    devices: u64,
}
static mut UNIT: Option<Unit> = None;

/// A caller keeps the reference for one step only.
fn unit() -> Option<&'static mut Unit> {
    // SAFETY: One processor uses this with interrupts off: M2 before M3 starts, and then the
    // tick with KERNEL held. No caller nests another or keeps the reference.
    unsafe { (*ptr::addr_of_mut!(UNIT)).as_mut() }
}

enum Hardware {
    Intel,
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
    root_bridge: Option<[u8; 2]>,
    grants: &[&DmaGrant],
) -> Result<Domain<'a>, Error> {
    let requester = lease.function_address();
    if requester.segment() != 0 || (requester.bus() != 0) != root_bridge.is_some() {
        return Err(Error::Inventory);
    }
    let (device, function) = (requester.device(), requester.function());
    // At most one of the two exists. AMD is for bus 0 only.
    let (intel, amd) = match root_bridge {
        Some(bridge) => (discovery.intel_unit_behind(bridge).ok(), None),
        None => (
            discovery.intel_unit(device, function).ok(),
            discovery.native_amd_unit(device, function),
        ),
    };
    let (register_base, register_bytes, address_width) = match (&intel, &amd) {
        (Some(unit), None) => (
            unit.register_base,
            // Behind the window of the kernel there is nothing that it uses.
            unit.register_bytes.min(paging::IOMMU_BYTES),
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
    let devfn = usize::from(device) * 8 + usize::from(function);
    if intel.is_some() {
        if unit().is_none() {
            let new = Unit::start(
                frames,
                paging,
                (register_base, register_bytes),
                cache_line,
                address_width,
            )?;
            // SAFETY: As in `unit`; there is no reference to the empty slot.
            unsafe { *ptr::addr_of_mut!(UNIT) = Some(new) };
        }
        let unit = unit().ok_or(Error::Busy)?;
        if unit.base != register_base {
            return Err(Error::Busy);
        }
        unit.attach(frames, requester.bus(), devfn, &granted)?;
        return Ok(Domain {
            _lease: lease,
            requester,
            hardware: Hardware::Intel,
            grants: granted,
            active: true,
        });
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
    let registers = Registers {
        bytes: register_bytes,
        iotlb: 0,
        fault_start: 0,
        fault_count: 0,
        limit: LIMIT,
    };
    let unit = amd.ok_or(Error::Inventory)?;
    let hardware = amd::Iommu::start(registers, unit, frames, cache_line, devfn, &granted)?;
    Ok(Domain {
        _lease: lease,
        requester,
        hardware: Hardware::Amd(hardware),
        grants: granted,
        active: true,
    })
}

impl Unit {
    /// Turns translation on with every device refused.
    fn start(
        frames: &mut Frames<FRAME_COUNT>,
        paging: &mut paging::Paging,
        (base, bytes): (u64, u64),
        cache_line: usize,
        address_width: u8,
    ) -> Result<Self, Error> {
        // A failure from here on uses the unit up. Trying again after an uncertain hardware
        // operation is forbidden, and so is the reuse of its memory.
        if TAKEN.swap(true, Ordering::AcqRel) {
            return Err(Error::Busy);
        }
        for offset in (0..bytes).step_by(PAGE as usize) {
            paging
                .map_native_device(frames, WINDOW + offset, base + offset)
                .map_err(|_| Error::Mapping)?;
        }
        let mut registers = Registers {
            bytes,
            iotlb: 0,
            fault_start: 0,
            fault_count: 0,
            limit: LIMIT,
        };
        let found = Abilities::new(
            registers.read32(0),
            registers.read64(8),
            registers.read64(16),
            registers.read32(0x1c),
            bytes,
        )
        .map_err(|unfit| match unfit {
            Unfit::Hardware => Error::Unsupported,
            Unfit::InUse => Error::Busy,
        })?;
        registers.iotlb = found.iotlb;
        registers.fault_start = found.faults;
        registers.fault_count = found.fault_count;
        if registers.read64(0x28) & INVALIDATE != 0
            || registers.read64(registers.iotlb) & INVALIDATE != 0
        {
            return Err(Error::Busy);
        }
        registers.write32(0x38, 1 << 31); // Fault events are polled; MSI stays masked.
        if registers.read32(0x38) & (1 << 31) == 0 {
            return Err(Error::Status);
        }
        // A fault from the time of the firmware must not count as one of ours.
        for index in 0..registers.fault_count {
            registers.write64(registers.fault_record(index) + 8, INVALIDATE);
        }
        registers.write32(0x34, 0x7d);
        if registers.read32(0x34) & 0x7f != 0 {
            return Err(Error::Status);
        }
        // Root, and one context for all buses, until `context` gives a bus its own.
        let mut tables = [0; 2];
        allocate(frames, &mut tables, address_width)?;
        let [root, others] = tables;
        for entry in 0..256 {
            table_write(others, entry * 2, SILENT);
            // A missing entry here cannot be silent, so every bus has one.
            table_write(root, entry * 2, others | 1);
        }
        for table in tables {
            flush_table(table, cache_line);
        }
        registers.write64(0x20, root); // Legacy tables.
        if registers.read64(0x20) != root {
            return Err(Error::Status);
        }
        registers.command(SRTP)?;
        registers.invalidate()?;
        registers.command(TE)?;
        if registers.read64(0x20) != root {
            return Err(Error::Status);
        }
        // After translation, never before: until now these ranges were the only protection.
        // A device that they stop leaves no fault, so it would only look dead.
        if found.protected_ranges && registers.read32(PROTECTED) & PROTECTED_ON != 0 {
            registers.write32(PROTECTED, 0);
            registers
                .wait32(PROTECTED, PROTECTED_ON, 0)
                .map_err(|_| Error::Protected)?;
        }
        // One test image takes four levels where the unit has both, because QEMU has no unit
        // with only four.
        let four = cfg!(feature = "test-xhci-readonly-fault") && registers.read64(8) >> 10 & 1 != 0;
        let levels = if four { 4 } else { found.levels };
        serial::hex(b"IOMMU:LEVELS:", levels.into());
        Ok(Self {
            base,
            registers,
            cache_line,
            address_width,
            levels,
            root,
            others,
            devices: 0,
        })
    }

    /// The table of a bus with a device of ours. `None`: the shared one, which never changes.
    fn context(&self, bus: u8) -> Option<u64> {
        let table = table_read(self.root, usize::from(bus) * 2) & !(PAGE - 1);
        (table != self.others).then_some(table)
    }

    /// Gives this bus its own table, in which every device is refused, as in the shared one.
    /// The caller empties the caches after its last change.
    fn new_context(&mut self, frames: &mut Frames<FRAME_COUNT>, bus: u8) -> Result<u64, Error> {
        let mut table = [0];
        allocate(frames, &mut table, self.address_width)?;
        for entry in 0..256 {
            table_write(table[0], entry * 2, SILENT);
        }
        flush_table(table[0], self.cache_line);
        table_write(self.root, usize::from(bus) * 2, table[0] | 1);
        flush_table(self.root, self.cache_line);
        Ok(table[0])
    }

    /// Lets one device reach its pages, while translation is on.
    fn attach(
        &mut self,
        frames: &mut Frames<FRAME_COUNT>,
        bus: u8,
        devfn: usize,
        granted: &[Granted],
    ) -> Result<(), Error> {
        let context = match self.context(bus) {
            Some(context) => context,
            None => self.new_context(frames, bus)?,
        };
        let mut tables = [0; 4];
        let tables = &mut tables[..usize::from(self.levels)];
        allocate(frames, tables, self.address_width)?;
        for pair in tables.windows(2) {
            table_write(pair[0], 0, pair[1] | 3);
        }
        for grant in granted {
            for (index, page) in grant.entries() {
                table_write(tables[tables.len() - 1], index, page | grant.rights);
            }
        }
        for table in tables.iter() {
            flush_table(*table, self.cache_line);
        }
        self.devices += 1;
        // The half with the present bit comes last, so the entry is never valid by half.
        // TT=00: requests with an address that the device translated itself are refused.
        let depth = u64::from(self.levels) - 2;
        table_write(context, devfn * 2 + 1, self.devices << 8 | depth);
        flush_table(context, self.cache_line);
        table_write(context, devfn * 2, tables[0] | 1);
        flush_table(context, self.cache_line);
        self.registers.invalidate()?;
        if self.registers.read32(0x1c) & TE == 0 {
            return Err(Error::Status);
        }
        Ok(())
    }

    /// The first recorded fault of this device. Those of other devices are thrown away: some
    /// graphics units are known to record them although the entry says not to.
    fn fault(&self, requester: u16) -> Result<Option<Fault>, Error> {
        let registers = &self.registers;
        let status = registers.read32(0x34);
        let mut seen = false;
        for index in 0..registers.fault_count {
            let offset = registers.fault_record(index);
            let high = registers.read64(offset + 8);
            if high & INVALIDATE == 0 {
                continue;
            }
            seen = true;
            if high as u16 != requester {
                registers.write64(offset + 8, INVALIDATE);
                continue;
            }
            let low = registers.read64(offset);
            // Bit 28: neither a read nor a write.
            if high != registers.read64(offset + 8) || high & (1 << 28) != 0 {
                return Err(Error::Status);
            }
            return Ok(Some(Fault {
                requester,
                address: low & !0xfff,
                denied: (high >> 32) as u8 == 5,
                write: Some(high & (1 << 62) == 0),
            }));
        }
        // A lost record can have been one of ours, so a neighbour that fills all of them stops
        // this device too.
        if status & 1 != 0 {
            return Err(Error::FaultOverflow);
        }
        if status & 2 != 0 && !seen {
            return Err(Error::Status);
        }
        Ok(None)
    }

    fn deny(&mut self, bus: u8, devfn: usize) -> Result<(), Error> {
        let context = self.context(bus).ok_or(Error::Status)?;
        self.registers.limit = DENY_LIMIT;
        table_write(context, devfn * 2, SILENT);
        flush_table(context, self.cache_line);
        let result = self.registers.invalidate();
        self.registers.limit = LIMIT;
        result?;
        if self.registers.read32(0x1c) & TE == 0 {
            return Err(Error::Status);
        }
        Ok(())
    }
}

fn allocate(
    frames: &mut Frames<FRAME_COUNT>,
    tables: &mut [u64],
    address_width: u8,
) -> Result<(), Error> {
    frames
        .allocate_many(Owner::Kernel, tables, paging::zero_dynamic)
        .map_err(|_| Error::Frame)?;
    let fits = |table: &u64| kernel_core::physical_page_fits(*table, address_width);
    if tables.iter().all(fits) {
        Ok(())
    } else {
        Err(Error::Address)
    }
}

impl Domain<'_> {
    pub(super) fn translation_enabled(&self) -> bool {
        self.active
            && match &self.hardware {
                Hardware::Intel => unit().is_some_and(|unit| unit.registers.read32(0x1c) & TE != 0),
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
        match &self.hardware {
            Hardware::Intel => {
                let requester = u16::from(self.requester.bus()) << 8 | self.devfn() as u16;
                unit().ok_or(Error::Status)?.fault(requester)
            }
            Hardware::Amd(iommu) => iommu.fault(),
        }
    }

    /// The number of the device on its bus.
    fn devfn(&self) -> usize {
        usize::from(self.requester.device()) * 8 + usize::from(self.requester.function())
    }

    /// Called only after controller halt and PCI bus-master clear/readback.
    /// Failure permanently retains all tables/pins; translation stays enabled.
    pub(super) fn deny_all(&mut self) -> Result<(), Error> {
        self.active = false;
        let (bus, devfn) = (self.requester.bus(), self.devfn());
        match &mut self.hardware {
            Hardware::Intel => unit().ok_or(Error::Status)?.deny(bus, devfn),
            Hardware::Amd(iommu) => iommu.deny(devfn),
        }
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

    fn fault_record(&self, index: u16) -> u64 {
        self.fault_start + u64::from(index) * 16
    }

    /// Turns one thing on and leaves the others as they are (10.4.4).
    fn command(&self, bit: u32) -> Result<(), Error> {
        self.write32(0x18, self.read32(0x1c) & KEEP | bit);
        self.wait32(0x1c, bit, bit)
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

fn table_read(page: u64, index: usize) -> u64 {
    assert!(index < 512);
    paging::physical_read(page, |base| {
        // SAFETY: As in `table_write`: one aligned word of a table that only the kernel
        // writes, behind the bounded scratch mapping.
        unsafe { base.cast::<u64>().add(index).read_volatile() }
    })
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
