//! Table v7 on a disk: open, save and read the documents of domain 0.
//!
//! A save writes content, map blocks and pages, flushes, writes the root and flushes
//! again. Nothing that the current root names is written before the new root is durable.
//! Documents above 1 MiB and removal in steps are not here yet. A volume that needs a
//! repair is only read until `Store::repair`.
//!
//! Before reuse after a restart, check the free map against the blocks named by live
//! versions. Two lost writes can leave both copies intact but stale, even when the
//! total number of allocated blocks is unchanged.
//!
//! A version that uses a reserved field must raise the table version, because a repair marks
//! a record that it cannot read as lost.
use crate::page::{
    self, block_sum, depth, in_use, map_end, map_entry, mark, put_map_entry, record_at, seal,
    Block, Change, Found, Kind, Layout, Record, State, Version, Volume, BLOCKS_PER_PAGE,
    COMMIT_PAGES, ENTRIES, RECORDS_PER_PAGE,
};
use crate::table::{
    self, address_v7, copy_sectors, recover_or_unclaimed_buffered, Collection, Entry, Making, Next,
    Recovered, Table, VERSION_V7,
};
use crate::{
    checksum_update, valid_name, Disk, Status, CHUNK, COLLECTIONS, DATA_START, FNV_OFFSET, HISTORY,
    LEGACY_DOMAINS, NAME, PER_DOMAIN, SECTOR, TABLE_SECTORS,
};
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Longest document that one commit saves.
pub const ONE_COMMIT: u64 = 1 << 20;
const CONTENT: usize = ONE_COMMIT as usize / CHUNK;
/// Its blocks: content, the lowest map blocks and one above them.
pub const SAVE_BLOCKS: usize = CONTENT + CONTENT.div_ceil(ENTRIES) + 1;
/// The most free map pages that the blocks of one version lie under. One commit writes
/// those of the new version, those of the one that leaves the history, and one record page.
const VERSION_PAGES: usize = (COMMIT_PAGES - 1) / 2;
/// Numbers `PER_DOMAIN..FIRST_NEW` belong to the other domains.
pub const FIRST_NEW: u32 = crate::OBJECTS as u32;

/// What a volume allows after it was opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Health {
    Good,
    /// A place holds, or may hold, a page of an attempt that broke off. The next commit
    /// makes it invalid first.
    Unclean,
    /// A page came from its other place, was lost, or the newest root may be damaged.
    /// Read-only until a repair.
    Damaged,
    /// The outcome of the last root is unknown. Open the volume again.
    Uncertain,
}

/// Blocks of one version, chosen in memory. Only the commit marks them used.
#[derive(Clone, Copy)]
struct Blocks {
    numbers: [u32; SAVE_BLOCKS],
    count: usize,
}

impl Blocks {
    const NONE: Self = Self {
        numbers: [0; SAVE_BLOCKS],
        count: 0,
    };
    fn as_slice(&self) -> &[u32] {
        &self.numbers[..self.count]
    }
    fn push(&mut self, block: u32) -> Result<(), Status> {
        *self.numbers.get_mut(self.count).ok_or(Status::Corrupt)? = block;
        self.count += 1;
        Ok(())
    }
}

/// A save that is being received, for the store that began it. Dropping it leaves nothing
/// on the volume.
pub struct Upload {
    document: u32,
    expected: u64,
    name: [u8; NAME],
    name_length: usize,
    length: u64,
    received: u64,
    content_sum: u64,
    blocks: Blocks,
    next: usize,
    /// The content block that is being filled, and one map block per level.
    content: Block,
    maps: [Block; 2],
    filled: [usize; 2],
    top: (u32, u64),
    /// `Store::epoch` when it began, or `BROKEN` after an append that failed.
    epoch: u64,
    /// `Dropped::kept`: the commit confirms the content before it reads that map again.
    kept: bool,
}

const BROKEN: u64 = u64::MAX;

fn next_epoch() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1); // `Store::new` starts at 0.
    NEXT.fetch_add(1, Relaxed)
}

impl Upload {
    /// No save; every use of it is refused.
    pub const NONE: Self = Self {
        document: 0,
        expected: 0,
        name: [0; NAME],
        name_length: 0,
        length: 0,
        received: 0,
        content_sum: 0,
        blocks: Blocks::NONE,
        next: 0,
        content: [0; CHUNK],
        maps: [[0; CHUNK]; 2],
        filled: [0; 2],
        top: (0, 0),
        epoch: BROKEN,
        kept: false,
    };

    fn take(&mut self) -> Result<u32, Status> {
        let block = *self.blocks.as_slice().get(self.next).ok_or(Status::Full)?;
        self.next += 1;
        Ok(block)
    }
}

/// One change of a document that writes no content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit<'a> {
    /// The document becomes the newest earlier version, so it can be restored.
    Delete,
    /// Remove the earlier versions; of a deleted document that is everything.
    Purge,
    Rename(&'a [u8]),
    /// Make earlier version `slot` the current one; the current one takes its place.
    Restore(usize),
    Meta {
        tags: u32,
        kind: u16,
        collection: u8,
    },
}

/// Documents that one commit changes.
pub const EDITS: usize = crate::TRANSACT_MAX;

/// The versions that a commit drops.
#[derive(Default)]
struct Dropped {
    versions: [Version; EDITS * HISTORY],
    count: usize,
    /// A version stays in use because its map cannot be read; that read can reset the disk.
    kept: bool,
}

impl Dropped {
    fn as_slice(&self) -> &[Version] {
        &self.versions[..self.count]
    }
}

/// What a repair found out about the blocks of a version.
enum Claim {
    Mine,
    /// Another version has one of them.
    Taken,
    /// Its map does not fit.
    Damaged,
    /// Its map cannot be read.
    Unread,
}

pub struct Store {
    pub(crate) table: Table,
    layout: Layout,
    health: Health,
    /// Found when a volume was opened, and kept when it is opened again: a repair or the
    /// first save overwrites the damaged copy (#1862).
    pub change_lost: bool,
    /// The free map and the documents did not agree, so a repair counts every block.
    recount: bool,
    /// Set bits in the committed free map, valid while the store is healthy.
    allocated: u32,
    // The existing two page buffers also provide contiguous mount scratch.
    scratch: [Block; 2],
    /// No other open store has this number. It changes after a failed flush, because the
    /// drive may then have dropped what every running upload wrote.
    epoch: u64,
}

/// Blocks of a content of `length` bytes with its map blocks.
fn needed(length: u64) -> usize {
    let content = length.div_ceil(CHUNK as u64) as usize;
    let mut total = content;
    let mut level = content;
    for _ in 0..depth(length).unwrap_or(0) {
        level = level.div_ceil(ENTRIES);
        total += level;
    }
    total
}

/// Enter one change in a record.
fn touch(record: &mut Record, request_id: u64, clock: u64) -> Result<(), Status> {
    record.revision = record.revision.checked_add(1).ok_or(Status::Full)?;
    record.request_id = request_id;
    record.modified = clock;
    if record.created == 0 {
        record.created = clock;
    }
    Ok(())
}

fn write_block(disk: &mut impl Disk, first: u64, block: &Block) -> Result<(), Status> {
    for (sector, bytes) in (first..).zip(block.as_chunks::<SECTOR>().0) {
        disk.write(sector, bytes)?;
    }
    Ok(())
}

