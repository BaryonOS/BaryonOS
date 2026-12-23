//! Table v7: metadata in small pages, each with two fixed places on the disk.
//!
//! The root says which place of a page is current; a commit writes the other one.
//! A page carries the random number of its volume, so that a page of an earlier
//! installation never counts. The checksum finds damage and mix-ups. It is not
//! authentication.
use crate::{
    checksum_update, get16, get32, get64, put16, put32, put64, valid_name, Disk, Status, CHUNK,
    CHUNK_SECTORS, COLLECTIONS, FNV_OFFSET, HISTORY, NAME,
};

/// Blocks before the first page: the root, domains 1 to 3 and their room.
pub const META_FIRST: u64 = 896;
/// Sectors of the root that say which place is current, and pages they can name.
pub const PLACE_SECTORS: usize = 15;
pub const PLACE_BYTES: usize = PLACE_SECTORS * 488;
pub const PAGES: u32 = PLACE_BYTES as u32 * 8;
/// Pages that one commit can name in the root.
pub const COMMIT_PAGES: usize = 48;

const HEAD: usize = 24;
const TAIL: usize = 4056;
pub const RECORD: usize = 800;
pub const RECORDS_PER_PAGE: u32 = 5;
const DOCUMENT: usize = 128;
const VERSION: usize = 224;
const _: () = assert!(DOCUMENT + (1 + HISTORY) * VERSION == RECORD);
const RECORDS_END: usize = HEAD + RECORDS_PER_PAGE as usize * RECORD;
const _: () = assert!(RECORDS_END <= TAIL);
/// Content blocks that one free map page describes.
pub const BLOCKS_PER_PAGE: u32 = 32_256;
const _: () = assert!(HEAD + BLOCKS_PER_PAGE as usize / 8 == TAIL);
/// Entries of a map block: block number (4) and check (16).
pub const ENTRIES: usize = 201;
const ENTRY: usize = 20;
const NONE: u32 = u32::MAX;

pub type Block = [u8; CHUNK];
/// The random number of a volume. Zero is no number.
pub type Volume = [u8; 16];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum Kind {
    Records = 1,
    Free = 2,
}

/// Where the parts of one partition are. Everything follows from its size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub documents: u32,
    pub free_pages: u32,
    /// First content block, and the number of them.
    pub content: u64,
    pub blocks: u32,
}

impl Layout {
    /// `None` when the range is too small for one free map page of content.
    pub fn of(sectors: u64) -> Option<Self> {
        // Block numbers have 32 bits: of a larger partition the first 16 TiB are used.
        let total = (sectors / CHUNK_SECTORS).min(u64::from(u32::MAX));
        let documents = (total / 16).clamp(512, 65_535) as u32;
        let records = documents.div_ceil(RECORDS_PER_PAGE);
        let rest = total.checked_sub(META_FIRST + 2 * u64::from(records))?;
        let per_page = u64::from(BLOCKS_PER_PAGE);
        let free_pages = rest.div_ceil(per_page + 2).min(u64::from(PAGES - records)) as u32;
        let content = META_FIRST + 2 * u64::from(records + free_pages);
        let blocks = total
            .checked_sub(content)?
            .min(u64::from(free_pages) * per_page) as u32;
        (blocks >= 512).then_some(Self {
            documents,
            free_pages,
            content,
            blocks,
        })
    }

    pub fn record_pages(&self) -> u32 {
        self.documents.div_ceil(RECORDS_PER_PAGE)
    }

    pub fn pages(&self) -> u32 {
        self.record_pages() + self.free_pages
    }

    /// The first sector of a place of a page.
    pub fn sector(&self, page: u32, second: bool) -> u64 {
        assert!(page < self.pages());
        (META_FIRST + 2 * u64::from(page) + u64::from(second)) * CHUNK_SECTORS
    }

    pub fn kind(&self, page: u32) -> Kind {
        if page < self.record_pages() {
            Kind::Records
        } else {
            Kind::Free
        }
    }
}

/// What the root says about the pages.
pub struct Root {
    pub generation: u64,
    pub volume: Volume,
    /// One bit per page: whether its second place is current.
    pub places: [u8; PLACE_BYTES],
}

impl Root {
    pub fn second(&self, page: u32) -> bool {
        self.places[page as usize / 8] >> (page % 8) & 1 == 1
    }
    pub fn flip(&mut self, page: u32) {
        self.places[page as usize / 8] ^= 1 << (page % 8);
    }
}

