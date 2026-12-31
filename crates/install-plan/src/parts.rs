//! What stands in the partition table of a disk, for the page where a person chooses the
//! place of the system (issue #2460). This only reads, and only the table itself: never a
//! sector of a partition. Every byte comes from a disk of somebody else, so a table counts
//! only as a whole. Nothing here says that a disk is empty or may be written: that stays
//! with [`crate::revalidate_target`].
use crate::layout::{crc32, crc32_on, exactly, ALIGN, DATA_TYPE, FIRMWARE_TYPE, FRONT, STORE_TYPE};
use crate::{ReadOnlyTarget, CHUNK, SECTOR};
use core::ops::Range;

/// As many as the usual table has places for. A larger table is [`Table::Other`].
pub const MAX_PARTS: usize = 128;
const ENTRY: usize = 128;

/// What a partition is for, by its type alone. The type can be wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The files that start a system.
    Start,
    /// Kept free by another system for itself.
    Reserved,
    Recovery,
    /// Files, or a system.
    Content,
    /// A part of a volume that can go on in other partitions or disks.
    Member,
    /// The store or the data of a Baryon OS, or the store of an installation drive.
    Baryon,
    Unknown,
}

/// The types as they are written, from the list of util-linux (`pt-gpt-partnames.h`).
const KINDS: [(u128, Kind); 29] = [
    (FIRMWARE_TYPE, Kind::Start),
    (0x2168_6148_6449_6e6f_744e_6565_6445_4649, Kind::Start), // BIOS boot
    (0xbc13_c2ff_59e6_4262_a352_b275_fd6f_7172, Kind::Start), // Linux extended boot
    (0x426f_6f74_0000_11aa_aa11_0030_6543_ecac, Kind::Start), // Apple boot
    (0xe3c9_e316_0b5c_4db8_817d_f92d_f002_15ae, Kind::Reserved), // Microsoft
    (0x8da6_3339_0007_60c0_c436_083a_c823_0908, Kind::Reserved), // Linux
    (0xde94_bba4_06d1_4d40_a16a_bfd5_0179_d6ac, Kind::Recovery), // Windows
    (0xebd0_a0a2_b9e5_4433_87c0_68b6_b726_99c7, Kind::Content), // Microsoft basic data
    (0x0fc6_3daf_8483_4772_8e79_3d69_d847_7de4, Kind::Content), // Linux file system
    (0x4f68_bce3_e8cd_4db1_96e7_fbca_f984_b709, Kind::Content), // Linux root (x86-64)
    (0x933a_c7e1_2eb4_4f13_b844_0e14_e2ae_f915, Kind::Content), // Linux home
    (0x3b8f_8425_20e0_4f3b_907f_1a25_a76f_98e8, Kind::Content), // Linux server data
    (0x4d21_b016_b534_45c2_a9fb_5c16_e091_fd2d, Kind::Content), // Linux variable data
    (0x0657_fd6d_a4ab_43c4_84e5_0933_c84b_4f4f, Kind::Content), // Linux swap
    (0x7c34_57ef_0000_11aa_aa11_0030_6543_ecac, Kind::Content), // Apple APFS
    (0x4846_5300_0000_11aa_aa11_0030_6543_ecac, Kind::Content), // Apple HFS+
    // Encryption can hold a volume of any kind.
    (0xca7d_7ccb_63ed_4c53_861c_1742_5360_59cc, Kind::Member), // Linux LUKS
    (0x7ffe_c5c9_2d00_49b7_8941_3ea1_0a55_86b7, Kind::Member), // Linux dm-crypt
    (0xe6d6_d379_f507_44c2_a23c_238f_2a3d_f928, Kind::Member), // Linux LVM
    (0xa19d_880f_05fc_4d3b_a006_743f_0f84_911e, Kind::Member), // Linux RAID
    (0x5808_c8aa_7e8f_42e0_85d2_e1e9_0434_cfb3, Kind::Member), // Microsoft LDM metadata
    (0xaf9b_60a0_1431_4f62_bc68_3311_714a_69ad, Kind::Member), // Microsoft LDM data
    (0xe75c_af8f_f680_4cee_afa3_b001_e56e_fc2d, Kind::Member), // Microsoft Storage Spaces
    (0x5374_6f72_6167_11aa_aa11_0030_6543_ecac, Kind::Member), // Apple Core Storage
    (0x5241_4944_0000_11aa_aa11_0030_6543_ecac, Kind::Member), // Apple RAID
    (0x5241_4944_5f4f_11aa_aa11_0030_6543_ecac, Kind::Member), // Apple RAID, offline
    (STORE_TYPE, Kind::Baryon),
    (DATA_TYPE, Kind::Baryon),
    // The store of an installation drive.
    (0x508d_6e8c_a345_42a9_b9eb_a61f_9031_7d6f, Kind::Baryon),
];