/// The page of the first document behind the reserved numbers. At most `EMPTY_PAGES` before
/// it can be missing on a formatted volume; the commit that needs it writes them first.
const FIRST_MORE_PAGE: u32 = crate::FIRST_MORE as u32 / RECORDS_PER_PAGE;
const EMPTY_PAGES: u32 = 2;
const _: () = assert!(FIRST_MORE_PAGE - (FIRST_NEW / RECORDS_PER_PAGE + 1) == EMPTY_PAGES);

impl Store {
    /// No volume. A store is large, so it is filled where it lies.
    pub const EMPTY: Self = Self::with(Table::EMPTY);

    pub(crate) const fn with(table: Table) -> Self {
        Self {
            table,
            layout: Layout::NONE,
            health: Health::Uncertain,
            change_lost: false,
            recount: false,
            allocated: 0,
            scratch: [[0; CHUNK]; 2],
            epoch: 0,
        }
    }

    fn reset(&mut self, layout: Layout) {
        self.table = table::EMPTY_TABLE;
        self.allocated = 0;
        (self.layout, self.health, self.recount) = (layout, Health::Uncertain, false);
        self.epoch = next_epoch();
    }

    fn initial_record_pages() -> u32 {
        record_at(FIRST_NEW).0 + 1
    }

    /// Only the page after the last used one can be new, or one up to that of the first
    /// document of `FIRST_MORE`: the reserved numbers before it may never be used. Check
    /// before creating the first root as well as when staging on an existing volume.
    pub(crate) fn can_stage(&self, document: u32, formatted: bool) -> bool {
        let pages = if formatted {
            self.table.root.records
        } else {
            Self::initial_record_pages()
        };
        record_at(document).0 <= pages.max(FIRST_MORE_PAGE)
    }

    /// Every number below this one can be staged now.
    pub(crate) fn stageable(&self) -> u32 {
        (self.table.root.records.max(FIRST_MORE_PAGE) + 1) * RECORDS_PER_PAGE
    }

    /// Pages of records that a commit of `document` writes: its own, and the empty ones that
    /// are not there yet before it.
    fn pages_to_write(&self, document: u32) -> usize {
        let before = record_at(document)
            .0
            .saturating_sub(self.table.root.records);
        1 + before as usize
    }

    /// Make an empty volume. The caller knows that the range may be overwritten.
    pub fn create(
        &mut self,
        disk: &mut impl Disk,
        sectors: u64,
        volume: Volume,
    ) -> Result<(), Status> {
        let layout = Layout::of(sectors).ok_or(Status::Range)?;
        if volume == [0; 16] {
            return Err(Status::Invalid);
        }
        self.reset(layout);
        self.table.format = VERSION_V7;
        self.table.root.volume = volume;
        self.table.root.sectors = sectors;
        // Until the first root is durable, the mark says that nothing here is a volume. It
        // changes when no root of an older volume can win from the first one of this.
        Making::Erasing.write(disk)?;
        for slot in 0..2 {
            for index in 0..copy_sectors(VERSION_V7) {
                if (slot, index) != (0, 0) {
                    disk.write(address_v7(slot, index), &[0; SECTOR])?;
                }
            }
        }
        for sector in TABLE_SECTORS..DATA_START {
            disk.write(sector, &[0; SECTOR])?;
        }
        self.flush(disk)?;
        Making::Writing.write(disk)?;
        // The records up to the first new document, and one free map page.
        let mut change = Change::new(&self.table.root);
        for page in 0..Self::initial_record_pages() {
            self.scratch[0] = [0; CHUNK];
            self.write_page(disk, &mut change, page, false)?;
        }
        self.scratch[0] = [0; CHUNK];
        self.write_page(disk, &mut change, layout.record_pages(), false)?;
        self.publish(disk, &change, 1)?;
        // The second one replaces the mark.
        self.publish(disk, &Change::new(&self.table.root), 1)?;
        self.health = Health::Good;
        Ok(())
    }

    /// Open a volume. `NotFound`: the range is empty, the installer
    /// marked it as cleared, or `create` broke off, and `create`
    /// may run. Every other error says that something else is there. It writes only to make places of a broken-off attempt invalid,
    /// and a disk that refuses that leaves the volume `Unclean`.
    pub fn open(
        &mut self,
        disk: &mut impl Disk,
        sectors: u64,
        read_only: bool,
    ) -> Result<(), Status> {
        match self.open_once(disk, sectors, read_only) {
            // The disk was reset while this read, so what it said may be gone.
            Err(Status::Stale) => self.open_once(disk, sectors, read_only),
            opened => opened,
        }
    }

    fn open_once(
        &mut self,
        disk: &mut impl Disk,
        sectors: u64,
        read_only: bool,
    ) -> Result<(), Status> {
        self.reset(Layout::of(sectors).ok_or(Status::Range)?);
        match recover_or_unclaimed_buffered(
            disk,
            &mut self.table,
            sectors,
            self.scratch.as_flattened_mut(),
        )? {
            Recovered::Mounted { change_lost, .. } if self.table.format == VERSION_V7 => {
                self.change_lost |= change_lost;
            }
            Recovered::Mounted { .. } | Recovered::Unfinished => return Err(Status::NotFound),
            Recovered::Unclaimed => return Err(Status::Foreign),
        }
        // A larger range than the volume was made for is not used.
        self.layout = Layout::of(self.table.root.sectors).ok_or(Status::Corrupt)?;
        if self.table.root.suspect {
            // The pages of the newest root may lie above this one. Only a repair may
            // touch them.
            self.health = Health::Damaged;
        } else if read_only {
            self.scan(disk, false)?;
        } else {
            // What the last session wrote must be durable before it is built upon.
            self.flush(disk)?;
            if self.scan(disk, true).is_err() {
                self.health = Health::Unclean;
            }
        }
        Ok(())
    }

    pub fn table(&self) -> &Table {
        &self.table
    }
    pub fn layout(&self) -> &Layout {
        &self.layout
    }
    pub fn health(&self) -> Health {
        self.health
    }

    /// Committed blocks (including maps and history) and total blocks in the personal pool.
    /// Staged uploads are not committed, so the difference is not a promise of writable space.
    pub fn allocation(&self) -> Option<(u32, u32)> {
        (self.table.format == VERSION_V7 && self.health == Health::Good && !self.needs_repair())
            .then_some((self.allocated, self.layout.blocks))
    }

    fn load(&mut self, disk: &mut impl Disk, number: u32) -> Result<Found, Status> {
        let (root, generation) = (&self.table.root, self.table.generation);
        let [page, spare] = &mut self.scratch;
        page::load(disk, &self.layout, root, generation, number, page, spare)
    }

    /// Whether the table copy that could not be read when this volume was opened reads now.
    /// It may be the newest, so the volume must then be opened again.
    pub(crate) fn unread_root_is_back(&self, disk: &mut impl Disk) -> bool {
        let slot = 1 - Table::slot(self.table.generation);
        self.table.root.unread
            && (0..copy_sectors(VERSION_V7))
                .all(|index| disk.read(address_v7(slot, index), &mut [0; SECTOR]).is_ok())
    }

    /// Changes when content that was not saved yet may be gone from the disk.
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    pub(crate) fn settle(&mut self, disk: &mut impl Disk) -> Result<(), Status> {
        disk.settle().inspect_err(|_| self.epoch = next_epoch())
    }

    pub fn flush(&mut self, disk: &mut impl Disk) -> Result<(), Status> {
        disk.flush().inspect_err(|_| self.epoch = next_epoch())
    }

