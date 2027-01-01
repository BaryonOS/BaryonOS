//! What every sector of an installed disk holds
//! (issue #1623): a GUID partition table with the
//! firmware volume, the update store and the data volume. The firmware volume is a
//! copy of the installation medium. The store has the header of the medium, and in
//! slot A the release that waits in the inbox of the medium: the installer image
//! itself is never copied. The recovery inbox is copied to the recovery inbox;
//! both recovery slots remain empty for the loader. Its own inbox holds the token
//! that the first start registers the computer with. The first sector behind the store, in the
//! same partition, names the licence that was accepted. Everything else is zero, and the first start makes
//! the volume in the zeros of the data partition.
use crate::{
    Classification, Failure, ReadOnlyTarget, CHUNK, LICENCE_SHA256, LICENCE_VERSION, SECTOR,
};
use core::ops::Range;

/// Partitions start and end on a multiple of this many sectors.
#[cfg(not(test))]
pub(crate) const ALIGN: u64 = 1024 * 1024 / SECTOR as u64;
#[cfg(not(test))]
pub const FIRMWARE_SECTORS: u64 = 64 * ALIGN;
/// `update_core::STORE_SECTORS`.
#[cfg(not(test))]
pub const STORE_SECTORS: u64 = 786_752;
/// `update_core::MANIFEST_SECTORS` and `update_core::POLICY_SECTORS`.
#[cfg(not(test))]
const MANIFEST: u64 = 16;
#[cfg(not(test))]
const POLICY: u64 = 64;
/// Smallest data partition: room for a larger volume than the present one.
#[cfg(not(test))]
pub const MIN_DATA_SECTORS: u64 = 64 * ALIGN;
/// Sectors written between two flushes. Each request has a time limit, and a slow drive
/// may keep everything it still has to write for the flush.
#[cfg(not(test))]
pub(crate) const FLUSH_SECTORS: u64 = 8 * ALIGN;

// The unit tests cut the power at every write, so they use a small disk.
#[cfg(test)]
pub(crate) const ALIGN: u64 = 40;
#[cfg(test)]
pub const FIRMWARE_SECTORS: u64 = 40;
#[cfg(test)]
pub const STORE_SECTORS: u64 = 104;
#[cfg(test)]
const MANIFEST: u64 = 8;
#[cfg(test)]
const POLICY: u64 = 8;
#[cfg(test)]
pub const MIN_DATA_SECTORS: u64 = 40;
#[cfg(test)]
pub(crate) const FLUSH_SECTORS: u64 = 64;

pub(crate) const FIRMWARE_AT: u64 = ALIGN;
pub(crate) const STORE_AT: u64 = FIRMWARE_AT + FIRMWARE_SECTORS;
pub(crate) const DATA_AT: u64 = STORE_AT + STORE_SECTORS.next_multiple_of(ALIGN);
/// `update_core::HEADER_SECTORS`.
pub(crate) const HEADER: u64 = 8;
/// Manifest and image of one slot. The store is a header, slots A and B, the inbox,
/// the recovery inbox, the policy inbox, the blocks of a recovery request and of a trial
/// confirmation, two places for a policy, two recovery slots, and the second header. Each
/// block is as long as a header.
const SLOT: u64 = (STORE_SECTORS - 4 * HEADER - 3 * POLICY) / 6;
const SLOT_A: u64 = HEADER;
/// `update_core::INBOX_MANIFEST`: no loader chooses a system from there.
pub const INBOX: u64 = SLOT_A + 2 * SLOT;
/// `update_core::RECOVERY_INBOX_MANIFEST`: verified independently by the loader.
pub const RECOVERY_INBOX: u64 = INBOX + SLOT;
/// In front of the 32 bytes of the token, in the first sector of the inbox.
pub const TOKEN_MAGIC: [u8; 16] = *b"BARYON-INSTALL-1";
/// Sectors of the 128 partition entries; each copy has a header beside them.
const ENTRIES: u64 = 32;
/// Boot record, header and entries.
pub(crate) const FRONT: u64 = 2 + ENTRIES;
const BACK: u64 = ENTRIES + 1;

/// The licence that was accepted before the disk was written: behind the store, because
/// only our own partitions are ours. No start reads it.
pub(crate) const LICENCE_AT: u64 = STORE_AT + STORE_SECTORS;
/// In front of the version and the SHA-256 of the text of the licence.
const LICENCE_MAGIC: [u8; 16] = *b"BARYON-LICENCE-1";
// Its own block of 4096 bytes, before the data partition, also when the store grows.
const _: () = assert!(LICENCE_AT.is_multiple_of(8) && LICENCE_AT + 8 <= DATA_AT);

