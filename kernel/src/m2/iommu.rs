//! Opt-in, single-BSP QEMU fixture for VT-d, and for AMD in `amd`. No userspace
//! authority is issued. The firmware names one of the two; with both there is none.
//!
//! One unit, set up once with every device refused; devices are added while translation is on.
//! Each has its own tables, its own number and its own faults, so it reaches only its own
//! pages. For one behind bridges the caller has checked that its requests keep their number.
//! It is then the only one, unless `ports` made those bridges refuse the number of another.
//! On Intel: legacy tables of three or four levels, 4-KiB pages and register invalidation.
//! Tables and failed initialization resources are permanently retained.
//! The kernel polls every device, so an interrupt of a device never has a purpose. AMD refuses
//! them in the entry of the device (but see `amd`), Intel with a table in which nothing is present. An Intel unit
//! without such a table, or with firmware that forbids it, leaves them open and reports it.
//! The caller clears PCI bus mastering before `deny`, or right after it when a port was lost.
//! This module never turns translation off or releases DMA frames.
//!
//! Register/table encodings: Intel VT-d Architecture Specification, revision
//! 4.0, sections 3.4.2, 5.1, 6.5, 6.7, 9.1, 9.3, 9.9 and 11.4; the sections 10.4 are those of revision
//! 3.0. Native evidence is separate from the ACPI inventory and from the host
//! device-execution model.

mod amd;

use super::{paging, FRAME_COUNT};
use crate::serial;
use boot_protocol::{
    acpi::{Availability, Discovery},
    dmar::{Abilities, Unfit},
};
use core::{
    arch::{asm, x86_64::__cpuid},
    ptr,
    sync::atomic::{fence, AtomicBool, Ordering},
};
use kernel_core::{
    device_execution::{DeviceLease, DmaDirection, DmaGrant, PciAddress, MAX_DMA_GRANTS},
    dma_faults::{Fault, Faults},
    Frames, Owner, PAGE,
};

const WINDOW: u64 = super::paging::IOMMU_MMIO;
pub(super) const IOVA_BASE: u64 = 0x10_0000;
/// All grants together. They end where the one leaf table ends.
const MAX_PAGES: usize = 256;
const _: () = assert!(IOVA_BASE as usize / PAGE as usize + MAX_PAGES <= 512);
const LIMIT: usize = 1_000_000;
/// For `deny` and `allow`, which run in the timer. The entry is already gone from memory when
/// `deny` waits. An IOMMU that does not answer in time may still know it, so the pages are never
/// used for anything else.
const TIMER_LIMIT: usize = 1_000;
/// The USB controller, the NVMe disk, and the sound card where the kernel has a driver for it.
const DEVICES: usize = if cfg!(feature = "native-hda") { 3 } else { 2 };
const TE: u32 = 1 << 31;
const SRTP: u32 = 1 << 30;
/// The command queue, the table for interrupts, and the use of that table.
const QIE: u32 = 1 << 26;
const SIRTP: u32 = 1 << 24;
const IRE: u32 = 1 << 25;
/// Lets interrupts of the old form pass the table. The kernel never sets it, and refuses a unit
/// in which it is on.
const OLD_FORM: u32 = 1 << 23;
/// Status bits that a command must repeat: all but those that work once (10.4.4).
const KEEP: u32 = 0x96ff_ffff;
const INVALIDATE: u64 = 1 << 63;
/// Protected memory enable register: on, and its status (10.4.16).
const PROTECTED: u64 = 0x64;
const PROTECTED_ON: u32 = 1 << 31 | 1;
/// An entry that is not present and whose faults are not recorded (9.3).
const SILENT: u64 = 2;
/// A write of a device to these addresses is an interrupt. No table of pages is asked for it.
pub(super) const INTERRUPTS: u64 = 0xfee0_0000;
static TAKEN: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Error {
    Inventory,
    Grant,
    Ownership,
    Address,
    /// The unit cannot do what is needed.
    Unsupported,
    /// The unit is on, another one is in use, or it cannot keep one more device apart.
    Busy,
    /// The device tried to reach something else. It gets no access again.
    Fault,
    /// Memory that the firmware protects stays out of reach of the device.
    Protected,
    Frame,
    Mapping,
    Timeout,
    Invalidation,
    Status,
    FaultOverflow,
}