    /// `flush` for a change. A reset before it can have taken what was written: that is an error
    /// of the disk, and `Stale` would tell the person that somebody else saved.
    fn confirm(&mut self, disk: &mut impl Disk) -> Result<(), Status> {
        self.flush(disk).map_err(|status| match status {
            Status::Stale => Status::Io,
            status => status,
        })
    }

    /// Load a page on the way to a write. A page that came from its other place is the last
    /// good copy, and the write would go over it: the volume becomes read-only instead.
    fn current(&mut self, disk: &mut impl Disk, number: u32) -> Result<(), Status> {
        match self.load(disk, number) {
            Ok(Found::Current) => Ok(()),
            Ok(Found::CurrentUnclean) => {
                let health = core::mem::replace(&mut self.health, Health::Unclean);
                self.make_invalid(disk, number)?;
                self.confirm(disk)?;
                self.health = health;
                Ok(())
            }
            Ok(Found::Recovered | Found::Unread) | Err(Status::Corrupt | Status::Io) => {
                self.health = Health::Damaged;
                Err(Status::Corrupt)
            }
            Err(status) => Err(status),
        }
    }

    /// Overwrite the place of a page that is not in use.
    fn make_invalid(&self, disk: &mut impl Disk, number: u32) -> Result<(), Status> {
        let other = !self.table.root.second(number);
        // All of it, because writing also makes a sector good that the drive cannot read.
        write_block(disk, self.layout.sector(number, other), &[0; CHUNK])
    }

    /// Before anything of a change is written: make a leftover invalid, for certain. The reads
    /// before it can have reset the disk. That took nothing that is needed, but ends the uploads.
    fn clean(&mut self, disk: &mut impl Disk, number: u32) -> Result<(), Status> {
        self.read_anew(disk)?;
        self.make_invalid(disk, number)?;
        self.confirm(disk)
    }

    /// A flush after which only reads follow that decide everything again.
    pub(crate) fn read_anew(&mut self, disk: &mut impl Disk) -> Result<(), Status> {
        match self.flush(disk) {
            Err(Status::Stale) => Ok(()),
            result => result,
        }
    }

    /// Whether something other than a page that does not fit asks for a repair.
    fn needs_repair(&self) -> bool {
        self.recount || self.table.root.suspect || self.table.root.repairing
    }

    /// Read both places of every used page and set the health. With `clean`, places that
    /// need it are made invalid and flushed; `Good` then means that a commit may begin.
    /// The answer is whether a page did not fit.
    fn scan(&mut self, disk: &mut impl Disk, clean: bool) -> Result<bool, Status> {
        let (mut unclean, mut damaged) = (false, false);
        let mut allocated = 0;
        let mut cached = None;
        let [mut bitmap, mut other] = [[0; CHUNK]; 2];
        let repair = self.needs_repair();
        let free = self.layout.record_pages();
        let root = &self.table.root;
        for number in (0..root.records).chain(free..free + root.free) {
            match self.load(disk, number) {
                Ok(Found::Current) => {}
                Ok(Found::CurrentUnclean) => {
                    unclean = true;
                    if clean {
                        self.clean(disk, number)?;
                    }
                }
                Ok(Found::Recovered | Found::Unread) | Err(Status::Corrupt | Status::Io) => {
                    damaged = true;
                    continue;
                }
                Err(status) => return Err(status),
            }
            // A valid page checksum does not guarantee that each record can be decoded.
            if !damaged && number < self.table.root.records {
                let root = &self.table.root;
                damaged = (0..RECORDS_PER_PAGE).any(|slot| {
                    let bytes = &self.scratch[0][record_at(slot).1];
                    let Ok(record) =
                        Record::decode(bytes, self.table.clocks[0], self.layout.blocks)
                    else {
                        return true;
                    };
                    for version in record.versions() {
                        if !version.damaged
                            && version.remaining != version.length
                            && !(0..root.free).all(|index| root.listed(free + index).is_some())
                        {
                            return true;
                        }
                        if !version.damaged && version.remaining == version.length {
                            // Read only maps. Adjacent versions usually share an allocation page.
                            let mut mismatch = false;
                            let check = self.walk(disk, version, |disk, (block, _), _| {
                                let index = block / BLOCKS_PER_PAGE;
                                if index >= root.free {
                                    mismatch = true;
                                    return Err(Status::Corrupt);
                                }
                                if cached != Some(index) {
                                    cached = None;
                                    let found = page::load(
                                        disk,
                                        &self.layout,
                                        root,
                                        self.table.generation,
                                        free + index,
                                        &mut bitmap,
                                        &mut other,
                                    )
                                    .inspect_err(|_| mismatch = true)?;
                                    if !matches!(found, Found::Current | Found::CurrentUnclean) {
                                        mismatch = true;
                                        return Err(Status::Corrupt);
                                    }
                                    cached = Some(index);
                                }
                                mismatch |= !in_use(&bitmap, block);
                                Ok(())
                            });
                            // A root-confirmed allocation map retains even the blocks of
                            // an unreadable old version. Otherwise its ownership is unknown.
                            if mismatch
                                || check.is_err()
                                    && !(0..root.free)
                                        .all(|index| root.listed(free + index).is_some())
                            {
                                return true;
                            }
                        }
                    }
                    false
                });
            } else if !damaged && number >= free {
                // The disjoint ranges together cover at most layout.blocks.
                let first = (number - free) * BLOCKS_PER_PAGE;
                let valid = self
                    .layout
                    .blocks
                    .saturating_sub(first)
                    .min(BLOCKS_PER_PAGE);
                allocated += page::allocated(&self.scratch[0], valid).ok_or(Status::Corrupt)?;
            }
        }
        self.allocated = allocated;
        self.health = if damaged || repair {
            Health::Damaged
        } else if unclean && !clean {
            Health::Unclean
        } else {
            Health::Good
        };
        Ok(damaged)
    }

    /// The record of `document`, and whether its page came or comes from the other place, so that
    /// its last change may be missing. `Corrupt`: both places of its page are damaged.
    /// `Io`: neither is good, and one cannot be read now.
    pub fn record(
        &mut self,
        disk: &mut impl Disk,
        document: u32,
    ) -> Result<(Record, bool), Status> {
        let (record, older) = self.read_record(disk, document)?;
        Ok((record, record.recovered || older))
    }

    /// The record that the root names. When only an older one can be read, or none, the volume
    /// needs a repair: nobody may take the older one for the last save.
    pub(crate) fn current_record(
        &mut self,
        disk: &mut impl Disk,
        document: u32,
    ) -> Result<Record, Status> {
        let status = match self.read_record(disk, document) {
            Ok((record, false)) => return Ok(record),
            Ok(_) => Status::Io,
            Err(status) => status,
        };
        Err(self.record_error(status))
    }

    fn record_error(&mut self, status: Status) -> Status {
        if self.health != Health::Uncertain {
            self.health = Health::Damaged;
        }
        status
    }