fn page_sum(volume: &Volume, page: &Block) -> u64 {
    checksum_update(checksum_update(FNV_OFFSET, volume), &page[..TAIL])
}

/// Complete a page for one commit. `body` is what the caller wrote after the head.
pub fn seal(page: &mut Block, kind: Kind, number: u32, generation: u64, volume: &Volume) -> u64 {
    page[..HEAD].fill(0);
    page[TAIL..].fill(0);
    page[..8].copy_from_slice(b"BRYNPAGE");
    put16(page, 8, kind as u16);
    put32(page, 12, number);
    put64(page, 16, generation);
    let sum = page_sum(volume, page);
    put64(page, TAIL, sum);
    sum
}

/// The generation of an intact page that belongs at this place of this volume.
pub fn check(page: &Block, kind: Kind, number: u32, volume: &Volume) -> Option<u64> {
    let fits = &page[..8] == b"BRYNPAGE"
        && get16(page, 8) == kind as u16
        && page[10..12] == [0; 2]
        && get32(page, 12) == number
        && get64(page, TAIL) == page_sum(volume, page)
        && page[TAIL + 8..].iter().all(|byte| *byte == 0)
        // Behind the last record.
        && (kind != Kind::Records || page[RECORDS_END..TAIL].iter().all(|byte| *byte == 0));
    let generation = get64(page, 16);
    (fits && generation != 0).then_some(generation)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// The page of the newest commit that wrote it.
    Current,
    /// The same, but the other place must be made invalid before the next root. It
    /// holds a broken-off attempt, or it cannot be read and may hold one: once a later
    /// root passes its number, the good page would look like a lost write.
    CurrentUnclean,
    /// The current place is damaged, or the drive lost its last write. The page
    /// comes from the other place, and the last change to it may be missing.
    Recovered,
}

enum Place {
    Good(u64),
    Unclean,
    Damaged,
}

/// Read a page. Both places are read, because an old page in the current place is
/// intact too: then the drive confirmed a write and lost it. `spare` ends with the
/// other place.
pub fn load(
    disk: &mut impl Disk,
    layout: &Layout,
    root: &Root,
    number: u32,
    page: &mut Block,
    spare: &mut Block,
) -> Result<Found, Status> {
    let kind = layout.kind(number);
    let second = root.second(number);
    let mut read = |second, out: &mut Block| match disk.read_run(layout.sector(number, second), out)
    {
        Ok(()) => Ok(match check(out, kind, number, &root.volume) {
            Some(generation) if generation <= root.generation => Place::Good(generation),
            Some(_) => Place::Unclean,
            None => Place::Damaged,
        }),
        // Only this place cannot be read; the other one may still be good.
        Err(Status::Io) => Ok(Place::Unclean),
        Err(error) => Err(error),
    };
    let current = read(second, page)?;
    let other = read(!second, spare)?;
    match (current, other) {
        (Place::Good(current), Place::Good(other)) if other <= current => Ok(Found::Current),
        (_, Place::Good(_)) => {
            core::mem::swap(page, spare);
            Ok(Found::Recovered)
        }
        (Place::Good(_), Place::Damaged) => Ok(Found::Current),
        (Place::Good(_), Place::Unclean) => Ok(Found::CurrentUnclean),
        _ => Err(Status::Corrupt),
    }
}

/// What a record is. Only an ordinary one is shown to anybody.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Ordinary,
    Uploading,
    Removing,
}

/// One version: its content hangs under one map block. The fields for encryption are
/// zero in v7, and a record with another value in them is refused.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Version {
    pub revision: u64,
    pub length: u64,
    /// Smaller than `length` only while a hidden record is filled or removed.
    pub remaining: u64,
    pub content_sum: u64,
    pub origin: u64,
    pub name: [u8; NAME],
    pub name_length: usize,
    /// The top map block and the checksum of its bytes.
    pub top: u32,
    pub check: u64,
}

/// Levels of map blocks above a content of `length` bytes. `None`: too long.
pub fn depth(length: u64) -> Option<u8> {
    let mut reach = CHUNK as u64;
    if length == 0 {
        return Some(0);
    }
    for depth in 1..=3 {
        reach *= ENTRIES as u64;
        if length <= reach {
            return Some(depth);
        }
    }
    None
}