struct Registers {
    bytes: u64,
    iotlb: u64,
    fault_start: u64,
    fault_count: u16,
    limit: usize,
}

/// The unit in use. It stays on until the computer restarts.
struct Unit {
    base: u64,
    hardware: Hardware,
    faults: Faults<Error, DEVICES>,
    /// Its devices so far, and whether one of them is behind a bridge.
    devices: usize,
    bridged: bool,
}
static mut UNIT: Option<Unit> = None;

/// A caller keeps the reference for one step only.
fn unit() -> Option<&'static mut Unit> {
    // SAFETY: One processor uses this with interrupts off: M2 before M3 starts, and then the
    // tick with KERNEL held. No caller nests another or keeps the reference.
    unsafe { (*ptr::addr_of_mut!(UNIT)).as_mut() }
}

enum Hardware {
    Intel(Intel),
    Amd(amd::Iommu),
}

struct Intel {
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
    /// The bits that must stay on.
    on: u32,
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
    /// The entry of the device while it may reach its pages.
    entry: [u64; 2],
    grants: [Granted; MAX_DMA_GRANTS],
    active: bool,
    /// It never had access to its pages.
    new: bool,
}

/// Where a device is, for the question whether it can share a unit with another.
#[derive(Clone, Copy)]
#[cfg_attr(not(feature = "native-xhci-probe"), allow(dead_code))]
pub(super) struct Place {
    /// Device and function on bus 0: of the device itself, or of the bridge above it.
    pub root: [u8; 2],
    pub bridged: bool,
    /// The whole way to it.
    #[cfg(feature = "nvme-disk")]
    pub path: pci_core::bridge::PciPath,
}

/// The firmware describes no IOMMU. Doubt is a no.
pub(super) fn absent(discovery: &Discovery) -> bool {
    // A damaged IVRS still has an entry in the ACPI root.
    discovery.availability == Availability::MissingDmar && !discovery.has_ivrs
}

pub(super) fn establish<'a>(
    discovery: &Discovery,
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut paging::Paging,
    lease: &'a DeviceLease,
    bridges: &[pci_core::PciAddress],
    grants: &[&DmaGrant],
) -> Result<Domain<'a>, Error> {
    let requester = lease.function_address();
    let root_bridge = bridges
        .first()
        .map(|bridge| [bridge.device, bridge.function]);
    if requester.segment() != 0 || (requester.bus() != 0) != root_bridge.is_some() {
        return Err(Error::Inventory);
    }
    #[cfg(feature = "native-xhci-probe")]
    let released = super::xhci::released();
    #[cfg(not(feature = "native-xhci-probe"))]
    let released = None;
    // At most one of the two exists.
    let intel = match root_bridge {
        Some(bridge) => discovery.intel_unit_behind(bridge, released),
        None => discovery.intel_unit(requester.device(), requester.function(), released),
    }
    .ok();
    let amd = discovery.native_amd_unit(number(requester));
    // A bridge above the device for which the firmware wants memory is not only ours.
    let bridge_id = |at: &pci_core::PciAddress| {
        u16::from(at.bus) << 8 | u16::from(at.device << 3 | at.function)
    };
    if amd.is_some()
        && bridges
            .iter()
            .map(bridge_id)
            .any(|id| discovery.amd_memory_for(id))
    {
        return Err(Error::Inventory);
    }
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
    if unit().is_none() {
        // The kernel can write only the memory that it manages.
        let device_table = super::pci_root()
            .amd_table()
            .filter(|table| table.end <= PAGE * FRAME_COUNT as u64);
        if amd.is_some() && device_table.is_none() {
            return Err(Error::Frame);
        }
        // A failure from here on uses the unit up. Trying again after an uncertain hardware
        // operation is forbidden, and so is the reuse of its memory.
        if TAKEN.swap(true, Ordering::AcqRel) {
            return Err(Error::Busy);
        }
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
        let hardware = match amd {
            Some(unit) => Hardware::Amd(amd::Iommu::start(
                registers,
                unit,
                discovery
                    .ivrs
                    .iter()
                    .flat_map(|table| table.interrupt_sources()),
                device_table.map_or(0, |table| table.start),
                frames,
                cache_line,
            )?),
            None => Hardware::Intel(Intel::start(
                registers,
                frames,
                cache_line,
                address_width,
                discovery.dmar_structures.interrupts,
            )?),
        };
        // SAFETY: As in `unit`; there is no reference to the empty slot.
        unsafe {
            *ptr::addr_of_mut!(UNIT) = Some(Unit {
                base: register_base,
                hardware,
                faults: Faults::new(),
                devices: 0,
                bridged: false,
            });
        }
    }
    let unit = unit().ok_or(Error::Busy)?;
    unit.admit(register_base, number(requester), root_bridge.is_some())?;
    let entry = match &mut unit.hardware {
        Hardware::Intel(unit) => unit.attach(frames, number(requester), &granted),
        Hardware::Amd(unit) => unit.attach(frames, number(requester), &granted),
    }
    .inspect_err(|error| {
        // Without memory for its tables this device gets nothing. At most its bus got a table that
        // refuses everything. Devices that have their entry go on; the place of this one stays
        // taken. Every other failure is one of the unit itself.
        if !matches!(error, Error::Frame | Error::Address) {
            unit.faults.fail(*error);
        }
    })?;
    Ok(Domain {
        _lease: lease,
        requester,
        entry,
        grants: granted,
        active: false,
        new: true,
    })
}

