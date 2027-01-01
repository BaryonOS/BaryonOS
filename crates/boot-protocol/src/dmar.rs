//! Which Intel IOMMU stands before a PCI function, from the DMAR table of the firmware.
//!
//! Section numbers refer to the Intel VT-d Architecture Specification, revision 3.0. The
//! table is untrusted: what it leaves unclear is a refusal, never a guess.
use crate::acpi::{read_u16, read_u64, Availability, Discovery, DmarUnit, Error, MAX_DMAR_UNITS};
use crate::PAGE_SIZE;

/// Functions of bus 0, one bit each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Functions([u64; 4]);

impl Functions {
    pub const NONE: Self = Self([0; 4]);
    fn add(&mut self, [device, function]: [u8; 2]) {
        self.0[usize::from(device / 8)] |= 1 << (device % 8 * 8 + function);
    }
    pub fn has(&self, [device, function]: [u8; 2]) -> bool {
        device < 32
            && function < 8
            && self.0[usize::from(device / 8)] & 1 << (device % 8 * 8 + function) != 0
    }
    fn iter(self) -> impl Iterator<Item = [u8; 2]> {
        (0..=255)
            .map(|both| [both / 8, both % 8])
            .filter(move |place| self.has(*place))
    }
}

/// Devices that a structure names, seen from bus 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Named {
    /// The function itself.
    pub functions: Functions,
    /// Something behind this function: all of it for a bridge, or one device.
    pub behind: Functions,
    /// Everything behind this bridge.
    pub bridges: Functions,
    /// The path begins on another bus.
    pub elsewhere: bool,
    /// A kind of device that the specification did not have.
    pub unknown: bool,
}

impl Named {
    pub const NONE: Self = Self {
        functions: Functions::NONE,
        behind: Functions::NONE,
        bridges: Functions::NONE,
        elsewhere: false,
        unknown: false,
    };

    /// Adds the device scopes in `bytes` (8.3.1). `flags`: byte 2 has a meaning there.
    fn read(&mut self, mut bytes: &[u8], flags: bool) -> Result<(), Error> {
        while !bytes.is_empty() {
            if bytes.len() < 8 {
                return Err(Error::Dmar);
            }
            let size = usize::from(bytes[1]);
            if size < 8
                || size > bytes.len()
                || size % 2 != 0
                || (bytes[2] != 0 && !flags)
                || bytes[3] != 0
            {
                return Err(Error::Dmar);
            }
            let path = bytes[6..size].as_chunks::<2>().0;
            if path.iter().any(|step| step[0] > 31 || step[1] > 7) {
                return Err(Error::Dmar);
            }
            match (bytes[0], bytes[5], path) {
                // An IOAPIC and an HPET only send interrupts.
                (3 | 4, ..) => {}
                (1 | 2 | 5, 1.., _) => self.elsewhere = true,
                // 5 is a device that ACPI names and that has a PCI number for its requests.
                (1 | 5, 0, [function]) => self.functions.add(*function),
                (2, 0, [bridge]) => {
                    self.bridges.add(*bridge);
                    self.behind.add(*bridge);
                }
                (1 | 2 | 5, 0, [first, ..]) => self.behind.add(*first),
                _ => self.unknown = true,
            }
            bytes = &bytes[size..];
        }
        Ok(())
    }
}

/// What CPUID leaf 0 gives in EBX, EDX and ECX on a processor of Intel.
pub const INTEL: [u32; 3] = [0x756e_6547, 0x4965_6e69, 0x6c65_746e];

/// Why no Intel IOMMU can contain a function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// No usable table, or the table of AMD is there too.
    Table,
    /// The table says that physical addresses are longer than any processor has.
    Width,
    /// A structure that is unknown, or that does not name its devices correctly.
    Structure,
    /// No unit, or more than one unit, stands before this function.
    Unit,
    /// The registers of a unit lie over memory, over those of another unit or over the
    /// configuration space of PCI.
    Registers,
    /// The function needs a translation that the kernel does not offer.
    Special,
    /// The firmware reserved memory for another device behind the same unit. Without that
    /// memory the device can fail, and with it the device reaches memory that is not its own.
    Reserved,
}

/// The table, apart from the units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Structures {
    /// Devices with memory that the firmware reserved (8.4).
    reserved: Named,
    /// Devices with special demands on the translation: SATC and SIDP.
    special: Named,
    unknown: bool,
    /// The firmware says that the kernel may use interrupt remapping (8.1).
    pub interrupts: bool,
    /// `Discovery::place_units` found nothing else where the registers of the units are.
    pub placed: bool,
}

impl Structures {
    /// For a trial on a machine whose firmware reserves nothing. More reserved memory can only
    /// lead to more refusals.
    pub fn reserve_for(&mut self, function: [u8; 2]) {
        self.reserved.functions.add(function);
    }

    pub(crate) const NONE: Self = Self {
        reserved: Named::NONE,
        special: Named::NONE,
        unknown: false,
        interrupts: false,
        placed: false,
    };
}

/// What the kernel uses of a unit, from its registers (10.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Abilities {
    /// Levels of the page tables: 3 or 4.
    pub levels: u8,
    /// Offset of the register that empties the translation cache.
    pub iotlb: u64,
    /// Offset and number of the fault records.
    pub faults: u64,
    pub fault_count: u16,
    /// The firmware can have ranges of memory that no device reaches, whatever the tables say.
    pub protected_ranges: bool,
    /// It has a table for interrupts, and the queue that such a table needs.
    pub remaps_interrupts: bool,
}

/// Why the kernel does not use a unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unfit {
    /// It cannot do what the kernel needs.
    Hardware,
    /// The firmware left it on.
    InUse,
}

