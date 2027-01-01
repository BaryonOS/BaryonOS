//! Bounded ACPI handoff and firmware-table discovery.
//!
//! The loader copies only the fixed-size UEFI RSDP into the retained BootInfo
//! page. Kernel callers provide a physical reader that validates firmware-memory
//! ownership before mapping each table.
use crate::dmar::{self, Named, Structures};
use crate::ivrs::{Ivrs, Unit, MOST_REGISTER_BYTES, REGISTER_BYTES};
use crate::{MemoryMap, PAGE_SIZE};

pub const HANDOFF_OFFSET: u64 = 192;
pub const HANDOFF_SIZE: usize = 64;
pub const HANDOFF_MAGIC: [u8; 8] = *b"NOSACPI\0";
pub const HANDOFF_VERSION: u16 = 1;
pub const MAX_TABLE_SIZE: usize = 4096;
pub const MAX_MCFG_REGIONS: usize = 32;
pub const MAX_DMAR_UNITS: usize = 16;
/// Enabled processor entries retained from one MADT; more fails the MADT closed.
pub const MAX_MADT_CPUS: usize = 32;
const MADT_FIXED_SIZE: usize = 44;
const ACPI_HEADER_SIZE: usize = 36;

const SOURCE_NONE: u8 = 0;
pub const SOURCE_ACPI_10: u8 = 1;
pub const SOURCE_ACPI_20: u8 = 2;
const SOURCE_REJECTED: u8 = 3;
const HANDOFF_CAPTURED: u8 = 1;
const HANDOFF_UNAVAILABLE: u8 = 0;
const HANDOFF_REJECTED: u8 = 2;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AcpiHandoff {
    pub magic: [u8; 8],
    pub version: u16,
    pub size: u16,
    pub state: u8,
    pub source: u8,
    pub rsdp_len: u8,
    pub reserved0: u8,
    pub rsdp: [u8; 36],
    pub reserved1: [u8; 12],
}

const _: () = assert!(core::mem::size_of::<AcpiHandoff>() == HANDOFF_SIZE);

impl AcpiHandoff {
    pub const fn unavailable() -> Self {
        Self {
            magic: HANDOFF_MAGIC,
            version: HANDOFF_VERSION,
            size: HANDOFF_SIZE as u16,
            state: HANDOFF_UNAVAILABLE,
            source: SOURCE_NONE,
            rsdp_len: 0,
            reserved0: 0,
            rsdp: [0; 36],
            reserved1: [0; 12],
        }
    }

    pub const fn rejected() -> Self {
        Self {
            magic: HANDOFF_MAGIC,
            version: HANDOFF_VERSION,
            size: HANDOFF_SIZE as u16,
            state: HANDOFF_REJECTED,
            source: SOURCE_REJECTED,
            rsdp_len: 0,
            reserved0: 0,
            rsdp: [0; 36],
            reserved1: [0; 12],
        }
    }

    pub fn captured(source: u8, rsdp: &[u8]) -> Result<Self, Error> {
        if !matches!(source, SOURCE_ACPI_10 | SOURCE_ACPI_20)
            || !matches!(rsdp.len(), 20 | 36)
            || (source == SOURCE_ACPI_10) != (rsdp.len() == 20)
        {
            return Err(Error::Handoff);
        }
        let mut result = Self::unavailable();
        result.state = HANDOFF_CAPTURED;
        result.source = source;
        result.rsdp_len = rsdp.len() as u8;
        result.rsdp[..rsdp.len()].copy_from_slice(rsdp);
        Ok(result)
    }

