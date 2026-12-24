//! The name of a disk in the header of its partition table (UEFI Specification 2.11,
//! section 5.3.2). The loader and the kernel read it with the same function, so that they
//! mean the same disk.

use crate::boot_disk::Guid;

const SIGNATURE: &[u8] = b"EFI PART";
const REVISION: u32 = 0x0001_0000;
const HEADER_BYTES: usize = 92;

/// There is a partition table, and it cannot be right.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Damaged;

/// The GUID in `header`, the whole second logical sector of a disk with `sectors` logical
/// sectors, so its length is the size of a sector. `None`: the sector was read and holds no partition table. A sector that could not
/// be read must not come here.
///
/// This checks the header only. The entries have a checksum of their own.
pub fn disk_guid(header: &[u8], sectors: u64) -> Result<Option<Guid>, Damaged> {
    if !header.starts_with(SIGNATURE) {
        return Ok(None);
    }
    let half = |at: usize| field(header, at).map(u32::from_le_bytes);
    let word = |at: usize| field(header, at).map(u64::from_le_bytes);
    let size = half(12)? as usize;
    if half(8)? != REVISION || size < HEADER_BYTES || half(20)? != 0 {
        return Err(Damaged);
    }
    let covered = header.get(..size).ok_or(Damaged)?;
    let (own, other, first, last) = (word(24)?, word(32)?, word(40)?, word(48)?);
    let (count, entry) = (half(80)?, half(84)?);
    let table = (u64::from(count) * u64::from(entry)).div_ceil(header.len() as u64);
    if checksum(covered) != half(16)?
        || own != 1
        || !(2..sectors).contains(&other)
        || word(72)? < 2
        // UEFI 2.11, table 5.5: an entry has 128 bytes times a power of two.
        || entry < 128
        || !entry.is_power_of_two()
        || count == 0
        || word(72)?.checked_add(table).is_none_or(|end| first < end)
        || last < first
        || last >= sectors
    {
        return Err(Damaged);
    }
    Guid::new(field(header, 56)?).map(Some).ok_or(Damaged)
}

fn field<const N: usize>(bytes: &[u8], at: usize) -> Result<[u8; N], Damaged> {
    let field = bytes.get(at..at + N).ok_or(Damaged)?;
    field.try_into().map_err(|_| Damaged)
}

/// CRC-32 of the header with zero in the place of the checksum itself.
fn checksum(header: &[u8]) -> u32 {
    let mut crc = !0u32;
    for (at, byte) in header.iter().enumerate() {
        let byte = if (16..20).contains(&at) { 0 } else { *byte };
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}