impl Abilities {
    /// From the version, capability, extended capability and global status registers, for a
    /// unit with `bytes` of mapped registers.
    pub fn new(version: u32, cap: u64, ecap: u64, status: u32, bytes: u64) -> Result<Self, Unfit> {
        // The pointers to the tables stay set after the firmware turned everything off.
        const POINTERS: u32 = 1 << 30 | 1 << 24;
        const DRAINS: u64 = 1 << 54 | 1 << 55;
        const WRITE_BUFFER: u64 = 1 << 4;
        const REMAPS: u64 = 1 << 1 | 1 << 3;
        if version == u32::MAX || cap == u64::MAX || ecap == u64::MAX || status == u32::MAX {
            return Err(Unfit::Hardware);
        }
        let levels = match (cap >> 9 & 1, cap >> 10 & 1) {
            (1, _) => 3,
            (_, 1) => 4,
            _ => return Err(Unfit::Hardware),
        };
        let found = Self {
            levels,
            iotlb: (ecap >> 8 & 0x3ff) * 16 + 8,
            faults: (cap >> 24 & 0x3ff) * 16,
            fault_count: (cap >> 40 & 0xff) as u16 + 1,
            protected_ranges: cap & (1 << 5 | 1 << 6) != 0,
            remaps_interrupts: ecap & REMAPS == REMAPS,
        };
        let faults_end = found.faults + u64::from(found.fault_count) * 16;
        if !(1..=5).contains(&(version >> 4 & 15))
            || (cap >> 16 & 0x3f) + 1 < 39
            || cap & DRAINS != DRAINS
            || cap & WRITE_BUFFER != 0
            || found.fault_count > 16
            || found.iotlb < 0x88
            || found.iotlb + 8 > bytes
            || found.faults < 0x80
            || faults_end > bytes
            || (found.faults < found.iotlb + 8 && found.iotlb - 8 < faults_end)
        {
            return Err(Unfit::Hardware);
        }
        if status & !POINTERS != 0 {
            return Err(Unfit::InUse);
        }
        Ok(found)
    }
}

/// What the kernel found about a disk behind ports and the USB controller that wants to share
/// its unit. The project owner accepts the word of a controller that is built into an Intel
/// computer about its own number, and of no other (issue 667).
#[derive(Clone, Copy, Debug)]
pub struct BehindPorts {
    /// The name that the processor gives itself, in the order EBX, EDX, ECX of CPUID leaf 0.
    pub processor: [u32; 3],
    /// Every port above the disk checks the numbers in requests.
    pub ports_check: bool,
    /// `pci_core::route::Route::built_in_usb` says yes.
    pub usb_built_in: bool,
}

impl Discovery {
    fn intel_units(&self) -> &[DmarUnit] {
        &self.dmar[..usize::from(self.dmar_count)]
    }

    /// The only unit that gets the requests of this function of bus 0 (8.3): the one that
    /// names it, or else the last one, when that takes all the others.
    fn owner(&self, function: [u8; 2]) -> Result<&DmarUnit, Refusal> {
        let units = || self.intel_units().iter().filter(|unit| unit.segment == 0);
        if units().any(|unit| unit.named.unknown || unit.named.behind.has(function)) {
            return Err(Refusal::Unit);
        }
        let mut names = units().filter(|unit| unit.named.functions.has(function));
        match (names.next(), names.next()) {
            (Some(unit), None) => Ok(unit),
            (Some(_), Some(_)) => Err(Refusal::Unit),
            (None, _) => self.takes_the_rest(),
        }
    }

    /// The unit for everything that no other unit names: the last one, and the only such.
    fn takes_the_rest(&self) -> Result<&DmarUnit, Refusal> {
        let mut units = self.intel_units().iter().filter(|unit| unit.segment == 0);
        if units.clone().filter(|unit| unit.include_all).count() != 1 {
            return Err(Refusal::Unit);
        }
        units
            .next_back()
            .filter(|unit| unit.include_all)
            .ok_or(Refusal::Unit)
    }

    /// The only unit that gets the requests of everything behind this bridge of bus 0. The
    /// table can also name single devices behind the bridge, or begin on another bus. It is
    /// then not clear which device that is, so only a unit that names the whole bridge counts.
    fn owner_behind(&self, bridge: [u8; 2]) -> Result<&DmarUnit, Refusal> {
        let units = || self.intel_units().iter().filter(|unit| unit.segment == 0);
        if units().any(|unit| {
            unit.named.unknown || unit.named.elsewhere || unit.named.functions.has(bridge)
        }) {
            return Err(Refusal::Unit);
        }
        let mut names = units().filter(|unit| unit.named.behind.has(bridge));
        match (names.next(), names.next()) {
            (Some(unit), None) if unit.named.bridges.has(bridge) => Ok(unit),
            (Some(_), _) => Err(Refusal::Unit),
            (None, _) => self.takes_the_rest(),
        }
    }

    /// What must hold before any unit is used.
    fn usable(&self) -> Result<(), Refusal> {
        let table = &self.dmar_structures;
        // Two kinds of IOMMU at once: neither is trusted.
        if self.availability != Availability::DiscoveryComplete || self.has_ivrs {
            return Err(Refusal::Table);
        }
        if self.dmar_host_address_width > 52 {
            return Err(Refusal::Width);
        }
        if table.unknown || table.reserved.unknown || table.special.unknown {
            return Err(Refusal::Structure);
        }
        if !table.placed {
            return Err(Refusal::Registers);
        }
        Ok(())
    }

    /// The firmware reserved memory for a device that can be behind `unit`. `own` is the
    /// function that asks. `released`: see [`Self::intel_unit_behind`].
    fn reserved_for_another(
        &self,
        unit: &DmarUnit,
        own: Option<[u8; 2]>,
        released: Option<[u8; 2]>,
    ) -> bool {
        let reserved = &self.dmar_structures.reserved;
        let counts = |other| Some(other) != own && Some(other) != released;
        (reserved.functions.iter()).any(|other| counts(other) && self.may_share(unit, other))
            || (reserved.behind.iter()).any(|bridge| self.may_share_behind(unit, bridge))
            || reserved.elsewhere
                && (unit.include_all
                    || unit.named.elsewhere
                    || unit.named.behind != Functions::NONE)
    }