/// How a device names itself in its requests.
fn number(place: PciAddress) -> u16 {
    u16::from(place.bus()) << 8 | u16::from(place.device()) << 3 | u16::from(place.function())
}

impl Unit {
    /// Whether one more device can use this unit. From then on it is one of its devices.
    fn admit(&mut self, base: u64, requester: u16, bridged: bool) -> Result<(), Error> {
        if let Some(error) = self.faults.failed() {
            return Err(error);
        }
        // A device behind a bridge can send the number of another device, and only the bridge
        // can refuse that. With one device there are no pages of another to reach.
        #[cfg(feature = "nvme-disk")]
        let refused = super::ports::relied();
        #[cfg(not(feature = "nvme-disk"))]
        let refused = false;
        if self.base != base
            || self.devices != 0 && (self.bridged || bridged) && !refused
            || !self.faults.follow(requester)
        {
            return Err(Error::Busy);
        }
        self.devices += 1;
        self.bridged |= bridged;
        Ok(())
    }

    /// What this device did wrong. The same answer from then on. After a command that the unit
    /// did not confirm, or when it no longer keeps devices in, every device gets that error.
    fn fault(&mut self, requester: u16) -> Result<Option<Fault>, Error> {
        if !self.enabled() {
            self.faults.fail(Error::Status);
        }
        match &mut self.hardware {
            Hardware::Intel(unit) => unit.collect(&mut self.faults),
            Hardware::Amd(unit) => unit.collect(&mut self.faults),
        }
        self.faults.of(requester).ok_or(Error::Status)?
    }

    fn registers(&mut self) -> &mut Registers {
        match &mut self.hardware {
            Hardware::Intel(unit) => &mut unit.registers,
            Hardware::Amd(unit) => &mut unit.registers,
        }
    }

    fn enabled(&self) -> bool {
        match &self.hardware {
            Hardware::Intel(unit) => unit.enabled(),
            Hardware::Amd(unit) => unit.enabled(),
        }
    }

    /// Lets the device reach its pages (`Some`) or nothing. A failure is kept for every device:
    /// `Domain::allow` asks for it first. Taking pages away is still tried after one.
    fn change(&mut self, requester: u16, entry: Option<[u64; 2]>) -> Result<(), Error> {
        self.change_within(TIMER_LIMIT, requester, entry)
    }