/// One partition, as the table names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub kind: Kind,
    /// The table asks every program to leave it alone.
    pub required: bool,
    /// Its own number, in the byte order of the table.
    pub id: [u8; 16],
    pub first: u64,
    /// The first sector behind it.
    pub end: u64,
    name: [u16; 36],
}
impl Entry {
    const NONE: Self = Self {
        kind: Kind::Unknown,
        required: false,
        id: [0; 16],
        first: 0,
        end: 0,
        name: [0; 36],
    };
    /// The name in the table, at most 36 characters. It is the text of somebody else and
    /// decides nothing: show it as a quotation. Everything but letters, digits, the
    /// signs of ASCII and a space is a question mark, so no control character and no mark
    /// for the direction of text comes through. Letters of Hebrew and Arabic have a
    /// direction of their own, so give the name its own line.
    pub fn name(&self) -> impl Iterator<Item = char> + '_ {
        characters(&self.name)
    }
}
fn characters(name: &[u16; 36]) -> impl Iterator<Item = char> + '_ {
    let letters = name.iter().copied().take_while(|letter| *letter != 0);
    char::decode_utf16(letters).map(|letter| match letter {
        // Letters that show nothing, or join the letter before them.
        Ok('\u{345}' | '\u{115f}' | '\u{1160}' | '\u{3164}' | '\u{ffa0}') => '?',
        Ok(c) if c.is_alphanumeric() || c.is_ascii_graphic() || c == ' ' => c,
        _ => '?',
    })
}

/// One line of what stands on a disk: a partition, or space in none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    /// `None`: space that the table gives to nobody.
    pub kind: Option<Kind>,
    pub sectors: u64,
    pub(crate) name: [u16; 36],
}
impl Row {
    /// As [`Entry::name`].
    pub fn name(&self) -> impl Iterator<Item = char> + '_ {
        characters(&self.name)
    }
}

/// What the look at the table found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Table {
    /// No table that this knows. The disk can still hold anything.
    None,
    /// A table of another kind or size, or two kinds at the same time.
    Other,
    /// A table that contradicts itself, or whose two copies differ.
    Damaged,
    /// Both copies are whole and the same: the partitions are in [`Parts`].
    Read,
}

