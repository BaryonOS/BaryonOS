//! Inventory of the ACPI table that names the AMD IOMMUs (IVRS). It enables nothing and
//! gives no right to DMA. The layout follows AMD's I/O virtualization specification,
//! document 48882, and was compared with revision 3.11 of April 2026, chapter 5; the
//! tests also read tables that QEMU made.
use crate::acpi::{read_u16, read_u32, read_u64, validate_table, Error};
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
    named_bus0: [u64; 4],
    /// Requests of these functions carry the ID of another device, or something else uses
    /// their ID: a device, a device without a PCI address, an interrupt controller or a
    /// timer. One device table entry then serves more than one of them.
    shared_bus0: [u64; 4],
    /// Interrupt controllers and timers.
    interrupts_bus0: [u64; 4],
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
    named_bus0: [0; 4],
    shared_bus0: [0; 4],
    interrupts_bus0: [0; 4],
    unknown_entries: false,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ivrs {
    units: [Unit; MAX_UNITS],
    count: usize,
    pub physical_address_width: u8,
    /// The firmware asks that some memory stays reachable for a device.
    pub has_memory_definitions: bool,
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
        validate_table(table, b"IVRS")?;
        if table.len() < HEADER {
            return Err(Error::Ivrs);
        }
        let mut result = Self {
            units: [EMPTY; MAX_UNITS],
            count: 0,
            physical_address_width: (read_u32(table, 36)? >> 8 & 0x7f) as u8,
            has_memory_definitions: false,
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
                    let unit = Unit::parse(block)?;
                    // The registers lie within the addresses that this machine has.
                    if unit.register_base + REGISTER_BYTES > 1 << result.physical_address_width {
                        return Err(Error::Ivrs);
                    }
                    result.add(unit)?;
                }
                0x20..=0x22 => {
                    memory_definition(block)?;
                    result.has_memory_definitions = true;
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

    /// The one IOMMU that stands between memory and this function on bus 0, or nothing as
    /// soon as the table leaves room for doubt. It is a candidate and no right to DMA.
    pub fn unit_for(&self, device: u8, function: u8) -> Option<&Unit> {
        let [unit] = self.units() else {
            return None;
        };
        if device > 31 || function > 7 || self.has_memory_definitions || self.has_other_blocks {
            return None;
        }
        let id = u16::from(device) << 3 | u16::from(function);
        (unit.segment == 0
            && !unit.unknown_entries
            && id != unit.device_id
            && (unit.all || has(&unit.named_bus0, id))
            && !has(&unit.shared_bus0, id))
        .then_some(unit)
    }
}

impl Unit {
    fn parse(block: &[u8]) -> Result<Self, Error> {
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
                0xf0 => unit.share(device),
                1 => unit.all = true,
                2 | 0x46 => unit.cover(device, device, None),
                3 | 0x47 => range = Some((device, None)),
                4 => {
                    let (first, carried) = range.take().ok_or(Error::Ivrs)?;
                    if first > device {
                        return Err(Error::Ivrs);
                    }
                    unit.cover(first, device, carried);
                }
                0x42 | 0x43 => {
                    let carried = Some(u16::from_le_bytes([entry[5], entry[6]]));
                    if kind == 0x42 {
                        unit.cover(device, device, carried);
                    } else {
                        range = Some((device, carried));
                    }
                }
                // An interrupt controller or timer. Its interrupts pass through the entry
                // of this ID, which can also be that of a function.
                0x48 if matches!(entry[7], 1 | 2) => {
                    let id = u16::from_le_bytes([entry[5], entry[6]]);
                    unit.share(id);
                    if id < 256 {
                        set(&mut unit.interrupts_bus0, id);
                    }
                }
                _ => unit.unknown_entries = true,
            }
        }
        if range.is_some() {
            return Err(Error::Ivrs);
        }
        Ok(unit)
    }

    /// Whether an interrupt controller or a timer uses this ID.
    pub fn sends_interrupts(&self, id: u16) -> bool {
        id < 256 && has(&self.interrupts_bus0, id)
    }

    fn cover(&mut self, first: u16, last: u16, carried: Option<u16>) {
        for id in first..=last.min(255) {
            set(&mut self.named_bus0, id);
            if carried.is_some_and(|carried| carried != id) {
                set(&mut self.shared_bus0, id);
            }
        }
        if let Some(id) = carried.filter(|&id| (first, last) != (id, id)) {
            self.share(id);
        }
    }

    fn share(&mut self, id: u16) {
        if id < 256 {
            set(&mut self.shared_bus0, id);
        }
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

fn memory_definition(block: &[u8]) -> Result<(), Error> {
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
    Ok(())
}

fn has(set: &[u64; 4], id: u16) -> bool {
    set[usize::from(id) / 64] & 1 << (id % 64) != 0
}
fn set(set: &mut [u64; 4], id: u16) {
    set[usize::from(id) / 64] |= 1 << (id % 64);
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
            assert!(!table.has_memory_definitions && !table.has_other_blocks);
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
        let memory = |kind: u8, size: usize, start: u64, length: u64| {
            let mut block = vec![0; 32];
            block[0] = kind;
            block[2] = size as u8;
            block[16..24].copy_from_slice(&start.to_le_bytes());
            block[24..32].copy_from_slice(&length.to_le_bytes());
            block.resize(size, 0);
            parse(&body(&[good.clone(), block]))
        };
        for kind in 0x20..=0x22 {
            let table = memory(kind, 32, 0x1000, 0x1000).unwrap();
            assert!(table.has_memory_definitions && !table.has_other_blocks);
            // For all devices, for one or for a range: the table then names no unit.
            assert!(table.unit_for(3, 0).is_none());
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