    pub fn validate(&self) -> Result<Option<&[u8]>, Error> {
        if self.magic != HANDOFF_MAGIC
            || self.version != HANDOFF_VERSION
            || usize::from(self.size) != HANDOFF_SIZE
            || self.reserved0 != 0
            || self.reserved1 != [0; 12]
        {
            return Err(Error::Handoff);
        }
        match (self.state, self.source, self.rsdp_len) {
            (HANDOFF_UNAVAILABLE, SOURCE_NONE, 0) if self.rsdp == [0; 36] => Ok(None),
            (HANDOFF_REJECTED, SOURCE_REJECTED, 0) if self.rsdp == [0; 36] => Err(Error::Handoff),
            (HANDOFF_CAPTURED, SOURCE_ACPI_10, 20) if self.rsdp[20..] == [0; 16] => {
                Ok(Some(&self.rsdp[..20]))
            }
            (HANDOFF_CAPTURED, SOURCE_ACPI_20, 36) => Ok(Some(&self.rsdp)),
            _ => Err(Error::Handoff),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Handoff,
    Rsdp,
    Address,
    Read,
    TableHeader,
    TableLength,
    Checksum,
    RootShape,
    DuplicateTable,
    Mcfg,
    Dmar,
    Ivrs,
    Madt,
    Capacity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Availability {
    MissingHandoff,
    RejectedHandoff,
    InvalidTables,
    MissingMcfg,
    MissingDmar,
    DmarWithoutUnits,
    DiscoveryComplete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct McfgRegion {
    /// Firmware address of bus zero, even when the first bus is nonzero.
    pub base: u64,
    pub segment: u16,
    pub start_bus: u8,
    pub end_bus: u8,
}

impl McfgRegion {
    /// Physical ECAM bytes occupied by the advertised buses. This is inventory
    /// only. It does not grant mapping rights or narrow device exclusions.
    pub fn ecam_range(&self) -> Option<core::ops::Range<u64>> {
        if self.base == 0 || !self.base.is_multiple_of(1 << 20) || self.start_bus > self.end_bus {
            return None;
        }
        let start = self.base.checked_add(u64::from(self.start_bus) << 20)?;
        let end = self.base.checked_add((u64::from(self.end_bus) + 1) << 20)?;
        (end <= 1 << 52).then_some(start..end)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmarUnit {
    pub register_base: u64,
    pub register_bytes: u64,
    pub segment: u16,
    pub include_all: bool,
    pub named: Named,
}

const EMPTY_MCFG: McfgRegion = McfgRegion {
    base: 0,
    segment: 0,
    start_bus: 0,
    end_bus: 0,
};
const EMPTY_DMAR: DmarUnit = DmarUnit {
    register_base: 0,
    register_bytes: 0,
    segment: 0,
    include_all: false,
    named: Named::NONE,
};

/// One enabled processor from the MADT. `apic_id` is the 8-bit xAPIC ID for
/// type-0 entries and the 32-bit x2APIC ID for type-9 entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MadtCpu {
    pub apic_id: u32,
    pub uid: u32,
    pub x2apic: bool,
}

const EMPTY_CPU: MadtCpu = MadtCpu {
    apic_id: 0,
    uid: 0,
    x2apic: false,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MadtStatus {
    Missing,
    /// Malformed, duplicate or over-capacity MADT. SMP stays unavailable; the
    /// other ACPI inventory is independent of this failure.
    Invalid,
    Valid,
}

/// Processor inventory only. Nothing here starts a processor or grants an
/// interrupt route; the kernel revalidates the base against IA32_APIC_BASE.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Madt {
    pub status: MadtStatus,
    pub local_apic_base: u64,
    pub pcat_compat: bool,
    pub cpus: [MadtCpu; MAX_MADT_CPUS],
    pub cpu_count: u8,
    /// Disabled but online-capable (hot-add) entries; never started at boot.
    pub online_capable: u8,
    /// Disabled entries that are not online-capable.
    pub disabled: u8,
    pub io_apic_count: u8,
}

impl Madt {
    const fn unavailable(status: MadtStatus) -> Self {
        Self {
            status,
            local_apic_base: 0,
            pcat_compat: false,
            cpus: [EMPTY_CPU; MAX_MADT_CPUS],
            cpu_count: 0,
            online_capable: 0,
            disabled: 0,
            io_apic_count: 0,
        }
    }

    pub fn cpus(&self) -> &[MadtCpu] {
        if self.status == MadtStatus::Valid {
            &self.cpus[..usize::from(self.cpu_count)]
        } else {
            &[]
        }
    }
}

/// What the firmware says about the TPM. Nothing here asks the TPM itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TpmTable {
    Absent,
    /// Damaged, too long, or named twice.
    Unclear,
    Found {
        /// How to give it a command: 6 is the FIFO interface, 7 the command/response buffer.
        start_method: u32,
        /// Address of the control area. Not checked against anything.
        control_area: u64,
    },
}

impl TpmTable {
    /// The control area is at 40 and the start method at 48. The tables that QEMU 8.2 makes for
    /// its `tpm-crb` and `tpm-tis` read right this way: 7 at `0xFED40040`, and 6.
    fn parse(table: &[u8]) -> Result<Self, Error> {
        validate_table(table, b"TPM2")?;
        Ok(Self::Found {
            start_method: read_u32(table, 48)?,
            control_area: read_u64(table, 40)?,
        })
    }
}

/// Memory that the firmware reserved for devices, as start and end: the structures of DMAR 8.4
/// and the memory definitions of IVRS. The memory map should list it as reserved too; this is
/// for firmware that forgot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceMemory {
    ranges: [(u64, u64); 8],
    count: usize,
}

impl DeviceMemory {
    pub(crate) const NONE: Self = Self {
        ranges: [(0, 0); 8],
        count: 0,
    };

    /// When all places are taken the last one grows, so it can name too much and never too little.
    pub(crate) fn add(&mut self, start: u64, end: u64) {
        if let Some(place) = self.ranges.get_mut(self.count) {
            *place = (start, end);
            self.count += 1;
        } else {
            let last = &mut self.ranges[self.count - 1];
            *last = (last.0.min(start), last.1.max(end));
        }
    }

    pub fn ranges(&self) -> impl Iterator<Item = (u64, u64)> + Clone + '_ {
        self.ranges[..self.count].iter().copied()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Discovery {
    pub availability: Availability,
    pub mcfg: [McfgRegion; MAX_MCFG_REGIONS],
    pub mcfg_count: u8,
    pub dmar: [DmarUnit; MAX_DMAR_UNITS],
    pub dmar_count: u8,
    pub dmar_host_address_width: u8,
    pub dmar_structures: Structures,
    pub(crate) memory_for_devices: DeviceMemory,
    /// The root names the table of AMD IOMMUs, also when that table is damaged.
    pub has_ivrs: bool,
    pub ivrs: Option<Ivrs>,
    /// `place_units` found nothing else where the registers of the AMD IOMMUs are.
    ivrs_placed: bool,
    pub madt: Madt,
    /// Physical address of the single FADT (`FACP`) root entry, 0 when absent
    /// or duplicated. Only the header signature is checked here; consumers
    /// must read and validate the table themselves.
    pub fadt: u64,
    /// Physical address of the DMAR table, 0 without one. Its structures are not checked for
    /// anyone who reads it again.
    pub dmar_table: u64,
    /// Address of the first IVRS table, also of a damaged one, or zero.
    pub ivrs_table: u64,
    /// As `fadt`, for the watchdog action table (`WDAT`).
    pub wdat: u64,
    pub tpm: TpmTable,
}

impl Discovery {
    pub const fn empty(availability: Availability) -> Self {
        Self {
            availability,
            mcfg: [EMPTY_MCFG; MAX_MCFG_REGIONS],
            mcfg_count: 0,
            dmar: [EMPTY_DMAR; MAX_DMAR_UNITS],
            dmar_count: 0,
            dmar_host_address_width: 0,
            dmar_structures: Structures::NONE,
            memory_for_devices: DeviceMemory::NONE,
            has_ivrs: false,
            ivrs: None,
            ivrs_placed: false,
            madt: Madt::unavailable(MadtStatus::Missing),
            fadt: 0,
            dmar_table: 0,
            ivrs_table: 0,
            wdat: 0,
            tpm: TpmTable::Absent,
        }
    }

    /// The memory that the firmware reserved for devices, in the structures known here. `None`: a table that could name some is
    /// not readable, so any memory can be theirs.
    pub fn device_memory(&self) -> Option<impl Iterator<Item = (u64, u64)> + Clone + '_> {
        let unread = matches!(
            self.availability,
            Availability::MissingHandoff
                | Availability::RejectedHandoff
                | Availability::InvalidTables
        );
        if unread || self.has_ivrs && self.ivrs.is_none() {
            return None;
        }
        Some(self.memory_for_devices.ranges())
    }

    /// Whether this page belongs to an IOMMU or to PCI configuration space, or may do
    /// so: without a table of that space, with more than one segment, whose devices
    /// nobody searches, or when the table of AMD IOMMUs could not be read as a whole.
    pub fn claims(&self, page: u64) -> bool {
        let known = &self.mcfg[..usize::from(self.mcfg_count)];
        let amd = match &self.ivrs {
            None => !self.has_ivrs,
            Some(table) => !table.has_other_blocks && !table.units().is_empty(),
        };
        !amd || known.is_empty()
            || known.iter().any(|region| region.segment != 0)
            || self.names(page, PAGE_SIZE)
    }

    /// Whether these `bytes` from `start` touch an IOMMU or the PCI configuration space of
    /// any segment that the tables name. An AMD unit counts with the most registers that it
    /// can have.
    pub fn names(&self, start: u64, bytes: u64) -> bool {
        let amd = self.ivrs.as_ref().map_or(&[][..], |table| table.units());
        let overlaps = |base: u64, size: u64| {
            start < base.saturating_add(size) && base < start.saturating_add(bytes)
        };
        self.mcfg[..usize::from(self.mcfg_count)]
            .iter()
            .any(|region| overlaps(region.base, (u64::from(region.end_bus) + 1) << 20))
            || self.dmar[..usize::from(self.dmar_count)]
                .iter()
                .any(|unit| overlaps(unit.register_base, unit.register_bytes))
            || amd
                .iter()
                .any(|unit| overlaps(unit.register_base, MOST_REGISTER_BYTES))
    }

    /// The page with all configuration registers of this function of segment 0, for access
    /// through memory. `None` when that is unclear: no region has the bus, the table names
    /// another segment, or the page lies in memory, among the fixed devices below 4 GiB or in
    /// the registers of an IOMMU. The map may
    /// list it as reserved (0) or as device memory (11), or leave it out. The table can still
    /// be wrong: compare the page with the usual configuration space before a write.
    pub fn configuration_page(
        &self,
        map: &MemoryMap<'_>,
        [bus, device, function]: [u8; 3],
    ) -> Option<u64> {
        let regions = &self.mcfg[..usize::from(self.mcfg_count)];
        if device > 31 || function > 7 || regions.iter().any(|region| region.segment != 0) {
            return None;
        }
        let region = (regions.iter()).find(|it| (it.start_bus..=it.end_bus).contains(&bus))?;
        region.ecam_range()?;
        let place = u64::from(bus) << 8 | u64::from(device) << 3 | u64::from(function);
        let page = region.base + place * PAGE_SIZE;
        let apart = |start: u64, bytes: u64| {
            page + PAGE_SIZE <= start || start.saturating_add(bytes) <= page
        };
        let amd = self.ivrs.as_ref().map_or(&[][..], |table| table.units());
        let (fixed, end) = crate::registers::PLATFORM;
        (apart(fixed, end - fixed)
            && (0..map.len())
                .filter_map(|i| map.descriptor(i))
                .all(|part| {
                    matches!(part.memory_type, 0 | 11)
                        || apart(part.physical_start, part.number_of_pages * PAGE_SIZE)
                })
            && self.dmar[..usize::from(self.dmar_count)]
                .iter()
                .all(|unit| apart(unit.register_base, unit.register_bytes))
            && amd
                .iter()
                .all(|unit| apart(unit.register_base, MOST_REGISTER_BYTES)))
        .then_some(page)
    }

    /// ACPI discovery is only inventory; no IOMMU is enabled by this interface.
    pub const fn dma_execution_allowed(self) -> bool {
        false
    }

    /// The AMD unit that can contain the function with this ID (bus, device and function), on a
    /// computer without the Intel table.
    pub fn native_amd_unit(&self, id: u16) -> Option<&Unit> {
        if self.availability != Availability::MissingDmar || !self.ivrs_placed {
            return None;
        }
        self.ivrs.as_ref()?.unit_for_id(id)
    }

    /// Whether the firmware wants some memory to stay reachable for the device with this ID behind
    /// an AMD unit. Without that table, no.
    pub fn amd_memory_for(&self, id: u16) -> bool {
        self.ivrs
            .as_ref()
            .is_some_and(|table| table.has_memory_for(id))
    }

    /// Compare the registers of the IOMMUs with the memory map. The table can name any
    /// address, and the driver writes there: not to memory, so also not to the kernel or to
    /// a page table, and not to the configuration space of PCI or to another unit. The map
    /// may list the registers as reserved (0) or as device memory (11), or leave them out.
    /// Until this call `intel_unit` and `native_amd_unit` name nothing.
    pub fn place_units(&mut self, map: &MemoryMap<'_>) {
        let pci = &self.mcfg[..usize::from(self.mcfg_count)];
        let free = |start: u64, end: u64| {
            outside_memory(map, start, end)
                && pci.iter().all(|region| {
                    // The address counts from bus 0, whatever the first bus is.
                    let after = region.base + ((u64::from(region.end_bus) + 1) << 20);
                    end <= region.base || after <= start
                })
        };
        self.ivrs_placed = self.ivrs.as_ref().is_some_and(|table| {
            (table.units().iter())
                .all(|unit| free(unit.register_base, unit.register_base + REGISTER_BYTES))
        });
        let units = &self.dmar[..usize::from(self.dmar_count)];
        self.dmar_structures.placed = units.iter().enumerate().all(|(index, unit)| {
            let (start, end) = (unit.register_base, unit.register_base + unit.register_bytes);
            free(start, end)
                && units[..index].iter().all(|other| {
                    end <= other.register_base
                        || other.register_base + other.register_bytes <= start
                })
        });
    }

    /// The page with the whole configuration space of a function of segment 0. `None` when the
    /// firmware does not name its bus, or when the page is in memory. The table can still be
    /// wrong: compare what is there with the usual access before a write.
    pub fn config_page(
        &self,
        map: &MemoryMap<'_>,
        bus: u8,
        device: u8,
        function: u8,
    ) -> Option<u64> {
        let region = self.mcfg[..usize::from(self.mcfg_count)]
            .iter()
            .find(|r| r.segment == 0 && (r.start_bus..=r.end_bus).contains(&bus))?;
        if device > 31 || function > 7 {
            return None;
        }
        // The address counts from bus 0, whatever the first bus is.
        let step = u64::from(bus) << 20 | u64::from(device) << 15 | u64::from(function) << 12;
        let page = region.base.checked_add(step)?;
        outside_memory(map, page, page + PAGE_SIZE).then_some(page)
    }

    /// In-place equivalent of `empty`: every count gates its array, so no
    /// stale entry stays observable and no large temporary is built.
    fn reset(&mut self, availability: Availability) {
        self.availability = availability;
        self.mcfg_count = 0;
        self.dmar_count = 0;
        self.dmar_host_address_width = 0;
        self.dmar_structures = Structures::NONE;
        self.memory_for_devices = DeviceMemory::NONE;
        self.has_ivrs = false;
        self.ivrs = None;
        self.ivrs_placed = false;
        self.madt.status = MadtStatus::Missing;
        self.madt.cpu_count = 0;
        self.madt.online_capable = 0;
        self.madt.disabled = 0;
        self.madt.io_apic_count = 0;
        self.madt.local_apic_base = 0;
        self.madt.pcat_compat = false;
        self.fadt = 0;
        self.dmar_table = 0;
        self.ivrs_table = 0;
        self.wdat = 0;
        self.tpm = TpmTable::Absent;
    }
}

/// Caller-owned table buffers (8 KiB). The kernel keeps one in static
/// bootstrap memory so discovery never puts them on its 16-KiB stack.
pub struct Scratch {
    root: [u8; MAX_TABLE_SIZE],
    table: [u8; MAX_TABLE_SIZE],
}

impl Scratch {
    pub const fn new() -> Self {
        Self {
            root: [0; MAX_TABLE_SIZE],
            table: [0; MAX_TABLE_SIZE],
        }
    }
}

impl Default for Scratch {
    fn default() -> Self {
        Self::new()
    }
}

/// Reads only the physical spans requested by the parser. Kernel implementations
/// must validate each span against the firmware memory map before mapping it.
pub trait PhysicalRead {
    fn read(&mut self, address: u64, output: &mut [u8]) -> Result<(), Error>;
}

/// Whether the kernel reads tables here: each page lies in memory that `map` lists for them (9 =
/// ACPI reclaim, 10 = ACPI NVS). The loader asks the same where it must know the kernel's answer.
pub fn readable(map: &MemoryMap<'_>, address: u64, length: usize) -> bool {
    let pages = || {
        let end = address.checked_add(u64::try_from(length).ok()?)?;
        let end = end.checked_next_multiple_of(PAGE_SIZE)?;
        (address != 0 && end <= 1 << 52).then_some((address & !(PAGE_SIZE - 1), end))
    };
    pages().is_some_and(|(start, end)| covers(map, start, end, &[9, 10]))
}

/// True when every byte of `start..end` lies in descriptors of `types`.
pub fn covers(map: &MemoryMap<'_>, start: u64, end: u64, types: &[u32]) -> bool {
    let mut cursor = start;
    while cursor < end {
        let next = (0..map.len()).find_map(|index| {
            let d = map.descriptor(index)?;
            // `MemoryMap::new` checked that no end overflows.
            let after = d.physical_start + d.number_of_pages * PAGE_SIZE;
            (types.contains(&d.memory_type) && d.physical_start <= cursor && cursor < after)
                .then_some(after)
        });
        let Some(next) = next else {
            return false;
        };
        cursor = next;
    }
    true
}

/// Discover bounded MCFG and DMAR descriptors, the MADT processor
/// inventory and the single FADT address. All tables are checksummed, length-limited, and read through
/// `PhysicalRead`; unknown root entries are ignored after validating their
/// address shape. MADT content errors only mark `madt` invalid.
pub fn discover(handoff: &AcpiHandoff, reader: &mut impl PhysicalRead) -> Discovery {
    let mut scratch = Scratch::new();
    let mut result = Discovery::empty(Availability::InvalidTables);
    discover_into(handoff, reader, &mut scratch, &mut result);
    result
}

/// `discover` with caller-provided scratch and result, for small stacks.
pub fn discover_into(
    handoff: &AcpiHandoff,
    reader: &mut impl PhysicalRead,
    scratch: &mut Scratch,
    result: &mut Discovery,
) {
    match handoff.validate() {
        Ok(Some(rsdp)) => {
            result.reset(Availability::InvalidTables);
            if discover_tables(rsdp, reader, scratch, result).is_err() {
                result.reset(Availability::InvalidTables);
            }
        }
        Ok(None) => result.reset(Availability::MissingHandoff),
        Err(_) => result.reset(Availability::RejectedHandoff),
    }
}

/// The map lists nothing here, or only reserved addresses (0) and device memory (11).
fn outside_memory(map: &MemoryMap<'_>, start: u64, end: u64) -> bool {
    (0..map.len()).filter_map(|i| map.descriptor(i)).all(|d| {
        // `MemoryMap::new` refuses a range that does not fit.
        let after = d.physical_start + d.number_of_pages * PAGE_SIZE;
        matches!(d.memory_type, 0 | 11) || end <= d.physical_start || after <= start
    })
}

fn discover_tables(
    rsdp: &[u8],
    reader: &mut impl PhysicalRead,
    scratch: &mut Scratch,
    result: &mut Discovery,
) -> Result<(), Error> {
    let root_address = parse_rsdp(rsdp)?;
    let mut root_header = [0u8; ACPI_HEADER_SIZE];
    reader
        .read(root_address, &mut root_header)
        .map_err(|_| Error::Read)?;
    let root_signature: &[u8; 4] = root_header[..4]
        .try_into()
        .map_err(|_| Error::TableHeader)?;
    if root_signature != b"XSDT" && root_signature != b"RSDT" {
        return Err(Error::TableHeader);
    }
    let root_length = table_length(&root_header)?;
    let entry_size = if root_signature == b"XSDT" { 8 } else { 4 };
    if root_length < ACPI_HEADER_SIZE
        || !(root_length - ACPI_HEADER_SIZE).is_multiple_of(entry_size)
    {
        return Err(Error::RootShape);
    }
    let Scratch { root, table } = scratch;
    reader
        .read(root_address, &mut root[..root_length])
        .map_err(|_| Error::Read)?;
    validate_table(&root[..root_length], root_signature)?;

    let mut saw_mcfg = false;
    let mut saw_dmar = false;
    let mut saw_madt = false;
    let mut saw_fadt = false;
    let mut saw_wdat = false;
    let mut offset = ACPI_HEADER_SIZE;
    while offset < root_length {
        let address = if entry_size == 8 {
            read_u64(&root[..], offset)?
        } else {
            u64::from(read_u32(&root[..], offset)?)
        };
        if address == 0 || !address.is_multiple_of(entry_size as u64) {
            return Err(Error::Address);
        }
        let mut header = [0u8; ACPI_HEADER_SIZE];
        reader.read(address, &mut header).map_err(|_| Error::Read)?;
        let signature = &header[..4];
        if signature == b"MCFG" {
            if saw_mcfg {
                return Err(Error::DuplicateTable);
            }
            saw_mcfg = true;
            let length = table_length(&header)?;
            if length > MAX_TABLE_SIZE {
                return Err(Error::TableLength);
            }
            reader
                .read(address, &mut table[..length])
                .map_err(|_| Error::Read)?;
            validate_table(&table[..length], b"MCFG")?;
            parse_mcfg(&table[..length], result)?;
        } else if signature == b"DMAR" {
            if saw_dmar {
                return Err(Error::DuplicateTable);
            }
            saw_dmar = true;
            let length = table_length(&header)?;
            if length > MAX_TABLE_SIZE {
                return Err(Error::TableLength);
            }
            reader
                .read(address, &mut table[..length])
                .map_err(|_| Error::Read)?;
            validate_table(&table[..length], b"DMAR")?;
            dmar::parse(&table[..length], result)?;
            result.dmar_table = address;
        } else if signature == b"IVRS" {
            // Damaged, too long or named twice: no AMD IOMMU, other inventory stays.
            let first = !core::mem::replace(&mut result.has_ivrs, true);
            if first {
                result.ivrs_table = address;
            }
            result.ivrs = table_length(&header)
                .ok()
                .filter(|length| first && *length <= MAX_TABLE_SIZE)
                .and_then(|length| {
                    reader.read(address, &mut table[..length]).ok()?;
                    Ivrs::read(&table[..length], &mut result.memory_for_devices).ok()
                });
        } else if signature == b"FACP" {
            // A second FADT is ambiguous: no S5 source, other inventory stays.
            result.fadt = if saw_fadt { 0 } else { address };
            saw_fadt = true;
        } else if signature == b"WDAT" {
            // A second one is ambiguous: no watchdog, other inventory stays.
            result.wdat = if saw_wdat { 0 } else { address };
            saw_wdat = true;
        } else if signature == b"TPM2" {
            // Damaged, too long or named twice: nothing is known of it, other inventory stays.
            let first = result.tpm == TpmTable::Absent;
            result.tpm = table_length(&header)
                .ok()
                .filter(|length| first && *length <= MAX_TABLE_SIZE)
                .and_then(|length| {
                    reader.read(address, &mut table[..length]).ok()?;
                    TpmTable::parse(&table[..length]).ok()
                })
                .unwrap_or(TpmTable::Unclear);
        } else if signature == b"APIC" {
            // A second MADT is ambiguous: fail SMP closed, keep other inventory.
            // Parsed in place: no Madt temporaries on the 16-KiB kernel stack.
            let parsed = if saw_madt {
                Err(Error::DuplicateTable)
            } else {
                saw_madt = true;
                match table_length(&header) {
                    // Even a rejected read only invalidates the MADT: MCFG/DMAR
                    // discovery must not depend on the optional SMP inventory.
                    Ok(length) => reader
                        .read(address, &mut table[..length])
                        .map_err(|_| Error::Read)
                        .and_then(|()| validate_table(&table[..length], b"APIC"))
                        .and_then(|()| parse_madt(&table[..length], &mut result.madt)),
                    Err(error) => Err(error),
                }
            };
            if parsed.is_err() {
                result.madt.status = MadtStatus::Invalid;
                result.madt.cpu_count = 0;
            }
        }
        offset += entry_size;
    }
    result.availability = if result.mcfg_count == 0 {
        Availability::MissingMcfg
    } else if !saw_dmar {
        Availability::MissingDmar
    } else if result.dmar_count == 0 {
        Availability::DmarWithoutUnits
    } else {
        Availability::DiscoveryComplete
    };
    Ok(())
}

/// Whether the checksummed root table (XSDT or RSDT) names a table with
/// `signature`. Only each entry's signature is read; entries are not
/// validated. A missing handoff is an error: absence cannot be proven.
pub fn root_has(
    handoff: &AcpiHandoff,
    reader: &mut impl PhysicalRead,
    root: &mut [u8; MAX_TABLE_SIZE],
    signature: &[u8; 4],
) -> Result<bool, Error> {
    let address = parse_rsdp(handoff.validate()?.ok_or(Error::Rsdp)?)?;
    let mut header = [0u8; ACPI_HEADER_SIZE];
    reader.read(address, &mut header).map_err(|_| Error::Read)?;
    let kind: &[u8; 4] = header[..4].try_into().map_err(|_| Error::TableHeader)?;
    let entry_size = match kind {
        b"XSDT" => 8,
        b"RSDT" => 4,
        _ => return Err(Error::TableHeader),
    };
    let length = table_length(&header)?;
    if !(length - ACPI_HEADER_SIZE).is_multiple_of(entry_size) {
        return Err(Error::RootShape);
    }
    reader
        .read(address, &mut root[..length])
        .map_err(|_| Error::Read)?;
    validate_table(&root[..length], kind)?;
    for offset in (ACPI_HEADER_SIZE..length).step_by(entry_size) {
        let entry = if entry_size == 8 {
            read_u64(&root[..], offset)?
        } else {
            u64::from(read_u32(&root[..], offset)?)
        };
        if entry == 0 || !entry.is_multiple_of(entry_size as u64) {
            return Err(Error::Address);
        }
        let mut found = [0u8; 4];
        reader.read(entry, &mut found).map_err(|_| Error::Read)?;
        if &found == signature {
            return Ok(true);
        }
    }
    Ok(false)
}

fn parse_rsdp(rsdp: &[u8]) -> Result<u64, Error> {
    if !(rsdp.len() == 20 || rsdp.len() == 36)
        || &rsdp[..8] != b"RSD PTR "
        || checksum(&rsdp[..20]) != 0
    {
        return Err(Error::Rsdp);
    }
    let revision = rsdp[15];
    if revision < 2 {
        if rsdp.len() != 20 {
            return Err(Error::Rsdp);
        }
        let root = u64::from(read_u32(rsdp, 16)?);
        if root == 0 || !root.is_multiple_of(4) {
            return Err(Error::Address);
        }
        return Ok(root);
    }
    if rsdp.len() != 36
        || read_u32(rsdp, 20)? != 36
        || checksum(rsdp) != 0
        || rsdp[33..36] != [0; 3]
    {
        return Err(Error::Rsdp);
    }
    let root = read_u64(rsdp, 24)?;
    if root == 0 || !root.is_multiple_of(8) {
        return Err(Error::Address);
    }
    Ok(root)
}

fn parse_mcfg(table: &[u8], result: &mut Discovery) -> Result<(), Error> {
    if table.len() < 44 || read_u64(table, 36)? != 0 || !(table.len() - 44).is_multiple_of(16) {
        return Err(Error::Mcfg);
    }
    for entry in table[44..].as_chunks::<16>().0 {
        if result.mcfg_count as usize == MAX_MCFG_REGIONS {
            return Err(Error::Capacity);
        }
        let region = McfgRegion {
            base: read_u64(entry, 0)?,
            segment: read_u16(entry, 8)?,
            start_bus: entry[10],
            end_bus: entry[11],
        };
        if read_u32(entry, 12)? != 0 {
            return Err(Error::Mcfg);
        }
        let range = region.ecam_range().ok_or(Error::Mcfg)?;
        for existing in &result.mcfg[..result.mcfg_count as usize] {
            if existing.segment == region.segment
                && region.start_bus <= existing.end_bus
                && existing.start_bus <= region.end_bus
            {
                return Err(Error::Mcfg);
            }
            let other = existing.ecam_range().ok_or(Error::Mcfg)?;
            if range.start < other.end && other.start < range.end {
                return Err(Error::Mcfg);
            }
        }
        result.mcfg[result.mcfg_count as usize] = region;
        result.mcfg_count += 1;
    }
    Ok(())
}

const MADT_LOCAL_APIC: u8 = 0;
const MADT_IO_APIC: u8 = 1;
const MADT_LOCAL_APIC_OVERRIDE: u8 = 5;
const MADT_LOCAL_X2APIC: u8 = 9;
const MADT_ENABLED: u32 = 1;
const MADT_ONLINE_CAPABLE: u32 = 2;

/// ACPI 6.5 section 5.2.12. Only interpreted structures need an exact length;
/// every structure must be at least two bytes and lie wholly inside the table.
/// Unknown/OEM structures are skipped. Reserved MADT and processor flag bits
/// are ignored because they do not change which processors are started.
///
/// Writes into `madt` in place (it stays `Invalid` until fully accepted) so
/// that no copy of the processor array lives on the kernel stack.
fn parse_madt(table: &[u8], madt: &mut Madt) -> Result<(), Error> {
    madt.status = MadtStatus::Invalid;
    madt.cpu_count = 0;
    madt.online_capable = 0;
    madt.disabled = 0;
    madt.io_apic_count = 0;
    madt.local_apic_base = 0;
    if table.len() < MADT_FIXED_SIZE {
        return Err(Error::Madt);
    }
    madt.pcat_compat = read_u32(table, 40)? & 1 != 0;
    let mut base = u64::from(read_u32(table, 36)?);
    let mut saw_override = false;
    let mut offset = MADT_FIXED_SIZE;
    while offset < table.len() {
        let kind = table[offset];
        let length = usize::from(*table.get(offset + 1).ok_or(Error::Madt)?);
        let end = offset.checked_add(length).ok_or(Error::Madt)?;
        if length < 2 || end > table.len() {
            return Err(Error::Madt);
        }
        let entry = &table[offset..end];
        let processor = match kind {
            MADT_LOCAL_APIC => {
                if length != 8 {
                    return Err(Error::Madt);
                }
                let apic_id = u32::from(entry[3]);
                // 0xff is the xAPIC broadcast destination, never one CPU.
                Some((
                    apic_id,
                    u32::from(entry[2]),
                    read_u32(entry, 4)?,
                    false,
                    0xff,
                ))
            }
            MADT_LOCAL_X2APIC => {
                if length != 16 {
                    return Err(Error::Madt);
                }
                let apic_id = read_u32(entry, 4)?;
                Some((
                    apic_id,
                    read_u32(entry, 12)?,
                    read_u32(entry, 8)?,
                    true,
                    u32::MAX,
                ))
            }
            MADT_IO_APIC => {
                if length != 12 {
                    return Err(Error::Madt);
                }
                madt.io_apic_count = madt.io_apic_count.checked_add(1).ok_or(Error::Madt)?;
                None
            }
            MADT_LOCAL_APIC_OVERRIDE => {
                if length != 12 || saw_override {
                    return Err(Error::Madt);
                }
                saw_override = true;
                base = read_u64(entry, 4)?;
                None
            }
            _ => None,
        };
        if let Some((apic_id, uid, flags, x2apic, broadcast)) = processor {
            let enabled = flags & MADT_ENABLED != 0;
            let online_capable = flags & MADT_ONLINE_CAPABLE != 0;
            if enabled && online_capable {
                // ACPI 6.3+: Online Capable is reserved-zero when Enabled is set.
                return Err(Error::Madt);
            }
            if enabled {
                if apic_id == broadcast
                    || madt.cpus[..usize::from(madt.cpu_count)]
                        .iter()
                        .any(|cpu| cpu.apic_id == apic_id)
                {
                    return Err(Error::Madt);
                }
                let index = usize::from(madt.cpu_count);
                if index == MAX_MADT_CPUS {
                    return Err(Error::Capacity);
                }
                madt.cpus[index] = MadtCpu {
                    apic_id,
                    uid,
                    x2apic,
                };
                madt.cpu_count += 1;
            } else if online_capable {
                madt.online_capable = madt.online_capable.checked_add(1).ok_or(Error::Madt)?;
            } else {
                madt.disabled = madt.disabled.checked_add(1).ok_or(Error::Madt)?;
            }
        }
        offset = end;
    }
    if base == 0 || !base.is_multiple_of(PAGE_SIZE) || base >= (1 << 52) || madt.cpu_count == 0 {
        return Err(Error::Madt);
    }
    madt.local_apic_base = base;
    madt.status = MadtStatus::Valid;
    Ok(())
}

fn table_length(header: &[u8; ACPI_HEADER_SIZE]) -> Result<usize, Error> {
    let length = usize::try_from(read_u32(header, 4)?).map_err(|_| Error::TableLength)?;
    if !(ACPI_HEADER_SIZE..=MAX_TABLE_SIZE).contains(&length) {
        return Err(Error::TableLength);
    }
    Ok(length)
}

pub(crate) fn validate_table(table: &[u8], signature: &[u8; 4]) -> Result<(), Error> {
    if table.len() < ACPI_HEADER_SIZE || &table[..4] != signature {
        return Err(Error::TableHeader);
    }
    if read_u32(table, 4)? as usize != table.len() {
        return Err(Error::TableLength);
    }
    if checksum(table) != 0 {
        return Err(Error::Checksum);
    }
    Ok(())
}

fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte))
}