    /// Whether the firmware reserved memory for exactly this function of bus 0.
    pub fn reserves_for(&self, function: [u8; 2]) -> bool {
        self.dmar_structures.reserved.functions.has(function)
    }

    /// The only other function of bus 0 with reserved memory that can be behind the unit of the
    /// disk at this place. `None` also when there are more, or when the unit is not clear.
    pub fn reserved_beside(&self, root: [u8; 2], bridged: bool) -> Option<[u8; 2]> {
        self.usable().ok()?;
        let unit = if bridged {
            self.owner_behind(root)
        } else {
            self.owner(root)
        }
        .ok()?;
        let mut others = (self.dmar_structures.reserved.functions.iter())
            .filter(|&other| other != root && self.may_share(unit, other));
        others.next().filter(|_| others.next().is_none())
    }

    /// The Intel unit that can contain this function of bus 0. The function must be off or
    /// taken over from the firmware: memory that the firmware reserved for it is not mapped.
    /// This is not permission for DMA, which needs working hardware and mapped pages.
    /// `released`: see [`Self::intel_unit_behind`].
    pub fn intel_unit(
        &self,
        device: u8,
        function: u8,
        released: Option<[u8; 2]>,
    ) -> Result<&DmarUnit, Refusal> {
        self.usable()?;
        if device > 31 || function > 7 {
            return Err(Refusal::Unit);
        }
        let place = [device, function];
        let unit = self.owner(place)?;
        let special = &self.dmar_structures.special;
        if special.functions.has(place) || special.behind.has(place) {
            return Err(Refusal::Special);
        }
        if self.reserved_for_another(unit, Some(place), released) {
            return Err(Refusal::Reserved);
        }
        Ok(unit)
    }

    /// The same for a function behind this bridge of bus 0. Memory that the firmware reserved
    /// for anything behind the bridge is a refusal, also when it was for this function: the
    /// kernel cannot tell the two apart.
    ///
    /// `released`: a function of bus 0 that the firmware has demonstrably given away, now, and
    /// that stands still or is contained itself. It does not need its reserved memory, which is
    /// never mapped, so that memory is no refusal for another device.
    pub fn intel_unit_behind(
        &self,
        bridge: [u8; 2],
        released: Option<[u8; 2]>,
    ) -> Result<&DmarUnit, Refusal> {
        self.usable()?;
        if bridge[0] > 31 || bridge[1] > 7 {
            return Err(Refusal::Unit);
        }
        let unit = self.owner_behind(bridge)?;
        let special = &self.dmar_structures.special;
        if special.functions.has(bridge) || special.behind.has(bridge) || special.elsewhere {
            return Err(Refusal::Special);
        }
        if self.reserved_for_another(unit, None, released) {
            return Err(Refusal::Reserved);
        }
        Ok(unit)
    }

    /// Whether the USB controller on bus 0 behind `unit` can share it with the disk at this
    /// place of bus 0. `behind`: that place is a bridge, and the disk is behind it. Doubt is a no.
    pub fn shares_with_disk(
        &self,
        unit: &DmarUnit,
        root: [u8; 2],
        behind: Option<BehindPorts>,
        released: Option<[u8; 2]>,
    ) -> bool {
        let other = match behind {
            None => self.intel_unit(root[0], root[1], released),
            Some(found) if found.processor == INTEL && found.ports_check && found.usb_built_in => {
                self.intel_unit_behind(root, released)
            }
            Some(_) => return false,
        };
        other.is_ok_and(|other| other.register_base == unit.register_base)
    }

    /// Whether the requests of this function of bus 0 can go to `unit`. Doubt is a yes.
    pub fn may_share(&self, unit: &DmarUnit, function: [u8; 2]) -> bool {
        self.owner(function)
            .map_or(true, |owner| owner.register_base == unit.register_base)
    }

    /// The same for the devices behind this bridge of bus 0.
    pub fn may_share_behind(&self, unit: &DmarUnit, bridge: [u8; 2]) -> bool {
        let named = &unit.named;
        named.elsewhere
            || named.functions.has(bridge)
            || named.behind.has(bridge)
            || unit.include_all
                && !self.intel_units().iter().any(|other| {
                    other.segment == 0
                        && other.register_base != unit.register_base
                        && other.named.bridges.has(bridge)
                })
    }
}

pub(crate) fn parse(table: &[u8], result: &mut Discovery) -> Result<(), Error> {
    if table.len() < 48
        || table[36] > 63
        // INTR_REMAP, X2APIC_OPT_OUT and DMA_CTRL_PLATFORM_OPT_IN; bits 3-7 reserved.
        || table[37] & !7 != 0
        || read_u16(table, 38)? != 0
        || table[40..48] != [0; 8]
    {
        return Err(Error::Dmar);
    }
    result.dmar_host_address_width = table[36] + 1;
    result.dmar_structures.interrupts = table[37] & 1 != 0;
    let mut offset = 48;
    while offset < table.len() {
        let kind = read_u16(table, offset)?;
        let length = usize::from(read_u16(table, offset + 2)?);
        if length < 4
            || offset
                .checked_add(length)
                .is_none_or(|end| end > table.len())
        {
            return Err(Error::Dmar);
        }
        let structure = &table[offset..offset + length];
        offset += length;
        let other = &mut result.dmar_structures;
        match kind {
            0 => unit(structure, result)?,
            1 => {
                if length < 24 || read_u16(structure, 4)? != 0 {
                    return Err(Error::Dmar);
                }
                let base = read_u64(structure, 8)?;
                let limit = read_u64(structure, 16)?;
                if !base.is_multiple_of(PAGE_SIZE)
                    || base >= (1 << 52)
                    || base > limit
                    || limit >= (1 << 52)
                    || !limit
                        .checked_add(1)
                        .is_some_and(|end| end.is_multiple_of(PAGE_SIZE))
                {
                    return Err(Error::Dmar);
                }
                result.memory_for_devices.add(base, limit + 1);
                if read_u16(structure, 6)? == 0 {
                    let mut named = Named::NONE;
                    // Memory for nobody is as unclear as a name that cannot be read.
                    other.unknown |= named.read(&structure[24..], false).is_err()
                        || named == Named::NONE
                        || other.reserved.read(&structure[24..], false).is_err();
                }
            }
            // Root ports with a cache of translations, distances to memory, and names of
            // ACPI devices. None says which unit stands before a function.
            2 if length >= 8 => {}
            3 if length == 20 => {}
            4 if length >= 8 => {}
            5 | 6 if length >= 8 => {
                if read_u16(structure, 6)? == 0 {
                    other.unknown |= other.special.read(&structure[8..], kind == 6).is_err();
                }
            }
            _ => other.unknown = true,
        }
    }
    Ok(())
}

