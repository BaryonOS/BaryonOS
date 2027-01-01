//! Inventory of the ACPI table that names the AMD IOMMUs (IVRS). It enables nothing and
//! gives no right to DMA. The layout follows AMD's I/O virtualization specification,
//! document 48882, and was compared with revision 3.11 of April 2026, chapter 5; the
//! tests also read tables that QEMU made.
use crate::acpi::{read_u16, read_u32, read_u64, validate_table, DeviceMemory, Error};
use crate::PAGE_SIZE;

/// More than one unit is refused for DMA anyway; this keeps the inventory small.
pub const MAX_UNITS: usize = 8;

const HEADER: usize = 48;
/// The registers of one IOMMU take at least 16 KiB and start at a multiple of it.
pub const REGISTER_BYTES: u64 = 4 * PAGE_SIZE;
/// With performance counters they take 512 KiB. The table does not say which of the two.
pub const MOST_REGISTER_BYTES: u64 = 128 * PAGE_SIZE;
const ADDRESS_LIMIT: u64 = 1 << 52;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unit {
    /// Block type 0x10, 0x11 or 0x40.
    kind: u8,
    /// Bus, device and function of the IOMMU itself.
    pub device_id: u16,
    pub capability: u16,
    pub register_base: u64,
    pub segment: u16,
    /// The firmware asks to translate the traffic of a HyperTransport tunnel too.
    pub tunnel: bool,
    all: bool,
    unknown_entries: bool,
}

const EMPTY: Unit = Unit {
    kind: 0,
    device_id: 0,
    capability: 0,
    register_base: 0,
    segment: 0,
    tunnel: false,
    all: false,
    unknown_entries: false,
};

/// Entries of one unit that are kept. More of them are doubt.
const MAX_USES: usize = 64;

/// What the table says about the IDs of one unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Use {
    /// These functions are behind the unit, and their requests can carry another ID.
    Functions(u16, u16, Option<u16>),
    /// A device without a PCI address uses this ID.
    OffBus(u16),
    /// An interrupt controller or a timer uses this ID.
    Interrupts(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Uses {
    list: [Use; MAX_USES],
    /// One more than fits when an entry was left out.
    count: usize,
}

impl Uses {
    const NONE: Self = Self {
        list: [Use::OffBus(0); MAX_USES],
        count: 0,
    };

    fn add(&mut self, entry: Use) {
        if let Some(place) = self.list.get_mut(self.count) {
            *place = entry;
        }
        self.count = (self.count + 1).min(MAX_USES + 1);
    }

    /// Nothing when an entry was left out.
    fn all(&self) -> Option<&[Use]> {
        self.list.get(..self.count)
    }
}

/// The devices that memory definitions name, as first and last ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Named {
    ranges: [(u16, u16); MAX_USES],
    count: usize,
    /// A definition is for every device, is unclear or did not fit.
    all: bool,
}

impl Named {
    const NONE: Self = Self {
        ranges: [(0, 0); MAX_USES],
        count: 0,
        all: false,
    };

    /// Of a block that `memory_definition` accepted. AMD 48882 revision 3.11, tables 112 and 113.
    fn add(&mut self, block: &[u8]) {
        let id = |at: usize| u16::from_le_bytes([block[at], block[at + 1]]);
        let range = match block[0] {
            0x21 => (id(4), id(4)),
            0x22 => (id(4), id(6)),
            _ => return self.all = true,
        };
        // Reserved flags, and another segment or a reserved byte.
        if range.0 > range.1 || block[1] & 0xf0 != 0 || block[8..16] != [0; 8] {
            return self.all = true;
        }
        // Firmware repeats a device for each part of memory.
        if self.ranges[..self.count].contains(&range) {
            return;
        }
        let Some(place) = self.ranges.get_mut(self.count) else {
            return self.all = true;
        };
        *place = range;
        self.count += 1;
    }

    fn has(&self, id: u16) -> bool {
        let named = &self.ranges[..self.count];
        self.all
            || named
                .iter()
                .any(|&(first, last)| (first..=last).contains(&id))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ivrs {
    units: [Unit; MAX_UNITS],
    count: usize,
    /// Of the first unit. With more than one unit nothing is decided.
    uses: Uses,
    pub physical_address_width: u8,
    /// The firmware asks that some memory stays reachable for these devices.
    memory_for: Named,
    pub has_other_blocks: bool,
}

/// IVHD special-device variety, AMD 48882 revision 3.11, table 109.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpecialDeviceKind {
    IoApic = 1,
    Hpet = 2,
}

/// Firmware inventory only: no route, DTE, vector or DMA authority is conveyed.
/// The handle identifies the MADT I/O APIC ID or HPET table number respectively.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpecialDevice {
    pub segment: u16,
    pub iommu_device_id: u16,
    pub source_id: u16,
    pub handle: u8,
    pub kind: SpecialDeviceKind,
}