    fn change_within(
        &mut self,
        limit: usize,
        requester: u16,
        entry: Option<[u64; 2]>,
    ) -> Result<(), Error> {
        self.registers().limit = limit;
        let result = match &mut self.hardware {
            Hardware::Intel(unit) => unit.change(requester, entry),
            Hardware::Amd(unit) => unit.change(requester, entry),
        };
        self.registers().limit = LIMIT;
        result.inspect_err(|error| self.faults.fail(*error))
    }
}

impl Intel {
    /// Turns translation on with every device refused. The registers are mapped.
    fn start(
        mut registers: Registers,
        frames: &mut Frames<FRAME_COUNT>,
        cache_line: usize,
        address_width: u8,
        may_remap: bool,
    ) -> Result<Self, Error> {
        let found = Abilities::new(
            registers.read32(0),
            registers.read64(8),
            registers.read64(16),
            registers.read32(0x1c),
            registers.bytes,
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
        let mut on = TE;
        #[cfg(feature = "native-nvme-probe")]
        let may_remap = may_remap && PRETEND.load(Ordering::Relaxed) != FORBIDDEN;
        if may_remap && found.remaps_interrupts {
            let mut tables = [0; 2];
            allocate(frames, &mut tables, address_width)?;
            registers.close_interrupts(tables, cache_line)?;
            on |= IRE;
            serial::write(b"IOMMU:INTERRUPTS:CLOSED\n");
        } else if found.remaps_interrupts {
            serial::write(b"IOMMU:INTERRUPTS:OPEN:FIRMWARE\n");
        } else {
            serial::write(b"IOMMU:INTERRUPTS:OPEN:HARDWARE\n");
        }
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
            registers,
            cache_line,
            address_width,
            levels,
            root,
            others,
            devices: 0,
            on,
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

    /// Makes the tables of one more device, while translation is on. It stays refused.
    fn attach(
        &mut self,
        frames: &mut Frames<FRAME_COUNT>,
        requester: u16,
        granted: &[Granted],
    ) -> Result<[u64; 2], Error> {
        let bus = (requester >> 8) as u8;
        if self.context(bus).is_none() {
            self.new_context(frames, bus)?;
        }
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
        // TT=00: requests with an address that the device translated itself are refused.
        let depth = u64::from(self.levels) - 2;
        let entry = [tables[0] | 1, self.devices << 8 | depth];
        // Also for the new table of its bus.
        self.change(requester, None)?;
        Ok(entry)
    }

    fn enabled(&self) -> bool {
        self.registers.read32(0x1c) & (self.on | OLD_FORM) == self.on
    }

    /// Gives every recorded fault to its device, and makes room for the next ones.
    fn collect(&self, faults: &mut Faults<Error, DEVICES>) {
        let registers = &self.registers;
        let status = registers.read32(0x34);
        // Bit 1 is on as long as a record is filled.
        if status & 3 == 0 {
            return;
        }
        let mut seen = false;
        for index in 0..registers.fault_count {
            let offset = registers.fault_record(index);
            let high = registers.read64(offset + 8);
            if high & INVALIDATE == 0 {
                continue;
            }
            seen = true;
            let low = registers.read64(offset);
            let reason = (high >> 32) as u8;
            // Refused by the table for interrupts. The record has no address then.
            let interrupt = matches!(reason, 0x20..=0x26);
            // Bit 28: neither a read nor a write.
            if high != registers.read64(offset + 8) || high & (1 << 28) != 0 && !interrupt {
                faults.unclear(Error::Status);
            } else {
                faults.record(Fault {
                    requester: high as u16,
                    address: if interrupt { INTERRUPTS } else { low & !0xfff },
                    // Write and read of a page that is not there or lacks the right.
                    denied: interrupt || matches!(reason, 5 | 6),
                    write: Some(interrupt || high & (1 << 62) == 0),
                });
            }
            registers.write64(offset + 8, INVALIDATE);
        }
        // A lost record can have been one of ours, so a neighbour that fills all of them stops
        // our devices too.
        if status & 1 != 0 {
            faults.unclear(Error::FaultOverflow);
            registers.write32(0x34, 1);
        }
        if status & 2 != 0 && !seen {
            faults.unclear(Error::Status);
        }
    }

    fn change(&mut self, requester: u16, entry: Option<[u64; 2]>) -> Result<(), Error> {
        let context = self.context((requester >> 8) as u8).ok_or(Error::Status)?;
        let at = usize::from(requester as u8) * 2;
        let [low, high] = entry.unwrap_or([SILENT, 0]);
        // The half with the present bit goes first and comes last, so the entry is never valid
        // by half.
        for (word, value) in [(0, SILENT), (1, high), (0, low)] {
            table_write(context, at + word, value);
            flush_table(context, self.cache_line);
        }
        self.registers.invalidate()?;
        if self.enabled() {
            Ok(())
        } else {
            Err(Error::Status)
        }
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

/// For the trial: whether the entry of this device leads to pages, read from the table that
/// the unit uses, and what it did wrong.
#[cfg(feature = "native-nvme-probe")]
pub(super) fn state(requester: u16) -> Option<(bool, Result<Option<Fault>, Error>)> {
    let unit = unit()?;
    let open = match &unit.hardware {
        Hardware::Intel(unit) => {
            let context = unit.context((requester >> 8) as u8)?;
            table_read(context, usize::from(requester as u8) * 2) & 1 != 0
        }
        Hardware::Amd(unit) => unit.open(requester),
    };
    Some((open, unit.fault(requester)))
}
/// For the trial: whether an Intel unit holds a record that the kernel did not read yet.
#[cfg(feature = "native-hda-beside")]
pub(super) fn pending() -> bool {
    unit().is_some_and(|unit| match &unit.hardware {
        Hardware::Intel(unit) => unit.registers.read32(0x34) & 2 != 0,
        Hardware::Amd(_) => false,
    })
}
/// For the trial: takes the pages of a device away while its bus mastering is still on.
#[cfg(feature = "native-nvme-probe")]
pub(super) fn withhold(requester: u16) -> Result<(), Error> {
    unit().ok_or(Error::Status)?.change(requester, None)
}

/// For the trial, before the first device: `FORBIDDEN`, as if the firmware does not let the kernel
/// use the table for interrupts, or `NO_ANSWER`, as if the queue does not answer in time.
#[cfg(feature = "native-nvme-probe")]
pub(super) static PRETEND: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);
#[cfg(feature = "native-nvme-probe")]
pub(super) const FORBIDDEN: u8 = 1;
#[cfg(feature = "native-nvme-probe")]
pub(super) const NO_ANSWER: u8 = 2;
/// For the trial: as `withhold`, but the kernel does not wait, as if the unit did not answer in
/// time.
#[cfg(feature = "native-nvme-probe")]
pub(super) fn expire(requester: u16) -> Result<(), Error> {
    unit()
        .ok_or(Error::Status)?
        .change_within(0, requester, None)
}
/// For the trial: the answer to one more device on bus 0.
#[cfg(feature = "native-nvme-probe")]
pub(super) fn admit(requester: u16) -> Result<(), Error> {
    let unit = unit().ok_or(Error::Status)?;
    unit.admit(unit.base, requester, false)
}

impl Domain<'_> {
    /// The device can reach its own pages and nothing else.
    pub(super) fn translation_enabled(&self) -> bool {
        self.active && unit().is_some_and(|unit| unit.enabled())
    }

    pub(super) fn iova(&self, grant: usize, page: usize) -> Result<u64, Error> {
        let grant = self.grants.get(grant).ok_or(Error::Grant)?;
        if page >= grant.pages {
            return Err(Error::Grant);
        }
        Ok(IOVA_BASE + (grant.first + page) as u64 * PAGE)
    }

    pub(super) fn fault(&self) -> Result<Option<Fault>, Error> {
        let unit = unit().ok_or(Error::Status)?;
        let requester = number(self.requester);
        let found = unit.fault(requester);
        // After a lost record the log of an AMD unit stands still, so nothing after it is seen.
        if !self.new || found.is_ok() || matches!(unit.hardware, Hardware::Amd(_)) {
            return found;
        }
        // Other devices can have filled the records since the unit is on.
        unit.faults.forgive_lost(requester);
        unit.faults.of(requester).ok_or(Error::Status)?
    }

    /// What this device does wrong is refused and not recorded. The records are shared: a device
    /// that fills them stops every other one. For a device that the computer can do without, and
    /// before its first `allow`.
    #[cfg(feature = "native-hda")]
    pub(super) fn record_nothing(&mut self) -> Result<(), Error> {
        match unit().ok_or(Error::Status)?.hardware {
            // The bit for a closed entry is also the one for an open entry (9.3).
            Hardware::Intel(_) => self.entry[0] |= SILENT,
            // It has other bits for this, which are not used yet.
            Hardware::Amd(_) => return Err(Error::Unsupported),
        }
        Ok(())
    }

    /// Takes the pages away. Called after PCI bus-master clear/readback, except when a port was
    /// lost: then the pages go first, because another device can use this number. Failure
    /// permanently retains all tables/pins; translation stays enabled.
    pub(super) fn deny(&mut self) -> Result<(), Error> {
        self.active = false;
        let unit = unit().ok_or(Error::Status)?;
        unit.change(number(self.requester), None)
    }

    /// Lets the device reach its pages: at the first start and again after `deny`, with bus
    /// mastering still off. Never after a fault, or a failed command for any device.
    pub(super) fn allow(&mut self) -> Result<(), Error> {
        if self.fault()?.is_some() {
            return Err(Error::Fault);
        }
        self.new = false;
        let unit = unit().ok_or(Error::Status)?;
        if let Err(error) = unit.change(number(self.requester), Some(self.entry)) {
            // An entry that was not confirmed must not stay.
            let _ = self.deny();
            return Err(error);
        }
        self.active = true;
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

    /// Refuses every interrupt of every device that this unit answers for. The unit remembers
    /// entries, and only its queue makes it forget them. So the queue is on for that one
    /// command, before translation, and the registers do the rest as before.
    fn close_interrupts(&self, [table, queue]: [u64; 2], cache_line: usize) -> Result<(), Error> {
        const ENTRIES_256: u64 = 7;
        const FORGET_INTERRUPTS: u64 = 4;
        /// Writes the upper half of this word to the address in the next one, after the first.
        const REPORT: u64 = 5 | 1 << 5 | 1 << 6;
        const TAIL: u64 = 2 << 4;
        /// Far behind the two commands.
        const ANSWER: usize = 510;
        const DONE: u64 = 1;
        // The table is a new page of zeros: no entry is present.
        for (word, value) in [
            FORGET_INTERRUPTS,
            0,
            REPORT | DONE << 32,
            queue + ANSWER as u64 * 8,
        ]
        .into_iter()
        .enumerate()
        {
            table_write(queue, word, value);
        }
        for page in [table, queue] {
            flush_table(page, cache_line);
        }
        self.write64(0xb8, table | ENTRIES_256);
        self.write64(0x88, 0);
        self.write64(0x90, queue);
        self.command(SIRTP)?;
        self.command(QIE)?;
        // QEMU shows the address of the queue only while the queue is on.
        if self.read64(0xb8) != table | ENTRIES_256 || self.read64(0x90) != queue {
            return Err(Error::Status);
        }
        self.write64(0x88, TAIL);
        #[cfg(feature = "native-nvme-probe")]
        let limit = if PRETEND.load(Ordering::Relaxed) == NO_ANSWER {
            0
        } else {
            self.limit
        };
        #[cfg(not(feature = "native-nvme-probe"))]
        let limit = self.limit;
        let done = (0..limit).any(|_| {
            core::hint::spin_loop();
            table_read(queue, ANSWER) as u32 == DONE as u32 && self.read64(0x80) == TAIL
        });
        // Bits 4 to 6: the queue stopped at an error.
        if !done || self.read32(0x34) & 0x70 != 0 {
            return Err(Error::Invalidation);
        }
        self.write32(0x18, self.read32(0x1c) & KEEP & !QIE);
        self.wait32(0x1c, QIE, 0)?;
        if self.read32(0x1c) & OLD_FORM != 0 {
            return Err(Error::Status);
        }
        self.command(IRE)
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
        // SAFETY: The kernel holds this page permanently, for this table only.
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
