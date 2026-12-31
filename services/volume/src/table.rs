//! Volume table v2 (S06) and fail-closed recovery.
//!
//! Generation `g` is always written to slot `g % 2`. Every table sector ends
//! with the table generation, an attempt digest (FNV-64 over the payload of
//! all sectors of that copy) and an FNV-64 over slot, sector index and the
//! first 504 bytes. A torn write is visible per sector, and sectors of two
//! different write attempts for the same generation never form one copy. Recovery may
//! only pick the newest completely valid copy when the other copy is either
//! the previous generation or an interrupted attempt at the next generation.
//!
//! v2 adds per-domain collections, object metadata (kind, tags, logical
//! created/modified stamps from a per-domain clock) and a two-deep version
//! history per object that makes earlier content, and deleted objects,
//! restorable.
//!
//! v4 adds domain 2 (no collections, private chunk pool). Its entries live
//! in a per-slot extension of `EXTENSION_SECTORS` that belongs to the copy:
//! logical sector indices `TABLE_SECTORS..` share the copy's generation,
//! attempt digest and sector checksum binding. A v2/v3 copy never reads it.
//!
//! v5 adds domain 3 in the same way: its own pool and a second extension,
//! whose logical indices follow those of the first.
use crate::page::{Change, Layout, Root, META_FIRST};
use crate::{
    checksum_update, chunks_for, domain_of, get16, get32, get64, pool, put16, put32, put64, quota,
    valid_name, Disk, Status, ALL_CHUNKS, CHUNK, CHUNKS, CHUNK_SECTORS, COLLECTIONS, DATA_START,
    DOMAINS, EXTENSION_SECTORS, EXTENSION_START, FNV_OFFSET, HISTORY, LEGACY_DOMAINS,
    LEGACY_OBJECTS, MAX_CHUNKS, MAX_LENGTH, NAME, NO_CHUNK, OBJECTS, PER_DOMAIN, PROJECT_DOMAIN,
    PROJECT_EXTENSION_START, QUOTA, SECTOR, SYSTEM_DOMAIN, TABLE_SECTORS, V4_CHUNKS,
    VOLUME_SECTORS, VOLUME_SECTORS_V5,
};

pub const MAGIC: &[u8; 8] = b"NOSVOL02";
const FORMAT_MARKER_MAGIC: &[u8; 8] = b"NOSFMT02";
const FORMAT_MARKER_VERSION: u16 = 1;
/// Base table version; also the version the format marker records (it means
/// "claimed by the NOSVOL writer", whatever table version follows).
pub const VERSION: u16 = 2;
/// Table v3 (S09-L2-PROVENANCE): v2 plus immutable provenance in bytes v2
/// requires to be zero. Written only from the first INSTALL commit on.
pub const VERSION_V3: u16 = 3;
/// Table v4: v3 plus domain 2 in the extension and its clock in the header.
/// Written only from the first commit that changes a domain-2 object on;
/// sticky like v3. A v2/v3 reader refuses it (unknown version).
pub const VERSION_V4: u16 = 4;
/// Table v5: v4 plus domain 3 in a second extension and its clock in the
/// header. Written only from the first commit that changes a domain-3 object
/// on; sticky. A v2 to v4 reader refuses it (unknown version).
pub const VERSION_V5: u16 = 5;
/// Table v7: the documents of domain 0 are in pages behind the table, and the sectors
/// that held them say which place of each page is current (`crate::page`). There is no
/// way from v2 to v5: a range that is large enough for v7 is v7 from its first commit.
///
/// Every later version keeps the first sector as it is here: the version at byte 8, the
/// generation in the trailer and the checksum at byte 504. Only then does an older system
/// answer `Newer`; with another seal it takes the volume for a damaged one.
pub const VERSION_V7: u16 = 7;
const MAGIC_V7: &[u8; 8] = b"BRYNVOL7";
pub const VERSION_BYTES: usize = 216;
pub const COLLECTION_BYTES: usize = 56;
pub const TABLE_SECTORS_USIZE: usize = TABLE_SECTORS as usize;
const TRAILER: usize = 488;
const HEAD: usize = 64;
/// v3 header: one collection `origin_revision` per collection slot, right
/// after the clocks of domains 0 and 1.
const COLLECTION_ORIGINS: usize = CLOCKS + 8 * LEGACY_DOMAINS;
const COLLECTION_ORIGINS_END: usize = COLLECTION_ORIGINS + 8 * LEGACY_DOMAINS * COLLECTIONS;
/// v4 header: domain 2's clock, after the v3 collection origins.
const SYSTEM_CLOCK: usize = COLLECTION_ORIGINS_END;
const SYSTEM_CLOCK_END: usize = SYSTEM_CLOCK + 8;
/// v5 header: domain 3's clock, after domain 2's.
const PROJECT_CLOCK: usize = SYSTEM_CLOCK_END;
const PROJECT_CLOCK_END: usize = PROJECT_CLOCK + 8;
/// v7 header: volume number, size, pages in use and whether a repair runs. The rest is zero, with room for the
/// keys of signing in.
const ROOT: usize = PROJECT_CLOCK_END;
const ROOT_END: usize = ROOT + 36;
/// The sectors of domain 0's entries, which hold the root of the pages in v7.
const ROOT_SECTORS: core::ops::RangeInclusive<u64> = 2..=17;
/// v3 head sector: `installed`, three object origins, current version origin.
const INSTALLED: usize = HEAD + VERSION_BYTES;
const OBJECT_ORIGINS: usize = INSTALLED + 8;
const HEAD_END: usize = OBJECT_ORIGINS + 32;
/// v3 history sector: one origin per history version after the records.
const HISTORY_ORIGINS: usize = HISTORY * VERSION_BYTES;
const HISTORY_END: usize = HISTORY_ORIGINS + 8 * HISTORY;

/// One immutable content + name snapshot of an object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Version {
    /// Object revision at which this snapshot was created (write/restore).
    pub revision: u64,
    pub length: usize,
    pub chunk_count: usize,
    pub name_length: usize,
    pub name: [u8; NAME],
    pub content_sum: u64,
    pub chunks: [u16; MAX_CHUNKS],
    pub sums: [u64; MAX_CHUNKS],
    /// v3: recorded source revision of this content (0 = none). Immutable
    /// provenance, moved with the version, never a live revision.
    pub origin: u64,
}

impl Version {
    pub const EMPTY: Self = Self {
        revision: 0,
        length: 0,
        chunk_count: 0,
        name_length: 0,
        name: [0; NAME],
        content_sum: 0,
        chunks: [NO_CHUNK; MAX_CHUNKS],
        sums: [0; MAX_CHUNKS],
        origin: 0,
    };

    pub fn name(&self) -> &[u8] {
        &self.name[..self.name_length]
    }

    pub fn chunks(&self) -> &[u16] {
        &self.chunks[..self.chunk_count]
    }

    fn encode(&self, out: &mut [u8]) {
        put64(out, 0, self.revision);
        put32(out, 8, self.length as u32);
        put16(out, 12, self.chunk_count as u16);
        out[14] = self.name_length as u8;
        put64(out, 16, self.content_sum);
        out[24..56].copy_from_slice(&self.name);
        for (index, chunk) in self.chunks.iter().enumerate() {
            put16(out, 56 + index * 2, *chunk);
        }
        for (index, sum) in self.sums.iter().enumerate() {
            put64(out, 88 + index * 8, *sum);
        }
    }