/// Borrows a completely validated table; no records are added to the boot ABI.
/// Only the highest IVHD type for each unit is represented, as in [`Ivrs::parse`].
#[repr(C)]
#[derive(Clone, Debug)]
pub struct SpecialDevices<'a> {
    table: &'a [u8],
    blocks: [u16; MAX_UNITS],
    cursor: u16,
    count: u8,
    index: u8,
}

impl Iterator for SpecialDevices<'_> {
    type Item = SpecialDevice;

    fn next(&mut self) -> Option<Self::Item> {
        while self.index < self.count {
            let start = usize::from(self.blocks[usize::from(self.index)]);
            let block = &self.table[start..];
            let end = start + usize::from(u16::from_le_bytes([block[2], block[3]]));
            let cursor = if self.cursor == 0 {
                start + if block[0] == 0x10 { 24 } else { 40 }
            } else {
                usize::from(self.cursor)
            };
            if cursor == end {
                self.index += 1;
                self.cursor = 0;
                continue;
            }
            // Construction validates every entry and retains an immutable borrow.
            let (entry, _) =
                device_entry(&self.table[cursor..end]).expect("validated IVHD device entry");
            self.cursor = (cursor + entry.len()) as u16;
            if entry[0] == 0x48 {
                return Some(SpecialDevice {
                    segment: u16::from_le_bytes([block[16], block[17]]),
                    iommu_device_id: u16::from_le_bytes([block[4], block[5]]),
                    source_id: u16::from_le_bytes([entry[5], entry[6]]),
                    handle: entry[4],
                    kind: if entry[7] == 1 {
                        SpecialDeviceKind::IoApic
                    } else {
                        SpecialDeviceKind::Hpet
                    },
                });
            }
        }
        None
    }
}

impl Ivrs {
    /// Validates a complete, unambiguous special-device inventory before exposing it.
    ///
    /// This opt-in path uses the loader's 4096-byte table budget. Unknown entries
    /// in the selected IVHD units, unknown blocks, reserved special fields, and
    /// repeated (kind, handle) keys are
    /// refused, including identical repetitions. The original [`Self::parse`]
    /// and its DMA-selection behaviour are unchanged. Shared source IDs under
    /// distinct keys remain visible; inventory is not permission to bind them.
    /// The caller must retain the table for the iterator's lifetime.
    pub fn parse_with_special_devices(table: &[u8]) -> Result<(Self, SpecialDevices<'_>), Error> {
        if table.len() > crate::acpi::MAX_TABLE_SIZE {
            return Err(Error::TableLength);
        }
        let parsed = Self::parse(table)?;
        if parsed.has_other_blocks || parsed.units().iter().any(|u| u.unknown_entries) {
            return Err(Error::Ivrs);
        }
        let mut blocks = [0; MAX_UNITS];
        let mut offset = HEADER;
        while offset < table.len() {
            let length = usize::from(read_u16(table, offset + 2)?);
            let block = &table[offset..offset + length];
            if matches!(block[0], 0x10 | 0x11 | 0x40) {
                let id = read_u16(block, 4)?;
                let segment = read_u16(block, 16)?;
                if let Some(index) = parsed
                    .units()
                    .iter()
                    .position(|u| u.kind == block[0] && u.device_id == id && u.segment == segment)
                {
                    blocks[index] = offset as u16;
                    let mut rest = &block[if block[0] == 0x10 { 24 } else { 40 }..];
                    while !rest.is_empty() {
                        let (entry, next) = device_entry(rest)?;
                        if entry[0] == 0x48
                            && (entry[1] != 0 || entry[2] != 0 || !matches!(entry[7], 1 | 2))
                        {
                            return Err(Error::Ivrs);
                        }
                        rest = next;
                    }
                }
            }
            offset += length;
        }
        let sources = SpecialDevices {
            table,
            blocks,
            cursor: 0,
            count: parsed.units().len() as u8,
            index: 0,
        };
        // At most 503 special entries fit this budget; do not silently deduplicate.
        let mut earlier = sources.clone();
        while let Some(a) = earlier.next() {
            for b in earlier.clone() {
                if a.kind == b.kind && a.handle == b.handle {
                    return Err(Error::Ivrs);
                }
            }
        }
        Ok((parsed, sources))
    }

    /// `table` is one whole table, its header included.
    pub fn parse(table: &[u8]) -> Result<Self, Error> {
        let mut memory = DeviceMemory::NONE;
        Self::read(table, &mut memory)
    }