impl Version {
    fn encode(&self, out: &mut [u8]) {
        out.fill(0);
        if self.revision == 0 {
            return;
        }
        put64(out, 0, self.revision);
        put64(out, 8, self.length);
        put64(out, 16, self.remaining);
        put64(out, 24, self.content_sum);
        put64(out, 32, self.origin);
        out[40..72].copy_from_slice(&self.name);
        put32(out, 72, self.top);
        put64(out, 76, self.check);
        out[92] = self.name_length as u8;
        out[93] = depth(self.length).unwrap_or(0);
    }

    fn decode(bytes: &[u8], blocks: u32) -> Result<Self, Status> {
        if bytes.iter().all(|byte| *byte == 0) {
            return Ok(Self::default());
        }
        let mut version = Self {
            revision: get64(bytes, 0),
            length: get64(bytes, 8),
            remaining: get64(bytes, 16),
            content_sum: get64(bytes, 24),
            origin: get64(bytes, 32),
            name: [0; NAME],
            name_length: usize::from(bytes[92]),
            top: get32(bytes, 72),
            check: get64(bytes, 76),
        };
        version.name.copy_from_slice(&bytes[40..72]);
        let empty = version.length == 0;
        let ok = version.revision != 0
            && version.remaining <= version.length
            && depth(version.length) == Some(bytes[93])
            && version.name_length <= NAME
            && valid_name(&version.name[..version.name_length])
            && version.name[version.name_length..].iter().all(|b| *b == 0)
            && if empty {
                version.top == 0 && version.check == 0
            } else {
                version.top < blocks
            }
            // The rest of the check, the algorithm, the key reference, the wrapped
            // key and the room behind them.
            && bytes[84..92].iter().chain(&bytes[94..VERSION]).all(|b| *b == 0);
        if ok {
            Ok(version)
        } else {
            Err(Status::Corrupt)
        }
    }
}

/// A document, or the hidden record of an upload or a removal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Record {
    pub revision: u64,
    pub request_id: u64,
    pub created: u64,
    pub modified: u64,
    pub origin_revision: u64,
    pub origin_created: u64,
    pub origin_modified: u64,
    pub tags: u32,
    pub kind: u16,
    pub present: bool,
    pub collection: u8,
    pub installed: u8,
    pub state: State,
    pub history_count: usize,
    pub current: Version,
    /// Newest first.
    pub history: [Version; HISTORY],
}

impl Record {
    pub fn used(&self) -> bool {
        self.revision != 0
    }

    /// Every version this record holds, current first.
    pub fn versions(&self) -> impl Iterator<Item = &Version> {
        core::iter::once(&self.current)
            .filter(|_| self.present)
            .chain(&self.history[..self.history_count])
    }

    pub fn encode(&self, out: &mut [u8]) {
        assert!(out.len() == RECORD);
        out.fill(0);
        if !self.used() {
            return;
        }
        let words = [
            self.revision,
            self.request_id,
            self.created,
            self.modified,
            self.origin_revision,
            self.origin_created,
            self.origin_modified,
        ];
        for (index, word) in words.into_iter().enumerate() {
            put64(out, index * 8, word);
        }
        // 56..64 is the owner, zero in v7.
        put32(out, 64, self.tags);
        put16(out, 68, self.kind);
        out[70] = u8::from(self.present);
        out[71] = self.collection;
        out[72] = self.installed;
        out[73] = self.state as u8;
        out[74] = self.history_count as u8;
        let versions = core::iter::once(&self.current).chain(&self.history);
        for (version, out) in versions.zip(out[DOCUMENT..].as_chunks_mut::<VERSION>().0) {
            version.encode(out);
        }
    }

    /// `clock` is the generation of the root: nothing on the disk is newer.
    pub fn decode(bytes: &[u8], clock: u64, blocks: u32) -> Result<Self, Status> {
        assert!(bytes.len() == RECORD);
        if bytes.iter().all(|byte| *byte == 0) {
            return Ok(Self::default());
        }
        let version = |index: usize| {
            let at = DOCUMENT + index * VERSION;
            Version::decode(&bytes[at..at + VERSION], blocks)
        };
        let mut record = Self {
            revision: get64(bytes, 0),
            request_id: get64(bytes, 8),
            created: get64(bytes, 16),
            modified: get64(bytes, 24),
            origin_revision: get64(bytes, 32),
            origin_created: get64(bytes, 40),
            origin_modified: get64(bytes, 48),
            tags: get32(bytes, 64),
            kind: get16(bytes, 68),
            present: bytes[70] == 1,
            collection: bytes[71],
            installed: bytes[72],
            state: match bytes[73] {
                0 => State::Ordinary,
                1 => State::Uploading,
                2 => State::Removing,
                _ => return Err(Status::Corrupt),
            },
            history_count: usize::from(bytes[74]),
            current: version(0)?,
            history: [Version::default(); HISTORY],
        };
        for (index, history) in record.history.iter_mut().enumerate() {
            *history = version(index + 1)?;
        }
        let zero = |range: core::ops::Range<usize>| bytes[range].iter().all(|b| *b == 0);
        if bytes[70] > 1 || !zero(56..64) || !zero(75..DOCUMENT) || !record.valid(clock) {
            return Err(Status::Corrupt);
        }
        Ok(record)
    }