/// The partitions of one disk in the order of their place, and the space that the table
/// gives to nobody.
pub struct Parts {
    list: [Entry; MAX_PARTS],
    count: usize,
    usable: Range<u64>,
}
impl Default for Parts {
    fn default() -> Self {
        Self::new()
    }
}
impl Parts {
    pub const fn new() -> Self {
        Self {
            list: [Entry::NONE; MAX_PARTS],
            count: 0,
            usable: 0..0,
        }
    }
    pub fn entries(&self) -> &[Entry] {
        &self.list[..self.count]
    }
    /// Space in no partition, in whole MiB. The table does not say that nothing stands there.
    pub fn free(&self) -> impl Iterator<Item = Range<u64>> + '_ {
        (0..=self.count).filter_map(|at| self.before(at))
    }
    /// The space between the entry at `at` and the one before it.
    fn before(&self, at: usize) -> Option<Range<u64>> {
        let entries = self.entries();
        let from = at
            .checked_sub(1)
            .map_or(self.usable.start, |at| entries[at].end);
        let to = entries.get(at).map_or(self.usable.end, |entry| entry.first);
        let from = from.checked_next_multiple_of(ALIGN)?;
        let to = to / ALIGN * ALIGN;
        (from < to).then_some(from..to)
    }
    /// The partitions and the space between them, in the order of their place.
    pub fn rows(&self) -> impl Iterator<Item = Row> + '_ {
        (0..=self.count).flat_map(|at| {
            let space = self.before(at).map(|space| Row {
                kind: None,
                sectors: space.end - space.start,
                name: [0; 36],
            });
            let entry = self.entries().get(at).map(|entry| Row {
                kind: Some(entry.kind),
                sectors: entry.end - entry.first,
                name: entry.name,
            });
            [space, entry].into_iter().flatten()
        })
    }

    /// Read the table of this disk. `None`: the disk does not read, or it is another one
    /// after the look. Only after [`Table::Read`] there are partitions here.
    pub fn read<T: ReadOnlyTarget>(&mut self, target: &mut T) -> Option<Table> {
        // First, so that nothing of an earlier disk stays when this one does not answer.
        (self.count, self.usable) = (0, 0..0);
        let binding = target.binding()?;
        let table = (self.table(target, binding.1)).filter(|_| target.binding() == Some(binding));
        if table != Some(Table::Read) {
            (self.count, self.usable) = (0, 0..0);
        }
        table
    }

    fn table<T: ReadOnlyTarget>(&mut self, target: &mut T, capacity: u64) -> Option<Table> {
        // Too small for any table.
        if capacity <= FRONT {
            return Some(Table::None);
        }
        let last = capacity - 1;
        let mut sectors = [[0xff; SECTOR]; 3];
        for (sector, at) in sectors.iter_mut().zip([0, 1, last]) {
            exactly(target.read(at, sector), SECTOR)?;
        }
        let [boot, front, back] = &sectors;
        let boot_record = boot[510..] == [0x55, 0xaa];
        match [front, back].map(|header| header.starts_with(b"EFI PART")) {
            [false, false] if boot_record => return Some(Table::Other),
            [false, false] => return Some(Table::None),
            [true, true] if boot_record => {}
            _ => return Some(Table::Damaged),
        }
        // One record of this type. Its start and length count for nothing: some programs write
        // others. A second record is a table of the older kind, which another system may go by.
        let mut records = boot[446..510].chunks(16).map(|record| record[4]);
        let mut used = records.by_ref().filter(|kind| *kind != 0);
        if (used.next(), used.next()) != (Some(0xee), None) {
            return Some(Table::Other);
        }
        let (front, back) = match (Header::of(front, 1, last), Header::of(back, last, 1)) {
            (Ok(front), Ok(back)) => (front, back),
            (Err(Table::Damaged), _) | (_, Err(Table::Damaged)) => return Some(Table::Damaged),
            _ => return Some(Table::Other),
        };
        let length = (front.count * ENTRY).div_ceil(SECTOR) as u64;
        let room = |at: u64, range: Range<u64>| {
            at >= range.start && at.checked_add(length).is_some_and(|end| end <= range.end)
        };
        if (Header { at: 0, ..front }) != (Header { at: 0, ..back })
            || front.first > front.last
            || !room(front.at, 2..front.first)
            || !room(back.at, front.last.saturating_add(1)..last)
        {
            return Some(Table::Damaged);
        }
        self.usable = front.first..front.last + 1;
        // Both copies have the same checksum in their headers, so the first one is enough
        // to take the partitions from, once both were compared with it.
        let mut whole = true;
        for (at, take) in [(back.at, false), (front.at, true)] {
            let (mut sum, mut left) = (!0, front.count * ENTRY);
            for first in (at..at + length).step_by(CHUNK) {
                let mut buffer = [0xff; CHUNK * SECTOR];
                let bytes = &mut buffer[..left.next_multiple_of(SECTOR).min(CHUNK * SECTOR)];
                exactly(target.read(first, bytes), bytes.len())?;
                let bytes = &bytes[..left.min(CHUNK * SECTOR)];
                sum = crc32_on(sum, bytes.iter().copied());
                left -= bytes.len();
                if take {
                    whole &= bytes.as_chunks().0.iter().all(|entry| self.add(entry));
                }
            }
            whole &= !sum == front.sum;
        }
        let list = &mut self.list[..self.count];
        list.sort_unstable_by_key(|entry| entry.first);
        let apart = list.windows(2).all(|pair| pair[0].end <= pair[1].first);
        let twice = |(at, entry): (usize, &Entry)| list[..at].iter().any(|e| e.id == entry.id);
        whole &= apart && !list.iter().enumerate().any(twice);
        Some(if whole { Table::Read } else { Table::Damaged })
    }

    /// False when this entry cannot be right.
    fn add(&mut self, bytes: &[u8; ENTRY]) -> bool {
        let guid = |at| *bytes[at..].first_chunk::<16>().unwrap();
        let number = |at| u64::from_le_bytes(*bytes[at..].first_chunk().unwrap());
        let mut kind = guid(0);
        if kind == [0; 16] {
            return true;
        }
        // The first three fields of a GUID are little-endian numbers.
        kind[..4].reverse();
        kind[4..6].reverse();
        kind[6..8].reverse();
        let kind = u128::from_be_bytes(kind);
        let (id, first, last) = (guid(16), number(32), number(40));
        if id == [0; 16] || first > last || first < self.usable.start || last >= self.usable.end {
            return false;
        }
        let mut name = [0; 36];
        for (letter, pair) in name.iter_mut().zip(bytes[56..].as_chunks().0) {
            *letter = u16::from_le_bytes(*pair);
        }
        self.list[self.count] = Entry {
            kind: (KINDS.iter().find(|(own, _)| *own == kind)).map_or(Kind::Unknown, |own| own.1),
            required: number(48) & 1 != 0,
            id,
            first,
            end: last + 1,
            name,
        };
        self.count += 1;
        true
    }
}