pub(crate) fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, Error> {
    let bytes = bytes
        .get(offset..offset.checked_add(2).ok_or(Error::TableLength)?)
        .ok_or(Error::TableLength)?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

pub(crate) fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, Error> {
    let bytes = bytes
        .get(offset..offset.checked_add(4).ok_or(Error::TableLength)?)
        .ok_or(Error::TableLength)?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

pub(crate) fn read_u64(bytes: &[u8], offset: usize) -> Result<u64, Error> {
    let bytes = bytes
        .get(offset..offset.checked_add(8).ok_or(Error::TableLength)?)
        .ok_or(Error::TableLength)?;
    Ok(u64::from_le_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ]))
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::{vec, vec::Vec};

    /// Owned-result form of `discover_tables` for the RSDP-level tests:
    /// fresh scratch and result per call, so no state carries over.
    fn owned_tables(rsdp: &[u8], reader: &mut impl PhysicalRead) -> Result<Discovery, Error> {
        let mut scratch = Scratch::new();
        let mut result = Discovery::empty(Availability::InvalidTables);
        discover_tables(rsdp, reader, &mut scratch, &mut result).map(|()| result)
    }

    struct Fixture {
        tables: Vec<(u64, Vec<u8>)>,
    }

    impl PhysicalRead for Fixture {
        fn read(&mut self, address: u64, output: &mut [u8]) -> Result<(), Error> {
            let (base, table) = self
                .tables
                .iter()
                .find(|(base, table)| {
                    address >= *base
                        && address
                            .checked_add(output.len() as u64)
                            .is_some_and(|end| end <= *base + table.len() as u64)
                })
                .ok_or(Error::Read)?;
            let start = (address - *base) as usize;
            output.copy_from_slice(&table[start..start + output.len()]);
            Ok(())
        }
    }

    fn checksum_byte(bytes: &mut [u8], index: usize) {
        bytes[index] = 0;
        bytes[index] = 0u8.wrapping_sub(checksum(bytes));
    }

    fn table(signature: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0u8; ACPI_HEADER_SIZE + body.len()];
        let length = bytes.len() as u32;
        bytes[..4].copy_from_slice(signature);
        bytes[4..8].copy_from_slice(&length.to_le_bytes());
        bytes[8] = 1;
        bytes[10..16].copy_from_slice(b"NOSOS ");
        bytes[16..24].copy_from_slice(b"TEST    ");
        bytes[24..28].copy_from_slice(&1u32.to_le_bytes());
        bytes[28..32].copy_from_slice(b"NOS ");
        bytes[32..36].copy_from_slice(&1u32.to_le_bytes());
        bytes[36..].copy_from_slice(body);
        checksum_byte(&mut bytes, 9);
        bytes
    }

    fn valid_fixture(include_dmar: bool) -> (AcpiHandoff, Fixture) {
        let mcfg_entry = [
            0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0x00, 0x00,
            0x00, 0x00,
        ];
        let mcfg = table(b"MCFG", &[&[0; 8][..], &mcfg_entry].concat());
        let mut dmar_body = [0u8; 12];
        dmar_body[0] = 47;
        let mut rmrr = [0u8; 24];
        rmrr[..2].copy_from_slice(&1u16.to_le_bytes());
        rmrr[2..4].copy_from_slice(&24u16.to_le_bytes());
        rmrr[8..16].copy_from_slice(&0x2000u64.to_le_bytes());
        rmrr[16..24].copy_from_slice(&0x2fffu64.to_le_bytes());
        let dmar = table(
            b"DMAR",
            &[
                &dmar_body[..],
                &[0, 0, 16, 0, 1, 0, 0, 0, 0, 16, 0, 0, 0, 0, 0, 0],
                &rmrr,
            ]
            .concat(),
        );
        let mut xsdt_body = Vec::new();
        xsdt_body.extend_from_slice(&0x2000u64.to_le_bytes());
        if include_dmar {
            xsdt_body.extend_from_slice(&0x3000u64.to_le_bytes());
        }
        let xsdt = table(b"XSDT", &xsdt_body);
        let mut rsdp = [0u8; 36];
        rsdp[..8].copy_from_slice(b"RSD PTR ");
        rsdp[9..15].copy_from_slice(b"NOSOS ");
        rsdp[15] = 2;
        rsdp[20..24].copy_from_slice(&36u32.to_le_bytes());
        rsdp[24..32].copy_from_slice(&0x1000u64.to_le_bytes());
        rsdp[8] = 0u8.wrapping_sub(checksum(&rsdp[..20]));
        rsdp[32] = 0u8.wrapping_sub(checksum(&rsdp));
        let handoff = AcpiHandoff::captured(SOURCE_ACPI_20, &rsdp).unwrap();
        let mut tables = vec![(0x1000, xsdt), (0x2000, mcfg)];
        if include_dmar {
            tables.push((0x3000, dmar));
        }
        (handoff, Fixture { tables })
    }

    #[test]
    fn memory_for_devices_is_known_only_from_readable_tables() {
        let ranges = |found: &Discovery| found.device_memory().map(|all| all.collect::<Vec<_>>());
        let (handoff, mut fixture) = valid_fixture(true);
        let found = discover(&handoff, &mut fixture);
        assert_eq!(ranges(&found), Some(vec![(0x2000, 0x3000)]));
        let (other, mut without) = valid_fixture(false);
        assert_eq!(ranges(&discover(&other, &mut without)), Some(vec![]));
        // One changed byte of the table, or no tables at all.
        fixture.tables[2].1[40] ^= 1;
        assert_eq!(ranges(&discover(&handoff, &mut fixture)), None);
        let none = Discovery::empty(Availability::MissingHandoff);
        assert_eq!(ranges(&none), None);
        // The same for a table of AMD with one definition.
        let mut body = [0u8; 44];
        body[1] = 48;
        body[12] = 0x20;
        body[14] = 32;
        body[28..36].copy_from_slice(&0x5000u64.to_le_bytes());
        body[36..44].copy_from_slice(&0x2000u64.to_le_bytes());
        fixture.tables[2].1 = table(b"IVRS", &body);
        let found = discover(&handoff, &mut fixture);
        assert_eq!(ranges(&found), Some(vec![(0x5000, 0x7000)]));
        fixture.tables[2].1[60] ^= 1;
        assert_eq!(ranges(&discover(&handoff, &mut fixture)), None);
    }

    #[test]
    fn more_memory_for_devices_than_places_is_still_all_named() {
        let mut memory = DeviceMemory::NONE;
        for index in 0..8 {
            memory.add(index * 0x10_0000, index * 0x10_0000 + 0x1000);
        }
        memory.add(0x50_0000, 0x50_2000);
        memory.add(0x90_0000, 0x90_1000);
        let found: Vec<_> = memory.ranges().collect();
        assert_eq!(found.len(), 8);
        assert_eq!(found[6..], [(0x60_0000, 0x60_1000), (0x50_0000, 0x90_1000)]);
    }

    #[test]
    fn root_has_finds_only_named_root_entries() {
        let mut root = [0u8; MAX_TABLE_SIZE];
        let (handoff, mut fixture) = valid_fixture(true);
        assert_eq!(
            root_has(&handoff, &mut fixture, &mut root, b"DMAR"),
            Ok(true)
        );
        assert_eq!(
            root_has(&handoff, &mut fixture, &mut root, b"TPM2"),
            Ok(false)
        );
        let (handoff, mut fixture) = valid_fixture(false);
        assert_eq!(
            root_has(&handoff, &mut fixture, &mut root, b"DMAR"),
            Ok(false)
        );
        // Absence is never inferred from a missing handoff or a broken root.
        assert_eq!(
            root_has(
                &AcpiHandoff::unavailable(),
                &mut fixture,
                &mut root,
                b"TPM2"
            ),
            Err(Error::Rsdp)
        );
        fixture.tables[0].1[20] ^= 1;
        assert_eq!(
            root_has(&handoff, &mut fixture, &mut root, b"TPM2"),
            Err(Error::Checksum)
        );
    }

    #[test]
    fn handoff_states_and_fixed_wire_shape_are_checked() {
        assert_eq!(AcpiHandoff::unavailable().validate(), Ok(None));
        assert_eq!(
            AcpiHandoff::captured(SOURCE_ACPI_10, &[0; 20])
                .unwrap()
                .validate()
                .unwrap()
                .unwrap()
                .len(),
            20
        );
        let mut bad = AcpiHandoff::unavailable();
        bad.reserved1[0] = 1;
        assert_eq!(bad.validate(), Err(Error::Handoff));
        let mut bad = AcpiHandoff::rejected();
        bad.state = HANDOFF_CAPTURED;
        assert_eq!(bad.validate(), Err(Error::Handoff));
    }

    #[test]
    fn discovers_bounded_mcfg_and_dmar_but_never_enables_dma() {
        let (handoff, mut fixture) = valid_fixture(true);
        assert_eq!(handoff.validate().unwrap().unwrap().len(), 36);
        assert_eq!(checksum(&handoff.rsdp[..20]), 0);
        assert_eq!(checksum(&handoff.rsdp), 0);
        assert_eq!(read_u32(&handoff.rsdp, 20), Ok(36));
        assert_eq!(handoff.rsdp[33..36], [0; 3]);
        let discovered = discover(&handoff, &mut fixture);
        assert_eq!(discovered.availability, Availability::DiscoveryComplete);
        assert_eq!(discovered.dmar_table, 0x3000);
        assert_eq!(discovered.mcfg_count, 1);
        assert_eq!(discovered.mcfg[0].base, 0x8000_0000);
        assert_eq!(discovered.mcfg[0].segment, 0);
        assert_eq!(discovered.dmar_count, 1);
        assert_eq!(discovered.dmar[0].register_base, 0x1000);
        assert!(!discovered.dma_execution_allowed());
        let claimed = |page| discovered.claims(page);
        let end = 0x8000_0000 + ((u64::from(discovered.mcfg[0].end_bus) + 1) << 20);
        assert!(claimed(0x1000) && claimed(0x8000_0000) && claimed(end - 0x1000));
        assert!(!claimed(end) && !claimed(0x7fff_f000) && !claimed(0));
        // What is not known may be anywhere.
        for change in [
            |found: &mut Discovery| found.has_ivrs = true,
            |found: &mut Discovery| found.mcfg_count = 0,
            |found: &mut Discovery| found.mcfg[0].segment = 1,
        ] {
            let mut found = discovered;
            change(&mut found);
            assert!(found.claims(0));
            // What the tables do name is still compared, in every segment.
            assert!(!found.names(0, 0x1000) && found.names(0, 0x1001));
            assert_eq!(found.names(0x8000_0000, 1), found.mcfg_count == 1);
        }
        // A whole table of AMD IOMMUs names the only pages that they take.
        const BASE: u64 = 0xfed8_0000;
        let mut body = [0u8; 12 + 28];
        body[1] = 48;
        body[12..20].copy_from_slice(&[0x10, 0, 28, 0, 0x10, 0, 0x40, 0]);
        body[20..28].copy_from_slice(&BASE.to_le_bytes());
        let mut amd = discovered;
        amd.has_ivrs = true;
        amd.ivrs = Ivrs::parse(&table(b"IVRS", &body)).ok();
        let last = BASE + MOST_REGISTER_BYTES - 0x1000;
        assert!(amd.claims(BASE) && amd.claims(last) && amd.claims(0x8000_0000));
        assert!(!amd.claims(BASE - 0x1000) && !amd.claims(last + 0x1000));
        amd.ivrs.as_mut().unwrap().has_other_blocks = true;
        assert!(amd.claims(0));
        amd.ivrs = Ivrs::parse(&table(b"IVRS", &body[..12])).ok();
        assert!(amd.ivrs.is_some() && amd.claims(0));
    }

    #[test]
    fn single_fadt_address_is_recorded_and_duplicates_fail_closed() {
        let (handoff, mut fixture) = valid_fixture(false);
        assert_eq!(discover(&handoff, &mut fixture).fadt, 0);
        let mut xsdt_body = 0x2000u64.to_le_bytes().to_vec();
        xsdt_body.extend_from_slice(&0x4000u64.to_le_bytes());
        fixture.tables[0].1 = table(b"XSDT", &xsdt_body);
        fixture.tables.push((0x4000, table(b"FACP", &[0; 80])));
        let discovered = discover(&handoff, &mut fixture);
        assert_eq!(discovered.fadt, 0x4000);
        assert_eq!(discovered.mcfg_count, 1);
        xsdt_body.extend_from_slice(&0x4000u64.to_le_bytes());
        fixture.tables[0].1 = table(b"XSDT", &xsdt_body);
        let discovered = discover(&handoff, &mut fixture);
        assert_eq!(discovered.fadt, 0);
        assert_eq!(discovered.mcfg_count, 1);
    }

    #[test]
    fn an_amd_iommu_counts_only_alone_and_undamaged() {
        let (handoff, fixture) = valid_fixture(true);
        let mut body = [0u8; 12 + 28];
        body[1] = 48; // physical address width
        body[12..16].copy_from_slice(&[0x10, 0, 28, 0]);
        body[16..20].copy_from_slice(&[0x10, 0, 0x40, 0]); // its place on the bus and capability
        body[20..28].copy_from_slice(&0xfed8_0000u64.to_le_bytes());
        body[36] = 1; // every device
        let good = table(b"IVRS", &body);
        let mut damaged = good.clone();
        damaged[50] ^= 1;
        let mut long = good.clone();
        long[4..8].copy_from_slice(&(MAX_TABLE_SIZE as u32 + 1).to_le_bytes());
        for (entries, ivrs, amd) in [
            (&[0x2000u64, 0x4000][..], &good, true),
            (&[0x4000, 0x2000], &good, true),
            (&[0x2000, 0x4000], &damaged, false),
            (&[0x2000, 0x4000], &long, false),
            (&[0x2000, 0x4000, 0x4000], &good, false),
            (&[0x2000, 0x4000, 0x4000, 0x4000], &good, false),
            // The Intel table next to it: neither counts.
            (&[0x2000, 0x3000, 0x4000], &good, false),
        ] {
            let entries: Vec<u8> = entries.iter().flat_map(|e| e.to_le_bytes()).collect();
            let mut fixture = Fixture {
                tables: fixture.tables.clone(),
            };
            fixture.tables[0].1 = table(b"XSDT", &entries);
            fixture.tables.push((0x4000, ivrs.clone()));
            let mut found = discover(&handoff, &mut fixture);
            assert!(found.has_ivrs && found.native_amd_unit(5 << 3).is_none());
            place(&mut found, &[(7, 0x1000, 1)]);
            assert_eq!(found.mcfg_count, 1);
            let unit = found.native_amd_unit(5 << 3).map(|unit| unit.register_base);
            assert_eq!(unit, amd.then_some(0xfed8_0000));
            assert!(found.intel_unit(5, 0, None).is_err());
            found.reset(Availability::MissingDmar);
            assert_eq!((found.has_ivrs, found.ivrs), (false, None));
        }
    }

    /// Memory type, first address and number of pages of each part of the map.
    fn memory_map(parts: &[(u32, u64, u64)]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for (kind, start, pages) in parts {
            for word in [u64::from(*kind), *start, 0, *pages, 0] {
                bytes.extend_from_slice(&word.to_le_bytes());
            }
        }
        bytes
    }

    fn place(found: &mut Discovery, parts: &[(u32, u64, u64)]) {
        found.place_units(&MemoryMap::new(&memory_map(parts), 40, 1).unwrap());
    }

    #[test]
    fn a_configuration_page_is_named_only_when_the_tables_leave_no_doubt() {
        const BASE: u64 = 0xe000_0000;
        const PORT: [u8; 3] = [2, 6, 1];
        const PAGE: u64 = BASE + (2 << 20 | 6 << 15 | 1 << 12);
        let page = |found: &Discovery, parts: &[(u32, u64, u64)], place| {
            let mut bytes = memory_map(&[(7, 0x10_0000, 0x100)]);
            bytes.extend(memory_map(parts));
            found.configuration_page(&MemoryMap::new(&bytes, 40, 1).unwrap(), place)
        };
        let region = |base, segment, start_bus, end_bus| McfgRegion {
            base,
            segment,
            start_bus,
            end_bus,
        };
        let with = |regions: &[McfgRegion]| {
            let mut found = Discovery::empty(Availability::DiscoveryComplete);
            found.mcfg[..regions.len()].copy_from_slice(regions);
            found.mcfg_count = regions.len() as u8;
            found
        };
        let found = with(&[region(BASE, 0, 0, 15)]);
        for (parts, named) in [
            (vec![], true),
            (vec![(0, BASE, 0x1000)], true),
            (vec![(11, BASE, 0x1000)], true),
            (vec![(7, PAGE - 0x1000, 1), (7, PAGE + 0x1000, 1)], true),
            (vec![(7, PAGE, 1)], false),
            (vec![(2, PAGE - 0x1000, 2)], false),
        ] {
            let expected = named.then_some(PAGE);
            assert_eq!(page(&found, &parts, PORT), expected, "{parts:x?}");
        }
        assert_eq!(page(&found, &[], [15, 31, 7]), Some(BASE + 0xff_f000));
        for place in [[16, 0, 0], [2, 32, 0], [2, 6, 8]] {
            assert_eq!(page(&found, &[], place), None, "{place:?}");
        }
        // The address counts from bus 0, also when the first bus is another one.
        let later = with(&[region(BASE, 0, 2, 2)]);
        assert_eq!(page(&later, &[], PORT), Some(PAGE));
        assert_eq!(page(&later, &[], [1, 6, 1]), None);
        for regions in [
            &[][..],
            &[region(BASE, 1, 0, 15)],
            &[region(BASE, 0, 0, 15), region(1 << 32, 1, 0, 15)],
            &[region(BASE + 1, 0, 0, 15)],
        ] {
            assert_eq!(page(&with(regions), &[], PORT), None, "{regions:x?}");
        }
        let mut unit = found;
        unit.dmar[0].register_bytes = 0x1000;
        unit.dmar_count = 1;
        for (base, named) in [(PAGE, false), (PAGE - 0x1000, true), (PAGE + 0x1000, true)] {
            unit.dmar[0].register_base = base;
            assert_eq!(page(&unit, &[], PORT), named.then_some(PAGE), "{base:x}");
        }
        // The registers of an AMD unit start at a multiple of 16 KiB.
        const FIRST: u64 = PAGE - PAGE_SIZE;
        for (base, named) in [
            (FIRST, false),
            (FIRST - (MOST_REGISTER_BYTES - REGISTER_BYTES), false),
            (FIRST - MOST_REGISTER_BYTES, true),
        ] {
            let mut body = [0u8; 12 + 28];
            body[1] = 48;
            body[12..20].copy_from_slice(&[0x10, 0, 28, 0, 0x10, 0, 0x40, 0]);
            body[20..28].copy_from_slice(&base.to_le_bytes());
            body[36] = 1;
            let mut unit = found;
            unit.ivrs = Ivrs::parse(&table(b"IVRS", &body)).ok();
            assert_eq!(unit.ivrs.as_ref().map(|table| table.units().len()), Some(1));
            assert_eq!(
                page(&unit, &[], [2, 6, 0]),
                named.then_some(FIRST),
                "{base:x}"
            );
        }
        // The fixed devices below 4 GiB: the first and last page there, and next to it.
        for (base, place, named) in [
            (0xfeb0_0000, [0, 31, 7], true),
            (0xfec0_0000, [0, 0, 0], false),
            (0xfff0_0000, [0, 31, 7], false),
            (1 << 32, [0, 0, 0], true),
        ] {
            let found = with(&[region(base, 0, 0, 0)]);
            assert_eq!(page(&found, &[], place).is_some(), named, "{base:x}");
        }
    }

    #[test]
    fn the_registers_of_an_amd_iommu_are_neither_memory_nor_pci() {
        const BASE: u64 = 0xfed8_0000;
        let mut body = [0u8; 12 + 28];
        body[1] = 48;
        body[12..20].copy_from_slice(&[0x10, 0, 28, 0, 0x10, 0, 0x40, 0]);
        body[20..28].copy_from_slice(&BASE.to_le_bytes());
        body[36] = 1;
        let mut found = Discovery::empty(Availability::MissingDmar);
        found.ivrs = Ivrs::parse(&table(b"IVRS", &body)).ok();
        assert!(found.ivrs.is_some() && found.native_amd_unit(5 << 3).is_none());
        let mut named = |parts: &[_], pci: &[McfgRegion]| {
            found.mcfg[..pci.len()].copy_from_slice(pci);
            found.mcfg_count = pci.len() as u8;
            place(&mut found, parts);
            found.native_amd_unit(5 << 3).is_some()
        };
        // Not in the map, reserved, device memory, and memory right next to it.
        let next = [(7, BASE - 0x1000, 1), (7, BASE + REGISTER_BYTES, 1)];
        for good in [&next[..], &[(0, BASE, 4)], &[(11, BASE - 0x8000, 64)]] {
            assert!(named(good, &[]));
        }
        // Every other kind (the kernel is of kind 2), and one page of the four is enough.
        for kind in (1..=15)
            .filter(|kind| *kind != 11)
            .chain([0x7000_0000, u32::MAX])
        {
            assert!(!named(&[(kind, BASE - 0x10_0000, 0x1000)], &[]), "{kind}");
        }
        for page in 0..4 {
            assert!(!named(
                &[(0, 0x1000, 1), (7, BASE + page * PAGE_SIZE, 1)],
                &[]
            ));
        }
        let region = |base, start_bus, end_bus| McfgRegion {
            base,
            segment: 0,
            start_bus,
            end_bus,
        };
        let far = region(0x8000_0000, 0, 255);
        for (pci, good) in [
            (region(0xfec0_0000, 0, 0), true),
            (region(0xfee0_0000, 0, 0), true),
            (region(0xfed0_0000, 0, 0), false),
            // The registers lie at bus 13 and the region begins at bus 13.
            (region(0xfe00_0000, 13, 13), false),
        ] {
            assert_eq!(named(&next, &[far, pci]), good, "{pci:?}");
        }
    }

    #[test]
    fn the_tpm_table_gives_its_form_and_place_or_is_unclear() {
        let (handoff, mut fixture) = valid_fixture(false);
        let known = discover(&handoff, &mut fixture);
        assert_eq!(known.tpm, TpmTable::Absent);
        let root = |tables: &[u64]| {
            let body: Vec<u8> = tables
                .iter()
                .flat_map(|at: &u64| at.to_le_bytes())
                .collect();
            table(b"XSDT", &body)
        };
        // Class and reserved, control area, start method, then parameters that nobody reads.
        let mut body = [0; 28];
        body[4..12].copy_from_slice(&0x1_fd21_0040_u64.to_le_bytes());
        body[12..16].copy_from_slice(&7_u32.to_le_bytes());
        let good = table(b"TPM2", &body);
        fixture.tables[0].1 = root(&[0x2000, 0x4000]);
        fixture.tables.push((0x4000, good.clone()));
        let found = TpmTable::Found {
            start_method: 7,
            control_area: 0x1_fd21_0040,
        };
        assert_eq!(discover(&handoff, &mut fixture).tpm, found);
        let last = fixture.tables.len() - 1;
        fixture.tables[last].1 = table(b"TPM2", &body[..16]);
        assert_eq!(discover(&handoff, &mut fixture).tpm, found);

        // The kernel reuses one result: what an earlier search found does not count as a repeat.
        let mut result = Discovery::empty(Availability::MissingHandoff);
        for _ in 0..2 {
            discover_into(&handoff, &mut fixture, &mut Scratch::new(), &mut result);
            assert_eq!(result.tpm, found);
        }

        let mut checksum = good.clone();
        checksum[45] ^= 1;
        // Readable up to its header, and no further.
        let mut cut = good.clone();
        cut.truncate(ACPI_HEADER_SIZE);
        for bad in [
            checksum,
            cut,
            table(b"TPM2", &body[..15]),
            table(b"TPM2", &[0; MAX_TABLE_SIZE]),
        ] {
            fixture.tables[last].1 = bad;
            // All other inventory stays, also that of a table that comes after it.
            for order in [[0x2000, 0x4000], [0x4000, 0x2000]] {
                fixture.tables[0].1 = root(&order);
                let result = discover(&handoff, &mut fixture);
                assert_eq!(result.tpm, TpmTable::Unclear);
                assert_eq!(
                    Discovery {
                        tpm: known.tpm,
                        ..result
                    },
                    known
                );
            }
        }
        fixture.tables[last].1 = good;
        for repeated in [
            &[0x2000, 0x4000, 0x4000][..],
            &[0x2000, 0x4000, 0x4000, 0x4000],
        ] {
            fixture.tables[0].1 = root(repeated);
            assert_eq!(discover(&handoff, &mut fixture).tpm, TpmTable::Unclear);
        }
    }

    #[test]
    fn single_watchdog_table_is_recorded_and_duplicates_fail_closed() {
        let (handoff, mut fixture) = valid_fixture(false);
        assert_eq!(discover(&handoff, &mut fixture).wdat, 0);
        let mut xsdt_body = 0x2000u64.to_le_bytes().to_vec();
        xsdt_body.extend_from_slice(&0x4000u64.to_le_bytes());
        fixture.tables[0].1 = table(b"XSDT", &xsdt_body);
        fixture.tables.push((0x4000, table(b"WDAT", &[0; 80])));
        assert_eq!(discover(&handoff, &mut fixture).wdat, 0x4000);
        xsdt_body.extend_from_slice(&0x4000u64.to_le_bytes());
        fixture.tables[0].1 = table(b"XSDT", &xsdt_body);
        let discovered = discover(&handoff, &mut fixture);
        assert_eq!((discovered.wdat, discovered.mcfg_count), (0, 1));
        assert!(!discovered.has_ivrs);
        fixture.tables[2].1 = table(b"IVRS", &[0; 80]);
        assert!(discover(&handoff, &mut fixture).has_ivrs);
    }

    #[test]
    fn no_dmar_is_an_explicit_unavailable_state() {
        let (handoff, mut fixture) = valid_fixture(false);
        let discovered = discover(&handoff, &mut fixture);
        assert_eq!(discovered.availability, Availability::MissingDmar);
        assert!(!discovered.dma_execution_allowed());
    }

    fn with_mcfg(entries: &[(u64, u16, u8, u8)]) -> Discovery {
        let (handoff, mut fixture) = valid_fixture(true);
        let mut body = vec![0; 8];
        for &(base, segment, first, last) in entries {
            body.extend_from_slice(&base.to_le_bytes());
            body.extend_from_slice(&segment.to_le_bytes());
            body.extend_from_slice(&[first, last, 0, 0, 0, 0]);
        }
        fixture.tables[1].1 = table(b"MCFG", &body);
        discover(&handoff, &mut fixture)
    }

    #[test]
    fn mcfg_counts_from_bus_zero_at_the_physical_limit() {
        let limit = 1u64 << 52;
        let highest = limit - (256 << 20);
        let valid = with_mcfg(&[(highest, 0, 255, 255)]);
        assert_eq!(valid.availability, Availability::DiscoveryComplete);
        assert_eq!(valid.mcfg[0].ecam_range(), Some(limit - (1 << 20)..limit));
        assert!(valid.claims(limit - 4096));
        for base in [highest + (1 << 20), u64::MAX - ((1 << 20) - 1)] {
            let bad = with_mcfg(&[(base, 0, 255, 255)]);
            assert_eq!(bad.availability, Availability::InvalidTables);
            assert_eq!(bad.mcfg_count, 0);
        }
    }

    #[test]
    fn a_config_page_is_named_only_for_a_listed_bus_outside_memory() {
        let found = with_mcfg(&[(0x8000_0000, 0, 16, 31), (0x9000_0000, 1, 0, 15)]);
        let page = 0x8000_0000 + (17 << 20) + (3 << 15) + (2 << 12);
        // One page of this kind of memory, at the page asked for or beside it.
        let ask = |kind: u32, start: u64, bus, device, function| {
            let mut bytes = [0; 40];
            bytes[..4].copy_from_slice(&kind.to_le_bytes());
            bytes[8..16].copy_from_slice(&start.to_le_bytes());
            bytes[24] = 1;
            let map = MemoryMap::new(&bytes, 40, 1).unwrap();
            found.config_page(&map, bus, device, function)
        };
        for kind in [0, 11] {
            assert_eq!(ask(kind, page, 17, 3, 2), Some(page));
        }
        for kind in [1, 2, 7, 9, 10, 12] {
            assert_eq!(ask(kind, page, 17, 3, 2), None);
            assert_eq!(ask(kind, page - 4096, 17, 3, 2), Some(page));
            assert_eq!(ask(kind, page + 4096, 17, 3, 2), Some(page));
        }
        // Not listed, only in another segment, and no such device or function.
        for (bus, device, function) in [(15, 0, 0), (32, 0, 0), (0, 0, 0), (17, 32, 0), (17, 0, 8)]
        {
            assert_eq!(ask(0, page, bus, device, function), None);
        }
        assert!(ask(0, page, 31, 31, 7).is_some());
    }

    #[test]
    fn mcfg_compares_shifted_bus_windows_across_segments() {
        let first = (0x8000_0000, 0, 16, 31);
        let alias = (0x8100_0000, 1, 0, 0);
        for entries in [[first, alias], [alias, first]] {
            let bad = with_mcfg(&entries);
            assert_eq!(bad.availability, Availability::InvalidTables);
            assert_eq!(bad.mcfg_count, 0);
        }
        let same_bus = with_mcfg(&[first, (0x9000_0000, 0, 31, 32)]);
        assert_eq!(same_bus.availability, Availability::InvalidTables);
        let adjacent = with_mcfg(&[first, (first.0, 0, 32, 47)]);
        assert_eq!(adjacent.availability, Availability::DiscoveryComplete);
        assert_eq!(adjacent.mcfg_count, 2);
        // Keep the conservative exclusion before the first enumerated bus.
        assert!(adjacent.claims(first.0));
        assert!(!adjacent.dma_execution_allowed());
    }

    #[test]
    fn rejects_bad_checksums_lengths_addresses_and_mcfg_overlap() {
        let (handoff, mut fixture) = valid_fixture(true);
        fixture.tables[0].1[9] ^= 1;
        assert_eq!(
            discover(&handoff, &mut fixture).availability,
            Availability::InvalidTables
        );
        let (handoff, mut fixture) = valid_fixture(true);
        fixture.tables[2].1[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(
            discover(&handoff, &mut fixture).availability,
            Availability::InvalidTables
        );
        let (handoff, mut fixture) = valid_fixture(true);
        let duplicate = fixture.tables[1].1[44..60].to_vec();
        fixture.tables[1].1.extend_from_slice(&duplicate);
        let new_length = fixture.tables[1].1.len() as u32;
        fixture.tables[1].1[4..8].copy_from_slice(&new_length.to_le_bytes());
        checksum_byte(&mut fixture.tables[1].1, 9);
        assert_eq!(
            discover(&handoff, &mut fixture).availability,
            Availability::InvalidTables
        );
    }

    #[test]
    fn rejects_dmar_register_and_reserved_memory_ranges_outside_bounds() {
        let (handoff, mut fixture) = valid_fixture(true);
        fixture.tables[2].1[56..64].copy_from_slice(&(1u64 << 52).to_le_bytes());
        checksum_byte(&mut fixture.tables[2].1, 9);
        assert_eq!(
            discover(&handoff, &mut fixture).availability,
            Availability::InvalidTables
        );

        let (handoff, mut fixture) = valid_fixture(true);
        fixture.tables[2].1[72..80].copy_from_slice(&0x2001u64.to_le_bytes());
        checksum_byte(&mut fixture.tables[2].1, 9);
        assert_eq!(
            discover(&handoff, &mut fixture).availability,
            Availability::InvalidTables
        );
    }

    fn set_length_and_checksum(table: &mut [u8]) {
        let length = table.len() as u32;
        table[4..8].copy_from_slice(&length.to_le_bytes());
        checksum_byte(table, 9);
    }

    #[test]
    fn rejects_root_shape_short_headers_duplicate_mcfg_and_extended_checksum() {
        let (handoff, _) = valid_fixture(true);
        let rsdp = handoff.validate().unwrap().unwrap().to_vec();

        let (_, mut fixture) = valid_fixture(true);
        fixture.tables[0].1.push(0);
        set_length_and_checksum(&mut fixture.tables[0].1);
        assert_eq!(
            owned_tables(&rsdp, &mut fixture).err(),
            Some(Error::RootShape)
        );

        let (_, mut fixture) = valid_fixture(true);
        fixture.tables[1].1[4..8].copy_from_slice(&35u32.to_le_bytes());
        assert_eq!(
            owned_tables(&rsdp, &mut fixture).err(),
            Some(Error::TableLength)
        );

        let (_, mut fixture) = valid_fixture(false);
        fixture.tables[0]
            .1
            .extend_from_slice(&0x2000u64.to_le_bytes());
        set_length_and_checksum(&mut fixture.tables[0].1);
        assert_eq!(
            owned_tables(&rsdp, &mut fixture).err(),
            Some(Error::DuplicateTable)
        );

        let mut bad = rsdp.clone();
        bad[32] ^= 1;
        assert_eq!(parse_rsdp(&bad), Err(Error::Rsdp));
    }

    #[test]
    fn rsdt_root_uses_four_byte_entries_and_checks_their_shape() {
        let mut rsdp = [0u8; 20];
        rsdp[..8].copy_from_slice(b"RSD PTR ");
        rsdp[16..20].copy_from_slice(&0x1000u32.to_le_bytes());
        rsdp[8] = 0u8.wrapping_sub(checksum(&rsdp));

        let (_, mut fixture) = valid_fixture(false);
        fixture.tables[0].1 = table(b"RSDT", &0x2000u32.to_le_bytes());
        let discovered = owned_tables(&rsdp, &mut fixture).unwrap();
        assert_eq!(discovered.availability, Availability::MissingDmar);
        assert_eq!(discovered.mcfg_count, 1);

        fixture.tables[0].1.extend_from_slice(&[0; 2]);
        set_length_and_checksum(&mut fixture.tables[0].1);
        assert_eq!(
            owned_tables(&rsdp, &mut fixture).err(),
            Some(Error::RootShape)
        );
    }

    #[test]
    fn accepts_valid_dmar_flags_and_drhd_size_but_rejects_reserved_bits() {
        let rsdp = valid_fixture(true).0.validate().unwrap().unwrap().to_vec();
        let with = |patch: &dyn Fn(&mut Vec<u8>)| {
            let (_, mut fixture) = valid_fixture(true);
            patch(&mut fixture.tables[2].1);
            checksum_byte(&mut fixture.tables[2].1, 9);
            owned_tables(&rsdp, &mut fixture)
        };
        // DMA_CTRL_PLATFORM_OPT_IN (bit 2) and a 2^3-page register set are valid.
        let ok = with(&|t| {
            t[37] = 0b111;
            t[53] = 3;
        })
        .unwrap();
        assert_eq!(ok.availability, Availability::DiscoveryComplete);
        // Bit 0 alone says whether the kernel may use interrupt remapping.
        assert!(ok.dmar_structures.interrupts);
        assert!(!with(&|t| t[37] = 0b110).unwrap().dmar_structures.interrupts);
        assert_eq!(with(&|t| t[37] = 0b1000).err(), Some(Error::Dmar));
        assert_eq!(with(&|t| t[53] = 0x10).err(), Some(Error::Dmar));
        // The whole aperture, not only its first page, must stay below 2^52.
        assert_eq!(
            with(&|t| {
                t[53] = 15;
                t[56..64].copy_from_slice(&((1u64 << 52) - 0x8000).to_le_bytes());
            })
            .err(),
            Some(Error::Dmar)
        );
    }

    #[test]
    fn rejects_bad_rsdp_checksum_and_untrusted_handoff() {
        let (mut handoff, mut fixture) = valid_fixture(true);
        handoff.rsdp[8] ^= 1;
        assert_eq!(
            discover(&handoff, &mut fixture).availability,
            Availability::InvalidTables
        );
        handoff = AcpiHandoff::rejected();
        assert_eq!(
            discover(&handoff, &mut fixture).availability,
            Availability::RejectedHandoff
        );
    }

    fn lapic(uid: u8, apic_id: u8, flags: u32) -> Vec<u8> {
        let mut entry = vec![MADT_LOCAL_APIC, 8, uid, apic_id];
        entry.extend_from_slice(&flags.to_le_bytes());
        entry
    }

    fn x2apic(apic_id: u32, flags: u32, uid: u32) -> Vec<u8> {
        let mut entry = vec![MADT_LOCAL_X2APIC, 16, 0, 0];
        entry.extend_from_slice(&apic_id.to_le_bytes());
        entry.extend_from_slice(&flags.to_le_bytes());
        entry.extend_from_slice(&uid.to_le_bytes());
        entry
    }

    fn base_override(base: u64) -> Vec<u8> {
        let mut entry = vec![MADT_LOCAL_APIC_OVERRIDE, 12, 0, 0];
        entry.extend_from_slice(&base.to_le_bytes());
        entry
    }

    fn madt(base: u32, entries: &[Vec<u8>]) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&base.to_le_bytes());
        body.extend_from_slice(&1u32.to_le_bytes());
        for entry in entries {
            body.extend_from_slice(entry);
        }
        table(b"APIC", &body)
    }

    /// QEMU-like inventory: two enabled xAPICs, one disabled, one hot-add,
    /// one enabled x2APIC, an I/O APIC, an override-free base and skipped
    /// ISO/NMI/OEM structures.
    fn qemu_like_entries() -> Vec<Vec<u8>> {
        let mut io_apic = vec![MADT_IO_APIC, 12, 0, 0];
        io_apic.extend_from_slice(&0xfec0_0000u32.to_le_bytes());
        io_apic.extend_from_slice(&0u32.to_le_bytes());
        vec![
            lapic(0, 0, MADT_ENABLED),
            lapic(1, 1, MADT_ENABLED),
            lapic(2, 2, 0),
            lapic(3, 3, MADT_ONLINE_CAPABLE),
            x2apic(300, MADT_ENABLED, 4),
            io_apic,
            vec![2, 10, 0, 0, 2, 0, 0, 0, 0, 0],
            vec![4, 6, 0xff, 0, 0, 1],
            vec![0x80, 3, 0x55],
        ]
    }

    /// MCFG at 0x2000 plus each MADT at 0x4000, 0x5000, ...
    fn madt_fixture(madts: Vec<Vec<u8>>) -> (AcpiHandoff, Fixture) {
        let (handoff, mut fixture) = valid_fixture(false);
        let mut xsdt_body = 0x2000u64.to_le_bytes().to_vec();
        for (index, bytes) in madts.into_iter().enumerate() {
            let address = 0x4000 + 0x1000 * index as u64;
            xsdt_body.extend_from_slice(&address.to_le_bytes());
            fixture.tables.push((address, bytes));
        }
        fixture.tables[0] = (0x1000, table(b"XSDT", &xsdt_body));
        (handoff, fixture)
    }

    fn discover_madt(madts: Vec<Vec<u8>>) -> Discovery {
        let (handoff, mut fixture) = madt_fixture(madts);
        discover(&handoff, &mut fixture)
    }

    /// MADT failure must not hide the independent PCI inventory.
    fn assert_only_madt_invalid(discovered: Discovery) {
        assert_eq!(discovered.madt.status, MadtStatus::Invalid);
        assert!(discovered.madt.cpus().is_empty());
        assert_eq!(discovered.availability, Availability::MissingDmar);
        assert_eq!(discovered.mcfg_count, 1);
    }

    fn rechecksum(mut table: Vec<u8>) -> Vec<u8> {
        let length = table.len() as u32;
        table[4..8].copy_from_slice(&length.to_le_bytes());
        checksum_byte(&mut table, 9);
        table
    }

    #[test]
    fn madt_inventory_keeps_only_enabled_unique_processors() {
        let discovered = discover_madt(vec![madt(0xfee0_0000, &qemu_like_entries())]);
        assert_eq!(discovered.availability, Availability::MissingDmar);
        let madt = discovered.madt;
        assert_eq!(madt.status, MadtStatus::Valid);
        assert_eq!(madt.local_apic_base, 0xfee0_0000);
        assert!(madt.pcat_compat);
        assert_eq!(madt.online_capable, 1);
        assert_eq!(madt.disabled, 1);
        assert_eq!(madt.io_apic_count, 1);
        let ids: Vec<(u32, u32, bool)> = madt
            .cpus()
            .iter()
            .map(|cpu| (cpu.apic_id, cpu.uid, cpu.x2apic))
            .collect();
        assert_eq!(ids, vec![(0, 0, false), (1, 1, false), (300, 4, true)]);
    }

    #[test]
    fn missing_madt_is_explicit_and_other_inventory_survives() {
        let discovered = discover_madt(vec![]);
        assert_eq!(discovered.madt.status, MadtStatus::Missing);
        assert!(discovered.madt.cpus().is_empty());
        assert_eq!(discovered.mcfg_count, 1);
        let (handoff, mut fixture) = valid_fixture(true);
        fixture.tables[0].1[9] ^= 1;
        assert_eq!(
            discover(&handoff, &mut fixture).madt.status,
            MadtStatus::Missing
        );
    }

    #[test]
    fn single_local_apic_address_override_replaces_the_base() {
        let mut entries = qemu_like_entries();
        entries.push(base_override(0x1_0000_0000));
        let discovered = discover_madt(vec![madt(0xfee0_0000, &entries)]);
        assert_eq!(discovered.madt.status, MadtStatus::Valid);
        assert_eq!(discovered.madt.local_apic_base, 0x1_0000_0000);
    }

    #[test]
    fn malformed_processor_inventory_fails_only_smp_closed() {
        let entries = qemu_like_entries;
        let mut cases: Vec<Vec<u8>> = Vec::new();
        let with = |extra: Vec<Vec<u8>>| {
            let mut all = entries();
            all.extend(extra);
            madt(0xfee0_0000, &all)
        };
        cases.push(with(vec![lapic(9, 1, MADT_ENABLED)]));
        cases.push(with(vec![x2apic(1, MADT_ENABLED, 9)]));
        cases.push(with(vec![lapic(9, 0xff, MADT_ENABLED)]));
        cases.push(with(vec![x2apic(u32::MAX, MADT_ENABLED, 9)]));
        cases.push(with(vec![lapic(9, 9, MADT_ENABLED | MADT_ONLINE_CAPABLE)]));
        cases.push(with(vec![
            base_override(0xfee0_0000),
            base_override(0xfee0_0000),
        ]));
        cases.push(with(vec![base_override(0)]));
        cases.push(with(vec![base_override(0xfee0_0800)]));
        cases.push(with(vec![base_override(1 << 52)]));
        cases.push(with(vec![vec![0x80, 0]]));
        cases.push(with(vec![vec![0x80, 1]]));
        cases.push(with(vec![vec![0x80]]));
        cases.push(with(vec![vec![0x80, 40, 0, 0]]));
        let mut short_lapic = lapic(9, 9, MADT_ENABLED);
        short_lapic[1] = 7;
        short_lapic.pop();
        cases.push(with(vec![short_lapic]));
        let mut long_x2apic = x2apic(400, MADT_ENABLED, 9);
        long_x2apic[1] = 17;
        long_x2apic.push(0);
        cases.push(with(vec![long_x2apic]));
        let mut short_io_apic = vec![MADT_IO_APIC, 8];
        short_io_apic.extend_from_slice(&[0; 6]);
        cases.push(with(vec![short_io_apic]));
        cases.push(madt(0, &entries()));
        cases.push(madt(0xfee0_0010, &entries()));
        cases.push(madt(
            0xfee0_0000,
            &[lapic(0, 0, 0), lapic(1, 1, MADT_ONLINE_CAPABLE)],
        ));
        let too_many: Vec<Vec<u8>> = (0..=MAX_MADT_CPUS as u8)
            .map(|id| lapic(id, id, MADT_ENABLED))
            .collect();
        cases.push(madt(0xfee0_0000, &too_many));
        let mut bad_checksum = madt(0xfee0_0000, &entries());
        bad_checksum[9] ^= 1;
        cases.push(bad_checksum);
        let mut too_short = madt(0xfee0_0000, &[]);
        too_short.truncate(40);
        cases.push(rechecksum(too_short));
        let mut oversized = madt(0xfee0_0000, &entries());
        oversized[4..8].copy_from_slice(&(MAX_TABLE_SIZE as u32 + 1).to_le_bytes());
        cases.push(oversized);
        for (index, case) in cases.into_iter().enumerate() {
            let discovered = discover_madt(vec![case]);
            assert_eq!(
                discovered.madt.status,
                MadtStatus::Invalid,
                "case {index} unexpectedly accepted"
            );
            assert_only_madt_invalid(discovered);
        }
        // Exactly the capacity is still accepted.
        let full: Vec<Vec<u8>> = (0..MAX_MADT_CPUS as u8)
            .map(|id| lapic(id, id, MADT_ENABLED))
            .collect();
        let accepted = discover_madt(vec![madt(0xfee0_0000, &full)]).madt;
        assert_eq!(accepted.status, MadtStatus::Valid);
        assert_eq!(accepted.cpus().len(), MAX_MADT_CPUS);
    }

    #[test]
    fn reused_result_never_keeps_a_stale_inventory() {
        // The kernel reuses one static Discovery and Scratch.
        let mut scratch = Scratch::new();
        let mut result = Discovery::empty(Availability::MissingHandoff);
        let (handoff, mut fixture) = madt_fixture(vec![madt(0xfee0_0000, &qemu_like_entries())]);
        discover_into(&handoff, &mut fixture, &mut scratch, &mut result);
        assert_eq!(result.madt.status, MadtStatus::Valid);
        assert_eq!(result.mcfg_count, 1);
        assert_eq!(result, discover(&handoff, &mut fixture));
        for (next, availability) in [
            (AcpiHandoff::rejected(), Availability::RejectedHandoff),
            (AcpiHandoff::unavailable(), Availability::MissingHandoff),
        ] {
            discover_into(&next, &mut fixture, &mut scratch, &mut result);
            assert_eq!(result.availability, availability);
            assert_eq!((result.mcfg_count, result.dmar_count), (0, 0));
            assert_eq!(result.madt.status, MadtStatus::Missing);
            assert!(result.madt.cpus().is_empty());
            discover_into(&handoff, &mut fixture, &mut scratch, &mut result);
        }
        fixture.tables[0].1[9] ^= 1; // corrupt XSDT checksum
        discover_into(&handoff, &mut fixture, &mut scratch, &mut result);
        assert_eq!(result.availability, Availability::InvalidTables);
        assert_eq!(result.mcfg_count, 0);
        assert!(result.madt.cpus().is_empty());
    }

    #[test]
    fn unreadable_madt_body_fails_only_smp_closed() {
        // Header readable, body outside what the reader accepts.
        let mut header_only = madt(0xfee0_0000, &qemu_like_entries());
        header_only.truncate(ACPI_HEADER_SIZE);
        assert_only_madt_invalid(discover_madt(vec![header_only]));
    }

    #[test]
    fn a_second_madt_makes_the_processor_inventory_ambiguous() {
        let first = madt(0xfee0_0000, &qemu_like_entries());
        for second in [
            first.clone(),
            madt(0xfee0_0000, &[lapic(0, 7, MADT_ENABLED)]),
        ] {
            assert_only_madt_invalid(discover_madt(vec![first.clone(), second]));
        }
        let mut bad = madt(0xfee0_0000, &[lapic(0, 7, MADT_ENABLED)]);
        bad[9] ^= 1;
        assert_only_madt_invalid(discover_madt(vec![bad, first]));
    }

    #[test]
    fn mutated_madt_never_panics_and_valid_results_keep_invariants() {
        let original = madt(0xfee0_0000, &qemu_like_entries());
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let (mut valid, mut invalid) = (0, 0);
        for _ in 0..4000 {
            let mut table = original.clone();
            for _ in 0..1 + next() % 4 {
                let index = ACPI_HEADER_SIZE + (next() as usize % (table.len() - ACPI_HEADER_SIZE));
                table[index] = next() as u8;
            }
            checksum_byte(&mut table, 9);
            // Reuse one (possibly previously valid) Madt: stale state must not survive.
            let mut madt = Madt::unavailable(MadtStatus::Valid);
            madt.cpu_count = MAX_MADT_CPUS as u8;
            let result = parse_madt(&table, &mut madt);
            assert_eq!(result.is_ok(), madt.status == MadtStatus::Valid);
            match result {
                Ok(()) => {
                    valid += 1;
                    let cpus = madt.cpus();
                    assert!(!cpus.is_empty() && cpus.len() <= MAX_MADT_CPUS);
                    assert!(
                        madt.local_apic_base != 0 && madt.local_apic_base.is_multiple_of(PAGE_SIZE)
                    );
                    for (i, cpu) in cpus.iter().enumerate() {
                        assert!(cpus[i + 1..]
                            .iter()
                            .all(|other| other.apic_id != cpu.apic_id));
                        assert!(cpu.x2apic || cpu.apic_id < 0xff);
                        assert!(!cpu.x2apic || cpu.apic_id != u32::MAX);
                    }
                }
                Err(error) => {
                    invalid += 1;
                    assert!(matches!(
                        error,
                        Error::Madt | Error::Capacity | Error::TableLength
                    ));
                }
            }
        }
        assert!(
            valid > 0 && invalid > 0,
            "mutation corpus must exercise both outcomes"
        );
    }
}