    fn decode(bytes: &[u8]) -> Result<Self, Status> {
        let mut version = Self {
            revision: get64(bytes, 0),
            length: get32(bytes, 8) as usize,
            chunk_count: usize::from(get16(bytes, 12)),
            name_length: usize::from(bytes[14]),
            name: [0; NAME],
            content_sum: get64(bytes, 16),
            chunks: [NO_CHUNK; MAX_CHUNKS],
            sums: [0; MAX_CHUNKS],
            origin: 0,
        };
        version.name.copy_from_slice(&bytes[24..56]);
        for index in 0..MAX_CHUNKS {
            version.chunks[index] = get16(bytes, 56 + index * 2);
            version.sums[index] = get64(bytes, 88 + index * 8);
        }
        if bytes[15] != 0 || version.chunk_count > MAX_CHUNKS || version.name_length > NAME {
            return Err(Status::Corrupt);
        }
        let canonical = version.name[version.name_length..]
            .iter()
            .all(|byte| *byte == 0)
            && version.chunks[version.chunk_count..]
                .iter()
                .all(|chunk| *chunk == NO_CHUNK)
            && version.sums[version.chunk_count..]
                .iter()
                .all(|sum| *sum == 0)
            && version
                .chunks()
                .iter()
                .all(|chunk| usize::from(*chunk) < ALL_CHUNKS);
        let shape = if version.revision == 0 {
            version == Self::EMPTY
        } else {
            valid_name(version.name())
                && version.length <= MAX_LENGTH
                && version.chunk_count == chunks_for(version.length)
        };
        if canonical && shape {
            Ok(version)
        } else {
            Err(Status::Corrupt)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Object revision; increments on every mutation of this object.
    pub revision: u64,
    /// Request that produced this revision; lets a client resolve an earlier
    /// Unknown outcome by reading state instead of replaying a write.
    pub request_id: u64,
    /// Logical time: the owning domain's clock at creation / last mutation.
    pub created: u64,
    pub modified: u64,
    pub tags: u32,
    pub kind: u16,
    pub present: bool,
    /// 0 = no collection, 1..=COLLECTIONS within the owning domain.
    pub collection: u8,
    pub history_count: usize,
    pub current: Version,
    /// Newest first. Deleting moves `current` here, so deletes are undoable.
    pub history: [Version; HISTORY],
    /// v3: number of versions the INSTALL that created this slot wrote
    /// (0 = never installed). Never cleared: it is the durable clock bound
    /// of rule R, not a provenance claim.
    pub installed: u8,
    /// v3: recorded source object revision and stamps (0 = none). Zeroed
    /// when the installed incarnation ends (PURGE of an absent entry, or a
    /// COMMIT that re-creates it); never fed into `touch`, CAS or quota.
    pub origin_revision: u64,
    pub origin_created: u64,
    pub origin_modified: u64,
}

impl Entry {
    pub const EMPTY: Self = Self {
        revision: 0,
        request_id: 0,
        created: 0,
        modified: 0,
        tags: 0,
        kind: 0,
        present: false,
        collection: 0,
        history_count: 0,
        current: Version::EMPTY,
        history: [Version::EMPTY; HISTORY],
        installed: 0,
        origin_revision: 0,
        origin_created: 0,
        origin_modified: 0,
    };

    /// Rule R: INSTALL of `n` versions raises the revision by `n` in one
    /// commit, so the v2 bound `revision <= clock` relaxes by `n - 1`.
    pub fn excess(&self) -> u64 {
        u64::from(self.installed.saturating_sub(1))
    }

    /// Drop the object provenance when the installed incarnation ends.
    pub fn end_incarnation(&mut self) {
        self.origin_revision = 0;
        self.origin_created = 0;
        self.origin_modified = 0;
    }

    pub fn name(&self) -> &[u8] {
        self.current.name()
    }
    pub fn length(&self) -> usize {
        self.current.length
    }

    /// Every version this object retains, current first.
    pub fn versions(&self) -> impl Iterator<Item = &Version> {
        core::iter::once(&self.current)
            .filter(move |_| self.present)
            .chain(self.history[..self.history_count].iter())
    }

    /// Unique chunks retained by this object (versions may share chunks).
    pub fn chunk_usage(&self) -> usize {
        let mut seen = [false; ALL_CHUNKS];
        let mut count = 0;
        for version in self.versions() {
            for chunk in version.chunks() {
                let chunk = usize::from(*chunk);
                if !seen[chunk] {
                    seen[chunk] = true;
                    count += 1;
                }
            }
        }
        count
    }

    pub fn references(&self, chunk: u16) -> bool {
        self.versions()
            .any(|version| version.chunks().contains(&chunk))
    }

    /// Push the current snapshot onto the history, dropping the oldest.
    pub fn push_history(&mut self) {
        if self.present {
            for index in (1..HISTORY).rev() {
                self.history[index] = self.history[index - 1];
            }
            self.history[0] = self.current;
            self.history_count = core::cmp::min(self.history_count + 1, HISTORY);
        }
    }

    /// Remove history version `slot` (< history_count), keeping the order of
    /// the others, and return it.
    pub fn take_history(&mut self, slot: usize) -> Version {
        assert!(slot < self.history_count);
        let taken = self.history[slot];
        for index in slot..HISTORY - 1 {
            self.history[index] = self.history[index + 1];
        }
        self.history_count -= 1;
        self.history[self.history_count..].fill(Version::EMPTY);
        taken
    }

    fn encode_head(&self, out: &mut [u8]) {
        put64(out, 0, self.revision);
        put64(out, 8, self.request_id);
        put64(out, 16, self.created);
        put64(out, 24, self.modified);
        put32(out, 32, self.tags);
        put16(out, 36, self.kind);
        out[38] = u8::from(self.present);
        out[39] = self.collection;
        out[40] = self.history_count as u8;
        self.current.encode(&mut out[HEAD..HEAD + VERSION_BYTES]);
        // All zero unless installed, so a v2 copy stays byte-identical.
        out[INSTALLED] = self.installed;
        put64(out, OBJECT_ORIGINS, self.origin_revision);
        put64(out, OBJECT_ORIGINS + 8, self.origin_created);
        put64(out, OBJECT_ORIGINS + 16, self.origin_modified);
        put64(out, OBJECT_ORIGINS + 24, self.current.origin);
    }

    fn encode_history(&self, out: &mut [u8]) {
        for (index, version) in self.history.iter().enumerate() {
            version.encode(&mut out[index * VERSION_BYTES..(index + 1) * VERSION_BYTES]);
            put64(out, HISTORY_ORIGINS + 8 * index, version.origin);
        }
    }

    /// `v3`: the header of this copy says version 3. In a version-2 copy every
    /// byte after the current version (v3 fields included) must be zero.
    fn decode_head(&mut self, bytes: &[u8], generation: u64, v3: bool) -> Result<(), Status> {
        self.revision = get64(bytes, 0);
        self.request_id = get64(bytes, 8);
        self.created = get64(bytes, 16);
        self.modified = get64(bytes, 24);
        self.tags = get32(bytes, 32);
        self.kind = get16(bytes, 36);
        self.present = match bytes[38] {
            0 => false,
            1 => true,
            _ => return Err(Status::Corrupt),
        };
        self.collection = bytes[39];
        self.history_count = usize::from(bytes[40]);
        self.current = Version::decode(&bytes[HEAD..HEAD + VERSION_BYTES])?;
        self.installed = bytes[INSTALLED];
        self.origin_revision = get64(bytes, OBJECT_ORIGINS);
        self.origin_created = get64(bytes, OBJECT_ORIGINS + 8);
        self.origin_modified = get64(bytes, OBJECT_ORIGINS + 16);
        self.current.origin = get64(bytes, OBJECT_ORIGINS + 24);
        let reserved = if v3 { HEAD_END } else { INSTALLED };
        if bytes[41..HEAD].iter().any(|byte| *byte != 0)
            || bytes[INSTALLED + 1..OBJECT_ORIGINS]
                .iter()
                .any(|byte| *byte != 0)
            || bytes[reserved..TRAILER].iter().any(|byte| *byte != 0)
            || self.history_count > HISTORY
            || usize::from(self.collection) > COLLECTIONS
            || self.revision > generation.saturating_add(self.excess())
            || self.modified > generation
            || self.created > self.modified
        {
            return Err(Status::Corrupt);
        }
        Ok(())
    }

    fn decode_history(&mut self, bytes: &[u8], v3: bool) -> Result<(), Status> {
        let reserved = if v3 { HISTORY_END } else { HISTORY_ORIGINS };
        if bytes[reserved..TRAILER].iter().any(|byte| *byte != 0) {
            return Err(Status::Corrupt);
        }
        for index in 0..HISTORY {
            self.history[index] =
                Version::decode(&bytes[index * VERSION_BYTES..(index + 1) * VERSION_BYTES])?;
            self.history[index].origin = get64(bytes, HISTORY_ORIGINS + 8 * index);
        }
        Ok(())
    }

    /// Per-object invariants that need both sectors.
    fn validate(&self) -> bool {
        if self.revision == 0 {
            return *self == Self::EMPTY;
        }
        let mut ok = self.request_id != 0 && self.created != 0 && self.modified != 0;
        if self.present {
            ok &= self.current.revision != 0 && self.current.revision <= self.revision;
        } else {
            ok &= self.current == Version::EMPTY
                && self.collection == 0
                && self.tags == 0
                && self.kind == 0;
        }
        // Revisions come from untrusted disk bytes: u64::MAX fails closed.
        let mut newer = if self.present {
            self.current.revision
        } else {
            match self.revision.checked_add(1) {
                Some(bound) => bound,
                None => return false,
            }
        };
        for (index, version) in self.history.iter().enumerate() {
            if index < self.history_count {
                ok &= version.revision != 0 && version.revision < newer;
                newer = version.revision;
            } else {
                ok &= *version == Version::EMPTY;
            }
        }
        ok &= self.validate_provenance();
        // Versions of one object may share a chunk only at the same position
        // with the same checksum (a restore re-references, never rewrites).
        let mut positions = [(u8::MAX, 0u64); ALL_CHUNKS];
        for version in self.versions() {
            for (position, chunk) in version.chunks().iter().enumerate() {
                let slot = &mut positions[usize::from(*chunk)];
                let sum = version.sums[position];
                if slot.0 == u8::MAX {
                    *slot = (position as u8, sum);
                } else if *slot != (position as u8, sum) {
                    ok = false;
                }
            }
        }
        ok
    }

    /// v3 invariants 2-4 (S09-L2-PROVENANCE 2.1). Empty versions carry no
    /// origin: `validate` compares them with `Version::EMPTY` in full.
    fn validate_provenance(&self) -> bool {
        let mut origins = [0u64; HISTORY + 1];
        origins[0] = self.current.origin;
        for (index, version) in self.history.iter().enumerate() {
            origins[index + 1] = version.origin;
        }
        let object = [
            self.origin_revision,
            self.origin_created,
            self.origin_modified,
        ];
        if self.installed == 0 {
            return object.iter().chain(&origins).all(|origin| *origin == 0);
        }
        let mut ok = usize::from(self.installed) <= HISTORY + 1
            && self.revision >= u64::from(self.installed)
            && (self.origin_revision == 0) == (self.origin_created == 0)
            && if self.origin_revision == 0 {
                self.origin_modified == 0
            } else {
                self.origin_created <= self.origin_modified
            };
        for (index, origin) in origins.iter().enumerate() {
            if *origin != 0 {
                ok &= origins[..index].iter().all(|other| other != origin)
                    && (self.origin_revision == 0 || *origin <= self.origin_revision);
            }
        }
        ok
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Collection {
    pub revision: u64,
    pub request_id: u64,
    pub present: bool,
    pub name_length: usize,
    pub name: [u8; NAME],
    /// v3: recorded source collection revision (0 = none); stored in the
    /// header sector, zeroed when the collection is deleted.
    pub origin_revision: u64,
}

impl Collection {
    pub const EMPTY: Self = Self {
        revision: 0,
        request_id: 0,
        present: false,
        name_length: 0,
        name: [0; NAME],
        origin_revision: 0,
    };

    pub fn name(&self) -> &[u8] {
        &self.name[..self.name_length]
    }

    fn encode(&self, out: &mut [u8]) {
        put64(out, 0, self.revision);
        put64(out, 8, self.request_id);
        out[16] = self.name_length as u8;
        out[17] = u8::from(self.present);
        out[24..56].copy_from_slice(&self.name);
    }

    fn decode(bytes: &[u8], generation: u64) -> Result<Self, Status> {
        let mut collection = Self {
            revision: get64(bytes, 0),
            request_id: get64(bytes, 8),
            present: false,
            name_length: usize::from(bytes[16]),
            name: [0; NAME],
            origin_revision: 0,
        };
        collection.name.copy_from_slice(&bytes[24..56]);
        collection.present = match bytes[17] {
            0 => false,
            1 => true,
            _ => return Err(Status::Corrupt),
        };
        let ok = bytes[18..24].iter().all(|byte| *byte == 0)
            && collection.revision <= generation
            && (collection.revision == 0) == (collection.request_id == 0)
            && collection.name_length <= NAME
            && collection.name[collection.name_length..]
                .iter()
                .all(|byte| *byte == 0)
            && if collection.present {
                collection.revision != 0 && valid_name(collection.name())
            } else {
                collection.name_length == 0
            };
        if ok {
            Ok(collection)
        } else {
            Err(Status::Corrupt)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Table {
    /// Table version of this copy, `VERSION` (2) to `VERSION_V5` (5).
    /// Sticky: no later copy has a lower version.
    pub format: u16,
    pub generation: u64,
    pub request_id: u64,
    /// Per-domain logical clock: the number of commits made by that domain.
    /// Object `created`/`modified` stamps use the owning domain's clock, so
    /// one domain cannot count another domain's commits. Every commit comes
    /// from exactly one domain, hence the clocks sum to `generation`. Domain
    /// 2's clock is zero below v4, domain 3's below v5.
    pub clocks: [u64; DOMAINS],
    /// Domain 2's entries are empty below v4, domain 3's below v5.
    pub entries: [Entry; OBJECTS],
    /// `domain * COLLECTIONS + (index - 1)`, domains 0 and 1 only.
    pub collections: [Collection; LEGACY_DOMAINS * COLLECTIONS],
    /// v7 only, else `Root::EMPTY`. The entries of domain 0 are then empty.
    pub root: Root,
}

/// Header offset of the per-domain clocks (one u64 per domain).
const CLOCKS: usize = 40;

/// The table one commit publishes: its generation, request and domain
/// clocks plus the replacement objects and collections.
#[derive(Clone, Copy)]
pub struct Next<'a> {
    pub format: u16,
    pub generation: u64,
    pub request_id: u64,
    pub clocks: [u64; DOMAINS],
    pub objects: &'a [(usize, Entry)],
    pub collections: &'a [Collection; LEGACY_DOMAINS * COLLECTIONS],
    /// v7: the pages that this commit wrote.
    pub change: Option<&'a Change>,
}

impl Default for Table {
    fn default() -> Self {
        Self::EMPTY
    }
}

/// Logical sector layout: 0 header, 1 collections, then per object `2 + 2o`
/// (head + current version) and `3 + 2o` (history). The indices of domains 2
/// and 3 (`TABLE_SECTORS..`) map to the slot's extensions, see [`address`].
pub const fn object_sectors(object: usize) -> (u64, u64) {
    (2 + 2 * object as u64, 3 + 2 * object as u64)
}

/// Logical sectors of one copy in table version `format`.
pub const fn copy_sectors(format: u16) -> u64 {
    match format {
        VERSION_V4 => TABLE_SECTORS + EXTENSION_SECTORS,
        VERSION_V5 | VERSION_V7 => TABLE_SECTORS + 2 * EXTENSION_SECTORS,
        _ => TABLE_SECTORS,
    }
}

/// Volume sector of logical sector `index` of the copy in `slot`.
pub const fn address(slot: u64, index: u64) -> u64 {
    if index < TABLE_SECTORS {
        slot * TABLE_SECTORS + index
    } else if index < TABLE_SECTORS + EXTENSION_SECTORS {
        EXTENSION_START + slot * EXTENSION_SECTORS + (index - TABLE_SECTORS)
    } else {
        PROJECT_EXTENSION_START
            + slot * EXTENSION_SECTORS
            + (index - TABLE_SECTORS - EXTENSION_SECTORS)
    }
}

/// Block, counted from `DATA_START`, where the base sectors of copy 1 of a v7 table begin.
/// At their older place both copies had sectors in one 4096-byte block of the disk, and a
/// drive may rewrite such a block as a whole.
const COPY_ONE: u64 = 512;
/// Blocks, counted from `DATA_START`, that no v7 volume uses: reserved for the system
/// records of accounts (#1765). They may hold anything, so write them before reading them.
pub const RESERVED_BLOCKS: [core::ops::Range<u64>; 2] = [480..512, 517..META_FIRST];
/// The volume begins at this sector of a partition, which begins on a whole MiB.
const VOLUME_FIRST: u64 = 4;
const _: () = {
    assert!((VOLUME_FIRST + address_v7(1, 0)).is_multiple_of(CHUNK_SECTORS));
    assert!((VOLUME_FIRST + address_v7(0, TABLE_SECTORS)).is_multiple_of(CHUNK_SECTORS));
    assert!(EXTENSION_SECTORS.is_multiple_of(CHUNK_SECTORS));
    // The table takes nothing of the reserved blocks, and they end at the fixed number.
    let [before, after] = RESERVED_BLOCKS;
    assert!(VOLUME_SECTORS_V5 <= DATA_START + before.start * CHUNK_SECTORS);
    assert!(address_v7(1, 0) >= DATA_START + before.end * CHUNK_SECTORS);
    assert!(address_v7(1, TABLE_SECTORS - 1) < DATA_START + after.start * CHUNK_SECTORS);
    assert!(after.end == 896);
};

/// `address` of a v7 table. Copy 0 stays where every version looks for it.
pub const fn address_v7(slot: u64, index: u64) -> u64 {
    if slot == 1 && index < TABLE_SECTORS {
        DATA_START + COPY_ONE * CHUNK_SECTORS + index
    } else {
        address(slot, index)
    }
}

/// Object and chunk counts a header records: the legacy values below v4,
/// so v2/v3 copies stay byte-identical, and the extended geometry in v4 and
/// v5, so a header describes the copy it heads. `QUOTA` (domains 0 and 1) is
/// recorded unchanged in every version; the others are bounded by their pool.
const fn geometry(format: u16) -> (usize, usize) {
    match format {
        VERSION_V4 => (LEGACY_OBJECTS + PER_DOMAIN, V4_CHUNKS),
        VERSION_V5 | VERSION_V7 => (OBJECTS, ALL_CHUNKS),
        _ => (LEGACY_OBJECTS, CHUNKS),
    }
}

const fn magic(format: u16) -> &'static [u8; 8] {
    match format {
        VERSION_V7 => MAGIC_V7,
        _ => MAGIC,
    }
}

/// Lowest table version that can hold a commit of `domain`: the first commit
/// of domain 2 or 3 upgrades the volume.
pub const fn version_for(domain: usize) -> u16 {
    match domain {
        SYSTEM_DOMAIN => VERSION_V4,
        PROJECT_DOMAIN => VERSION_V5,
        _ => VERSION,
    }
}

/// The empty table is 34 KiB, so a program should hold it once.
pub(crate) static EMPTY_TABLE: Table = Table::EMPTY;

impl Table {
    /// An all-zero volume is the empty generation-0 state; nothing is formatted.
    pub const EMPTY: Self = Self {
        format: VERSION,
        generation: 0,
        request_id: 0,
        clocks: [0; DOMAINS],
        entries: [Entry::EMPTY; OBJECTS],
        collections: [Collection::EMPTY; LEGACY_DOMAINS * COLLECTIONS],
        root: Root::EMPTY,
    };

    pub const fn slot(generation: u64) -> u64 {
        generation % 2
    }

    /// Collection `index` of domain 0 or 1 (the others have none; `wire`
    /// refuses every collection selector of domains 2 and 3).
    pub fn collection(&self, domain: usize, index: usize) -> &Collection {
        &self.collections[domain * COLLECTIONS + index - 1]
    }

    pub fn domain_chunks(&self, domain: usize) -> usize {
        self.entries[domain * PER_DOMAIN..(domain + 1) * PER_DOMAIN]
            .iter()
            .map(Entry::chunk_usage)
            .sum()
    }

    /// Sum of the domain's own object and collection revisions. It is a
    /// change detector for paged listings, never a grant.
    pub fn domain_generation(&self, domain: usize) -> u64 {
        let objects = self.entries[domain * PER_DOMAIN..(domain + 1) * PER_DOMAIN]
            .iter()
            .fold(0u64, |sum, entry| sum.wrapping_add(entry.revision));
        // Domains 2 and 3 have no collections: an empty range, never a panic.
        self.collections
            .get(domain * COLLECTIONS..(domain + 1) * COLLECTIONS)
            .unwrap_or(&[])
            .iter()
            .fold(objects, |sum, collection| {
                sum.wrapping_add(collection.revision)
            })
    }

    pub fn references(&self, chunk: u16) -> bool {
        self.entries.iter().any(|entry| entry.references(chunk))
    }

    pub fn encode_sector(&self, index: u64) -> [u8; SECTOR] {
        let next = Next {
            format: self.format,
            generation: self.generation,
            request_id: self.request_id,
            clocks: self.clocks,
            objects: &[],
            collections: &self.collections,
            change: None,
        };
        self.encode_with(index, &next, self.attempt_digest(&next))
    }

    /// Digest binding all sectors of one write attempt: FNV-64 over the
    /// payload (bytes before the trailer) of every sector of the copy.
    pub fn attempt_digest(&self, next: &Next) -> u64 {
        (0..copy_sectors(next.format)).fold(FNV_OFFSET, |digest, index| {
            let payload = self.payload_with(index, next);
            checksum_update(digest, &payload[..TRAILER])
        })
    }

    /// Encode sector `index` of the table `next` describes. This lets a
    /// commit stream its next copy without materializing a second table.
    pub fn encode_with(&self, index: u64, next: &Next, attempt: u64) -> [u8; SECTOR] {
        let mut sector = self.payload_with(index, next);
        seal(
            &mut sector,
            Self::slot(next.generation),
            index,
            next.generation,
            attempt,
        );
        sector
    }

    /// Write the copy that `next` describes. A v4 or later copy writes its extensions
    /// first. Until the first base sector is written, the target slot's base still holds
    /// the older copy and recovery picks the current one, so a failure there (for example
    /// a disk scope without the extension) is a certain abort: `Some`. After that the copy
    /// may or may not be durable: `None`.
    pub fn write_next(&self, disk: &mut impl Disk, next: &Next) -> Result<(), Option<Status>> {
        let slot = Self::slot(next.generation);
        let attempt = self.attempt_digest(next);
        let address = match next.format {
            VERSION_V7 => address_v7,
            _ => address,
        };
        for index in TABLE_SECTORS..copy_sectors(next.format) {
            disk.write(
                address(slot, index),
                &self.encode_with(index, next, attempt),
            )
            .map_err(Some)?;
        }
        for index in 0..TABLE_SECTORS {
            disk.write(
                address(slot, index),
                &self.encode_with(index, next, attempt),
            )
            .map_err(|_| None)?;
        }
        disk.flush().map_err(|_| None)
    }

    fn payload_with(&self, index: u64, next: &Next) -> [u8; SECTOR] {
        assert!(index < copy_sectors(next.format));
        let (objects, collections) = (next.objects, next.collections);
        let mut sector = [0; SECTOR];
        match index {
            0 => {
                let (object_count, chunk_count) = geometry(next.format);
                sector[..8].copy_from_slice(magic(next.format));
                put16(&mut sector, 8, next.format);
                put16(&mut sector, 10, object_count as u16);
                put16(&mut sector, 12, chunk_count as u16);
                put16(&mut sector, 14, crate::CHUNK_SECTORS as u16);
                put64(&mut sector, 16, next.generation);
                put64(&mut sector, 24, next.request_id);
                put16(&mut sector, 32, MAX_CHUNKS as u16);
                put16(&mut sector, 34, QUOTA as u16);
                sector[36] = HISTORY as u8;
                sector[37] = COLLECTIONS as u8;
                for (domain, clock) in next.clocks[..LEGACY_DOMAINS].iter().enumerate() {
                    put64(&mut sector, CLOCKS + 8 * domain, *clock);
                }
                // Zero below v4 and v5: only commits of domain 2 or 3 advance
                // them, and those publish that version.
                put64(&mut sector, SYSTEM_CLOCK, next.clocks[SYSTEM_DOMAIN]);
                put64(&mut sector, PROJECT_CLOCK, next.clocks[PROJECT_DOMAIN]);
                if next.format == VERSION_V7 {
                    self.root
                        .encode_header(next.change, &mut sector[ROOT..ROOT_END]);
                }
                for (index, collection) in collections.iter().enumerate() {
                    put64(
                        &mut sector,
                        COLLECTION_ORIGINS + 8 * index,
                        collection.origin_revision,
                    );
                }
            }
            1 => {
                for (index, collection) in collections.iter().enumerate() {
                    collection.encode(
                        &mut sector[index * COLLECTION_BYTES..(index + 1) * COLLECTION_BYTES],
                    );
                }
            }
            index if next.format == VERSION_V7 && ROOT_SECTORS.contains(&index) => {
                self.root
                    .encode(index as usize - 2, next.change, &mut sector);
            }
            _ => {
                let object = (index as usize - 2) / 2;
                let entry = objects
                    .iter()
                    .find(|(id, _)| *id == object)
                    .map_or(&self.entries[object], |(_, entry)| entry);
                if index.is_multiple_of(2) {
                    entry.encode_head(&mut sector);
                } else {
                    entry.encode_history(&mut sector);
                }
            }
        }
        sector
    }

    /// Decode one table copy from a sector source, validating every field and
    /// every cross-entry invariant. Streaming keeps the native stack bounded.
    pub fn decode_from(
        slot: u64,
        mut sector: impl FnMut(u64) -> Result<[u8; SECTOR], Status>,
        out: &mut Self,
    ) -> Result<(), Status> {
        *out = EMPTY_TABLE;
        let mut sealed = (0, 0);
        let mut digest = FNV_OFFSET;
        // The header decides whether the copy continues in its extension.
        let (mut index, mut end) = (0, TABLE_SECTORS);
        while index < end {
            let bytes = sector(index)?;
            match classify(slot, index, &bytes) {
                SectorState::Valid(found, attempt) if index == 0 || (found, attempt) == sealed => {
                    sealed = (found, attempt)
                }
                _ => return Err(Status::Corrupt),
            }
            digest = checksum_update(digest, &bytes[..TRAILER]);
            out.decode_sector(slot, index, &bytes, sealed.0)?;
            if index == 0 {
                end = copy_sectors(out.format);
            }
            index += 1;
        }
        // All sectors must come from the same write attempt.
        if digest != sealed.1 {
            return Err(Status::Corrupt);
        }
        out.validate()
    }

    fn decode_sector(
        &mut self,
        slot: u64,
        index: u64,
        bytes: &[u8; SECTOR],
        generation: u64,
    ) -> Result<(), Status> {
        match index {
            0 => {
                // Only the header carries the version; the copy's other
                // sectors are checked against it (one write attempt, one format).
                let format = get16(bytes, 8);
                let reserved = match format {
                    VERSION => COLLECTION_ORIGINS,
                    VERSION_V3 => COLLECTION_ORIGINS_END,
                    VERSION_V4 => SYSTEM_CLOCK_END,
                    VERSION_V5 => PROJECT_CLOCK_END,
                    VERSION_V7 => ROOT_END,
                    _ => return Err(Status::Corrupt),
                };
                let (object_count, chunk_count) = geometry(format);
                if Self::slot(generation) != slot
                    || &bytes[..8] != magic(format)
                    || get16(bytes, 10) != object_count as u16
                    || get16(bytes, 12) != chunk_count as u16
                    || get16(bytes, 14) != crate::CHUNK_SECTORS as u16
                    || get64(bytes, 16) != generation
                    || get64(bytes, 24) == 0
                    || get16(bytes, 32) != MAX_CHUNKS as u16
                    || get16(bytes, 34) != QUOTA as u16
                    || usize::from(bytes[36]) != HISTORY
                    || usize::from(bytes[37]) != COLLECTIONS
                    || bytes[38..CLOCKS].iter().any(|byte| *byte != 0)
                    || bytes[reserved..TRAILER].iter().any(|byte| *byte != 0)
                {
                    return Err(Status::Corrupt);
                }
                self.format = format;
                for (index, collection) in self.collections.iter_mut().enumerate() {
                    collection.origin_revision = get64(bytes, COLLECTION_ORIGINS + 8 * index);
                }
                self.generation = generation;
                self.request_id = get64(bytes, 24);
                for (domain, clock) in self.clocks[..LEGACY_DOMAINS].iter_mut().enumerate() {
                    *clock = get64(bytes, CLOCKS + 8 * domain);
                }
                // Below v4 and v5 these bytes are reserved, so they read zero.
                self.clocks[SYSTEM_DOMAIN] = get64(bytes, SYSTEM_CLOCK);
                self.clocks[PROJECT_DOMAIN] = get64(bytes, PROJECT_CLOCK);
                if format == VERSION_V7 {
                    self.root.decode_header(&bytes[ROOT..ROOT_END])?;
                }
            }
            1 => {
                let used = LEGACY_DOMAINS * COLLECTIONS * COLLECTION_BYTES;
                if bytes[used..TRAILER].iter().any(|byte| *byte != 0) {
                    return Err(Status::Corrupt);
                }
                for (index, collection) in self.collections.iter_mut().enumerate() {
                    // The origin came from the header sector decoded before.
                    let origin = collection.origin_revision;
                    *collection = Collection::decode(
                        &bytes[index * COLLECTION_BYTES..(index + 1) * COLLECTION_BYTES],
                        generation,
                    )?;
                    collection.origin_revision = origin;
                }
            }
            index if self.format == VERSION_V7 && ROOT_SECTORS.contains(&index) => {
                self.root.decode(index as usize - 2, bytes)?;
            }
            _ => {
                let object = (index as usize - 2) / 2;
                // v4 and v5 carry every v3 field.
                let v3 = self.format >= VERSION_V3;
                if index.is_multiple_of(2) {
                    self.entries[object].decode_head(bytes, generation, v3)?;
                } else {
                    self.entries[object].decode_history(bytes, v3)?;
                }
            }
        }
        Ok(())
    }

    fn validate(&self) -> Result<(), Status> {
        // Every commit advances exactly one domain clock. Each commit bumps a
        // given object or collection at most once, so no revision or stamp
        // can exceed its own domain's clock.
        let total = self
            .clocks
            .iter()
            .try_fold(0u64, |sum, clock| sum.checked_add(*clock));
        if total != Some(self.generation)
            || self
                .collections
                .iter()
                .enumerate()
                .any(|(index, collection)| collection.revision > self.clocks[index / COLLECTIONS])
        {
            return Err(Status::Corrupt);
        }
        // v3 invariant 6: a collection origin needs a present collection
        // (present implies revision != 0, `Collection::decode`). A v2 copy
        // carries no provenance: `decode_sector` requires those bytes zero.
        if self
            .collections
            .iter()
            .any(|collection| collection.origin_revision != 0 && !collection.present)
        {
            return Err(Status::Corrupt);
        }
        let mut owner = [u8::MAX; ALL_CHUNKS];
        for (object, entry) in self.entries.iter().enumerate() {
            let domain = domain_of(object);
            let clock = self.clocks[domain];
            if !entry.validate()
                || entry.revision > clock.saturating_add(entry.excess())
                || entry.modified > clock
            {
                return Err(Status::Corrupt);
            }
            // Domains 2 and 3 have no collections; checked before any lookup.
            if entry.collection != 0
                && (domain >= LEGACY_DOMAINS
                    || !self
                        .collection(domain, usize::from(entry.collection))
                        .present)
            {
                return Err(Status::Corrupt);
            }
            for version in entry.versions() {
                for chunk in version.chunks() {
                    // Every chunk lies in its own domain's pool.
                    if !pool(domain).contains(chunk) {
                        return Err(Status::Corrupt);
                    }
                    let slot = &mut owner[usize::from(*chunk)];
                    if *slot != u8::MAX && *slot != object as u8 {
                        return Err(Status::Corrupt);
                    }
                    *slot = object as u8;
                }
            }
        }
        if (0..DOMAINS).any(|domain| self.domain_chunks(domain) > quota(domain)) {
            return Err(Status::Corrupt);
        }
        // The last commit must be reflected by at least one object or
        // collection it changed (every commit records its request ID).
        let reflected = self
            .entries
            .iter()
            .any(|entry| entry.revision != 0 && entry.request_id == self.request_id)
            || self.collections.iter().any(|collection| {
                collection.revision != 0 && collection.request_id == self.request_id
            });
        // In v7 it can be a document, whose record is in a page.
        if self.generation == 0 || !reflected && self.format != VERSION_V7 {
            return Err(Status::Corrupt);
        }
        Ok(())
    }
}

fn sector_sum(slot: u64, index: u64, sector: &[u8; SECTOR]) -> u64 {
    let value = checksum_update(FNV_OFFSET, &[slot as u8, index as u8]);
    checksum_update(value, &sector[..504])
}

fn seal(sector: &mut [u8; SECTOR], slot: u64, index: u64, generation: u64, attempt: u64) {
    put64(sector, TRAILER, generation);
    put64(sector, TRAILER + 8, attempt);
    let sum = sector_sum(slot, index, sector);
    put64(sector, 504, sum);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectorState {
    /// Never written: the whole sector is zero.
    Zero,
    /// Trailer and checksum match this slot/index; carries the generation
    /// and the digest of the write attempt that produced the sector.
    Valid(u64, u64),
    /// Garbage, misplaced or partially written.
    Invalid,
}

fn is_format_marker(sector: &[u8; SECTOR]) -> bool {
    &sector[..8] == FORMAT_MARKER_MAGIC
        && get16(sector, 8) == FORMAT_MARKER_VERSION
        && get16(sector, 10) == VERSION
        && get32(sector, 12) == DATA_START as u32
        && get32(sector, 16) == VOLUME_SECTORS as u32
        && get32(sector, 20) == CHUNKS as u32
        && sector[24..504].iter().all(|byte| *byte == 0)
        && get64(sector, 504) == checksum_update(FNV_OFFSET, &sector[..504])
}

pub fn classify(slot: u64, index: u64, sector: &[u8; SECTOR]) -> SectorState {
    if sector.iter().all(|byte| *byte == 0) {
        return SectorState::Zero;
    }
    let generation = get64(sector, TRAILER);
    if generation == 0 || get64(sector, 504) != sector_sum(slot, index, sector) {
        SectorState::Invalid
    } else {
        SectorState::Valid(generation, get64(sector, TRAILER + 8))
    }
}

/// One table copy as read from disk, before the cross-copy decision. Only
/// sector states and validity are kept; the chosen copy is decoded again.
#[derive(Clone, Copy, Debug)]
pub struct SlotScan {
    pub states: [SectorState; TABLE_SECTORS_USIZE],
    pub format_marker: bool,
    /// The header is sealed and names a table version above the last one known here.
    pub newer: bool,
    /// Generation of a completely valid copy.
    pub valid: Option<u64>,
    /// Table version of that valid copy (`choose` keeps the format sticky).
    pub format: u16,
}

impl SlotScan {
    /// Classify every sector of `slot`; only a uniformly sealed copy is then
    /// fully decoded (into `scratch`) to decide validity.
    pub fn scan(
        slot: u64,
        mut sector: impl FnMut(u64) -> Result<[u8; SECTOR], Status>,
        scratch: &mut Table,
    ) -> Result<Self, Status> {
        let mut states = [SectorState::Zero; TABLE_SECTORS_USIZE];
        let (mut format_marker, mut newer) = (false, false);
        let mut copy = TABLE_SECTORS;
        for index in 0..TABLE_SECTORS {
            let bytes = sector(index)?;
            if index == 0 {
                format_marker = slot == 0 && is_format_marker(&bytes);
                copy = copy_sectors(get16(&bytes, 8));
            }
            states[index as usize] = classify(slot, index, &bytes);
            if index == 0 {
                newer =
                    matches!(states[0], SectorState::Valid(..)) && get16(&bytes, 8) > VERSION_V7;
            }
        }
        // A v4 or v5 copy is one write attempt over its base and extensions. An
        // extension sector of another (or no) attempt makes the copy torn,
        // exactly like a torn base sector, so it is recorded on the header:
        // the copy is then never uniform and never decoded.
        if let SectorState::Valid(generation, attempt) = states[0] {
            if states.iter().all(|state| *state == states[0]) {
                for index in TABLE_SECTORS..copy {
                    if classify(slot, index, &sector(index)?)
                        != SectorState::Valid(generation, attempt)
                    {
                        states[0] = SectorState::Invalid;
                        break;
                    }
                }
            }
        }
        let mut scan = Self {
            states,
            format_marker,
            newer,
            valid: None,
            format: 0,
        };
        if scan.uniform() {
            let mut io = Ok(());
            let decoded = Table::decode_from(
                slot,
                |index| {
                    let bytes = sector(index);
                    if let Err(status) = bytes {
                        io = Err(status);
                    }
                    bytes
                },
                scratch,
            );
            io?;
            scan.valid = decoded.ok().map(|()| scratch.generation);
            scan.format = scratch.format;
        }
        Ok(scan)
    }

    fn all_zero(&self) -> bool {
        self.states.iter().all(|state| *state == SectorState::Zero)
    }

    fn format_marker_only(&self) -> bool {
        self.format_marker
            && self.states[1..]
                .iter()
                .all(|state| *state == SectorState::Zero)
    }

    /// Every sector carries the same valid generation. Such a copy looks
    /// complete; if it nevertheless failed to decode it is corruption, not a
    /// torn write, and recovery must stop rather than silently skip it.
    fn uniform(&self) -> bool {
        match self.states[0] {
            SectorState::Valid(g, a) => self.states.iter().all(|s| *s == SectorState::Valid(g, a)),
            _ => false,
        }
    }

    /// Acceptable companion of a durable generation `g`: each sector is the
    /// previous copy `g-1` (zero when `g == 1`), a written sector of the
    /// interrupted next attempt `g+1`, or a torn sector.
    ///
    /// Next to a v7 copy every older sector will do: the drive may have lost a part of
    /// `g-1`, and `g` is whole. The volume then opens as `suspect`.
    fn compatible_with(&self, g: u64, format: u16) -> bool {
        if self.uniform() && self.valid.is_none() {
            return false;
        }
        self.states.iter().all(|state| match *state {
            SectorState::Zero => g == 1 || format == VERSION_V7,
            // Generations come from untrusted disk bytes: never overflow.
            SectorState::Valid(found, _) => {
                found.checked_add(1) == Some(g)
                    || g.checked_add(1) == Some(found)
                    || format == VERSION_V7 && found < g
            }
            SectorState::Invalid => true,
        })
    }

    /// Beside the recovered generation `g` (0: none) this copy may be a
    /// complete later one that was damaged. A save rewrites every sector of a
    /// copy, so one sector left of the state before `g` shows that the later
    /// save never finished, or that only the old copy is damaged. The reverse
    /// is not certain: a save cut off with only new or torn sectors, and an old
    /// copy damaged in every sector, count as lost too. A finished save with a
    /// sector that the drive never wrote looks interrupted and does not count.
    fn may_be_later(&self, g: u64) -> bool {
        self.valid.is_none()
            && self.states.iter().all(|state| match *state {
                SectorState::Zero => false,
                SectorState::Valid(found, _) => found > g,
                SectorState::Invalid => true,
            })
    }
}

/// Decide which copy (if any) holds the durable table. `None` = empty volume.
pub fn choose(slots: [SlotScan; 2]) -> Result<Option<u64>, Status> {
    let [zero, one] = slots;
    // Also next to a copy that is known: that one is older, and using it would hide the
    // changes since.
    if zero.newer || one.newer {
        return Err(Status::Newer);
    }
    match (zero.valid, one.valid) {
        (Some(a), Some(b)) => {
            let v7 = zero.format == VERSION_V7 && one.format == VERSION_V7 && a != b;
            if v7 || a.min(b).checked_add(1) == Some(a.max(b)) {
                // Sticky format: no writer goes back from v3 to v2.
                let (newer, older) = if a > b { (zero, one) } else { (one, zero) };
                if newer.format < older.format {
                    return Err(Status::Corrupt);
                }
                Ok(Some(Table::slot(a.max(b))))
            } else {
                Err(Status::Corrupt)
            }
        }
        (Some(g), None) if one.compatible_with(g, zero.format) => Ok(Some(0)),
        (None, Some(g)) if zero.compatible_with(g, one.format) => Ok(Some(1)),
        (None, None) => {
            // Only "never committed" is acceptable: slot 0 untouched and slot 1
            // either untouched or a torn attempt at generation 1.
            let first_attempt = !one.uniform()
                && one.states.iter().all(|state| {
                    matches!(
                        state,
                        SectorState::Zero | SectorState::Valid(1, _) | SectorState::Invalid
                    )
                });
            if (zero.all_zero() || zero.format_marker_only()) && (one.all_zero() || first_attempt) {
                Ok(None)
            } else {
                Err(Status::Corrupt)
            }
        }
        _ => Err(Status::Corrupt),
    }
}

/// Recover the durable table through the service's own disk capability into
/// `out`. Unmarked empty volumes are checked in full; committed content is
/// verified lazily on access.
pub fn recover(disk: &mut impl Disk, out: &mut Table) -> Result<(), Status> {
    recover_with_state(disk, out).map(|_| ())
}

/// Recover the durable table and report whether this volume has ever been
/// explicitly claimed by the NOSVOL02 writer. An unmarked empty volume is
/// accepted only when every sector in the v2 scope (`VOLUME_SECTORS`) is zero.
pub fn recover_with_state(disk: &mut impl Disk, out: &mut Table) -> Result<bool, Status> {
    recover_with_state_scoped(disk, out, VOLUME_SECTORS)
}

/// `recover_with_state` for a caller that knows its disk scope, which `Disk`
/// cannot report: an unmarked volume must be zero up to `sectors`, clamped to
/// `VOLUME_SECTORS..=VOLUME_SECTORS_V5`, so stray bytes in a private pool or
/// an extension are refused before a commit of that domain overwrites them.
pub fn recover_with_state_scoped(
    disk: &mut impl Disk,
    out: &mut Table,
    sectors: u64,
) -> Result<bool, Status> {
    match recover_or_unclaimed(disk, out, sectors, &mut [0; CHUNK])? {
        Recovered::Mounted { initialized, .. } => Ok(initialized),
        Recovered::Unclaimed | Recovered::Unfinished => Err(Status::Corrupt),
    }
}

/// What a scoped recovery found (#1209).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recovered {
    /// The scope is ours or blank: `true` once the format marker or a table
    /// is present, as `recover_with_state_scoped` returns it.
    Mounted {
        initialized: bool,
        /// The other copy may have held a later, saved state (#1862).
        change_lost: bool,
    },
    /// No format marker and no sealed table sector in either copy, yet the
    /// scope is not zero: it holds data that was never ours. `out` is left
    /// empty. A torn copy of our own (any sealed sector) stays `Corrupt`.
    Unclaimed,
    /// Making a v7 volume broke off here. There is nothing to keep.
    Unfinished,
}

/// What sector 0 holds while a v7 volume is made. The first commit after the volume is
/// complete replaces it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Making {
    /// The range may still have parts of an older volume.
    Erasing = 1,
    /// Both table copies were empty when this became durable.
    Writing = 2,
}

const MAKING_MAGIC: &[u8; 8] = b"BRYNMAKE";

impl Making {
    /// Durable when this returns.
    pub fn write(self, disk: &mut impl Disk) -> Result<(), Status> {
        disk.write(0, &self.sector())?;
        disk.flush()
    }

    /// The two differ in one byte, so a torn write of the second is one of them.
    fn sector(self) -> [u8; SECTOR] {
        let mut sector = [0; SECTOR];
        sector[..8].copy_from_slice(MAKING_MAGIC);
        sector[8] = self as u8;
        sector
    }

    fn of(sector: &[u8; SECTOR]) -> Option<Self> {
        [Self::Erasing, Self::Writing]
            .into_iter()
            .find(|making| making.sector() == *sector)
    }

    /// The first write of all broke off on an empty disk.
    fn torn(sector: &[u8; SECTOR]) -> bool {
        let length = sector.iter().rposition(|byte| *byte != 0);
        length.is_some_and(|last| MAKING_MAGIC.starts_with(&sector[..=last]))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection {
    Legacy,
    Large,
    /// A header could not be read. Call `Service::expect_volume` before
    /// `mount_large` so only a fully recovered v7 table can be used.
    ExistingLarge,
}

/// Choose the recovery geometry on a confirmed large partition. Slot zero is
/// shared, but slot one may be the only surviving copy. Read at most three
/// headers relative to the volume start, before granting disk access.
/// Recovery still checks the entire unclaimed range before formatting.
pub fn select_v7(
    sectors: u64,
    mut read: impl FnMut(u64) -> Result<[u8; SECTOR], Status>,
) -> Result<Selection, Status> {
    Layout::of(sectors).ok_or(Status::Range)?;
    let (mut legacy, mut large, mut conflict) = (false, false, false);
    let (mut unread, mut making) = (false, false);
    for (slot, sector) in [(0, 0), (1, address(1, 0)), (1, address_v7(1, 0))] {
        let header = match read(sector) {
            Ok(header) => header,
            Err(Status::Io) => {
                unread = true;
                continue;
            }
            Err(status) => return Err(status),
        };
        if matches!(classify(slot, 0, &header), SectorState::Valid(..)) {
            let version = get16(&header, 8);
            if version > VERSION_V7 {
                return Err(Status::Newer);
            }
            let v7 = version == VERSION_V7;
            conflict |= slot == 1 && v7 != (sector == address_v7(1, 0));
            large |= v7;
            legacy |= !v7;
        } else if slot == 0 {
            legacy |= is_format_marker(&header);
            making = Making::of(&header).is_some() || Making::torn(&header);
        }
    }
    if conflict || legacy && (large || making) {
        return Err(Status::Corrupt);
    }
    if unread {
        // Only a sealed v7 header warrants trying recovery after I/O.
        // A marker alone cannot establish that a previous root exists.
        return large.then_some(Selection::ExistingLarge).ok_or(Status::Io);
    }
    Ok(if legacy {
        Selection::Legacy
    } else {
        Selection::Large
    })
}

/// `recover_with_state_scoped` that tells an unclaimed non-zero scope apart
/// from a damaged volume of ours. Reads only. `buffer` holds what is read ahead; the
/// stack of the service has no room for it.
pub fn recover_or_unclaimed(
    disk: &mut impl Disk,
    out: &mut Table,
    sectors: u64,
    buffer: &mut [u8; CHUNK],
) -> Result<Recovered, Status> {
    recover_or_unclaimed_buffered(disk, out, sectors, buffer)
}

/// The store lends its existing two page buffers while no page load is live.
/// Public recovery callers retain their original four-KiB scratch contract.
pub(crate) fn recover_or_unclaimed_buffered(
    disk: &mut impl Disk,
    out: &mut Table,
    sectors: u64,
    buffer: &mut [u8],
) -> Result<Recovered, Status> {
    if buffer.len() < CHUNK {
        return Err(Status::Invalid);
    }
    let mut ahead = ReadAhead {
        first: 0,
        length: 0,
        bytes: buffer,
        address: if Layout::of(sectors).is_some() {
            address_v7
        } else {
            address
        },
    };
    let mut unread = false;
    let mut scan = |slot| {
        let earlier = unread;
        let sector = |index| match ahead.table(disk, slot, index) {
            // Counts as torn, so that the other sectors still show how old the copy is.
            Err(Status::Io) if !earlier => {
                unread = true;
                Ok([0xff; SECTOR])
            }
            read => read,
        };
        SlotScan::scan(slot, sector, out)
    };
    let (zero, one) = (scan(0)?, scan(1)?);
    let sealed = [zero, one].iter().any(|scan| {
        scan.format_marker
            || scan
                .states
                .iter()
                .any(|state| matches!(state, SectorState::Valid(..)))
    });
    let v7 = Layout::of(sectors).is_some();
    let mut torn = false;
    if v7 && !unread && zero.valid.is_none() && one.valid.is_none() {
        let mut first = [0; SECTOR];
        disk.read(0, &mut first)?;
        let rest = &zero.states[1..];
        let unfinished = match Making::of(&first) {
            // Before the old copies are gone. A newer version still says so itself.
            Some(Making::Erasing) => true,
            Some(Making::Writing) => {
                rest.iter().all(|state| *state == SectorState::Zero)
                    && one.states.iter().all(|state| {
                        matches!(
                            state,
                            SectorState::Zero | SectorState::Valid(1, _) | SectorState::Invalid
                        )
                    })
            }
            None => {
                torn = Making::torn(&first)
                    && rest.iter().all(|state| *state == SectorState::Zero)
                    && one.all_zero();
                false
            }
        };
        if unfinished && !zero.newer && !one.newer {
            *out = EMPTY_TABLE;
            return Ok(Recovered::Unfinished);
        }
    }
    let chosen = match choose([zero, one]) {
        Err(Status::Newer) => return Err(Status::Newer),
        // Only a whole v7 copy can do without the other one.
        Ok(Some(slot)) if unread && [zero, one][slot as usize].format == VERSION_V7 => Some(slot),
        _ if unread => return Err(Status::Io),
        // Our writer seals every table sector it writes, so table slots that
        // hold bytes but no seal or marker were never ours (#1209: md v1.2
        // and LUKS2 secondary headers lie there).
        Err(Status::Corrupt) if torn => None,
        Err(Status::Corrupt) if !sealed => {
            *out = EMPTY_TABLE;
            return Ok(Recovered::Unclaimed);
        }
        chosen => chosen?,
    };
    match chosen {
        None => {
            let initialized = zero.format_marker_only();
            if initialized && v7 {
                // The installer wrote the marker on a cleared range. A first commit of an
                // older version lies where copy 1 was.
                ahead.length = 0;
                let length = (DATA_START - TABLE_SECTORS) as usize * SECTOR;
                for at in (0..length).step_by(CHUNK) {
                    let bytes = &mut ahead.bytes[..(length - at).min(CHUNK)];
                    if !blank(disk, TABLE_SECTORS + (at / SECTOR) as u64, bytes)? {
                        return Err(Status::Corrupt);
                    }
                }
            }
            if !initialized {
                let mut empty = torn || zero.all_zero() && one.all_zero();
                if empty {
                    // The loop puts other sectors in the buffer.
                    ahead.length = 0;
                    // An unmarked v7 range can hold foreign data beyond the legacy pools.
                    let (start, end) = if v7 {
                        (TABLE_SECTORS, sectors)
                    } else {
                        (DATA_START, sectors.clamp(VOLUME_SECTORS, VOLUME_SECTORS_V5))
                    };
                    // Only this complete unmarked-v7 scan uses the larger owned
                    // workspace. Table copies, legacy and marker checks keep 4KiB.
                    let batch = if v7
                        && ahead.bytes.len() >= 2 * CHUNK
                        && disk.read_batch_max() >= 2 * CHUNK
                    {
                        2 * CHUNK_SECTORS
                    } else {
                        CHUNK_SECTORS
                    };
                    for first in (start..end).step_by(batch as usize) {
                        let length = (end - first).min(batch) as usize * SECTOR;
                        let bytes = &mut ahead.bytes[..length];
                        if !blank(disk, first, bytes)? {
                            empty = false;
                            break;
                        }
                    }
                }
                if !empty {
                    *out = EMPTY_TABLE;
                    return if sealed {
                        Err(Status::Corrupt)
                    } else {
                        Ok(Recovered::Unclaimed)
                    };
                }
            }
            *out = EMPTY_TABLE;
            if torn {
                return Ok(Recovered::Unfinished);
            }
            Ok(Recovered::Mounted {
                initialized,
                change_lost: one.may_be_later(0),
            })
        }
        Some(slot) => {
            Table::decode_from(slot, |index| ahead.table(disk, slot, index), out)?;
            // A reset since the scan can bring back what this copy held before, which is
            // older than the other copy.
            let scanned = if slot == 0 { zero.valid } else { one.valid };
            if scanned != Some(out.generation) {
                return Err(Status::Io);
            }
            // A range has one kind of table for its whole life; nothing converts it.
            if (out.format == VERSION_V7) != v7 || out.root.sectors > sectors {
                *out = EMPTY_TABLE;
                return Err(Status::Corrupt);
            }
            let other = [one, zero][slot as usize];
            out.root.unread = unread;
            let first = out.generation == 1 && (other.all_zero() || other.format_marker_only());
            out.root.suspect = out.format == VERSION_V7
                && !first
                && other.valid.and_then(|older| older.checked_add(1)) != Some(out.generation);
            Ok(Recovered::Mounted {
                initialized: true,
                change_lost: other.may_be_later(out.generation),
            })
        }
    }
}

/// Read the copy that recovery chose once more, whole and from the disk. The scan also
/// touches sectors of the other copy, and one of those that cannot be read resets the disk
/// at every mount; the chosen copy has none.
pub fn read_again(
    disk: &mut impl Disk,
    out: &mut Table,
    buffer: &mut [u8; CHUNK],
) -> Result<(), Status> {
    let generation = out.generation;
    let slot = Table::slot(generation);
    let mut ahead = ReadAhead {
        first: 0,
        length: 0,
        bytes: buffer,
        address,
    };
    Table::decode_from(slot, |index| ahead.table(disk, slot, index), out)?;
    if out.generation != generation {
        return Err(Status::Io);
    }
    Ok(())
}

/// Persist a recognizable format marker before the first staged content or
/// metadata write. The checksum detects damage; this marker is not an
/// authentication mechanism.
pub fn write_format_marker(disk: &mut impl Disk) -> Result<(), Status> {
    let mut sector = [0; SECTOR];
    sector[..8].copy_from_slice(FORMAT_MARKER_MAGIC);
    put16(&mut sector, 8, FORMAT_MARKER_VERSION);
    put16(&mut sector, 10, VERSION);
    put32(&mut sector, 12, DATA_START as u32);
    put32(&mut sector, 16, VOLUME_SECTORS as u32);
    put32(&mut sector, 20, CHUNKS as u32);
    let checksum = checksum_update(FNV_OFFSET, &sector[..504]);
    put64(&mut sector, 504, checksum);
    disk.write(0, &sector)?;
    disk.flush()
}

/// Make a damaged copy invalid for good. Its content can be reused from now on,
/// and a cut in the next save could put back exactly the bytes that are wrong.
/// The rest stays, so a later mount still tells that a change was lost.
pub fn retire(disk: &mut impl Disk, slot: u64) -> Result<(), Status> {
    let mut sector = [0; SECTOR];
    disk.read(address(slot, 0), &mut sector)?;
    sector[TRAILER..].fill(0xff);
    disk.write(address(slot, 0), &sector)
}

// The first mount can inspect the whole partition. Compare eight bytes at a
// time without requiring the service's scratch buffer to be word-aligned.
fn zero_run(bytes: &[u8]) -> bool {
    let (words, tail) = bytes.as_chunks::<8>();
    words.iter().all(|word| u64::from_ne_bytes(*word) == 0) && tail.iter().all(|byte| *byte == 0)
}

#[test]
fn a_single_occupied_byte_prevents_first_format() {
    let mut buffer = [0xff; CHUNK + 2];
    for length in [7, SECTOR, CHUNK - 1, CHUNK] {
        let run = &mut buffer[1..=length];
        run.fill(0);
        assert!(zero_run(run));
        for offset in 0..length {
            run[offset] = 0x80;
            assert!(!zero_run(run));
            run[offset] = 0;
        }
    }
}

/// Whether the sectors hold only zeros. The first one with content decides, also
/// when a sector after it cannot be read.
fn blank(disk: &mut impl Disk, first: u64, bytes: &mut [u8]) -> Result<bool, Status> {
    if disk.read_run(first, bytes).is_ok() {
        return Ok(zero_run(bytes));
    }
    let mut sector = [0; SECTOR];
    for at in first..first + (bytes.len() / SECTOR) as u64 {
        disk.read(at, &mut sector)?;
        if sector != [0; SECTOR] {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The table sectors after the requested one, so that a copy, which is read in
/// order, costs one request per chunk.
struct ReadAhead<'a> {
    first: u64,
    length: usize,
    bytes: &'a mut [u8],
    address: fn(u64, u64) -> u64,
}
impl ReadAhead<'_> {
    fn table(
        &mut self,
        disk: &mut impl Disk,
        slot: u64,
        index: u64,
    ) -> Result<[u8; SECTOR], Status> {
        let sector = (self.address)(slot, index);
        let mut at = sector
            .wrapping_sub(self.first)
            .saturating_mul(SECTOR as u64) as usize;
        if at >= self.length {
            // Never past the part of the copy that holds `index`: the next part
            // lies elsewhere, and the scope can end here.
            let end = if index < TABLE_SECTORS {
                TABLE_SECTORS
            } else {
                let part = (index - TABLE_SECTORS) / EXTENSION_SECTORS;
                TABLE_SECTORS + (part + 1) * EXTENSION_SECTORS
            };
            let length = (end - index).min(CHUNK_SECTORS) as usize * SECTOR;
            self.length = 0;
            if disk.read_run(sector, &mut self.bytes[..length]).is_err() {
                // The scan may stop before the sector that cannot be read.
                let mut bytes = [0; SECTOR];
                disk.read(sector, &mut bytes)?;
                return Ok(bytes);
            }
            (self.first, self.length, at) = (sector, length, 0);
        }
        let mut bytes = [0; SECTOR];
        bytes.copy_from_slice(&self.bytes[at..at + SECTOR]);
        Ok(bytes)
    }
}