/// What both copies must say the same about, and the place of their entries.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Header {
    id: [u8; 16],
    first: u64,
    last: u64,
    at: u64,
    count: usize,
    sum: u32,
}
impl Header {
    fn of(bytes: &[u8; SECTOR], own: u64, other: u64) -> Result<Self, Table> {
        let half = |at| u32::from_le_bytes(*bytes[at..].first_chunk().unwrap());
        let word = |at| u64::from_le_bytes(*bytes[at..].first_chunk().unwrap());
        let covered = bytes.get(..half(12) as usize).ok_or(Table::Damaged)?;
        // The checksum counts as zero in its own sum.
        let blank = (0..).zip(covered).map(|(at, byte)| match at {
            16..20 => 0,
            _ => *byte,
        });
        let id = *bytes[56..].first_chunk().unwrap();
        if covered.len() < 92
            || crc32(blank) != half(16)
            || half(20) != 0
            || word(24) != own
            || word(32) != other
            || id == [0; 16]
        {
            return Err(Table::Damaged);
        }
        let count = half(80) as usize;
        if half(8) != 0x1_0000 || half(84) as usize != ENTRY || !(1..=MAX_PARTS).contains(&count) {
            return Err(Table::Other);
        }
        Ok(Self {
            id,
            first: word(40),
            last: word(48),
            at: word(72),
            count,
            sum: half(88),
        })
    }
}