    /// The same, and `memory` gets what the definitions name.
    pub(crate) fn read(table: &[u8], memory: &mut DeviceMemory) -> Result<Self, Error> {
        validate_table(table, b"IVRS")?;
        if table.len() < HEADER {
            return Err(Error::Ivrs);
        }
        let mut result = Self {
            units: [EMPTY; MAX_UNITS],
            count: 0,
            uses: Uses::NONE,
            physical_address_width: (read_u32(table, 36)? >> 8 & 0x7f) as u8,
            memory_for: Named::NONE,
            has_other_blocks: false,
        };
        if !(32..=52).contains(&result.physical_address_width) {
            return Err(Error::Ivrs);
        }
        let mut rest = &table[HEADER..];
        while !rest.is_empty() {
            let length = usize::from(read_u16(rest, 2)?);
            if length < 4 {
                return Err(Error::Ivrs);
            }
            let (block, next) = rest.split_at_checked(length).ok_or(Error::Ivrs)?;
            rest = next;
            match block[0] {
                0x10 | 0x11 | 0x40 => {
                    let (unit, uses) = Unit::parse(block)?;
                    // The registers lie within the addresses that this machine has.
                    if unit.register_base + REGISTER_BYTES > 1 << result.physical_address_width {
                        return Err(Error::Ivrs);
                    }
                    result.add(unit)?;
                    if result.units[0] == unit {
                        result.uses = uses;
                    }
                }
                0x20..=0x22 => {
                    let (start, end) = memory_definition(block)?;
                    memory.add(start, end);
                    result.memory_for.add(block);
                }
                _ => result.has_other_blocks = true,
            }
        }
        Ok(result)
    }

    /// Newer firmware describes one IOMMU in a block of each type. The highest type says
    /// the most, so it counts.
    fn add(&mut self, unit: Unit) -> Result<(), Error> {
        let same = self.units[..self.count]
            .iter_mut()
            .find(|u| (u.segment, u.device_id) == (unit.segment, unit.device_id));
        if let Some(known) = same {
            if known.kind == unit.kind || known.register_base != unit.register_base {
                return Err(Error::Ivrs);
            }
            if known.kind < unit.kind {
                *known = unit;
            }
            return Ok(());
        }
        if self.units[..self.count]
            .iter()
            .any(|u| u.register_base == unit.register_base)
        {
            return Err(Error::Ivrs);
        }
        *self.units.get_mut(self.count).ok_or(Error::Capacity)? = unit;
        self.count += 1;
        Ok(())
    }

    pub fn units(&self) -> &[Unit] {
        &self.units[..self.count]
    }

    /// As [`Self::unit_for_id`], for a function on bus 0.
    pub fn unit_for(&self, device: u8, function: u8) -> Option<&Unit> {
        if device > 31 || function > 7 {
            return None;
        }
        self.unit_for_id(u16::from(device) << 3 | u16::from(function))
    }

    /// The one IOMMU that stands between memory and the function with this ID, or nothing as
    /// soon as the table leaves room for doubt. It is a candidate and no right to DMA.
    ///
    /// The requests of the function carry its own ID, and nothing else uses that ID. Otherwise
    /// one entry of the device table serves more than one of them. The firmware asks for no memory
    /// for it. What it asks for another device is no doubt: that device gets no memory at all.
    pub fn unit_for_id(&self, id: u16) -> Option<&Unit> {
        let [unit] = self.units() else {
            return None;
        };
        let uses = self.uses.all()?;
        let named = |entry: &Use| matches!(*entry, Use::Functions(first, last, _) if (first..=last).contains(&id));
        let shared = |entry: &Use| match *entry {
            Use::Functions(first, last, Some(carried)) => {
                (first..=last).contains(&id) && carried != id
                    || carried == id && (first, last) != (id, id)
            }
            Use::Functions(_, _, None) => false,
            Use::OffBus(other) | Use::Interrupts(other) => other == id,
        };
        (unit.segment == 0
            && !self.memory_for.has(id)
            && !self.has_other_blocks
            && !unit.unknown_entries
            && id != unit.device_id
            && (unit.all || uses.iter().any(named))
            && !uses.iter().any(shared))
        .then_some(unit)
    }

    /// For a trial on a machine whose firmware asks for none. More of it can only lead to more
    /// refusals.
    pub fn ask_memory_for(&mut self, first: u16, last: u16) {
        let mut block = [0; 32];
        block[0] = 0x22;
        block[4..6].copy_from_slice(&first.to_le_bytes());
        block[6..8].copy_from_slice(&last.to_le_bytes());
        self.memory_for.add(&block);
    }

