//! Pure command bytes; no register access, DMA mapping or authorization.
//! Caller independently owns the exact PCI function/ECAM/BAR mapping and pinned
//! exclusive DMA aperture, including disjoint command-list and received-FIS areas.
//! Address containment (including firmware/RAM bounds) never grants those rights.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Geometry,
    Range,
    Request,
}

/// Non-identifying geometry from an ATA IDENTIFY DEVICE response.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Geometry {
    sectors: u64,
    sector_bytes: u32,
    flush_ext: bool,
}
impl Geometry {
    pub fn sectors(self) -> u64 {
        self.sectors
    }
    pub fn sector_bytes(self) -> u32 {
        self.sector_bytes
    }
    /// Advertised support only, never permission to write or flush.
    /// ATA8-ACS rev4a Table 22, word 83 bit 13; WRITE DMA EXT is mandatory
    /// for the DMA/LBA48 devices accepted by `parse_identify` (§7.62.1).
    pub fn write_flush_supported(self) -> bool {
        self.flush_ext
    }
}

/// ATA8-ACS T13/1699-D rev4a, IDENTIFY words 0,49,83,100–106,117–118,255.
/// Only DMA/LBA48 ATA devices with 512 or 4096 logical bytes are supported.
/// Serial, model and firmware fields are neither returned nor logged.
/// Missing/invalid word 106 is refused rather than assuming legacy 512-byte sectors.
pub fn parse_identify(bytes: &[u8; 512]) -> Result<Geometry, Error> {
    let word = |n: usize| u16::from_le_bytes([bytes[n * 2], bytes[n * 2 + 1]]);
    if word(0) == 0
        || word(0) & 0x8004 != 0
        || word(49) & 0x300 != 0x300
        || word(83) & 0xc400 != 0x4400
        || (bytes[510] == 0xa5 && bytes.iter().fold(0u8, |a, b| a.wrapping_add(*b)) != 0)
    {
        return Err(Error::Geometry);
    }
    let sectors = u64::from_le_bytes(bytes[200..208].try_into().unwrap());
    if sectors == 0 || sectors >= 1 << 48 || word(106) & 0xcff0 != 0x4000 {
        return Err(Error::Geometry);
    }
    let sector_bytes = if word(106) & 0x1000 != 0 {
        let words = u32::from(word(117)) | u32::from(word(118)) << 16;
        if words != 2048 {
            return Err(Error::Geometry);
        }
        4096
    } else {
        512
    };
    Ok(Geometry {
        sectors,
        sector_bytes,
        flush_ext: word(83) & 0x2000 != 0,
    })
}

/// A numeric half-open range, not a capability.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Range {
    pub start: u64,
    pub bytes: u64,
}
impl Range {
    fn end(self) -> Result<u64, Error> {
        self.start
            .checked_add(self.bytes)
            .filter(|_| self.bytes != 0)
            .ok_or(Error::Range)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Layout {
    pub aperture: Range,
    /// Exactly 144 bytes, aligned to 128; space for one PRDT entry.
    pub table: Range,
    /// Exactly the transfer length, word aligned; zero bytes for FLUSH.
    pub data: Range,
    pub supports_64_bit: bool,
}

/// AHCI1.3.1 §4.2: initialized header and table; A, PMP, reset and NCQ clear.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Descriptor {
    pub header: [u8; 32],
    pub table: [u8; 144],
}

pub fn identify(layout: Layout) -> Result<Descriptor, Error> {
    build(layout, 0xec, 0, 0, 512)
}

/// READ DMA EXT (ATA8-ACS §7.25), never the special zero count (65536 sectors).
pub fn read(layout: Layout, geometry: Geometry, lba: u64, count: u16) -> Result<Descriptor, Error> {
    let bytes = u32::from(count)
        .checked_mul(geometry.sector_bytes)
        .ok_or(Error::Request)?;
    let end = lba.checked_add(u64::from(count)).ok_or(Error::Request)?;
    if count == 0 || lba >= 1 << 48 || end > geometry.sectors || end > 1 << 48 || bytes > 4096 {
        return Err(Error::Request);
    }
    build(layout, 0x25, lba, count, bytes)
}
/// WRITE DMA EXT (ATA8-ACS rev4a §7.62), with the same bounded range as READ.
/// AHCI1.3.1 §4.2.2 W=1 denotes system-memory-to-device transfer.
pub fn write(
    layout: Layout,
    geometry: Geometry,
    lba: u64,
    count: u16,
) -> Result<Descriptor, Error> {
    if !geometry.write_flush_supported() {
        return Err(Error::Geometry);
    }
    let mut result = read(layout, geometry, lba, count)?;
    result.header[0] |= 1 << 6;
    result.table[2] = 0x35;
    Ok(result)
}
/// FLUSH CACHE EXT (ATA8-ACS rev4a §7.15), with reserved command fields zero.
/// AHCI1.3.1 §4.2.2 PRDTL=0 prevents any data transfer.
pub fn flush(layout: Layout, geometry: Geometry) -> Result<Descriptor, Error> {
    if !geometry.write_flush_supported() {
        return Err(Error::Geometry);
    }
    build(layout, 0xea, 0, 0, 0)
}

fn build(
    layout: Layout,
    opcode: u8,
    lba: u64,
    count: u16,
    bytes: u32,
) -> Result<Descriptor, Error> {
    let aperture_end = layout.aperture.end()?;
    let table_end = layout.table.end()?;
    let data_end = layout
        .data
        .start
        .checked_add(layout.data.bytes)
        .ok_or(Error::Range)?;
    if layout.table.bytes != 144
        || layout.data.bytes != u64::from(bytes)
        || layout.table.start & 127 != 0
        || layout.data.start & 1 != 0
        || layout.table.start < layout.aperture.start
        || table_end > aperture_end
        || layout.data.start < layout.aperture.start
        || data_end > aperture_end
        || (bytes != 0 && layout.table.start < data_end && layout.data.start < table_end)
        || (!layout.supports_64_bit && (table_end > 1 << 32 || data_end > 1 << 32))
    {
        return Err(Error::Range);
    }
    let mut result = Descriptor {
        header: [0; 32],
        table: [0; 144],
    };
    // CFL=5 dwords; PRDBC starts at zero and non-data commands have no PRDT.
    let flags = if bytes == 0 { 5u32 } else { 0x0001_0005 };
    result.header[0..4].copy_from_slice(&flags.to_le_bytes());
    result.header[8..16].copy_from_slice(&layout.table.start.to_le_bytes());
    result.table[0] = 0x27; // Register H2D FIS.
    result.table[1] = 0x80; // Command, not control update; direct device.
    result.table[2] = opcode;
    if opcode == 0x25 {
        let address = lba.to_le_bytes();
        result.table[4..7].copy_from_slice(&address[..3]);
        result.table[7] = 0x40; // LBA mode.
        result.table[8..11].copy_from_slice(&address[3..6]);
        result.table[12..14].copy_from_slice(&count.to_le_bytes());
    }
    if bytes != 0 {
        result.table[128..136].copy_from_slice(&layout.data.start.to_le_bytes());
        result.table[140..144].copy_from_slice(&(bytes - 1).to_le_bytes());
    }
    Ok(result)
}