/// The types of our partitions (decision record), and of the EFI system partition.
pub(crate) const FIRMWARE_TYPE: u128 = 0xc12a_7328_f81f_11d2_ba4b_00a0_c93e_c93b;
pub(crate) const STORE_TYPE: u128 = 0x631a_289b_50fb_4104_9a79_1d4c_cc86_7fd9;
pub(crate) const DATA_TYPE: u128 = 0x1534_8463_c8c8_4571_8db1_6696_9b99_edfd;

/// Smallest disk that holds the whole layout.
pub const MIN_TARGET_SECTORS: u64 = DATA_AT + MIN_DATA_SECTORS + BACK;

const _: () = assert!(FRONT <= FIRMWARE_AT && ALIGN.is_multiple_of(CHUNK as u64));
// The store starts on 4096 bytes too, so its ranges share no block of the disk.
const _: () = assert!(STORE_AT.is_multiple_of(8));

/// The two ranges of the medium that are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// `FIRMWARE_SECTORS` with the loader and the policy files.
    Firmware,
    /// `STORE_SECTORS` with the signed system.
    Store,
}

/// What an installation reads of the medium: the part, its first sector and the number
/// of sectors. The loader puts these pieces in memory one after the other. `images` has the
/// sectors of the system and of the recovery, see `Medium::images`; the manifest in front of
/// each is `MANIFEST` long. What is behind an image in its place is not read.
pub fn pieces([system, recovery]: [u32; 2]) -> [(Part, u64, u64); 5] {
    [
        (Part::Firmware, 0, FIRMWARE_SECTORS),
        (Part::Store, 0, HEADER),
        (Part::Store, INBOX, MANIFEST + u64::from(system)),
        (Part::Store, RECOVERY_INBOX, MANIFEST + u64::from(recovery)),
        (Part::Store, STORE_SECTORS - HEADER, HEADER),
    ]
}

/// Where these sectors are among the pieces. `None` when one piece does not have them all.
pub fn packed(images: [u32; 2], part: Part, first: u64, count: u64) -> Option<u64> {
    let mut before = 0;
    for (piece, at, sectors) in pieces(images) {
        if part == piece && first >= at && first.checked_add(count)? <= at + sectors {
            return Some(before + first - at);
        }
        before += sectors;
    }
    None
}

/// The medium that this system was started from. Both parts must stay the same, also
/// between two attempts: an interrupted installation is recognised by them.
pub trait Medium {
    /// The sectors of the image of the system and of the recovery, in this order. They stay
    /// the same, and neither is longer than its place without the manifest. The installed disk is
    /// zero behind them.
    fn images(&self) -> [u32; 2];
    /// Read whole sectors, at most `CHUNK`, from `first` in that part. The exact
    /// byte count, or `None` on error.
    fn read(&mut self, part: Part, first: u64, out: &mut [u8]) -> Option<usize>;
}

/// The names of the disk and its three partitions, and the token of this start of
/// the medium.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Ids([[u8; 16]; 4], [u8; 32]);

/// Without the token, which is a secret until the first start.
impl core::fmt::Debug for Ids {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("Ids").field(&self.0).finish_non_exhaustive()
    }
}

impl Ids {
    /// Version 4 UUIDs in the byte order of the table. `None` when two are equal:
    /// the source is not random; or when the kernel gave no token.
    pub fn from_random(random: [u8; 64], token: [u8; 32]) -> Option<Self> {
        let mut ids = [[0; 16]; 4];
        for (id, bytes) in ids.iter_mut().zip(random.as_chunks().0) {
            *id = *bytes;
            id[7] = id[7] & 0x0f | 0x40;
            id[8] = id[8] & 0x3f | 0x80;
        }
        let unique = (1..4).all(|i| !ids[..i].contains(&ids[i]));
        (unique && token != [0; 32]).then_some(Self(ids, token))
    }

