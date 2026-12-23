//! What every sector of an installed disk holds
//! (docs/decisions/ADR-DISK-LAYOUT-20261222.md): a GUID partition table with the
//! firmware volume, the update store and the data volume. The first two are copies
//! of the installation medium. Everything else is zero, and the first start makes
//! the volume in the zeros of the data partition.
use crate::{Classification, ReadOnlyTarget, CHUNK, SECTOR};

/// Partitions start and end on a multiple of this many sectors.
#[cfg(not(test))]
const ALIGN: u64 = 1024 * 1024 / SECTOR as u64;
#[cfg(not(test))]
pub const FIRMWARE_SECTORS: u64 = 64 * ALIGN;
/// `update_core::STORE_SECTORS`.
#[cfg(not(test))]
pub const STORE_SECTORS: u64 = 196_652;
/// The least that the kernel accepts for the data partition. The volume lies in it.
#[cfg(not(test))]
pub const MIN_DATA_SECTORS: u64 = 4096;

// The unit tests cut the power at every write, so they use a small disk.
#[cfg(test)]
const ALIGN: u64 = 40;
#[cfg(test)]
pub const FIRMWARE_SECTORS: u64 = 40;
#[cfg(test)]
pub const STORE_SECTORS: u64 = 44;
#[cfg(test)]
pub const MIN_DATA_SECTORS: u64 = 40;

pub(crate) const FIRMWARE_AT: u64 = ALIGN;
const STORE_AT: u64 = FIRMWARE_AT + FIRMWARE_SECTORS;
pub(crate) const DATA_AT: u64 = STORE_AT + STORE_SECTORS.next_multiple_of(ALIGN);
/// Sectors of the 128 partition entries; each copy has a header beside them.
const ENTRIES: u64 = 32;
/// Boot record, header and entries.
pub(crate) const FRONT: u64 = 2 + ENTRIES;
const BACK: u64 = ENTRIES + 1;

/// Smallest disk that holds the whole layout.
pub const MIN_TARGET_SECTORS: u64 = DATA_AT + MIN_DATA_SECTORS + BACK;

const _: () = assert!(FRONT <= FIRMWARE_AT && ALIGN.is_multiple_of(CHUNK as u64));

/// The two ranges of the medium that are copied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// `FIRMWARE_SECTORS` with the loader and the policy files.
    Firmware,
    /// `STORE_SECTORS` with the signed system.
    Store,
}

/// The medium that this system was started from.
pub trait Medium {
    /// Read whole sectors, at most `CHUNK`, from `first` in that part. The exact
    /// byte count, or `None` on error or cancellation.
    fn read(&mut self, part: Part, first: u64, out: &mut [u8]) -> Option<usize>;
}

/// The names of the disk and its three partitions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ids([[u8; 16]; 4]);

impl Ids {
    /// Version 4 UUIDs in the byte order of the table. `None` when two are equal:
    /// the source is not random.
    pub fn from_random(random: [u8; 64]) -> Option<Self> {
        let mut ids = [[0; 16]; 4];
        for (id, bytes) in ids.iter_mut().zip(random.as_chunks().0) {
            *id = *bytes;
            id[7] = id[7] & 0x0f | 0x40;
            id[8] = id[8] & 0x3f | 0x80;
        }
        let unique = (1..4).all(|i| !ids[..i].contains(&ids[i]));
        unique.then_some(Self(ids))
    }

    /// The names that an interrupted installation left, zero where it had none yet.
    /// Whether they are ours follows from everything around them.
    fn found<T: ReadOnlyTarget>(target: &mut T, capacity: u64) -> Option<Self> {
        let mut ids = [[0; 16]; 4];
        for (header, entries) in [(1, 2), (capacity - 1, capacity - BACK)] {
            let mut merge = |sector, places: &[(usize, usize)]| {
                let mut bytes = [0xff; SECTOR];
                exactly(target.read(sector, &mut bytes), SECTOR)?;
                for (id, at) in places {
                    for (id, byte) in ids[*id].iter_mut().zip(&bytes[*at..]) {
                        *id |= byte;
                    }
                }
                Some(())
            };
            merge(header, &[(0, 56)])?;
            merge(entries, &[(1, 16), (2, 144), (3, 272)])?;
        }
        Some(Self(ids))
    }
}

/// A partial fill must not pass for content.
pub(crate) fn exactly(count: Option<usize>, wanted: usize) -> Option<()> {
    (count == Some(wanted)).then_some(())
}

/// What the installed disk holds from sector `first` on. `None`: the medium cannot
/// be read.
pub(crate) fn content<M: Medium>(
    capacity: u64,
    ids: &Ids,
    medium: &mut M,
    first: u64,
    out: &mut [u8],
) -> Option<()> {
    out.fill(0);
    let end = first + (out.len() / SECTOR) as u64;
    for (part, at, count) in [
        (Part::Firmware, FIRMWARE_AT, FIRMWARE_SECTORS),
        (Part::Store, STORE_AT, STORE_SECTORS),
    ] {
        let (from, to) = (first.max(at), end.min(at + count));
        if from < to {
            let bytes = &mut out[(from - first) as usize * SECTOR..(to - first) as usize * SECTOR];
            exactly(medium.read(part, from - at, bytes), bytes.len())?;
        }
    }
    for (sector, bytes) in (first..end).zip(out.as_chunks_mut::<SECTOR>().0) {
        table(capacity, ids, sector, bytes);
    }
    Some(())
}