fn unit(structure: &[u8], result: &mut Discovery) -> Result<(), Error> {
    // DRHD byte 5: bits 3:0 are the register-set size exponent
    // (2^n pages); bits 7:4 are reserved.
    if structure.len() < 16 || structure[4] & !1 != 0 || structure[5] & 0xf0 != 0 {
        return Err(Error::Dmar);
    }
    let register_bytes = PAGE_SIZE << (structure[5] & 0x0f);
    if usize::from(result.dmar_count) == MAX_DMAR_UNITS {
        return Err(Error::Capacity);
    }
    let register_base = read_u64(structure, 8)?;
    if register_base == 0
        || !register_base.is_multiple_of(PAGE_SIZE)
        || register_base
            .checked_add(register_bytes)
            .is_none_or(|end| end > (1 << 52))
    {
        return Err(Error::Dmar);
    }
    let mut named = Named::NONE;
    named.read(&structure[16..], false)?;
    result.dmar[usize::from(result.dmar_count)] = DmarUnit {
        register_base,
        register_bytes,
        segment: read_u16(structure, 6)?,
        include_all: structure[4] & 1 != 0,
        named,
    };
    result.dmar_count += 1;
    Ok(())
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::{acpi::McfgRegion, MemoryMap};
    use std::{vec, vec::Vec};

    const USB: [u8; 2] = [0x14, 0];
    const DISK: [u8; 2] = [0x17, 0];
    const GRAPHICS: [u8; 2] = [2, 0];
    const PORT: [u8; 2] = [0x1c, 0];
    const FIRST: u64 = 0xfed9_0000;
    const SECOND: u64 = 0xfed9_1000;

    fn scope(kind: u8, bus: u8, path: &[[u8; 2]]) -> Vec<u8> {
        let mut bytes = vec![kind, 6 + 2 * path.len() as u8, 0, 0, 0, bus];
        bytes.extend(path.iter().flatten());
        bytes
    }
    #[test]
    fn a_unit_is_used_only_when_it_can_do_everything_and_is_off() {
        // As QEMU: 39 bits, three levels, drains, one record at 0x220, cache register at 0xf8.
        let cap = 1 << 54 | 1 << 55 | 0x22 << 24 | 38 << 16 | 1 << 9;
        let ecap = 0xf << 8;
        let unit = |cap: u64, status| Abilities::new(0x10, cap, ecap, status, 0x1000);
        let expected = Abilities {
            levels: 3,
            iotlb: 0xf8,
            faults: 0x220,
            fault_count: 1,
            protected_ranges: false,
            remaps_interrupts: false,
        };
        assert_eq!(unit(cap, 0), Ok(expected));
        for (more, remaps) in [(1 << 1, false), (1 << 3, false), (1 << 1 | 1 << 3, true)] {
            let found = Abilities::new(0x10, cap, ecap | more, 0, 0x1000).unwrap();
            assert_eq!(found.remaps_interrupts, remaps, "{more:x}");
        }
        assert_eq!(unit(cap, 1 << 30 | 1 << 24), Ok(expected));
        let four = unit(cap ^ (1 << 9 | 1 << 10) | 1 << 5, 0).unwrap();
        assert_eq!((four.levels, four.protected_ranges), (4, true));
        assert_eq!(unit(cap | 1 << 10, 0).unwrap().levels, 3);
        for wrong in [
            cap & !(1 << 9), // No depth that the kernel has.
            cap & !(0x3f << 16) | 37 << 16,
            cap & !(1 << 54),
            cap & !(1 << 55),
            cap | 1 << 4, // The write buffer needs a flush.
            cap | 16 << 40,
            cap & !(0x3ff << 24),
            cap | 0x3ff << 24,                // Records behind the registers.
            cap & !(0x3ff << 24) | 0xf << 24, // Records over the cache register.
            u64::MAX,
        ] {
            assert_eq!(unit(wrong, 0), Err(Unfit::Hardware), "{wrong:x}");
        }
        assert_eq!(
            Abilities::new(0, cap, ecap, 0, 0x1000),
            Err(Unfit::Hardware)
        );
        // Translation, a log, queued invalidation, interrupt remapping or the old form is on.
        for bit in [31, 28, 26, 25, 23] {
            assert_eq!(unit(cap, 1 << bit), Err(Unfit::InUse));
        }
    }

    fn structure(kind: u16, body: &[u8]) -> Vec<u8> {
        let length = 4 + body.len() as u16;
        [&kind.to_le_bytes()[..], &length.to_le_bytes(), body].concat()
    }
    fn unit_of(segment: u8, base: u64, all: bool, scopes: &[Vec<u8>]) -> Vec<u8> {
        let head = [all.into(), 0, segment, 0];
        structure(
            0,
            &[&head[..], &base.to_le_bytes(), &scopes.concat()].concat(),
        )
    }
    fn unit(base: u64, all: bool, scopes: &[Vec<u8>]) -> Vec<u8> {
        unit_of(0, base, all, scopes)
    }
    fn reserved(scopes: &[Vec<u8>]) -> Vec<u8> {
        let (base, limit) = (0x7000_0000u64.to_le_bytes(), 0x7000_ffffu64.to_le_bytes());
        structure(1, &[&[0; 4][..], &base, &limit, &scopes.concat()].concat())
    }
    fn special(kind: u16, scopes: &[Vec<u8>]) -> Vec<u8> {
        structure(kind, &[&[0; 4][..], &scopes.concat()].concat())
    }
    fn table(width: u8, structures: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = vec![0; 48];
        bytes[36] = width - 1;
        bytes.extend(structures.concat());
        bytes
    }
    fn place(found: &mut Discovery, parts: &[(u32, u64, u64)]) {
        let mut bytes = Vec::new();
        for (kind, start, pages) in [(7, 0x10_0000, 0x100)].iter().chain(parts) {
            bytes.extend(u64::from(*kind).to_le_bytes());
            for value in [*start, 0, *pages, 0] {
                bytes.extend(value.to_le_bytes());
            }
        }
        found.place_units(&MemoryMap::new(&bytes, 40, 1).unwrap());
    }
    fn discovery(width: u8, structures: &[Vec<u8>]) -> Discovery {
        let mut found = Discovery::empty(Availability::DiscoveryComplete);
        parse(&table(width, structures), &mut found).unwrap();
        place(&mut found, &[]);
        found
    }
    fn usb(found: &Discovery) -> Result<u64, Refusal> {
        found
            .intel_unit(USB[0], USB[1], None)
            .map(|unit| unit.register_base)
    }
    /// The registers of the unit for the USB controller.
    fn chosen(structures: &[Vec<u8>]) -> Result<u64, Refusal> {
        usb(&discovery(39, structures))
    }

    #[test]
    fn a_unit_that_names_the_function_goes_before_the_one_that_takes_all() {
        let all = || unit(SECOND, true, &[scope(3, 0xf0, &[[0x1f, 0]])]);
        let names = |kind, bus, path: &[[u8; 2]]| unit(FIRST, false, &[scope(kind, bus, path)]);
        let other = |all, scopes: &[_]| unit_of(1, FIRST, all, scopes);
        let both = unit(SECOND, true, &[scope(1, 0, &[USB])]);
        for (structures, expected) in [
            (vec![all()], Ok(SECOND)),
            (vec![names(1, 0, &[GRAPHICS]), all()], Ok(SECOND)),
            (vec![names(1, 0, &[USB]), all()], Ok(FIRST)),
            (vec![names(5, 0, &[USB]), all()], Ok(FIRST)),
            (vec![names(1, 0, &[USB])], Ok(FIRST)),
            // Another segment has its own functions.
            (
                vec![other(false, &[scope(1, 0, &[USB])]), all()],
                Ok(SECOND),
            ),
            (vec![other(true, &[])], Err(Refusal::Unit)),
            // Another function, another bus, a bridge, or a device behind it.
            (vec![names(1, 0, &[[0x14, 1]])], Err(Refusal::Unit)),
            (vec![names(1, 1, &[USB])], Err(Refusal::Unit)),
            (vec![names(2, 0, &[USB]), all()], Err(Refusal::Unit)),
            (vec![names(1, 0, &[USB, [0, 0]]), all()], Err(Refusal::Unit)),
            // Nobody, two that name it, two that take all, one that is not the last.
            (vec![], Err(Refusal::Unit)),
            (vec![names(1, 0, &[USB]), both], Err(Refusal::Unit)),
            (vec![unit(FIRST, true, &[]), all()], Err(Refusal::Unit)),
            (vec![all(), names(1, 0, &[GRAPHICS])], Err(Refusal::Unit)),
            // A kind of device that the specification does not have.
            (vec![names(9, 0, &[GRAPHICS]), all()], Err(Refusal::Unit)),
        ] {
            assert_eq!(chosen(&structures), expected, "{structures:x?}");
        }
        let found = discovery(39, &[all()]);
        assert_eq!(found.intel_unit(32, 0, None), Err(Refusal::Unit));
        assert_eq!(found.intel_unit(0, 8, None), Err(Refusal::Unit));
        assert!(!found.dma_execution_allowed());
    }

    #[test]
    fn reserved_memory_of_a_neighbour_is_a_refusal_and_that_of_the_function_is_not() {
        let first = [scope(1, 0, &[GRAPHICS]), scope(2, 0, &[PORT])];
        let with =
            |more: Vec<u8>| chosen(&[unit(FIRST, false, &first), unit(SECOND, true, &[]), more]);
        let below = [1, 0];
        for (kind, bus, path, good) in [
            (1, 0, vec![USB], true),
            (1, 0, vec![GRAPHICS], true),
            (1, 0, vec![PORT, below], true),
            (2, 0, vec![PORT], true),
            (1, 0, vec![DISK], false),
            (1, 0, vec![DISK, below], false),
            (2, 0, vec![DISK], false),
            (1, 3, vec![below], false),
        ] {
            let expected = if good {
                Ok(SECOND)
            } else {
                Err(Refusal::Reserved)
            };
            let result = with(reserved(&[scope(kind, bus, &path)]));
            assert_eq!(result, expected, "{kind} {path:?}");
        }
        // A unit that only names functions gets no other ones.
        assert_eq!(
            chosen(&[
                unit(FIRST, false, &[scope(1, 0, &[USB])]),
                reserved(&[scope(1, 3, &[below])]),
            ]),
            Ok(FIRST)
        );
        // Unless it also names something behind a bridge: that can be the same device.
        for behind in [scope(2, 0, &[PORT]), scope(1, 0, &[PORT, below])] {
            assert_eq!(
                chosen(&[
                    unit(FIRST, false, &[scope(1, 0, &[USB]), behind]),
                    reserved(&[scope(1, 3, &[below])]),
                ]),
                Err(Refusal::Reserved)
            );
        }
        // A name that cannot be read, and memory for nobody.
        for bad in [
            scope(9, 0, &[USB]),
            vec![1, 7, 0, 0],
            vec![],
            scope(3, 0, &[USB]),
        ] {
            assert_eq!(with(reserved(&[bad])), Err(Refusal::Structure));
        }
    }

    /// The disk is on bus 0 or behind `PORT`, in the unit that also takes the USB controller.
    #[test]
    fn reserved_memory_of_a_released_controller_is_no_refusal_for_the_disk() {
        let graphics = unit(FIRST, false, &[scope(1, 0, &[GRAPHICS])]);
        let rest = unit(SECOND, true, &[]);
        let asked = |more: &[Vec<u8>], released| {
            let found = discovery(39, &[&[graphics.clone(), rest.clone()], more].concat());
            let base = |unit: &DmarUnit| unit.register_base;
            let disk = found.intel_unit(DISK[0], DISK[1], released).map(base);
            assert_eq!(disk, found.intel_unit_behind(PORT, released).map(base));
            let beside = found.reserved_beside(DISK, false);
            assert_eq!(beside, found.reserved_beside(PORT, true));
            (disk, beside)
        };
        let usb = reserved(&[scope(1, 0, &[USB])]);
        let refused = Err(Refusal::Reserved);
        assert_eq!(
            asked(core::slice::from_ref(&usb), None),
            (refused, Some(USB))
        );
        assert_eq!(
            asked(core::slice::from_ref(&usb), Some(GRAPHICS)),
            (refused, Some(USB))
        );
        assert_eq!(
            asked(core::slice::from_ref(&usb), Some(USB)),
            (Ok(SECOND), Some(USB))
        );
        // The graphics have a unit of their own, so their memory does not count here.
        let own = reserved(&[scope(1, 0, &[GRAPHICS])]);
        assert_eq!(
            asked(&[usb.clone(), own], Some(USB)),
            (Ok(SECOND), Some(USB))
        );
        assert_eq!(asked(&[], None), (Ok(SECOND), None));
        // Memory for anything else stays a refusal: another function, something behind the
        // released one or behind another bridge, or on another bus.
        for (other, beside) in [
            (scope(1, 0, &[[0x14, 1]]), None),
            (scope(1, 0, &[USB, [0, 0]]), Some(USB)),
            (scope(2, 0, &[USB]), Some(USB)),
            (scope(2, 0, &[[0x1d, 0]]), Some(USB)),
            (scope(1, 3, &[[0, 0]]), Some(USB)),
        ] {
            let more = [usb.clone(), reserved(&[other])];
            assert_eq!(asked(&more, Some(USB)), (refused, beside), "{more:x?}");
        }
        // The disk in a unit of its own: there is nothing to release.
        let named = unit(FIRST, false, &[scope(1, 0, &[DISK])]);
        let found = discovery(39, &[named, rest.clone(), usb.clone()]);
        assert!(found.intel_unit(DISK[0], DISK[1], None).is_ok());
        assert_eq!(found.reserved_beside(DISK, false), None);
        assert!(found.reserves_for(USB) && !found.reserves_for(DISK));
        // The trial asks for the same thing without a table.
        let mut found = discovery(39, &[graphics, rest]);
        found.dmar_structures.reserve_for(USB);
        assert_eq!(
            found.intel_unit(DISK[0], DISK[1], None),
            Err(Refusal::Reserved)
        );
    }

    /// The registers of the unit for everything behind `PORT`.
    fn behind(structures: &[Vec<u8>]) -> Result<u64, Refusal> {
        discovery(39, structures)
            .intel_unit_behind(PORT, None)
            .map(|unit| unit.register_base)
    }

    #[test]
    fn behind_a_bridge_only_a_unit_that_names_all_of_it_counts() {
        let all = |scopes: &[_]| unit(SECOND, true, scopes);
        let names = |scopes: &[_]| unit(FIRST, false, scopes);
        let port = || scope(2, 0, &[PORT]);
        let below = [0, 0];
        for (structures, expected) in [
            (vec![all(&[])], Ok(SECOND)),
            // As in the table of QEMU: an IOAPIC on another bus.
            (vec![all(&[scope(3, 0xf0, &[[0x1f, 0]])])], Ok(SECOND)),
            (vec![names(&[port()]), all(&[])], Ok(FIRST)),
            (vec![names(&[port()])], Ok(FIRST)),
            (vec![names(&[scope(2, 0, &[DISK])]), all(&[])], Ok(SECOND)),
            (vec![names(&[scope(1, 0, &[DISK])]), all(&[])], Ok(SECOND)),
            // The unit of another segment.
            (
                vec![unit_of(1, FIRST, false, &[port()]), all(&[])],
                Ok(SECOND),
            ),
            // Nobody, two that name it, and two that take the rest.
            (vec![], Err(Refusal::Unit)),
            (vec![names(&[])], Err(Refusal::Unit)),
            (vec![names(&[port()]), all(&[port()])], Err(Refusal::Unit)),
            (vec![unit(FIRST, true, &[]), all(&[])], Err(Refusal::Unit)),
            (vec![all(&[]), names(&[])], Err(Refusal::Unit)),
            // Only something deeper: it can be this device or another one.
            (
                vec![names(&[scope(1, 0, &[PORT, below])]), all(&[])],
                Err(Refusal::Unit),
            ),
            (
                vec![names(&[scope(2, 0, &[PORT, below])]), all(&[])],
                Err(Refusal::Unit),
            ),
            (
                vec![names(&[port()]), all(&[scope(1, 0, &[PORT, below, below])])],
                Err(Refusal::Unit),
            ),
            // The bridge as if it were a device, a path from another bus, an unknown kind.
            (
                vec![names(&[port(), scope(1, 0, &[PORT])]), all(&[])],
                Err(Refusal::Unit),
            ),
            (
                vec![names(&[port()]), all(&[scope(1, 3, &[below])])],
                Err(Refusal::Unit),
            ),
            (
                vec![names(&[scope(9, 0, &[DISK])]), all(&[])],
                Err(Refusal::Unit),
            ),
        ] {
            assert_eq!(behind(&structures), expected, "{structures:x?}");
        }
        let found = discovery(39, &[all(&[])]);
        assert_eq!(found.intel_unit_behind([32, 0], None), Err(Refusal::Unit));
        assert_eq!(found.intel_unit_behind([0, 8], None), Err(Refusal::Unit));
        let mut changed = found;
        changed.has_ivrs = true;
        assert_eq!(changed.intel_unit_behind(PORT, None), Err(Refusal::Table));
        let mut changed = found;
        changed.dmar_structures.placed = false;
        assert_eq!(
            changed.intel_unit_behind(PORT, None),
            Err(Refusal::Registers)
        );
    }

    #[test]
    fn behind_a_bridge_reserved_memory_and_special_demands_are_refusals() {
        let below = [0, 0];
        let with = |more: Vec<u8>| {
            behind(&[
                unit(FIRST, false, &[scope(2, 0, &[PORT])]),
                unit(SECOND, true, &[]),
                more,
            ])
        };
        for (kind, bus, path, reserved_is, special_is) in [
            // Another unit, or a device on bus 0.
            (1, 0, vec![USB], Ok(FIRST), Ok(FIRST)),
            (2, 0, vec![DISK], Ok(FIRST), Ok(FIRST)),
            // The bridge as if it were a device.
            (
                1,
                0,
                vec![PORT],
                Err(Refusal::Reserved),
                Err(Refusal::Special),
            ),
            // Behind the bridge: this device or another one.
            (
                1,
                0,
                vec![PORT, below],
                Err(Refusal::Reserved),
                Err(Refusal::Special),
            ),
            (
                2,
                0,
                vec![PORT],
                Err(Refusal::Reserved),
                Err(Refusal::Special),
            ),
            (
                1,
                3,
                vec![below],
                Err(Refusal::Reserved),
                Err(Refusal::Special),
            ),
        ] {
            let scopes = [scope(kind, bus, &path)];
            assert_eq!(with(reserved(&scopes)), reserved_is, "{kind} {path:?}");
            assert_eq!(with(special(5, &scopes)), special_is, "{kind} {path:?}");
            assert_eq!(with(special(6, &scopes)), special_is, "{kind} {path:?}");
        }
        // A device on bus 0 behind the same unit.
        assert_eq!(
            behind(&[unit(FIRST, true, &[]), reserved(&[scope(1, 0, &[USB])]),]),
            Err(Refusal::Reserved)
        );
    }

    #[test]
    fn other_structures_count_only_when_they_name_the_function() {
        let with = |more: &Vec<u8>| chosen(&[unit(FIRST, true, &[]), more.clone()]);
        for more in [
            structure(2, &[0; 4]),
            structure(3, &[0; 16]),
            structure(4, &[0; 12]),
            special(5, &[scope(1, 0, &[DISK])]),
            special(6, &[scope(1, 0, &[DISK])]),
        ] {
            assert_eq!(with(&more), Ok(FIRST), "{more:x?}");
        }
        let mut flagged = scope(1, 0, &[USB]);
        flagged[2] = 1;
        for (more, refusal) in [
            (special(5, &[scope(1, 0, &[USB])]), Refusal::Special),
            (
                special(6, core::slice::from_ref(&flagged)),
                Refusal::Special,
            ),
            (special(5, &[flagged]), Refusal::Structure),
            (structure(2, &[]), Refusal::Structure),
            (structure(3, &[0; 12]), Refusal::Structure),
            (structure(4, &[]), Refusal::Structure),
            (structure(7, &[0; 4]), Refusal::Structure),
            (structure(99, &[]), Refusal::Structure),
        ] {
            assert_eq!(with(&more), Err(refusal), "{more:x?}");
        }
    }

    #[test]
    fn registers_must_lie_apart_from_memory_and_from_each_other() {
        let all = unit(SECOND, true, &[]);
        let next = unit(FIRST, false, &[scope(1, 0, &[GRAPHICS])]);
        assert_eq!(chosen(&[next.clone(), all.clone()]), Ok(SECOND));
        let mut wide = next;
        wide[5] = 1;
        for other in [wide, unit(SECOND, false, &[])] {
            assert_eq!(chosen(&[other, all.clone()]), Err(Refusal::Registers));
        }

        let mut found = discovery(39, &[all]);
        for (parts, good) in [
            (vec![], true),
            (vec![(0, SECOND, 1)], true),
            (vec![(11, SECOND, 1)], true),
            (vec![(7, SECOND - 0x1000, 1), (7, SECOND + 0x1000, 1)], true),
            (vec![(7, SECOND, 1)], false),
            (vec![(2, SECOND - 0x1000, 2)], false),
        ] {
            place(&mut found, &parts);
            assert_eq!(usb(&found).is_ok(), good, "{parts:x?}");
        }
        found.mcfg[0] = McfgRegion {
            base: 0xfe00_0000,
            segment: 0,
            start_bus: 0,
            end_bus: 15,
        };
        found.mcfg_count = 1;
        place(&mut found, &[]);
        assert_eq!(usb(&found), Err(Refusal::Registers));
    }

    #[test]
    fn a_controller_and_a_disk_on_bus_0_must_have_the_same_unit() {
        assert!(shares(&[unit(SECOND, true, &[])], DISK, None));
        for own in [USB, DISK] {
            let two = [
                unit(FIRST, false, &[scope(1, 0, &[own])]),
                unit(SECOND, true, &[]),
            ];
            assert!(!shares(&two, DISK, None), "{own:x?}");
        }
    }

    fn shares(structures: &[Vec<u8>], root: [u8; 2], behind: Option<BehindPorts>) -> bool {
        let found = discovery(39, structures);
        let unit = *found.intel_unit(USB[0], USB[1], None).unwrap();
        let mut amd = found;
        amd.has_ivrs = true;
        assert!(!amd.shares_with_disk(&unit, root, behind, None));
        found.shares_with_disk(&unit, root, behind, None)
    }

    #[test]
    fn beside_a_disk_behind_ports_each_condition_is_needed() {
        let name = |name: &[u8; 12]| {
            [0, 4, 8].map(|at| u32::from_le_bytes(name[at..at + 4].try_into().unwrap()))
        };
        let good = BehindPorts {
            processor: name(b"GenuineIntel"),
            ports_check: true,
            usb_built_in: true,
        };
        let all = || unit(SECOND, true, &[]);
        assert!(shares(&[all()], PORT, Some(good)));
        for change in [
            |found: &mut BehindPorts| found.ports_check = false,
            |found: &mut BehindPorts| found.usb_built_in = false,
            |found: &mut BehindPorts| found.processor.swap(1, 2),
            |found: &mut BehindPorts| found.processor = [0; 3],
        ] {
            let mut bad = good;
            change(&mut bad);
            assert!(!shares(&[all()], PORT, Some(bad)), "{bad:x?}");
        }
        for other in [b"AuthenticAMD", b"GenuineIotel"] {
            let processor = name(other);
            assert!(!shares(
                &[all()],
                PORT,
                Some(BehindPorts { processor, ..good })
            ));
        }
        // USB or the port has a unit of its own, or a device behind the port wants more.
        for more in [
            unit(FIRST, false, &[scope(1, 0, &[USB])]),
            unit(FIRST, false, &[scope(2, 0, &[PORT])]),
        ] {
            assert!(!shares(&[more, all()], PORT, Some(good)));
        }
        let wants = special(5, &[scope(2, 0, &[PORT])]);
        assert!(!shares(&[all(), wants], PORT, Some(good)));
    }

    #[test]
    fn the_table_itself_must_be_usable() {
        let all = || [unit(FIRST, true, &[])];
        for (width, good) in [(36, true), (39, true), (52, true), (53, false), (64, false)] {
            let expected = if good { Ok(FIRST) } else { Err(Refusal::Width) };
            assert_eq!(usb(&discovery(width, &all())), expected);
        }
        let mut found = Discovery::empty(Availability::DiscoveryComplete);
        parse(&table(39, &all()), &mut found).unwrap();
        assert_eq!(usb(&found), Err(Refusal::Registers), "not placed");
        place(&mut found, &[]);
        for change in [
            |found: &mut Discovery| found.has_ivrs = true,
            |found: &mut Discovery| found.availability = Availability::InvalidTables,
        ] {
            let mut changed = found;
            change(&mut changed);
            assert_eq!(usb(&changed), Err(Refusal::Table));
        }
    }

    #[test]
    fn a_malformed_unit_refuses_the_whole_table() {
        let changed = |at: usize, value: u8| {
            let mut bytes = unit(FIRST, true, &[scope(1, 0, &[USB])]);
            bytes[at] = value;
            bytes
        };
        let end = 16; // The device scope begins here.
        for bytes in [
            changed(4, 2),
            changed(5, 0x10),
            changed(end + 1, 7),
            changed(end + 1, 10),
            changed(end + 2, 1),
            changed(end + 3, 1),
            changed(end + 6, 32),
            changed(end + 7, 8),
            unit(0, true, &[]),
            unit(FIRST + 1, true, &[]),
            unit(1 << 52, true, &[]),
            unit(FIRST, true, &[vec![1, 7, 0, 0, 0, 0, 5]]),
            vec![0, 0, 3, 0],
            vec![0, 0, 20, 0],
        ] {
            let mut found = Discovery::empty(Availability::DiscoveryComplete);
            let result = parse(&table(39, core::slice::from_ref(&bytes)), &mut found);
            assert_eq!(result, Err(Error::Dmar), "{bytes:x?}");
        }
        let many: Vec<_> = (0..17)
            .map(|n| unit(FIRST + n * 0x1000, false, &[]))
            .collect();
        let mut found = Discovery::empty(Availability::DiscoveryComplete);
        assert_eq!(parse(&table(39, &many), &mut found), Err(Error::Capacity));
    }

    #[test]
    fn a_neighbour_shares_the_unit_unless_the_table_says_otherwise() {
        let first = [scope(1, 0, &[GRAPHICS]), scope(2, 0, &[PORT])];
        let found = discovery(39, &[unit(FIRST, false, &first), unit(SECOND, true, &[])]);
        let ours = found.intel_unit(USB[0], USB[1], None).unwrap();
        assert!(found.may_share(ours, DISK) && !found.may_share(ours, GRAPHICS));
        assert!(found.may_share_behind(ours, [1, 0]) && !found.may_share_behind(ours, PORT));
        // Two units that claim it: it can be ours.
        let twice = || scope(1, 0, &[DISK]);
        let first = [twice(), scope(1, 0, &[USB])];
        let found = discovery(
            39,
            &[unit(FIRST, false, &first), unit(SECOND, true, &[twice()])],
        );
        let ours = found.intel_unit(USB[0], USB[1], None).unwrap();
        assert!(found.may_share(ours, DISK) && !found.may_share(ours, GRAPHICS));
        assert!(!found.may_share_behind(ours, PORT));
    }
}
