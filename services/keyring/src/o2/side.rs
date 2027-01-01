//! One side of the A/B slot sets as one volume object, so that one atomic
//! object write commits the whole set. Fixed layout, little-endian: magic
//! `O2SIDE`, format version u16, the four record lengths u16 in slot order (0
//! is an empty slot), then the records without gaps. What follows is zero.
//! Empty means no bytes at all: an absent object. A stored side has a record.
//!
//! No checksum: the volume checks object contents, and `O2STATE03` carries
//! the digests of the other three records.
//!
//! Version 6 is version 5 with [`KeyMark`] between the header and the records. It is
//! written only for an account with security keys. A release that does not know them reads
//! with [`unpack`] and gets `Newer`.

use super::{recovery::RCV_BYTES, sets::Slots, O2Error, DIGEST_BYTES};

const MAGIC: &[u8; 6] = b"O2SIDE";
/// Raise it also when only the format of one of the four records changes: this number
/// alone tells an older release `Newer`. A changed record in an unchanged side looks
/// damaged to it.
const VERSION: u16 = 5;
const HEADER: usize = MAGIC.len() + 2 + 4 * 2;
/// The largest encoding of each record, in slot order.
const RECORDS: [usize; 4] = [754, 926, 663, RCV_BYTES];
/// The largest packed side.
pub const SIDE_MAX: usize = HEADER + RECORDS[0] + RECORDS[1] + RECORDS[2] + RECORDS[3];
const _: () = assert!(SIDE_MAX <= 4096);

/// The version of a side with a [`KeyMark`].
const KEYED: u16 = VERSION + 1;
/// Flags u8, then the digest.
const MARK: usize = 1 + DIGEST_BYTES;
/// The largest packed side of an account with security keys.
pub const KEYED_MAX: usize = SIDE_MAX + MARK;
const _: () = assert!(KEYED_MAX <= 4096);

/// What a side says about the security keys of its account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyMark {
    /// The account has no password. It stands here and not in the record of the keys: when
    /// that one is damaged, no page may ask for a password that nothing opens.
    pub no_password: bool,
    /// [`super::keys::digest`] of the record of the keys of this side.
    pub digest: [u8; DIGEST_BYTES],
}

/// Packs a side and returns its length; the rest of `out` becomes zero.
pub fn pack(slots: &Slots, out: &mut [u8; SIDE_MAX]) -> Result<usize, O2Error> {
    write(slots, None, out)
}

/// [`pack`] for an account with security keys. The record that `mark` names is written and
/// flushed before the side.
pub fn pack_keyed(
    slots: &Slots,
    mark: &KeyMark,
    out: &mut [u8; KEYED_MAX],
) -> Result<usize, O2Error> {
    write(slots, Some(mark), out)
}

fn write(slots: &Slots, mark: Option<&KeyMark>, out: &mut [u8]) -> Result<usize, O2Error> {
    out.fill(0);
    out[..6].copy_from_slice(MAGIC);
    let mut at = HEADER;
    let mut version = VERSION;
    if let Some(mark) = mark {
        version = KEYED;
        out[at] = u8::from(mark.no_password);
        out[at + 1..][..DIGEST_BYTES].copy_from_slice(&mark.digest);
        at += MARK;
    }
    out[6..8].copy_from_slice(&version.to_le_bytes());
    let start = at;
    for (slot, record) in slots.iter().enumerate() {
        let Some(record) = record else { continue };
        if record.is_empty() || record.len() > RECORDS[slot] {
            return Err(O2Error::Format);
        }
        out[8 + 2 * slot..][..2].copy_from_slice(&(record.len() as u16).to_le_bytes());
        out[at..][..record.len()].copy_from_slice(record);
        at += record.len();
    }
    if at == start {
        return Err(O2Error::Format);
    }
    Ok(at)
}

/// The slots of a stored side, or four empty ones for no bytes. AUTH never
/// overwrites a side that is `O2Error::Newer`.
pub fn unpack(data: &[u8]) -> Result<Slots<'_>, O2Error> {
    read(data, VERSION).map(|(slots, _)| slots)
}

/// [`unpack`] for a release that knows security keys: it takes both versions.
pub fn unpack_keyed(data: &[u8]) -> Result<(Slots<'_>, Option<KeyMark>), O2Error> {
    read(data, KEYED)
}

fn read(data: &[u8], newest: u16) -> Result<(Slots<'_>, Option<KeyMark>), O2Error> {
    let mut slots = [None; 4];
    if data.is_empty() {
        return Ok((slots, None));
    }
    let (header, mut rest) = data.split_first_chunk::<HEADER>().ok_or(O2Error::Format)?;
    let version = u16::from_le_bytes([header[6], header[7]]);
    if &header[..6] != MAGIC || version < VERSION {
        return Err(O2Error::Format);
    }
    if version > newest {
        return Err(O2Error::Newer);
    }
    let mut mark = None;
    if version == KEYED {
        let (bytes, tail) = rest.split_first_chunk::<MARK>().ok_or(O2Error::Format)?;
        let (flags, digest) = bytes.split_first().ok_or(O2Error::Format)?;
        if *flags > 1 {
            return Err(O2Error::Format);
        }
        mark = Some(KeyMark {
            no_password: *flags == 1,
            digest: digest.try_into().map_err(|_| O2Error::Format)?,
        });
        rest = tail;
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
    if slots == [None; 4] || rest.iter().any(|byte| *byte != 0) {
        return Err(O2Error::Format);
    }
    Ok((slots, mark))
}