    /// What an interrupted installation left, zero where it had none yet. A name or the
    /// token counts only behind the 16 bytes that this layout has in front of it.
    fn found<T: ReadOnlyTarget>(target: &mut T, capacity: u64) -> Option<Self> {
        let unnamed = Self([[0; 16]; 4], [0; 32]);
        let mut ids = unnamed;
        for (header, entries) in [(1, 2), (capacity - 1, capacity - BACK)] {
            for (id, sector, at) in [
                (0, header, 56),
                (1, entries, 16),
                (2, entries, 144),
                (3, entries, 272),
            ] {
                let (mut have, mut want) = ([0xff; SECTOR], [0; SECTOR]);
                exactly(target.read(sector, &mut have), SECTOR)?;
                table(capacity, &unnamed, sector, &mut want);
                if have[at - 16..at] == want[at - 16..at] {
                    ids.0[id].copy_from_slice(&have[at..at + 16]);
                }
            }
        }
        let mut have = [0xff; SECTOR];
        exactly(target.read(STORE_AT + INBOX, &mut have), SECTOR)?;
        if have[..16] == TOKEN_MAGIC {
            ids.1.copy_from_slice(&have[16..48]);
        }
        Some(ids)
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
    let places = [
        FIRMWARE_AT,
        STORE_AT,
        STORE_AT + SLOT_A,
        STORE_AT + RECOVERY_INBOX,
        STORE_AT + STORE_SECTORS - HEADER,
    ];
    for ((part, source, count), at) in pieces(medium.images()).into_iter().zip(places) {
        let (from, to) = (first.max(at), end.min(at + count));
        if from < to {
            let bytes = &mut out[(from - first) as usize * SECTOR..(to - first) as usize * SECTOR];
            exactly(medium.read(part, source + from - at, bytes), bytes.len())?;
        }
    }
    if ids.1 != [0; 32] && (first..end).contains(&(STORE_AT + INBOX)) {
        let bytes = &mut out[(STORE_AT + INBOX - first) as usize * SECTOR..];
        bytes[..16].copy_from_slice(&TOKEN_MAGIC);
        bytes[16..48].copy_from_slice(&ids.1);
    }
    if (first..end).contains(&LICENCE_AT) {
        let bytes = &mut out[(LICENCE_AT - first) as usize * SECTOR..];
        bytes[..16].copy_from_slice(&LICENCE_MAGIC);
        bytes[16..][..LICENCE_VERSION.len()].copy_from_slice(LICENCE_VERSION.as_bytes());
        bytes[32..64].copy_from_slice(&LICENCE_SHA256);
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
    let parts: [([u8; 16], u64, u64, &str); 3] = [
        (
            FIRMWARE_TYPE.to_be_bytes(),
            FIRMWARE_AT,
            STORE_AT,
            "Firmware",
        ),
        (STORE_TYPE.to_be_bytes(), STORE_AT, DATA_AT, "Update store"),
        (DATA_TYPE.to_be_bytes(), DATA_AT, end, "Data"),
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
pub(crate) fn crc32(bytes: impl Iterator<Item = u8>) -> u32 {
    !crc32_on(!0, bytes)
}
/// The same over bytes that come in pieces: begin with `!0`, and invert the last sum.
pub(crate) fn crc32_on(sum: u32, bytes: impl Iterator<Item = u8>) -> u32 {
    bytes.fold(sum, |sum, byte| {
        (0..8).fold(sum ^ u32::from(byte), |sum, _| {
            (sum >> 1) ^ (0xedb8_8320 & (sum & 1).wrapping_neg())
        })
    })
}

/// The GUID in this header of a partition table, only when its checksum is right.
pub fn table_guid(header: &[u8; SECTOR]) -> Option<[u8; 16]> {
    let number = |at| u32::from_le_bytes(*header[at..].first_chunk().unwrap());
    let own = header.get(..number(12) as usize)?;
    if own.len() < 92 || own[..8] != *b"EFI PART" {
        return None;
    }
    // The checksum counts as zero in its own sum.
    let blank = (0..).zip(own).map(|(at, byte)| match at {
        16..20 => 0,
        _ => *byte,
    });
    (crc32(blank) == number(16)).then(|| *header[56..].first_chunk().unwrap())
}

/// The first and the last MiB: every partition table and most file systems show there.
pub(crate) fn ends(capacity: u64) -> [Range<u64>; 2] {
    let front = capacity.min(ALIGN);
    [
        0..front,
        front.max(capacity.saturating_sub(ALIGN))..capacity,
    ]
}

// Revalidation visits every block of a blank target. Check whole words without
// assuming alignment or skipping a final partial word.
fn has_nonzero_byte(bytes: &[u8]) -> bool {
    let (words, tail) = bytes.as_chunks::<8>();
    words.iter().any(|word| u64::from_ne_bytes(*word) != 0) || tail.iter().any(|byte| *byte != 0)
}

/// What these sectors say about the disk. `go_on` hears how many were read.
pub(crate) fn classify<T: ReadOnlyTarget, M: Medium>(
    capacity: u64,
    ranges: [Range<u64>; 2],
    target: &mut T,
    medium: &mut M,
    mut go_on: impl FnMut(u64) -> bool,
) -> Result<Classification, Failure> {
    if capacity == 0 {
        return Err(Failure::Disk);
    }
    let (mut ids, mut done, mut complete) = (None, 0, false);
    // Bulk target reads may span two aligned pages; medium and write chunks stay unchanged.
    const READ_CHUNK: usize = 16;
    let large = target.read_limit() >= READ_CHUNK * SECTOR;
    let mut buffer = [0u8; READ_CHUNK * SECTOR + 4095];
    let offset = buffer.as_ptr().align_offset(4096);
    let have = &mut buffer[offset..offset + READ_CHUNK * SECTOR];
    let mut want = [0; CHUNK * SECTOR];
    let long = target.zero_limit();
    // Up to here the target said that something is not zero, so it is read.
    let mut read_to = 0;
    for range in ranges {
        let mut first = range.start;
        while first < range.end {
            // A complete old copy is ignored, even when its boundary splits a bulk read.
            // Stop before it rather than reading bytes that the old scan never needed.
            let end = if complete && first < FIRMWARE_AT {
                range.end.min(FIRMWARE_AT)
            } else if complete && first < DATA_AT {
                range.end.min(DATA_AT)
            } else {
                range.end
            };
            let remaining = end - first;
            // The consent is for a new copy, so the old one may be of any version.
            let ignored = complete && (FIRMWARE_AT..DATA_AT).contains(&first);
            // Zeros never change the outcome, so only the read of them is left out. That also
            // holds in a complete copy: a zero may be anywhere behind its first header.
            let ask = long.min(remaining) / 8 * 8;
            if !ignored && first >= read_to && ask > READ_CHUNK as u64 {
                if target.zero(first, ask).ok_or(Failure::Disk)? {
                    done += ask;
                    if !go_on(done) {
                        return Err(Failure::Cancelled);
                    }
                    first += ask;
                    continue;
                }
                read_to = first + ask;
            }
            let count = if large && remaining >= READ_CHUNK as u64 {
                READ_CHUNK as u64
            } else {
                remaining.min(CHUNK as u64)
            };
            let have = &mut have[..count as usize * SECTOR];
            // The consent is for a new copy, so the old one may be of any version.
            let copy = complete && first >= FIRMWARE_AT && first + count <= DATA_AT;
            if !copy {
                // A byte that the read does not fill must not pass for zero.
                have.fill(0xff);
                #[cfg(test)]
                assert!(have.as_ptr().addr().is_multiple_of(4096));
                exactly(target.read(first, have), have.len()).ok_or(Failure::Disk)?;
            }
            if !copy && (complete || has_nonzero_byte(have)) {
                if capacity < MIN_TARGET_SECTORS {
                    return Ok(Classification::Unknown);
                }
                if ids.is_none() {
                    ids = Some(Ids::found(target, capacity).ok_or(Failure::Disk)?);
                }
                let ids = ids.as_ref().ok_or(Failure::Disk)?;
                // Build expected bytes in the original chunks: no medium read grows.
                for (part, have) in have.chunks(CHUNK * SECTOR).enumerate() {
                    let first = first + (part * CHUNK) as u64;
                    let want = &mut want[..have.len()];
                    content(capacity, ids, medium, first, want).ok_or(Failure::Medium)?;
                    // The first header comes last: with it the installation is complete.
                    // Its first start removes the token, before any system can run.
                    let header = SECTOR..2 * SECTOR;
                    if first == 0 && have[header.clone()] == want[header] {
                        if ids.1 == [0; 32] {
                            return Ok(Classification::Unknown);
                        }
                        complete = true;
                    }
                    // A power cut leaves each byte old, which was zero, or new. `Ids::found`
                    // also needs pieces of at least 128 bytes, not smaller ones.
                    let ours = |(have, want): (&u8, &u8)| *have == 0 || have == want;
                    if !have.iter().zip(&*want).all(ours) {
                        return Ok(Classification::Unknown);
                    }
                }
            }
            done += count;
            if !go_on(done) {
                return Err(Failure::Cancelled);
            }
            first += count;
        }
    }
    Ok(match ids {
        None => Classification::Blank,
        Some(_) => Classification::Interrupted,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_nonzero_byte_checks_every_lane_and_tail_without_reading_padding() {
        let mut bytes = [0xff; CHUNK * SECTOR + 2];
        for n in [0, 1, 7, 8, 9, SECTOR, CHUNK * SECTOR - 1, CHUNK * SECTOR] {
            let block = &mut bytes[1..1 + n];
            block.fill(0);
            assert!(!has_nonzero_byte(block));
            for i in 0..n {
                block[i] = 0x80;
                assert!(has_nonzero_byte(block));
                block[i] = 0;
            }
        }
    }

    /// Written by hand from the UEFI specification and issue #1623, for the small
    /// layout of these tests. `tools/install_disk.py` reads the real one.
    #[test]
    fn the_table_has_the_bytes_of_the_specification() {
        for (capacity, boot_size) in [(MIN_TARGET_SECTORS + 5, 277_u32), (1 << 33, u32::MAX)] {
            let names = Ids::from_random(core::array::from_fn(|i| i as u8 + 1), [5; 32]).unwrap();
            let sector = |at| {
                let mut out = [0; SECTOR];
                table(capacity, &names, at, &mut out);
                out
            };
            let long =
                |bytes: &[u8], at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
            let boot = sector(0);
            assert!(boot[..446].iter().all(|byte| *byte == 0));
            assert_eq!(boot[446..454], [0, 0, 2, 0, 0xee, 0xff, 0xff, 0xff]);
            assert_eq!(boot[454..458], [1, 0, 0, 0]);
            assert_eq!(boot[458..462], boot_size.to_le_bytes());
            assert!(boot[462..510].iter().all(|byte| *byte == 0));
            assert_eq!(boot[510..], [0x55, 0xaa]);

            let last = capacity - 1;
            let entries = sector(2);
            assert_eq!(entries, sector(capacity - 33));
            let sum = crc32(entries.into_iter().chain([0; 31 * SECTOR]));
            for (at, other, table) in [(1, last, 2), (last, 1, capacity - 33)] {
                let mut header = sector(at);
                assert_eq!(header[..16], *b"EFI PART\0\0\x01\0\x5c\0\0\0");
                assert_eq!([24, 32, 40].map(|i| long(&header, i)), [at, other, 34]);
                assert_eq!([48, 72].map(|i| long(&header, i)), [capacity - 34, table]);
                assert_eq!(
                    header[56..72],
                    [1, 2, 3, 4, 5, 6, 7, 0x48, 0x89, 10, 11, 12, 13, 14, 15, 16]
                );
                assert_eq!(header[80..88], [128, 0, 0, 0, 128, 0, 0, 0]);
                assert_eq!(header[88..92], sum.to_le_bytes());
                assert!(header[92..].iter().all(|byte| *byte == 0));
                let guid = header[56..72].try_into().unwrap();
                assert_eq!(super::table_guid(&header), Some(guid));
                for at in 0..92 {
                    let mut other = header;
                    other[at] ^= 1;
                    assert_eq!(super::table_guid(&other), None, "byte {at}");
                }
                let own = core::mem::take(&mut header[16..20].try_into().unwrap());
                header[16..20].fill(0);
                assert_eq!(crc32(header[..92].iter().copied()), u32::from_le_bytes(own));
            }

            let end = (capacity - 33) / 40 * 40 - 1;
            let kinds: [[u8; 16]; 3] = [
                *b"\x28\x73\x2a\xc1\x1f\xf8\xd2\x11\xba\x4b\x00\xa0\xc9\x3e\xc9\x3b",
                *b"\x9b\x28\x1a\x63\xfb\x50\x04\x41\x9a\x79\x1d\x4c\xcc\x86\x7f\xd9",
                *b"\x63\x84\x34\x15\xc8\xc8\x71\x45\x8d\xb1\x66\x96\x9b\x99\xed\xfd",
            ];
            let parts = [
                (40, 79, "Firmware"),
                (80, 199, "Update store"),
                (200, end, "Data"),
            ];
            for ((entry, kind), (from, to, name)) in entries.chunks(128).zip(kinds).zip(parts) {
                assert_eq!(entry[..16], kind);
                assert_eq!([32, 40, 48].map(|i| long(entry, i)), [from, to, 0]);
                let letters: Vec<u8> = name.bytes().flat_map(|letter| [letter, 0]).collect();
                assert_eq!(entry[56..56 + letters.len()], letters);
                assert!(entry[56 + letters.len()..].iter().all(|byte| *byte == 0));
            }
            assert!(entries[384..].iter().all(|byte| *byte == 0));
            for at in [3, 33, 34, capacity - 34, capacity - 32, capacity - 2] {
                assert_eq!(sector(at), [0; SECTOR]);
            }
        }
    }

    #[test]
    fn the_checksum_is_the_one_of_the_format() {
        assert_eq!(super::crc32(b"123456789".iter().copied()), 0xcbf4_3926);
    }
}