    /// Whether the firmware asks that some memory stays reachable for the device with this ID. The
    /// kernel maps none of it for any device. Doubt is a yes.
    pub fn has_memory_for(&self, id: u16) -> bool {
        self.memory_for.has(id)
    }

    /// The IDs on any bus that interrupt controllers and timers use. Complete only when
    /// [`Self::unit_for_id`] names the unit.
    pub fn interrupt_sources(&self) -> impl Iterator<Item = u16> + '_ {
        let uses = self.uses.all().unwrap_or_default();
        uses.iter().filter_map(|entry| match *entry {
            Use::Interrupts(id) => Some(id),
            _ => None,
        })
    }
}

impl Unit {
    fn parse(block: &[u8]) -> Result<(Self, Uses), Error> {
        let mut rest = block
            .get(if block[0] == 0x10 { 24 } else { 40 }..)
            .ok_or(Error::Ivrs)?;
        let mut unit = Self {
            kind: block[0],
            device_id: read_u16(block, 4)?,
            capability: read_u16(block, 6)?,
            register_base: read_u64(block, 8)?,
            segment: read_u16(block, 16)?,
            tunnel: block[1] & 1 != 0,
            ..EMPTY
        };
        if !(0x40..0x100).contains(&unit.capability)
            || !unit.capability.is_multiple_of(4)
            || unit.register_base == 0
            || !unit.register_base.is_multiple_of(REGISTER_BYTES)
            || unit.register_base > ADDRESS_LIMIT - REGISTER_BYTES
        // no overflow in `parse`
        {
            return Err(Error::Ivrs);
        }
        let mut uses = Uses::NONE;
        // First device of a range, and the ID that its requests carry.
        let mut range: Option<(u16, Option<u16>)> = None;
        while !rest.is_empty() {
            let (entry, next) = device_entry(rest)?;
            let kind = entry[0];
            rest = next;
            if range.is_some() != (kind == 4) {
                return Err(Error::Ivrs);
            }
            let device = u16::from_le_bytes([entry[1], entry[2]]);
            match kind {
                0 | 0x40 => {}
                // It has no place on the bus, but its requests carry this ID.
                0xf0 => uses.add(Use::OffBus(device)),
                1 => unit.all = true,
                2 | 0x46 => uses.add(Use::Functions(device, device, None)),
                3 | 0x47 => range = Some((device, None)),
                4 => {
                    let (first, carried) = range.take().ok_or(Error::Ivrs)?;
                    if first > device {
                        return Err(Error::Ivrs);
                    }
                    uses.add(Use::Functions(first, device, carried));
                }
                0x42 | 0x43 => {
                    let carried = Some(u16::from_le_bytes([entry[5], entry[6]]));
                    if kind == 0x42 {
                        uses.add(Use::Functions(device, device, carried));
                    } else {
                        range = Some((device, carried));
                    }
                }
                // An interrupt controller or timer. Its interrupts pass through the entry
                // of this ID, which can also be that of a function.
                0x48 if matches!(entry[7], 1 | 2) => {
                    let id = u16::from_le_bytes([entry[5], entry[6]]);
                    uses.add(Use::Interrupts(id));
                }
                _ => unit.unknown_entries = true,
            }
        }
        if range.is_some() {
            return Err(Error::Ivrs);
        }
        Ok((unit, uses))
    }
}

fn device_entry(rest: &[u8]) -> Result<(&[u8], &[u8]), Error> {
    let length = match rest.first().ok_or(Error::Ivrs)? {
        0..=0x3f => 4,
        0x40..=0x7f => 8,
        // A device that ACPI names; the last bytes are its own name.
        0xf0 => 22 + usize::from(*rest.get(21).ok_or(Error::Ivrs)?),
        _ => return Err(Error::Ivrs),
    };
    rest.split_at_checked(length).ok_or(Error::Ivrs)
}