    /// A collection can be removed only after checking the current personal records.
    pub(crate) fn collection_in_use(
        &mut self,
        disk: &mut impl Disk,
        index: usize,
    ) -> Result<bool, Status> {
        if !(1..=COLLECTIONS).contains(&index) {
            return Err(Status::Range);
        }
        match self.health {
            Health::Uncertain => return Err(Status::Unknown),
            Health::Damaged => return Err(Status::Corrupt),
            Health::Good | Health::Unclean => {}
        }
        for page in 0..self.table.root.records {
            match self.load(disk, page) {
                Ok(Found::Current) => {}
                Ok(Found::CurrentUnclean) => self.health = Health::Unclean,
                Ok(Found::Recovered | Found::Unread) => return Err(self.record_error(Status::Io)),
                Err(status) => return Err(self.record_error(status)),
            }
            let first = page * RECORDS_PER_PAGE;
            for document in first..(first + RECORDS_PER_PAGE).min(self.layout.documents) {
                if (PER_DOMAIN as u32..FIRST_NEW).contains(&document) {
                    continue;
                }
                let bytes = &self.scratch[0][record_at(document).1];
                let record = Record::decode(bytes, self.table.clocks[0], self.layout.blocks)
                    .map_err(|status| self.record_error(status))?;
                if usize::from(record.collection) == index {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// `true`: from the place that the root does not name.
    fn read_record(
        &mut self,
        disk: &mut impl Disk,
        document: u32,
    ) -> Result<(Record, bool), Status> {
        let (page, range) = record_at(document);
        if (PER_DOMAIN as u32..FIRST_NEW).contains(&document) || document >= self.layout.documents {
            return Err(Status::Range);
        }
        if page >= self.table.root.records {
            return Ok((Record::default(), false));
        }
        let found = self.load(disk, page)?;
        let record = Record::decode(
            &self.scratch[0][range],
            self.table.clocks[0],
            self.layout.blocks,
        )?;
        Ok((record, matches!(found, Found::Recovered | Found::Unread)))
    }

    /// Read a map or content block into `out`. The only way to a block, so that nothing
    /// uses one whose checksum does not fit.
    fn block(
        &self,
        disk: &mut impl Disk,
        (block, sum): (u32, u64),
        map: bool,
        out: &mut Block,
    ) -> Result<(), Status> {
        disk.read_run(self.layout.block(block), out)?;
        if block_sum(&self.table.root.volume, out) != sum || map && !map_end(out) {
            return Err(Status::Corrupt);
        }
        Ok(())
    }

    /// The map entry of content block `index` of a version, or the map block itself that
    /// lies `above` levels over the content.
    fn find(
        &self,
        disk: &mut impl Disk,
        version: &Version,
        index: u64,
        above: u8,
        map: &mut Block,
    ) -> Result<(u32, u64), Status> {
        let mut at = (version.top, version.check);
        for level in (above..depth(version.length).ok_or(Status::Corrupt)?).rev() {
            self.block(disk, at, true, map)?;
            let entry = index / (ENTRIES as u64).pow(u32::from(level)) % ENTRIES as u64;
            at = map_entry(map, entry as usize, self.layout.blocks)?.ok_or(Status::Corrupt)?;
        }
        Ok(at)
    }

    /// Read content block `index` of a version: the number of its bytes that count. The
    /// caller compares the checksum of the whole content where it reads all of it.
    pub fn read(
        &self,
        disk: &mut impl Disk,
        version: &Version,
        index: u64,
        out: &mut Block,
    ) -> Result<usize, Status> {
        if version.damaged {
            return Err(Status::Corrupt);
        }
        let left = index
            .checked_mul(CHUNK as u64)
            .and_then(|start| version.length.checked_sub(start))
            .filter(|left| *left != 0)
            .ok_or(Status::Range)?;
        let at = self.find(disk, version, index, 0, out)?;
        self.block(disk, at, false, out)?;
        Ok(left.min(CHUNK as u64) as usize)
    }

    /// Visit every block of a version with its checksum, and whether it is a map block. A
    /// map block was read and fits before it is visited.
    fn walk<D: Disk>(
        &self,
        disk: &mut D,
        version: &Version,
        mut visit: impl FnMut(&mut D, (u32, u64), bool) -> Result<(), Status>,
    ) -> Result<(), Status> {
        if version.damaged {
            return Ok(());
        }
        let content = version.length.div_ceil(CHUNK as u64);
        let mut map = [0; CHUNK];
        for above in 0..depth(version.length).ok_or(Status::Corrupt)? {
            let each = (ENTRIES as u64).pow(u32::from(above) + 1);
            for part in 0..content.div_ceil(each) {
                let at = self.find(disk, version, part * each, above + 1, &mut map)?;
                self.block(disk, at, true, &mut map)?;
                visit(disk, at, true)?;
                if above == 0 {
                    for entry in 0..(content - part * each).min(each) {
                        let at = map_entry(&map, entry as usize, self.layout.blocks)?;
                        visit(disk, at.ok_or(Status::Corrupt)?, false)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Begin a save of `length` bytes. `others` are the uploads that run at the same time;
    /// they keep their blocks. A full volume is refused here, before anything is written.
    pub fn begin(
        &mut self,
        disk: &mut impl Disk,
        others: &[&Upload],
        document: u32,
        expected: u64,
        name: &[u8],
        length: u64,
    ) -> Result<Upload, Status> {
        let mut upload = Upload::NONE;
        let target = (document, expected);
        self.begin_in(disk, &mut upload, others, target, name, length, 0)?;
        Ok(upload)
    }

    /// `begin` in memory of the caller, because an upload is large. After it, so many saves of
    /// the longest document must still fit, one after another.
    #[allow(clippy::too_many_arguments)]
    pub fn begin_in(
        &mut self,
        disk: &mut impl Disk,
        upload: &mut Upload,
        others: &[&Upload],
        (document, expected): (u32, u64),
        name: &[u8],
        length: u64,
        saves: usize,
    ) -> Result<(), Status> {
        upload.epoch = BROKEN;
        if !valid_name(name) || length > ONE_COMMIT {
            return Err(Status::Range);
        }
        self.ready(disk)?;
        if !self.can_stage(document, true) {
            return Err(Status::Range);
        }
        let record = self.record_to_change(disk, document)?;
        if record.revision != expected {
            return Err(Status::Stale);
        }
        (upload.document, upload.expected) = (document, expected);
        upload.name = [0; NAME];
        upload.name[..name.len()].copy_from_slice(name);
        (upload.name_length, upload.length) = (name.len(), length);
        (upload.received, upload.content_sum) = (0, FNV_OFFSET);
        (upload.blocks.count, upload.next, upload.filled) = (0, 0, [0; 2]);
        upload.top = (0, 0);
        upload.content.fill(0);
        upload.maps.iter_mut().for_each(page::empty_map);
        let wanted = needed(length);
        let longest = if saves == 0 { 0 } else { needed(ONE_COMMIT) };
        // A map page with fewer free blocks would spread the version over too many of them.
        let least = wanted.max(longest).div_ceil(VERSION_PAGES);
        // Each save can leave one page with too few for the next.
        let mut room = saves * (longest + least.saturating_sub(1));
        let mut free = 0;
        while upload.blocks.count < wanted || room != 0 {
            if free == self.layout.free_pages {
                return Err(Status::Full);
            }
            self.free_page(disk, free)?;
            let first = free * BLOCKS_PER_PAGE;
            let end = self.layout.blocks.min(first + BLOCKS_PER_PAGE);
            let page = &self.scratch[0];
            let is_free = |block: &u32| {
                !in_use(page, *block) && !others.iter().any(|o| o.blocks.as_slice().contains(block))
            };
            if (first..end).filter(is_free).take(least).count() < least {
                free += 1;
                continue;
            }
            for block in (first..end).filter(is_free) {
                if upload.blocks.count < wanted {
                    upload.blocks.push(block)?;
                } else if room != 0 {
                    room -= 1;
                } else {
                    break;
                }
            }
            free += 1;
        }
        let mut dropped = Dropped::default();
        let mut after = record;
        self.drop_version(disk, &mut dropped, after.push_history())?;
        self.plan(
            disk,
            self.pages_to_write(upload.document),
            &upload.blocks,
            &dropped,
        )?;
        if dropped.kept {
            self.read_anew(disk)?;
        }
        (upload.epoch, upload.kept) = (self.epoch, dropped.kept);
        Ok(())
    }

    /// Check, before the first write of a commit, every free map page that it writes again
    /// and that the root can name all its pages.
    fn plan(
        &mut self,
        disk: &mut impl Disk,
        records: usize,
        new: &Blocks,
        dropped: &Dropped,
    ) -> Result<(), Status> {
        let (mut from, mut pages) = (0, records);
        while let Some(free) = self.next_free(disk, from, new, dropped)? {
            self.free_page(disk, free)?;
            let mut agree = true;
            for version in dropped.as_slice() {
                self.walk(disk, version, |_, (block, _), _| {
                    agree &= block / BLOCKS_PER_PAGE != free || in_use(&self.scratch[0], block);
                    Ok(())
                })?;
            }
            if !agree {
                return Err(self.disagree());
            }
            (from, pages) = (free + 1, pages + 1);
        }
        if pages > COMMIT_PAGES {
            return Err(Status::Full);
        }
        Ok(())
    }

    /// The first free map page from `from` on that covers a block of `new` or `dropped`.
    fn next_free(
        &self,
        disk: &mut impl Disk,
        from: u32,
        new: &Blocks,
        dropped: &Dropped,
    ) -> Result<Option<u32>, Status> {
        let mut first = None;
        let mut visit = |block: u32| {
            let page = block / BLOCKS_PER_PAGE;
            if page >= from && first.is_none_or(|first| page < first) {
                first = Some(page);
            }
        };
        new.as_slice().iter().for_each(|block| visit(*block));
        for version in dropped.as_slice() {
            self.walk(disk, version, |_, (block, _), _| {
                visit(block);
                Ok(())
            })?;
        }
        Ok(first)
    }

    /// The record of `document`, from a page that may be written again.
    fn record_to_change(&mut self, disk: &mut impl Disk, document: u32) -> Result<Record, Status> {
        let page = record_at(document).0;
        if page < self.table.root.records {
            self.current(disk, page)?;
        }
        // This reads the page again, and that read can fail: an older record is no conflict.
        match self.read_record(disk, document)? {
            (record, false) => Ok(record),
            _ => Err(self.record_error(Status::Io)),
        }
    }

    /// Add a version whose blocks become free.
    fn drop_version(
        &self,
        disk: &mut impl Disk,
        dropped: &mut Dropped,
        version: Option<Version>,
    ) -> Result<(), Status> {
        let Some(version) = version else {
            return Ok(());
        };
        let mut fits = || self.walk(disk, &version, |_, _, _| Ok(()));
        // shortcut: the blocks of an old version that is damaged or cannot be read stay in
        // use, until a repair counts them again. Refusing would stop every later save.
        if fits().is_err() && fits().is_err() {
            dropped.kept = true;
            return Ok(());
        }
        *dropped
            .versions
            .get_mut(dropped.count)
            .ok_or(Status::Range)? = version;
        dropped.count += 1;
        Ok(())
    }

    /// Load free map page `free` into `page`; one that was never used is all free.
    fn free_page(&mut self, disk: &mut impl Disk, free: u32) -> Result<(), Status> {
        if free < self.table.root.free {
            self.current(disk, self.layout.record_pages() + free)?;
        } else {
            self.scratch[0] = [0; CHUNK];
        }
        Ok(())
    }

    /// Add the next bytes of the content. After an error the upload is of no use.
    pub fn append(
        &mut self,
        disk: &mut impl Disk,
        upload: &mut Upload,
        bytes: &[u8],
    ) -> Result<(), Status> {
        if upload.epoch != self.epoch {
            return Err(Status::Io);
        }
        self.receive(disk, upload, bytes)
            .inspect_err(|_| upload.epoch = BROKEN)
    }

    fn receive(
        &mut self,
        disk: &mut impl Disk,
        upload: &mut Upload,
        mut bytes: &[u8],
    ) -> Result<(), Status> {
        if bytes.len() as u64 > upload.length - upload.received {
            return Err(Status::Range);
        }
        upload.content_sum = checksum_update(upload.content_sum, bytes);
        while !bytes.is_empty() {
            let at = upload.received as usize % CHUNK;
            let (now, rest) = bytes.split_at(bytes.len().min(CHUNK - at));
            upload.content[at..at + now.len()].copy_from_slice(now);
            upload.received += now.len() as u64;
            bytes = rest;
            if upload.received.is_multiple_of(CHUNK as u64) || upload.received == upload.length {
                let content = core::mem::replace(&mut upload.content, [0; CHUNK]);
                self.put(disk, upload, 0, &content)?;
            }
        }
        Ok(())
    }

    /// Write a block and enter it in the map block above it. A map block that is full, or
    /// the last of its level, is written in the same way.
    fn put(
        &mut self,
        disk: &mut impl Disk,
        upload: &mut Upload,
        level: usize,
        block: &Block,
    ) -> Result<(), Status> {
        let number = upload.take()?;
        write_block(disk, self.layout.block(number), block)?;
        let sum = block_sum(&self.table.root.volume, block);
        if level == usize::from(depth(upload.length).ok_or(Status::Range)?) {
            upload.top = (number, sum);
            return Ok(());
        }
        put_map_entry(&mut upload.maps[level], upload.filled[level], number, sum);
        upload.filled[level] += 1;
        if upload.filled[level] == ENTRIES || upload.received == upload.length {
            let map = upload.maps[level];
            page::empty_map(&mut upload.maps[level]);
            upload.filled[level] = 0;
            self.put(disk, upload, level + 1, &map)?;
        }
        Ok(())
    }

    /// Finish the save: the document has its new version and keeps the two before it. The
    /// answer is its revision. After an error other than `Unknown` nothing changed.
    pub fn commit(
        &mut self,
        disk: &mut impl Disk,
        upload: &Upload,
        request_id: u64,
    ) -> Result<u64, Status> {
        if upload.received != upload.length || request_id == 0 {
            return Err(Status::Range);
        }
        self.ready(disk)?;
        if upload.kept {
            self.confirm(disk)?;
        }
        let mut record = self.record_to_change(disk, upload.document)?;
        if record.revision != upload.expected {
            return Err(Status::Stale);
        }
        let clock = self.table.clocks[0].checked_add(1).ok_or(Status::Full)?;
        if !record.present {
            // A new document never inherits the origin of a removed one.
            record.end_incarnation();
        }
        let mut dropped = Dropped::default();
        self.drop_version(disk, &mut dropped, record.push_history())?;
        self.plan(
            disk,
            self.pages_to_write(upload.document),
            &upload.blocks,
            &dropped,
        )?;
        // Also after a flush that failed just now.
        if upload.epoch != self.epoch || dropped.kept && !upload.kept {
            return Err(Status::Io);
        }
        if record.state == State::Lost {
            record.created = 0;
        }
        touch(&mut record, request_id, clock)?;
        record.present = true;
        (record.state, record.recovered) = (State::Ordinary, false);
        record.current = Version {
            revision: record.revision,
            length: upload.length,
            remaining: upload.length,
            damaged: false,
            wrong: false,
            content_sum: upload.content_sum,
            origin: 0,
            name: upload.name,
            name_length: upload.name_length,
            top: upload.top.0,
            check: upload.top.1,
        };
        let records = [(upload.document, record)];
        self.finish(disk, &records, &upload.blocks, &dropped, request_id)?;
        Ok(record.revision)
    }

    /// Change up to `EDITS` documents in one commit, or none of them. Each edit names the
    /// document and the revision that it expects. The answer is the revision of the last.
    pub fn change(
        &mut self,
        disk: &mut impl Disk,
        edits: &[(u32, u64, Edit)],
        request_id: u64,
    ) -> Result<u64, Status> {
        if edits.is_empty() || edits.len() > EDITS || request_id == 0 {
            return Err(Status::Range);
        }
        self.ready(disk)?;
        let clock = self.table.clocks[0].checked_add(1).ok_or(Status::Full)?;
        let mut records = [(0, Record::default()); EDITS];
        let mut dropped = Dropped::default();
        let mut last = 0;
        for (index, (document, expected, edit)) in edits.iter().enumerate() {
            if records[..index].iter().any(|(other, _)| other == document) {
                return Err(Status::Invalid);
            }
            let mut record = self.record_to_change(disk, *document)?;
            let missing = match edit {
                Edit::Purge => !record.used(),
                Edit::Restore(slot) => *slot >= record.history_count,
                _ => !record.present,
            };
            if missing {
                return Err(Status::NotFound);
            }
            if record.revision != *expected {
                return Err(Status::Stale);
            }
            match *edit {
                Edit::Delete => {
                    self.drop_version(disk, &mut dropped, record.push_history())?;
                    record.present = false;
                    record.current = Version::default();
                    (record.collection, record.tags, record.kind) = (0, 0, 0);
                }
                Edit::Purge => {
                    while record.history_count != 0 {
                        let old = record.take_history(0);
                        self.drop_version(disk, &mut dropped, Some(old))?;
                    }
                    if !record.present {
                        record.end_incarnation();
                        (record.state, record.recovered) = (State::Ordinary, false);
                    }
                }
                Edit::Rename(name) => {
                    if !valid_name(name) {
                        return Err(Status::Range);
                    }
                    record.current.name = [0; NAME];
                    record.current.name[..name.len()].copy_from_slice(name);
                    record.current.name_length = name.len();
                }
                Edit::Restore(slot) => {
                    let restored = record.take_history(slot);
                    if restored.damaged {
                        return Err(Status::Corrupt);
                    }
                    // There is room: the restored version left it.
                    record.push_history();
                    record.present = true;
                    record.current = Version {
                        revision: record.revision.checked_add(1).ok_or(Status::Full)?,
                        ..restored
                    };
                }
                Edit::Meta {
                    tags,
                    kind,
                    collection,
                } => {
                    let place = usize::from(collection);
                    if place > COLLECTIONS || place != 0 && !self.table.collection(0, place).present
                    {
                        return Err(Status::Range);
                    }
                    (record.tags, record.kind, record.collection) = (tags, kind, collection);
                }
            }
            touch(&mut record, request_id, clock)?;
            last = record.revision;
            records[index] = (*document, record);
        }
        let records = &mut records[..edits.len()];
        records.sort_unstable_by_key(|(document, _)| *document);
        match self.plan(disk, records.len(), &Blocks::NONE, &dropped) {
            // The blocks lie under more free map pages than one commit can name. Each
            // version alone fits, because one commit wrote it.
            Err(Status::Full) if edits.len() == 1 && dropped.count > 1 => {
                let document = edits[0].0;
                let mut record = self.record_to_change(disk, document)?;
                let mut oldest = Dropped::default();
                let last = record.take_history(record.history_count - 1);
                self.drop_version(disk, &mut oldest, Some(last))?;
                self.plan(disk, 1, &Blocks::NONE, &oldest)?;
                let records = [(document, record)];
                self.finish(disk, &records, &Blocks::NONE, &oldest, request_id)?;
                return self.change(disk, edits, request_id);
            }
            result => result?,
        }
        self.finish(disk, records, &Blocks::NONE, &dropped, request_id)?;
        if edits.iter().any(|(_, _, edit)| *edit == Edit::Purge) {
            // The other place of the page still has the removed versions, with their names.
            // The removal is durable, so an error here is no failure for the person; the
            // names then stay in that place until the page is written again.
            let _ = self.finish(
                disk,
                records,
                &Blocks::NONE,
                &Dropped::default(),
                request_id,
            );
        }
        Ok(last)
    }

    /// The commit itself: `records`, by rising number, and the free map.
    fn finish(
        &mut self,
        disk: &mut impl Disk,
        records: &[(u32, Record)],
        new: &Blocks,
        dropped: &Dropped,
        request_id: u64,
    ) -> Result<(), Status> {
        if dropped.kept {
            self.read_anew(disk)?;
        }
        let mut change = Change::new(&self.table.root);
        let allocated = self
            .write_records(disk, &mut change, records)
            .and_then(|()| self.write_free(disk, &mut change, new, dropped))
            .inspect_err(|_| self.not_published())?;
        self.publish(disk, &change, request_id)?;
        self.allocated = allocated;
        Ok(())
    }

    /// Pages above the root may be on the disk now. A repair that broke off stays needed.
    fn not_published(&mut self) {
        if self.health == Health::Good {
            self.health = Health::Unclean;
        }
    }

    /// Make a `Damaged` volume writable again. Afterwards every page is good, every version
    /// has its own blocks or says that it is damaged, and a document of a page that was
    /// lost says so. `claims` is working memory: more blocks make it faster.
    ///
    /// The first commit of a repair says that it runs and the last one that it ended, so a
    /// power cut between them only means that the next repair begins again.
    ///
    /// A place that cannot be read may be readable later, so `Io` stops the repair and the
    /// volume stays read-only. With `give_up`, which the person asked for, such a place
    /// counts as lost.
    pub fn repair(
        &mut self,
        disk: &mut impl Disk,
        claims: &mut [Block],
        give_up: bool,
    ) -> Result<(), Status> {
        match self.health {
            Health::Damaged => {}
            Health::Uncertain => return Err(Status::Unknown),
            _ => return self.ready(disk),
        }
        // A number from the disk: no commit below may pass the last one.
        if claims.is_empty() || self.table.generation > u64::MAX >> 1 {
            return Err(Status::Full);
        }
        if self.table.root.unread && !give_up {
            return Err(Status::Io);
        }
        // The free map will not know the blocks of a running upload.
        self.epoch = next_epoch();
        // Everything is read again below, so a reset before this costs nothing.
        self.read_anew(disk)?;
        if self.scan(disk, true)? || self.table.root.repairing || self.recount {
            self.repair_records(disk, give_up)?;
            self.count_blocks(disk, claims, give_up)?;
        }
        let mut change = Change::new(&self.table.root);
        change.repairing = false;
        self.publish_repair(disk, &change)?;
        self.recount = false;
        if self.scan(disk, true)? {
            return Err(Status::Corrupt);
        }
        Ok(())
    }

    /// `publish` for a repair, which then reads everything back. The next commit goes over
    /// the other root, so this one must be whole: if not, the volume must be opened again,
    /// from that other root. A page that the drive lost is found only while the root names
    /// it.
    fn publish_repair(&mut self, disk: &mut impl Disk, change: &Change) -> Result<(), Status> {
        self.publish(disk, change, 1)?;
        let slot = Table::slot(self.table.generation);
        for index in 0..copy_sectors(VERSION_V7) {
            let mut sector = [0; SECTOR];
            let read = disk.read(address_v7(slot, index), &mut sector);
            if read.is_err() || sector != self.table.encode_sector(index) {
                self.health = Health::Uncertain;
                return Err(Status::Io);
            }
        }
        for (page, _) in &change.listed[..change.count] {
            match self.load(disk, u32::from(*page))? {
                Found::Current | Found::CurrentUnclean => {}
                Found::Recovered | Found::Unread => return Err(Status::Io),
            }
        }
        Ok(())
    }

    /// Write every record page that did not fit again, from its other place, or with
    /// `Lost` records when that is damaged as well.
    fn repair_records(&mut self, disk: &mut impl Disk, give_up: bool) -> Result<(), Status> {
        // `scan` skips a page of which a read failed. A broken-off attempt that is still in its
        // other place would count as the newest page after the first root below.
        for page in 0..self.table.root.records {
            match self.load(disk, page) {
                Ok(Found::CurrentUnclean) => self.clean(disk, page)?,
                Ok(Found::Unread) | Err(Status::Io) if !give_up => return Err(Status::Io),
                _ => {}
            }
        }
        let clock = self.table.clocks[0];
        let lost = Record {
            revision: clock,
            request_id: 1,
            created: clock,
            modified: clock,
            state: State::Lost,
            ..Record::default()
        };
        let mut change = Change::new(&self.table.root);
        change.repairing = true;
        for page in 0..self.table.root.records {
            let (readable, recovered) = match self.load(disk, page) {
                Ok(Found::Unread) | Err(Status::Io) if !give_up => return Err(Status::Io),
                Ok(Found::Recovered | Found::Unread) => (true, true),
                Err(Status::Corrupt | Status::Io) => (false, true),
                Ok(_) => (true, false),
                Err(status) => return Err(status),
            };
            let mut rewrite = recovered;
            for document in page * RECORDS_PER_PAGE..(page + 1) * RECORDS_PER_PAGE {
                let range = record_at(document).1;
                let known = !(PER_DOMAIN as u32..FIRST_NEW).contains(&document)
                    && document < self.layout.documents;
                let old = if readable {
                    Record::decode(&self.scratch[0][range.clone()], clock, self.layout.blocks)
                } else {
                    Err(Status::Corrupt)
                };
                let record = match old {
                    Ok(record) => Record {
                        recovered: record.recovered || recovered && record.used(),
                        ..record
                    },
                    Err(_) => {
                        rewrite = true;
                        if known {
                            lost
                        } else {
                            Record::default()
                        }
                    }
                };
                record.encode(&mut self.scratch[0][range]);
            }
            if !rewrite {
                continue;
            }
            self.write_page(disk, &mut change, page, recovered)?;
            if change.count == COMMIT_PAGES {
                self.publish_repair(disk, &change)?;
                change = Change::new(&self.table.root);
            }
        }
        // Also without a page: the free map must not be used until it is counted.
        self.publish_repair(disk, &change)
    }

    /// Build the free map again from the documents, `claims.len()` pages at a time.
    fn count_blocks(
        &mut self,
        disk: &mut impl Disk,
        claims: &mut [Block],
        give_up: bool,
    ) -> Result<(), Status> {
        let many = claims.len().min(COMMIT_PAGES);
        let claims = &mut claims[..many];
        // Two lost writes of one page leave an old page that looks right. Its blocks may
        // have another owner now, and only their content says whose they are.
        let mut verify = false;
        self.compare(disk, verify, give_up)?;
        let mut first = 0;
        while first < self.table.root.free {
            claims.iter_mut().for_each(|page| page.fill(0));
            if !self.claim_all(disk, claims, first, &mut verify, give_up)? {
                first = 0;
                continue;
            }
            let end = self.table.root.free.min(first + many as u32);
            let mut change = Change::new(&self.table.root);
            for (free, claimed) in (first..end).zip(&*claims) {
                self.scratch[0] = *claimed;
                self.write_page(disk, &mut change, self.layout.record_pages() + free, false)?;
            }
            self.publish_repair(disk, &change)?;
            first = end;
        }
        Ok(())
    }

    /// Read the content of the versions from a lost page, or of all, and store in the
    /// record whether it is right. Once per version: a read that fails only sometimes must
    /// not give two answers.
    fn compare(&mut self, disk: &mut impl Disk, all: bool, give_up: bool) -> Result<(), Status> {
        self.every_version(disk, |store, disk, recovered, version| {
            if !(all || recovered) {
                return Ok(Some(*version));
            }
            let mut content = [0; CHUNK];
            let (mut wrong, mut some) = (false, version.length == 0);
            let fits = store.walk(disk, version, |disk, (block, sum), map| {
                if !map {
                    match store.block(disk, (block, sum), false, &mut content) {
                        Err(Status::Corrupt) => wrong = true,
                        Err(Status::Io) if give_up => wrong = true,
                        result => {
                            result?;
                            some = true;
                        }
                    }
                }
                Ok(())
            });
            Ok(match fits {
                // Its map does not fit, or nothing of its content is left.
                Err(Status::Corrupt) => None,
                Err(Status::Io) if give_up => None,
                result => {
                    result?;
                    some.then_some(Version { wrong, ..*version })
                }
            })
        })
    }

    /// Enter the blocks of every version in `claims`, which begins at free map page
    /// `first`. A version whose block belongs to one before it is marked damaged, so the
    /// order decides: documents from a lost page come last, and in each of these two
    /// groups those whose content is right go first. A bad content alone costs nothing.
    /// Restart at the first page after reordering or dropping versions. A discarded
    /// version may already own blocks in a window that was published earlier.
    fn claim_all(
        &mut self,
        disk: &mut impl Disk,
        claims: &mut [Block],
        first: u32,
        verify: &mut bool,
        give_up: bool,
    ) -> Result<bool, Status> {
        let mut discarded = false;
        for turn in [(false, false), (false, true), (true, false), (true, true)] {
            let (mut shared, mut invalid) = (false, false);
            self.every_version(disk, |store, disk, recovered, version| {
                if (recovered, version.wrong) != turn || shared || invalid {
                    return Ok(Some(*version));
                }
                Ok(match store.claim(disk, version, claims, first)? {
                    Claim::Mine => Some(*version),
                    Claim::Taken if !recovered && !*verify => {
                        shared = true;
                        Some(*version)
                    }
                    Claim::Unread if !give_up => return Err(Status::Io),
                    Claim::Damaged => {
                        // A duplicate in this map can leave partial claims in the window.
                        invalid = true;
                        None
                    }
                    Claim::Taken | Claim::Unread => {
                        discarded = true;
                        None
                    }
                })
            })?;
            if invalid {
                return Ok(false);
            }
            if shared {
                self.compare(disk, true, give_up)?;
                *verify = true;
                return Ok(false);
            }
        }
        Ok(!discarded)
    }

    /// Let `visit` replace each version; `None` marks it damaged. It also gets whether the
    /// document is from a lost page.
    fn every_version<D: Disk>(
        &mut self,
        disk: &mut D,
        mut visit: impl FnMut(&Self, &mut D, bool, &Version) -> Result<Option<Version>, Status>,
    ) -> Result<(), Status> {
        for document in 0..self.table.root.records * RECORDS_PER_PAGE {
            let (page, range) = record_at(document);
            if document % RECORDS_PER_PAGE == 0 {
                self.current(disk, page)?;
            }
            let (clock, blocks) = (self.table.clocks[0], self.layout.blocks);
            let old = Record::decode(&self.scratch[0][range.clone()], clock, blocks)?;
            let mut record = old;
            let versions = core::iter::once(&mut record.current).chain(&mut record.history);
            for version in versions.filter(|version| version.revision != 0) {
                *version = visit(self, disk, old.recovered, version)?.unwrap_or(Version {
                    damaged: true,
                    wrong: false,
                    top: 0,
                    check: 0,
                    ..*version
                });
            }
            if record != old {
                record.encode(&mut self.scratch[0][range]);
                let mut change = Change::new(&self.table.root);
                self.write_page(disk, &mut change, page, false)?;
                // This reads the same page back into `page`.
                self.publish_repair(disk, &change)?;
            }
        }
        Ok(())
    }

    fn claim(
        &self,
        disk: &mut impl Disk,
        version: &Version,
        claims: &mut [Block],
        first: u32,
    ) -> Result<Claim, Status> {
        let count = claims.len();
        let place = |block: u32| {
            let page = (block / BLOCKS_PER_PAGE).checked_sub(first)? as usize;
            (page < count).then_some(page)
        };
        let mut taken = false;
        let fits = self.walk(disk, version, |_, (block, _), _| {
            taken |= place(block).is_some_and(|page| in_use(&claims[page], block));
            Ok(())
        });
        match fits {
            Err(Status::Corrupt) => return Ok(Claim::Damaged),
            Err(Status::Io) => return Ok(Claim::Unread),
            result => result?,
        }
        if taken {
            return Ok(Claim::Taken);
        }
        let mut twice = false;
        self.walk(disk, version, |_, (block, _), _| {
            if let Some(page) = place(block) {
                twice |= in_use(&claims[page], block);
                mark(&mut claims[page], block, true);
            }
            Ok(())
        })?;
        Ok(if twice { Claim::Damaged } else { Claim::Mine })
    }

    /// Whether a commit may begin, after the cleaning that it needs.
    pub(crate) fn ready(&mut self, disk: &mut impl Disk) -> Result<(), Status> {
        if self.health == Health::Unclean {
            self.scan(disk, true)?;
        }
        match self.health {
            // A purge takes two.
            Health::Good if self.table.generation >= u64::MAX - 1 => Err(Status::Full),
            Health::Good => Ok(()),
            Health::Uncertain => Err(Status::Unknown),
            _ => Err(Status::Corrupt),
        }
    }

    fn write_records(
        &mut self,
        disk: &mut impl Disk,
        change: &mut Change,
        records: &[(u32, Record)],
    ) -> Result<(), Status> {
        for records in records.chunk_by(|a, b| record_at(a.0).0 == record_at(b.0).0) {
            let page = record_at(records[0].0).0;
            if !self.can_stage(records[0].0, true) {
                return Err(Status::Range);
            }
            if page >= self.table.root.records {
                for empty in self.table.root.records..page {
                    self.scratch[0] = [0; CHUNK];
                    self.write_page(disk, change, empty, false)?;
                }
                self.scratch[0] = [0; CHUNK];
            } else {
                self.current(disk, page)?;
            }
            for (document, record) in records {
                record.encode(&mut self.scratch[0][record_at(*document).1]);
            }
            self.write_page(disk, change, page, false)?;
        }
        Ok(())
    }

    /// Mark `new` used and `dropped` free, one page at a time by rising number.
    fn write_free(
        &mut self,
        disk: &mut impl Disk,
        change: &mut Change,
        new: &Blocks,
        dropped: &Dropped,
    ) -> Result<u32, Status> {
        let mut from = 0;
        let mut allocated = self.allocated;
        let total = self.layout.blocks;
        while let Some(free) = self.next_free(disk, from, new, dropped)? {
            self.free_page(disk, free)?;
            let mut page = self.scratch[0];
            let mut agree = true;
            let mut set = |block: u32, used: bool| {
                if block / BLOCKS_PER_PAGE == free {
                    if block >= total || in_use(&page, block) == used {
                        agree = false;
                        return;
                    }
                    match used {
                        true if allocated < total => allocated += 1,
                        false if allocated > 0 => allocated -= 1,
                        _ => agree = false,
                    }
                    mark(&mut page, block, used);
                }
            };
            new.as_slice().iter().for_each(|block| set(*block, true));
            for version in dropped.as_slice() {
                self.walk(disk, version, |_, (block, _), _| {
                    set(block, false);
                    Ok(())
                })?;
            }
            if !agree {
                return Err(self.disagree());
            }
            self.scratch[0] = page;
            self.write_page(disk, change, self.layout.record_pages() + free, false)?;
            from = free + 1;
        }
        Ok(allocated)
    }

    /// The free map and the documents name different blocks.
    fn disagree(&mut self) -> Status {
        (self.health, self.recount) = (Health::Damaged, true);
        Status::Corrupt
    }

    /// Write `page` to the place that is not in use. With `stay` it goes to the current
    /// place, because a repair found that only the other one is good.
    fn write_page(
        &mut self,
        disk: &mut impl Disk,
        change: &mut Change,
        number: u32,
        stay: bool,
    ) -> Result<(), Status> {
        let kind = self.layout.kind(number);
        let generation = self.table.generation + 1;
        let volume = &self.table.root.volume;
        let sum = seal(&mut self.scratch[0], kind, number, generation, volume);
        change.add(number, sum)?;
        if stay {
            change.stay();
        }
        let second = self.table.root.second(number);
        if !self.table.root.used(&self.layout, number) {
            // Nothing read these places yet.
            for place in [false, true] {
                disk.write(self.layout.sector(number, place), &[0; SECTOR])?;
            }
            self.confirm(disk)?;
            let end = match kind {
                Kind::Records => (&mut change.records, number + 1),
                Kind::Free => (&mut change.free, number + 1 - self.layout.record_pages()),
            };
            *end.0 = end.1.max(*end.0);
        }
        write_block(
            disk,
            self.layout.sector(number, second == stay),
            &self.scratch[0],
        )
    }

    /// Make the content and the pages durable, then write the root that makes them count.
    fn publish(
        &mut self,
        disk: &mut impl Disk,
        change: &Change,
        request_id: u64,
    ) -> Result<(), Status> {
        self.write_root(disk, 0, &[], None, Some(change), request_id)
    }

    /// Commit a root. `objects` and `collections` belong to the domains that live in it; the
    /// caller enters them in the table afterwards.
    pub(crate) fn write_root(
        &mut self,
        disk: &mut impl Disk,
        domain: usize,
        objects: &[(usize, Entry)],
        collections: Option<&[Collection; LEGACY_DOMAINS * COLLECTIONS]>,
        change: Option<&Change>,
        request_id: u64,
    ) -> Result<(), Status> {
        if let Err(status) = self.confirm(disk) {
            self.not_published();
            return Err(status);
        }
        let mut clocks = self.table.clocks;
        clocks[domain] += 1;
        let next = Next {
            format: VERSION_V7,
            generation: self.table.generation + 1,
            request_id,
            clocks,
            objects,
            collections: collections.unwrap_or(&self.table.collections),
            change,
        };
        match self.table.write_next(disk, &next) {
            Ok(()) => {
                self.table.generation += 1;
                self.table.request_id = request_id;
                self.table.clocks = clocks;
                if let Some(change) = change {
                    self.table.root.apply(change);
                }
                Ok(())
            }
            Err(Some(status)) => {
                self.not_published();
                Err(status)
            }
            Err(None) => {
                self.epoch = next_epoch();
                self.health = Health::Uncertain;
                Err(Status::Unknown)
            }
        }
    }
}
