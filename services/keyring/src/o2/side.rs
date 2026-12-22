//! One side of the A/B slot sets as one volume object, so that one atomic
//! object write commits the whole set. Fixed layout, little-endian: magic
//! `O2SIDE`, format version u16, the four record lengths u16 in slot order (0
//! is an empty slot), then the records without gaps. What follows is zero.
//!
//! No checksum: the volume checks object contents, and `O2STATE01` carries
//! the digests of the other three records.

use super::{recovery::RCV_BYTES, sets::Slots, O2Error};

const MAGIC: &[u8; 6] = b"O2SIDE";
const VERSION: u16 = 1;
const HEADER: usize = MAGIC.len() + 2 + 4 * 2;
/// The largest encoding of each record, in slot order.
const RECORDS: [usize; 4] = [753, 926, 573, RCV_BYTES];
/// The largest packed side.
pub const SIDE_MAX: usize = HEADER + RECORDS[0] + RECORDS[1] + RECORDS[2] + RECORDS[3];
const _: () = assert!(SIDE_MAX <= 4096);

/// Packs a side and returns its length; the rest of `out` becomes zero.
pub fn pack(slots: &Slots, out: &mut [u8; SIDE_MAX]) -> Result<usize, O2Error> {
    out.fill(0);
    out[..6].copy_from_slice(MAGIC);
    out[6..8].copy_from_slice(&VERSION.to_le_bytes());
    let mut at = HEADER;
    for (slot, record) in slots.iter().enumerate() {
        let Some(record) = record else { continue };
        if record.is_empty() || record.len() > RECORDS[slot] {
            return Err(O2Error::Format);
        }
        out[8 + 2 * slot..][..2].copy_from_slice(&(record.len() as u16).to_le_bytes());
        out[at..][..record.len()].copy_from_slice(record);
        at += record.len();
    }
    Ok(at)
}

/// The slots of a stored side. An absent object (no bytes) and one of only
/// zeros are an empty side.
pub fn unpack(data: &[u8]) -> Result<Slots<'_>, O2Error> {
    let mut slots = [None; 4];
    if data.iter().all(|byte| *byte == 0) {
        return Ok(slots);
    }
    let (header, mut rest) = data.split_first_chunk::<HEADER>().ok_or(O2Error::Format)?;
    if &header[..6] != MAGIC || header[6..8] != VERSION.to_le_bytes() {
        return Err(O2Error::Format);
    }
    for (slot, record) in slots.iter_mut().enumerate() {
        let length = usize::from(u16::from_le_bytes([
            header[8 + 2 * slot],
            header[9 + 2 * slot],
        ]));
        if length > RECORDS[slot] {
            return Err(O2Error::Format);
        }
        let (bytes, tail) = rest.split_at_checked(length).ok_or(O2Error::Format)?;
        *record = (length != 0).then_some(bytes);
        rest = tail;
    }
    if rest.iter().any(|byte| *byte != 0) {
        return Err(O2Error::Format);
    }
    Ok(slots)
}