/// Fill in `out` when `sector` belongs to the partition table.
fn table(capacity: u64, ids: &Ids, sector: u64, out: &mut [u8]) {
    let last = capacity - 1;
    if sector == 0 {
        // Tells programs without knowledge of the table that the disk is full.
        out[447..450].copy_from_slice(&[0, 2, 0]);
        out[450..454].copy_from_slice(&[0xee, 0xff, 0xff, 0xff]);
        out[454..458].copy_from_slice(&1u32.to_le_bytes());
        out[458..462].copy_from_slice(&u32::try_from(last).unwrap_or(u32::MAX).to_le_bytes());
        out[510..].copy_from_slice(&[0x55, 0xaa]);
    } else if sector == 1 {
        header(capacity, ids, [1, last, 2], out);
    } else if sector == last {
        header(capacity, ids, [last, 1, capacity - BACK], out);
    } else if sector == 2 || sector == capacity - BACK {
        entries(capacity, ids, out);
    }
}

fn header(capacity: u64, ids: &Ids, [own, other, table]: [u64; 3], out: &mut [u8]) {
    let mut first = [0; SECTOR];
    entries(capacity, ids, &mut first);
    let zeros = (ENTRIES as usize - 1) * SECTOR;
    let sum = crc32(first.into_iter().chain(core::iter::repeat_n(0, zeros)));
    out[..8].copy_from_slice(b"EFI PART");
    for (at, value) in [(8, 0x10000), (12, 92), (80, 128), (84, 128), (88, sum)] {
        out[at..at + 4].copy_from_slice(&u32::to_le_bytes(value));
    }
    for (at, value) in [
        (24, own),
        (32, other),
        (40, FRONT),
        (48, capacity - BACK - 1),
        (72, table),
    ] {
        out[at..at + 8].copy_from_slice(&u64::to_le_bytes(value));
    }
    out[56..72].copy_from_slice(&ids.0[0]);
    let sum = crc32(out[..92].iter().copied());
    out[16..20].copy_from_slice(&sum.to_le_bytes());
}

/// The first sector of the entries; the others are zero.
fn entries(capacity: u64, ids: &Ids, out: &mut [u8]) {
    let end = (capacity - BACK) / ALIGN * ALIGN;
    // Type GUIDs in the byte order of the table: the EFI system partition, and those
    // of the decision record.
    let parts: [([u8; 16], u64, u64, &str); 3] = [
        (
            0xc12a_7328_f81f_11d2_ba4b_00a0_c93e_c93b_u128.to_be_bytes(),
            FIRMWARE_AT,
            STORE_AT,
            "Firmware",
        ),
        (
            0x631a_289b_50fb_4104_9a79_1d4c_cc86_7fd9_u128.to_be_bytes(),
            STORE_AT,
            DATA_AT,
            "Update store",
        ),
        (
            0x1534_8463_c8c8_4571_8db1_6696_9b99_edfd_u128.to_be_bytes(),
            DATA_AT,
            end,
            "Data",
        ),
    ];
    for ((entry, id), (mut kind, first, end, name)) in out
        .as_chunks_mut::<128>()
        .0
        .iter_mut()
        .zip(&ids.0[1..])
        .zip(parts)
    {
        // The first three fields of a GUID are little-endian numbers.
        kind[..4].reverse();
        kind[4..6].reverse();
        kind[6..8].reverse();
        entry[..16].copy_from_slice(&kind);
        entry[16..32].copy_from_slice(id);
        entry[32..40].copy_from_slice(&first.to_le_bytes());
        entry[40..48].copy_from_slice(&(end - 1).to_le_bytes());
        for (place, letter) in entry[56..]
            .as_chunks_mut()
            .0
            .iter_mut()
            .zip(name.encode_utf16())
        {
            *place = letter.to_le_bytes();
        }
    }
}

/// The CRC-32 of the table format.
fn crc32(bytes: impl Iterator<Item = u8>) -> u32 {
    !bytes.fold(!0, |sum, byte| {
        (0..8).fold(sum ^ u32::from(byte), |sum, _| {
            (sum >> 1) ^ (0xedb8_8320 & (sum & 1).wrapping_neg())
        })
    })
}

/// Read the whole disk. `None`: it could not be read to the end.
pub(crate) fn classify<T: ReadOnlyTarget, M: Medium>(
    capacity: u64,
    target: &mut T,
    medium: &mut M,
) -> Option<Classification> {
    let mut ids = None;
    let (mut have, mut want) = ([0; CHUNK * SECTOR], [0; CHUNK * SECTOR]);
    let mut first = 0;
    if capacity == 0 {
        return None;
    }
    while first < capacity {
        let count = (capacity - first).min(CHUNK as u64);
        let (have, want) = (
            &mut have[..count as usize * SECTOR],
            &mut want[..count as usize * SECTOR],
        );
        have.fill(0xff);
        exactly(target.read(first, have), have.len())?;
        if have.iter().any(|byte| *byte != 0) {
            if capacity < MIN_TARGET_SECTORS {
                return Some(Classification::Unknown);
            }
            if ids.is_none() {
                ids = Some(Ids::found(target, capacity)?);
            }
            content(capacity, ids.as_ref()?, medium, first, want)?;
            // A power cut leaves each byte old, which was zero, or new.
            if have
                .iter()
                .zip(&*want)
                .any(|(have, want)| *have != 0 && have != want)
            {
                return Some(Classification::Unknown);
            }
            // The first header comes last: with it the installation is complete.
            if first == 0 && have[SECTOR..2 * SECTOR] == want[SECTOR..2 * SECTOR] {
                return Some(Classification::Unknown);
            }
        }
        first += count;
    }
    Some(match ids {
        None => Classification::Blank,
        Some(_) => Classification::Interrupted,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_checksum_is_the_one_of_the_format() {
        assert_eq!(super::crc32(b"123456789".iter().copied()), 0xcbf4_3926);
    }
}