    fn valid(&self, clock: u64) -> bool {
        // An installation of `n` versions raises the revision by `n` in one commit.
        let excess = u64::from(self.installed.saturating_sub(1));
        let mut ok = self.revision != 0
            && self.revision <= clock.saturating_add(excess)
            && self.request_id != 0
            && self.created != 0
            && self.created <= self.modified
            && self.modified <= clock
            && usize::from(self.collection) <= COLLECTIONS
            && self.history_count <= HISTORY;
        if !self.present {
            ok &= self.current == Version::default()
                && (self.collection, self.tags, self.kind) == (0, 0, 0);
        }
        // Each version is older than the one before it.
        let mut newest = Some(self.revision);
        if self.present {
            ok &= self.current.revision != 0 && self.current.revision <= self.revision;
            newest = self.current.revision.checked_sub(1);
        }
        for (index, version) in self.history.iter().enumerate() {
            if index < self.history_count {
                ok &= version.revision != 0 && newest.is_some_and(|n| version.revision <= n);
                newest = version.revision.checked_sub(1);
            } else {
                ok &= *version == Version::default();
            }
        }
        // Only a hidden record may hold a part of a content.
        ok && (self.state != State::Ordinary || self.versions().all(|v| v.remaining == v.length))
    }
}

/// The bytes of a record in its page.
pub fn record_at(document: u32) -> (u32, core::ops::Range<usize>) {
    let at = HEAD + (document % RECORDS_PER_PAGE) as usize * RECORD;
    (document / RECORDS_PER_PAGE, at..at + RECORD)
}

/// One bit per content block of a free map page: 1 is in use.
pub fn in_use(page: &Block, block: u32) -> bool {
    let bit = block % BLOCKS_PER_PAGE;
    page[HEAD + bit as usize / 8] >> (bit % 8) & 1 == 1
}
pub fn mark(page: &mut Block, block: u32, used: bool) {
    let bit = block % BLOCKS_PER_PAGE;
    let byte = &mut page[HEAD + bit as usize / 8];
    *byte = *byte & !(1 << (bit % 8)) | u8::from(used) << (bit % 8);
}

/// An entry of a map block: the block below it and the checksum of its bytes.
pub fn map_entry(map: &Block, index: usize, blocks: u32) -> Result<Option<(u32, u64)>, Status> {
    let bytes = &map[index * ENTRY..(index + 1) * ENTRY];
    let (block, sum) = (get32(bytes, 0), get64(bytes, 4));
    if bytes[12..] != [0; 8] || (block != NONE && block >= blocks) || (block == NONE && sum != 0) {
        return Err(Status::Corrupt);
    }
    Ok((block != NONE).then_some((block, sum)))
}
pub fn put_map_entry(map: &mut Block, index: usize, block: u32, sum: u64) {
    let bytes = &mut map[index * ENTRY..(index + 1) * ENTRY];
    bytes.fill(0);
    put32(bytes, 0, block);
    put64(bytes, 4, sum);
}
/// Whether the bytes behind the last entry are zero.
pub fn map_ends(map: &Block) -> bool {
    map[ENTRIES * ENTRY..].iter().all(|byte| *byte == 0)
}
pub fn empty_map(map: &mut Block) {
    map.fill(0);
    for index in 0..ENTRIES {
        put_map_entry(map, index, NONE, 0);
    }
}
/// The checksum of a map or content block. The volume number keeps out a map block of
/// an earlier installation.
pub fn block_sum(volume: &Volume, block: &[u8]) -> u64 {
    checksum_update(checksum_update(FNV_OFFSET, volume), block)
}