fn memory_definition(block: &[u8]) -> Result<(u64, u64), Error> {
    if block.len() != 32 {
        return Err(Error::Ivrs);
    }
    let (start, length) = (read_u64(block, 16)?, read_u64(block, 24)?);
    if length == 0
        || !start.is_multiple_of(PAGE_SIZE)
        || !length.is_multiple_of(PAGE_SIZE)
        || start.checked_add(length).is_none_or(|e| e > ADDRESS_LIMIT)
    {
        return Err(Error::Ivrs);
    }
    Ok((start, start + length))
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::{vec, vec::Vec};

    // Everything behind the ACPI header, as QEMU 8.2.2 with SeaBIOS wrote it for
    // `-machine q35 -device amd-iommu`.
    const PLAIN: &[u8] = &[
        0x00, 0x28, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0xd1, 0x34,
        0x00, 0x08, 0x00, 0x40, 0x00, 0x00, 0x00, 0xd8, 0xfe, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x44, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x02, 0x08, 0x00, 0x00, 0x02,
        0xf8, 0x00, 0x00, 0x02, 0xfa, 0x00, 0x00, 0x02, 0xfb, 0x00, 0x00, 0x48, 0x00, 0x00, 0x00,
        0x00, 0xa0, 0x00, 0x01,
    ];
    // The same with `intremap=on`, a root port and a bridge to conventional PCI behind it.
    const BRIDGE: &[u8] = &[
        0x00, 0x28, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0xd1, 0x48,
        0x00, 0x08, 0x00, 0x40, 0x00, 0x00, 0x00, 0xd8, 0xfe, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x44, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x02, 0x08, 0x00, 0x00, 0x02,
        0x10, 0x00, 0x00, 0x02, 0x00, 0x01, 0x00, 0x43, 0x00, 0x02, 0x00, 0x00, 0x00, 0x02, 0x00,
        0x04, 0xff, 0x02, 0x00, 0x02, 0xf8, 0x00, 0x00, 0x02, 0xfa, 0x00, 0x00, 0x02, 0xfb, 0x00,
        0x00, 0x48, 0x00, 0x00, 0x00, 0x00, 0xa0, 0x00, 0x01,
    ];
    const IOMMU: u16 = 0x10;

    fn table(body: &[u8]) -> Vec<u8> {
        let mut table = vec![0; 36];
        table[..4].copy_from_slice(b"IVRS");
        table[4..8].copy_from_slice(&(36 + body.len() as u32).to_le_bytes());
        table.extend(body);
        let sum = table.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte));
        table[9] = sum.wrapping_neg();
        table
    }
    fn parse(body: &[u8]) -> Result<Ivrs, Error> {
        Ivrs::parse(&table(body))
    }
    /// One table with a block of this type for the IOMMU at `device`.
    fn block(kind: u8, device: u16, base: u64, entries: &[u8]) -> Vec<u8> {
        let size = if kind == 0x10 { 24 } else { 40 };
        let mut block = vec![0; size];
        block[0] = kind;
        block[2..4].copy_from_slice(&((size + entries.len()) as u16).to_le_bytes());
        block[4..6].copy_from_slice(&device.to_le_bytes());
        block[6] = 0x40;
        block[8..16].copy_from_slice(&base.to_le_bytes());
        // The feature words of the longer blocks are no entries.
        block[18..].fill(0xff);
        block.extend(entries);
        block
    }
    fn body(blocks: &[Vec<u8>]) -> Vec<u8> {
        let mut body = vec![0, 0x28, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        blocks.iter().for_each(|block| body.extend(block));
        body
    }
    fn entries(entries: &[u8]) -> Result<Ivrs, Error> {
        parse(&body(&[block(0x10, IOMMU, 0xfed8_0000, entries)]))
    }

    #[test]
    fn tables_of_qemu_name_one_iommu_and_the_functions_behind_it() {
        for source in [PLAIN, BRIDGE] {
            let table = parse(source).unwrap();
            let [unit] = table.units() else { panic!() };
            assert_eq!(unit.register_base, 0xfed8_0000);
            assert_eq!((unit.segment, table.physical_address_width), (0, 40));
            assert!(table.memory_for == Named::NONE && !table.has_other_blocks);
            assert!(table.unit_for(31, 2).is_some() && unit.tunnel);
            // The IOMMU itself, a function that the table does not name, and no function.
            let own = unit.device_id;
            assert!(table.unit_for((own >> 3) as u8, (own & 7) as u8).is_none());
            assert!(table.unit_for(30, 0).is_none());
            assert!(table.unit_for(32, 0).is_none() && table.unit_for(0, 8).is_none());
        }
    }

    #[test]
    fn a_function_that_shares_its_id_gets_no_unit() {
        let all = [1, 0, 0, 0];
        assert!(entries(&all).unwrap().unit_for(3, 0).is_some());
        // 00:03.0 sends its requests as 00:04.0.
        let mut alias = all.to_vec();
        alias.extend([0x42, 0x18, 0, 0, 0, 0x20, 0, 0]);
        let table = entries(&alias).unwrap();
        assert!(table.unit_for(3, 0).is_none() && table.unit_for(4, 0).is_none());
        assert!(table.unit_for(5, 0).is_some());
        // A whole bus behind the bridge 00:04.0.
        let mut bus = all.to_vec();
        bus.extend([0x43, 0, 2, 0, 0, 0x20, 0, 0, 4, 0xff, 2, 0]);
        let table = entries(&bus).unwrap();
        assert!(table.unit_for(4, 0).is_none() && table.unit_for(3, 0).is_some());
    }

    #[test]
    fn an_id_on_any_bus_is_judged_like_one_on_bus_0() {
        // Buses 1 to 3, and 02:04.0 sends as 03:00.0.
        let mut list = vec![3, 0, 1, 0, 4, 0xff, 3, 0];
        list.extend([0x42, 0x20, 2, 0, 0, 0, 3, 0]);
        // An interrupt controller, and a device that ACPI names.
        list.extend([0x48, 0, 0, 0, 7, 0xa0, 2, 1]);
        list.extend([0xf0, 0x28, 1]);
        list.extend([0; 19]);
        let table = entries(&list).unwrap();
        for id in [0x100, 0x127, 0x129, 0x21f, 0x221, 0x29f, 0x301, 0x3ff] {
            assert!(table.unit_for_id(id).is_some(), "{id:#x}");
        }
        for id in [0xff, 0x400, 0x220, 0x300, 0x2a0, 0x128, IOMMU] {
            assert!(table.unit_for_id(id).is_none(), "{id:#x}");
        }
        assert!(table.interrupt_sources().eq([0x2a0]));
        // A whole bus that sends as its bridge.
        let bus = entries(&[1, 0, 0, 0, 0x43, 0, 2, 0, 0, 0, 1, 0, 4, 0xff, 2, 0]).unwrap();
        assert!(bus.unit_for_id(0x100).is_none() && bus.unit_for_id(0x2ff).is_none());
        assert!(bus.unit_for_id(0x101).is_some() && bus.unit_for_id(0x300).is_some());
    }

    #[test]
    fn a_list_that_does_not_fit_gives_no_unit() {
        let table = |count| {
            let mut list = vec![1, 0, 0, 0];
            (0..count).for_each(|_| list.extend([2, 0x18, 0, 0]));
            entries(&list).unwrap()
        };
        assert!(table(MAX_USES).unit_for_id(0x100).is_some());
        for count in [MAX_USES + 1, 2 * MAX_USES] {
            assert!(table(count).unit_for_id(0x100).is_none());
            assert_eq!(table(count).interrupt_sources().count(), 0);
        }
    }

    #[test]
    fn the_interrupt_sources_are_those_of_the_highest_type() {
        let source = |id| [1, 0, 0, 0, 0x48, 0, 0, 0, 0, id, 1, 1];
        let old = block(0x10, IOMMU, 0xfed8_0000, &source(8));
        let new = block(0x11, IOMMU, 0xfed8_0000, &source(16));
        for blocks in [[old.clone(), new.clone()], [new, old]] {
            let table = parse(&body(&blocks)).unwrap();
            assert!(table.interrupt_sources().eq([0x110]));
            assert!(table.unit_for_id(0x108).is_some() && table.unit_for_id(0x110).is_none());
        }
    }

    #[test]
    fn ranges_have_a_start_and_an_end() {
        let table = entries(&[3, 0x18, 0, 0, 4, 0x1f, 0, 0]).unwrap();
        assert!(table.unit_for(3, 0).is_some() && table.unit_for(3, 7).is_some());
        assert!(table.unit_for(2, 7).is_none() && table.unit_for(4, 0).is_none());
        // To the last ID there is.
        assert!(entries(&[3, 0, 0, 0, 4, 0xff, 0xff, 0]).is_ok());
        for wrong in [
            &[3, 0x18, 0, 0][..],
            &[4, 0x18, 0, 0],
            &[3, 0x18, 0, 0, 2, 0x20, 0, 0, 4, 0x28, 0, 0],
            &[3, 0x18, 0, 0, 4, 0x10, 0, 0],
        ] {
            assert_eq!(entries(wrong), Err(Error::Ivrs));
        }
    }

    #[test]
    fn the_highest_type_of_one_iommu_counts_in_any_order() {
        let all = [1, 0, 0, 0];
        let old = block(0x10, IOMMU, 0xfed8_0000, &all);
        let new = block(0x11, IOMMU, 0xfed8_0000, &[2, 0x18, 0, 0]);
        for blocks in [[old.clone(), new.clone()], [new.clone(), old.clone()]] {
            let table = parse(&body(&blocks)).unwrap();
            assert_eq!(table.units().len(), 1);
            assert!(table.unit_for(3, 0).is_some() && table.unit_for(4, 0).is_none());
        }
        // Two of one type, one IOMMU in two places, and two IOMMUs in one place.
        for other in [
            old.clone(),
            block(0x11, IOMMU, 0xfec0_0000, &all),
            block(0x11, 0x18, 0xfed8_0000, &all),
        ] {
            assert_eq!(parse(&body(&[old.clone(), other])), Err(Error::Ivrs));
        }
        // With two IOMMUs a function on bus 0 has no single one.
        let table = parse(&body(&[old, block(0x10, 0x4002, 0xfec0_0000, &all)])).unwrap();
        assert!(table.units().len() == 2 && table.unit_for(3, 0).is_none());
    }

    #[test]
    fn doubt_gives_no_unit() {
        let all = [1, 0, 0, 0];
        let good = block(0x40, IOMMU, 0xfed8_0000, &all);
        assert!(parse(&body(std::slice::from_ref(&good)))
            .unwrap()
            .unit_for(3, 0)
            .is_some());
        let mut memory = vec![0; 32];
        memory[..3].copy_from_slice(&[0x20, 0, 32]);
        memory[17] = 0x10;
        memory[25] = 0x10;
        let other = vec![0x50, 0, 4, 0];
        for block in [memory.clone(), other] {
            let table = parse(&body(&[good.clone(), block])).unwrap();
            assert!(table.unit_for(3, 0).is_none());
        }
        memory[16] = 1;
        assert_eq!(parse(&body(&[good, memory])), Err(Error::Ivrs));
        let elsewhere = {
            let mut block = block(0x10, IOMMU, 0xfed8_0000, &all);
            block[16] = 1;
            parse(&body(&[block])).unwrap()
        };
        assert!(elsewhere.unit_for(3, 0).is_none());
        assert!(!entries(&all).unwrap().units()[0].tunnel);
        for unknown in [
            &[1, 0, 0, 0, 0x3f, 0, 0, 0][..],
            &[1, 0, 0, 0, 0x48, 0, 0, 0, 0, 0xa0, 0, 3],
        ] {
            assert!(entries(unknown).unwrap().unit_for(3, 0).is_none());
        }
    }

    #[test]
    fn memory_for_a_device_refuses_that_device_only() {
        let definition = |kind: u8, flags: u8, first: u16, last: u16| {
            let mut block = vec![0; 32];
            block[..4].copy_from_slice(&[kind, flags, 32, 0]);
            block[4..6].copy_from_slice(&first.to_le_bytes());
            block[6..8].copy_from_slice(&last.to_le_bytes());
            (block[17], block[25]) = (0x10, 0x10);
            block
        };
        let with = |more: &[Vec<u8>]| {
            let mut blocks = vec![block(0x40, IOMMU, 0xfed8_0000, &[1, 0, 0, 0])];
            blocks.extend_from_slice(more);
            parse(&body(&blocks)).unwrap()
        };
        let refused = |table: &Ivrs, id| {
            assert_eq!(table.unit_for_id(id).is_none(), table.has_memory_for(id));
            table.has_memory_for(id)
        };
        // Read and write at the same address, and the exclusion range.
        for flags in [7, 8] {
            let one = with(&[definition(0x21, flags, 0x100, 0)]);
            assert!(!refused(&one, 0xff) && refused(&one, 0x100) && !refused(&one, 0x101));
            let range = with(&[definition(0x22, flags, 0x100, 0x107)]);
            assert!(!refused(&range, 0xff) && refused(&range, 0x100));
            assert!(refused(&range, 0x107) && !refused(&range, 0x108));
        }
        let every = |block| refused(&with(&[block]), 0x300);
        assert!(every(definition(0x20, 7, 0, 0)));
        assert!(every(definition(0x22, 7, 0x107, 0x100)), "reversed");
        assert!(every(definition(0x21, 0x17, 0x100, 0)), "unknown flag");
        for at in 8..16 {
            let mut unclear = definition(0x21, 7, 0x100, 0);
            unclear[at] = 1;
            assert!(every(unclear), "byte {at}");
        }
        // Each device twice, as for two parts of memory, and then one more than fits.
        let mut many: Vec<_> = (0..MAX_USES as u16 * 2)
            .map(|at| definition(0x21, 7, 0x100 + at / 2, 0))
            .collect();
        assert!(!refused(&with(&many), 0x300) && refused(&with(&many), 0x100));
        many.push(definition(0x21, 7, 0x200, 0));
        assert!(refused(&with(&many), 0x300));
    }

    #[test]
    fn an_id_that_something_off_the_bus_also_uses_gets_no_unit() {
        // A device that ACPI names, with the ID of 00:03.0.
        let mut named = vec![1, 0, 0, 0, 0xf0, 0x18, 0];
        named.extend([0; 18]);
        named.extend([2, b'i', b'd']);
        // An interrupt controller and a timer with the ID of 00:03.0.
        let controller = |variety| vec![1, 0, 0, 0, 0x48, 0, 0, 0, 0, 0x18, 0, variety];
        for list in [named.clone(), controller(1), controller(2)] {
            let table = entries(&list).unwrap();
            assert!(table.unit_for(3, 0).is_none() && table.unit_for(4, 0).is_some());
        }
        named.pop();
        assert_eq!(entries(&named), Err(Error::Ivrs));
    }

    #[test]
    fn the_long_entries_name_functions_too() {
        let one = entries(&[0x46, 0x18, 0, 0, 0, 0, 0, 0]).unwrap();
        assert!(one.unit_for(3, 0).is_some() && one.unit_for(4, 0).is_none());
        let range = entries(&[0x47, 0x18, 0, 0, 0, 0, 0, 0, 4, 0x1f, 0, 0]).unwrap();
        assert!(range.unit_for(3, 7).is_some() && range.unit_for(4, 0).is_none());
    }

    #[test]
    fn memory_definitions_and_the_address_width_have_limits() {
        let good = block(0x40, IOMMU, 0xfed8_0000, &[1, 0, 0, 0]);
        let mut named = DeviceMemory::NONE;
        let mut memory = |kind: u8, size: usize, start: u64, length: u64| {
            let mut block = vec![0; 32];
            block[0] = kind;
            block[2] = size as u8;
            block[16..24].copy_from_slice(&start.to_le_bytes());
            block[24..32].copy_from_slice(&length.to_le_bytes());
            block.resize(size, 0);
            Ivrs::read(&table(&body(&[good.clone(), block])), &mut named)
        };
        for kind in 0x20..=0x22 {
            let table = memory(kind, 32, 0x1000, 0x1000).unwrap();
            assert!(table.memory_for != Named::NONE && !table.has_other_blocks);
            // For all devices, or for 00:00.0 only.
            assert_eq!(table.unit_for(3, 0).is_none(), kind == 0x20);
            assert!(table.unit_for(0, 0).is_none());
        }
        for (size, start, length) in [
            (28, 0x1000, 0x1000),
            (36, 0x1000, 0x1000),
            (32, 0x1000, 0),
            (32, 0x1000, 0x800),
            (32, 0x800, 0x1000),
            (32, 1 << 52, 0x1000),
            (32, !0xfff, 0x1000),
        ] {
            assert_eq!(memory(0x20, size, start, length), Err(Error::Ivrs));
        }
        assert!(named.ranges().eq([(0x1000, 0x2000); 3]));
        let width = |bits: u8, base| {
            let mut body = body(&[block(0x10, IOMMU, base, &[])]);
            body[1] = bits;
            parse(&body).map(|table| table.physical_address_width)
        };
        assert_eq!(width(40, (1 << 40) - REGISTER_BYTES), Ok(40));
        assert_eq!(width(52, (1 << 52) - REGISTER_BYTES), Ok(52));
        for (bits, base) in [
            (40, 1 << 40),
            (31, 0xfed_8000),
            (53, 0xfed8_0000),
            (0, 0xfed8_0000),
        ] {
            assert_eq!(width(bits, base), Err(Error::Ivrs));
        }
    }

    #[test]
    fn wrong_places_and_too_many_units_are_refused() {
        for base in [0, 0xfed8_1000, 1 << 52, !0x3fff] {
            let one = block(0x10, IOMMU, base, &[]);
            assert_eq!(parse(&body(&[one])), Err(Error::Ivrs));
        }
        for capability in [0u16, 0x3c, 0x42, 0x100] {
            let mut one = block(0x10, IOMMU, 0xfed8_0000, &[]);
            one[6..8].copy_from_slice(&capability.to_le_bytes());
            assert_eq!(parse(&body(&[one])), Err(Error::Ivrs));
        }
        let many = |count: u16| {
            let unit = |n| block(0x10, n, 0x1_0000_0000 + (u64::from(n) << 20), &[]);
            parse(&body(&(0..count).map(unit).collect::<Vec<_>>()))
        };
        assert_eq!(many(8).unwrap().units().len(), MAX_UNITS);
        assert_eq!(many(9), Err(Error::Capacity));
    }

    /// No cut and no changed byte makes the reader stop or go on for ever.
    #[test]
    fn a_damaged_table_never_panics() {
        let full = table(BRIDGE);
        for end in 0..full.len() {
            assert!(Ivrs::parse(&full[..end]).is_err());
            let _ = parse(&BRIDGE[..end.min(BRIDGE.len())]);
        }
        for at in 0..full.len() {
            let mut wrong = full.clone();
            wrong[at] ^= 1;
            assert!(Ivrs::parse(&wrong).is_err());
        }
        for at in 0..BRIDGE.len() {
            for value in 0..=255 {
                let mut body = BRIDGE.to_vec();
                body[at] = value;
                let _ = parse(&body);
            }
        }
    }
}
