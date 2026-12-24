//! Table v7 on a disk: open, save and read the documents of domain 0.
//!
//! A save writes content, map blocks and pages, flushes, writes the root and flushes
//! again. Nothing that the current root names is written before the new root is durable.
//! Documents above 1 MiB and removal in steps are not here yet. A volume that needs a
//! repair is only read until `Store::repair`.
use crate::page::{
    self, block_sum, depth, in_use, map_end, map_entry, mark, put_map_entry, record_at, seal,
    Block, Change, Found, Kind, Layout, Record, State, Version, Volume, BLOCKS_PER_PAGE,
    COMMIT_PAGES, ENTRIES, RECORD, RECORDS_PER_PAGE,
};
use crate::table::{
    address, copy_sectors, recover_or_unclaimed, Next, Recovered, Table, VERSION_V7,
};
use crate::{
    checksum_update, valid_name, Disk, Status, CHUNK, FNV_OFFSET, HISTORY, NAME, PER_DOMAIN, SECTOR,
};
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Longest document that one commit saves.
pub const ONE_COMMIT: u64 = 1 << 20;
const CONTENT: usize = ONE_COMMIT as usize / CHUNK;
/// Its blocks: content, the lowest map blocks and one above them.
pub const SAVE_BLOCKS: usize = CONTENT + CONTENT.div_ceil(ENTRIES) + 1;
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
}

const BROKEN: u64 = u64::MAX;

fn next_epoch() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Relaxed)
}

impl Upload {
    fn take(&mut self) -> Result<u32, Status> {
        let block = *self.blocks.as_slice().get(self.next).ok_or(Status::Full)?;
        self.next += 1;
        Ok(block)
    }
}

/// What a repair found out about the blocks of a version.
#[derive(PartialEq, Eq)]
enum Claim {
    Mine,
    /// Another version has one of them.
    Taken,
    /// One of them is not what the version says it is.
    Damaged,
}

pub struct Store {
    table: Table,
    layout: Layout,
    health: Health,
    /// The free map and the documents did not agree, so a repair counts every block.
    recount: bool,
    page: Block,
    spare: Block,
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

/// The first free map page from `from` on that covers a block of `new` or `dropped`.
fn next_free(from: u32, new: &Blocks, dropped: &Blocks) -> Option<u32> {
    let all = new.as_slice().iter().chain(dropped.as_slice());
    all.map(|b| b / BLOCKS_PER_PAGE)
        .filter(|p| *p >= from)
        .min()
}

fn write_block(disk: &mut impl Disk, first: u64, block: &Block) -> Result<(), Status> {
    for (sector, bytes) in (first..).zip(block.as_chunks::<SECTOR>().0) {
        disk.write(sector, bytes)?;
    }
    Ok(())
}

impl Store {
    /// Make an empty volume. The caller knows that the range may be overwritten.
    pub fn create(disk: &mut impl Disk, sectors: u64, volume: Volume) -> Result<Self, Status> {
        let layout = Layout::of(sectors).ok_or(Status::Range)?;
        if volume == [0; 16] {
            return Err(Status::Invalid);
        }
        let mut store = Self {
            table: Table::EMPTY,
            layout,
            health: Health::Good,
            recount: false,
            page: [0; CHUNK],
            spare: [0; CHUNK],
            epoch: next_epoch(),
        };
        store.table.format = VERSION_V7;
        store.table.root.volume = volume;
        store.table.root.sectors = sectors;
        // Both roots of an older volume would win from the first one of this volume.
        for slot in 0..2 {
            for index in 0..copy_sectors(VERSION_V7) {
                disk.write(address(slot, index), &[0; SECTOR])?;
            }
        }
        store.flush(disk)?;
        // The records up to the first new document, and one free map page.
        let mut change = Change::new(&store.table.root);
        for page in 0..=record_at(FIRST_NEW).0 {
            store.page = [0; CHUNK];
            store.write_page(disk, &mut change, page, false)?;
        }
        store.page = [0; CHUNK];
        store.write_page(disk, &mut change, layout.record_pages(), false)?;
        store.publish(disk, &change, 1)?;
        Ok(store)
    }

    /// Open a volume. It writes only to make places of a broken-off attempt invalid,
    /// and a disk that refuses that leaves the volume `Unclean`.
    pub fn open(disk: &mut impl Disk, sectors: u64, read_only: bool) -> Result<Self, Status> {
        let layout = Layout::of(sectors).ok_or(Status::Range)?;
        let mut store = Self {
            table: Table::EMPTY,
            layout,
            health: Health::Good,
            recount: false,
            page: [0; CHUNK],
            spare: [0; CHUNK],
            epoch: next_epoch(),
        };
        match recover_or_unclaimed(disk, &mut store.table, sectors, &mut store.page)? {
            Recovered::Mounted(_) if store.table.format == VERSION_V7 => {}
            Recovered::Mounted(_) => return Err(Status::NotFound),
            Recovered::Unclaimed => return Err(Status::Foreign),
        }
        // A larger range than the volume was made for is not used.
        store.layout = Layout::of(store.table.root.sectors).ok_or(Status::Corrupt)?;
        if store.table.root.suspect {
            // The pages of the newest root may lie above this one. Only a repair may
            // touch them.
            store.health = Health::Damaged;
        } else if read_only {
            store.scan(disk, false)?;
        } else {
            // What the last session wrote must be durable before it is built upon.
            store.flush(disk)?;
            if store.scan(disk, true).is_err() {
                store.health = Health::Unclean;
            }
        }
        Ok(store)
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

    fn load(&mut self, disk: &mut impl Disk, number: u32) -> Result<Found, Status> {
        let (root, generation) = (&self.table.root, self.table.generation);
        page::load(
            disk,
            &self.layout,
            root,
            generation,
            number,
            &mut self.page,
            &mut self.spare,
        )
    }

    fn flush(&mut self, disk: &mut impl Disk) -> Result<(), Status> {
        disk.flush().inspect_err(|_| self.epoch = next_epoch())
    }

    /// Load a page on the way to a write. A page that came from its other place is the last
    /// good copy, and the write would go over it: the volume becomes read-only instead.
    fn current(&mut self, disk: &mut impl Disk, number: u32) -> Result<(), Status> {
        match self.load(disk, number) {
            Ok(Found::Current) => Ok(()),
            Ok(Found::CurrentUnclean) => {
                self.health = Health::Unclean;
                self.make_invalid(disk, number)?;
                self.flush(disk)?;
                self.health = Health::Good;
                Ok(())
            }
            Ok(Found::Recovered) | Err(Status::Corrupt) => {
                self.health = Health::Damaged;
                Err(Status::Corrupt)
            }
            Err(status) => Err(status),
        }
    }

    /// Overwrite the place of a page that is not in use.
    fn make_invalid(&self, disk: &mut impl Disk, number: u32) -> Result<(), Status> {
        let other = !self.table.root.second(number);
        disk.write(self.layout.sector(number, other), &[0; SECTOR])
    }

    /// Read both places of every used page and set the health. With `clean`, places that
    /// need it are made invalid and flushed; `Good` then means that a commit may begin.
    /// The answer is whether a page did not fit.
    fn scan(&mut self, disk: &mut impl Disk, clean: bool) -> Result<bool, Status> {
        let (mut unclean, mut damaged) = (false, false);
        let repair = self.recount || self.table.root.suspect || self.table.root.repairing;
        let free = self.layout.record_pages();
        let root = &self.table.root;
        for number in (0..root.records).chain(free..free + root.free) {
            match self.load(disk, number) {
                Ok(Found::Current) => {}
                Ok(Found::CurrentUnclean) => {
                    unclean = true;
                    if clean {
                        self.make_invalid(disk, number)?;
                    }
                }
                Ok(Found::Recovered) | Err(Status::Corrupt) => damaged = true,
                Err(status) => return Err(status),
            }
        }
        if unclean && clean {
            self.flush(disk)?;
        }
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
    pub fn record(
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
        let record = Record::decode(&self.page[range], self.table.clocks[0], self.layout.blocks)?;
        Ok((record, record.recovered || found == Found::Recovered))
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

    /// Every block of a version, content and map.
    fn blocks_of(&self, disk: &mut impl Disk, version: &Version) -> Result<Blocks, Status> {
        let mut blocks = Blocks::NONE;
        self.walk(disk, version, |_, (block, _), _| blocks.push(block))?;
        Ok(blocks)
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
        if !valid_name(name) || length > ONE_COMMIT {
            return Err(Status::Range);
        }
        self.ready(disk)?;
        // Only the page after the last used one can be new.
        if record_at(document).0 > self.table.root.records {
            return Err(Status::Range);
        }
        let record = self.record_to_change(disk, document)?;
        if record.revision != expected {
            return Err(Status::Stale);
        }
        let mut upload = Upload {
            document,
            expected,
            name: [0; NAME],
            name_length: name.len(),
            length,
            received: 0,
            content_sum: FNV_OFFSET,
            blocks: Blocks::NONE,
            next: 0,
            content: [0; CHUNK],
            maps: [[0; CHUNK]; 2],
            filled: [0; 2],
            top: (0, 0),
            epoch: self.epoch,
        };
        upload.name[..name.len()].copy_from_slice(name);
        upload.maps.iter_mut().for_each(page::empty_map);
        let wanted = needed(length);
        let mut free = 0;
        while upload.blocks.count < wanted {
            if free == self.layout.free_pages {
                return Err(Status::Full);
            }
            self.free_page(disk, free)?;
            let first = free * BLOCKS_PER_PAGE;
            let end = self.layout.blocks.min(first + BLOCKS_PER_PAGE);
            for block in first..end {
                let taken = in_use(&self.page, block)
                    || others.iter().any(|o| o.blocks.as_slice().contains(&block));
                if !taken {
                    upload.blocks.push(block)?;
                    if upload.blocks.count == wanted {
                        break;
                    }
                }
            }
            free += 1;
        }
        // One commit writes the record page and this many free map pages.
        let dropped = self.dropped(disk, &record)?;
        let (mut from, mut pages) = (0, 1);
        while let Some(free) = next_free(from, &upload.blocks, &dropped) {
            self.free_page(disk, free)?;
            let mut old = dropped.as_slice().iter();
            if old.any(|b| b / BLOCKS_PER_PAGE == free && !in_use(&self.page, *b)) {
                return Err(self.disagree());
            }
            (from, pages) = (free + 1, pages + 1);
        }
        if pages > COMMIT_PAGES {
            return Err(Status::Full);
        }
        Ok(upload)
    }

    /// The record of `document`, from a page that may be written again.
    fn record_to_change(&mut self, disk: &mut impl Disk, document: u32) -> Result<Record, Status> {
        let page = record_at(document).0;
        if page < self.table.root.records {
            self.current(disk, page)?;
        }
        Ok(self.record(disk, document)?.0)
    }

    /// The blocks of the version that the next save of `record` drops.
    fn dropped(&mut self, disk: &mut impl Disk, record: &Record) -> Result<Blocks, Status> {
        if !record.present || record.history_count < HISTORY {
            return Ok(Blocks::NONE);
        }
        match self.blocks_of(disk, &record.history[HISTORY - 1]) {
            // shortcut: the blocks of a damaged old version stay in use, until the repair
            // commit counts them again. Refusing would stop every later save.
            Err(Status::Corrupt) => Ok(Blocks::NONE),
            blocks => blocks,
        }
    }

    /// Load free map page `free` into `page`; one that was never used is all free.
    fn free_page(&mut self, disk: &mut impl Disk, free: u32) -> Result<(), Status> {
        if free < self.table.root.free {
            self.current(disk, self.layout.record_pages() + free)?;
        } else {
            self.page = [0; CHUNK];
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
        upload: Upload,
        request_id: u64,
    ) -> Result<u64, Status> {
        if upload.received != upload.length || request_id == 0 {
            return Err(Status::Range);
        }
        self.ready(disk)?;
        let mut record = self.record_to_change(disk, upload.document)?;
        if record.revision != upload.expected {
            return Err(Status::Stale);
        }
        let clock = self.table.clocks[0].checked_add(1).ok_or(Status::Full)?;
        let dropped = self.dropped(disk, &record)?;
        // Every page that this commit writes again is good, before the first write.
        let mut from = 0;
        while let Some(free) = next_free(from, &upload.blocks, &dropped) {
            self.free_page(disk, free)?;
            from = free + 1;
        }
        // Also after a flush that failed just now.
        if upload.epoch != self.epoch {
            return Err(Status::Io);
        }
        if record.present {
            record.history.rotate_right(1);
            record.history[0] = record.current;
            record.history_count = HISTORY.min(record.history_count + 1);
        } else {
            // A new document never inherits the origin of a removed one.
            (
                record.origin_revision,
                record.origin_created,
                record.origin_modified,
            ) = (0, 0, 0);
        }
        record.revision = record.revision.checked_add(1).ok_or(Status::Full)?;
        record.request_id = request_id;
        record.modified = clock;
        if record.created == 0 || record.state == State::Lost {
            record.created = clock;
        }
        record.present = true;
        (record.state, record.recovered) = (State::Ordinary, false);
        record.current = Version {
            revision: record.revision,
            length: upload.length,
            remaining: upload.length,
            damaged: false,
            content_sum: upload.content_sum,
            origin: 0,
            name: upload.name,
            name_length: upload.name_length,
            top: upload.top.0,
            check: upload.top.1,
        };
        let mut change = Change::new(&self.table.root);
        let written = self
            .write_record(disk, &mut change, upload.document, &record)
            .and_then(|()| self.write_free(disk, &mut change, &upload.blocks, &dropped));
        if let Err(status) = written {
            // Pages above the root may be on the disk now.
            if self.health == Health::Good {
                self.health = Health::Unclean;
            }
            return Err(status);
        }
        self.publish(disk, &change, request_id)?;
        Ok(record.revision)
    }

    /// Make a `Damaged` volume writable again. Afterwards every page is good, every version
    /// has its own blocks or says that it is damaged, and a document of a page that was
    /// lost says so. `claims` is working memory: more blocks make it faster.
    ///
    /// The first commit of a repair says that it runs and the last one that it ended, so a
    /// power cut between them only means that the next repair begins again.
    pub fn repair(&mut self, disk: &mut impl Disk, claims: &mut [Block]) -> Result<(), Status> {
        match self.health {
            Health::Damaged => {}
            Health::Uncertain => return Err(Status::Unknown),
            _ => return self.ready(disk),
        }
        // A number from the disk: no commit below may pass the last one.
        if claims.is_empty() || self.table.generation > u64::MAX >> 1 {
            return Err(Status::Full);
        }
        // The free map will not know the blocks of a running upload.
        self.epoch = next_epoch();
        self.flush(disk)?;
        if self.scan(disk, true)? || self.table.root.repairing || self.recount {
            self.discard_bad(disk)?;
            self.repair_records(disk)?;
            self.count_blocks(disk, claims)?;
        }
        let mut change = Change::new(&self.table.root);
        change.repairing = false;
        self.publish(disk, &change, 1)?;
        self.recount = false;
        if self.scan(disk, true)? {
            return Err(Status::Corrupt);
        }
        Ok(())
    }

    /// Overwrite every place that does not fit. A lost write in the current place can look
    /// right once the root no longer lists the page.
    fn discard_bad(&mut self, disk: &mut impl Disk) -> Result<(), Status> {
        let free = self.layout.record_pages();
        for number in (0..self.table.root.records).chain(free..free + self.table.root.free) {
            let second = self.table.root.second(number);
            match self.load(disk, number) {
                Ok(Found::Current | Found::CurrentUnclean) => continue,
                Ok(Found::Recovered) => {}
                Err(Status::Corrupt) => self.make_invalid(disk, number)?,
                Err(status) => return Err(status),
            }
            disk.write(self.layout.sector(number, second), &[0; SECTOR])?;
        }
        self.flush(disk)
    }

    /// Write every record page that did not fit again, from its other place, or with
    /// `Lost` records when that is damaged as well.
    fn repair_records(&mut self, disk: &mut impl Disk) -> Result<(), Status> {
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
            let recovered = match self.load(disk, page) {
                Ok(Found::Recovered) => true,
                Err(Status::Corrupt) => false,
                Ok(_) => continue,
                Err(status) => return Err(status),
            };
            for document in page * RECORDS_PER_PAGE..(page + 1) * RECORDS_PER_PAGE {
                let range = record_at(document).1;
                let known = !(PER_DOMAIN as u32..FIRST_NEW).contains(&document)
                    && document < self.layout.documents;
                let old = if recovered {
                    Record::decode(&self.page[range.clone()], clock, self.layout.blocks)
                } else {
                    Err(Status::Corrupt)
                };
                let record = match old {
                    Ok(record) => Record {
                        recovered: record.used(),
                        ..record
                    },
                    Err(_) if known => lost,
                    Err(_) => Record::default(),
                };
                record.encode(&mut self.page[range]);
            }
            self.write_page(disk, &mut change, page, true)?;
            if change.count == COMMIT_PAGES {
                self.publish(disk, &change, 1)?;
                change = Change::new(&self.table.root);
            }
        }
        // Also without a page: the free map must not be used until it is counted.
        self.publish(disk, &change, 1)
    }

    /// Build the free map again from the documents, `claims.len()` pages at a time.
    fn count_blocks(&mut self, disk: &mut impl Disk, claims: &mut [Block]) -> Result<(), Status> {
        let many = claims.len().min(COMMIT_PAGES);
        let claims = &mut claims[..many];
        // Two lost writes of one page leave an old page that looks right. Its blocks may
        // have another owner now, and only their content says whose they are.
        let mut verify = false;
        let mut first = 0;
        while first < self.table.root.free {
            claims.iter_mut().for_each(|page| page.fill(0));
            if !self.claim_all(disk, claims, first, verify)? {
                (verify, first) = (true, 0);
                continue;
            }
            let end = self.table.root.free.min(first + many as u32);
            let mut change = Change::new(&self.table.root);
            for (free, claimed) in (first..end).zip(&*claims) {
                self.page = *claimed;
                self.write_page(disk, &mut change, self.layout.record_pages() + free, false)?;
            }
            self.publish(disk, &change, 1)?;
            first = end;
        }
        Ok(())
    }

    /// Enter the blocks of every version in `claims`, which begins at free map page
    /// `first`. Documents from a lost page come last and prove every block, because theirs
    /// may have been used again. A version that cannot have its blocks is marked damaged.
    /// `false`: two other versions have the same block, so all of them must prove theirs.
    fn claim_all(
        &mut self,
        disk: &mut impl Disk,
        claims: &mut [Block],
        first: u32,
        verify: bool,
    ) -> Result<bool, Status> {
        for recovered in [false, true] {
            for document in 0..self.table.root.records * RECORDS_PER_PAGE {
                let (page, range) = record_at(document);
                if range.start == record_at(0).1.start {
                    self.current(disk, page)?;
                }
                let mut record = Record::decode(
                    &self.page[range.clone()],
                    self.table.clocks[0],
                    self.layout.blocks,
                )?;
                if record.recovered != recovered {
                    continue;
                }
                let mut changed = false;
                let versions = core::iter::once(&mut record.current).chain(&mut record.history);
                for version in versions.filter(|version| version.revision != 0) {
                    let prove = verify || recovered;
                    let claim = self.claim(disk, version, claims, first, prove);
                    if claim == Claim::Taken && !prove {
                        return Ok(false);
                    }
                    if claim != Claim::Mine {
                        (version.damaged, version.top, version.check) = (true, 0, 0);
                        changed = true;
                    }
                }
                if changed {
                    record.encode(&mut self.page[range]);
                    let mut change = Change::new(&self.table.root);
                    self.write_page(disk, &mut change, page, false)?;
                    self.publish(disk, &change, 1)?;
                }
            }
        }
        Ok(true)
    }

    fn claim(
        &self,
        disk: &mut impl Disk,
        version: &Version,
        claims: &mut [Block],
        first: u32,
        prove: bool,
    ) -> Claim {
        let count = claims.len();
        let place = |block: u32| {
            let page = (block / BLOCKS_PER_PAGE).checked_sub(first)? as usize;
            (page < count).then_some(page)
        };
        let mut content = [0; CHUNK];
        let mut taken = false;
        // A block that cannot be read is tried once more; then it counts as damaged.
        let mut check = || {
            self.walk(disk, version, |disk, (block, sum), map| {
                if prove && !map {
                    self.block(disk, (block, sum), false, &mut content)?;
                }
                taken |= place(block).is_some_and(|page| in_use(&claims[page], block));
                Ok(())
            })
        };
        if check().is_err() && check().is_err() {
            return Claim::Damaged;
        }
        if taken {
            return Claim::Taken;
        }
        let entered = self.walk(disk, version, |_, (block, _), _| {
            if let Some(page) = place(block) {
                mark(&mut claims[page], block, true);
            }
            Ok(())
        });
        match entered {
            Ok(()) => Claim::Mine,
            Err(_) => Claim::Damaged,
        }
    }

    /// Whether a commit may begin, after the cleaning that it needs.
    fn ready(&mut self, disk: &mut impl Disk) -> Result<(), Status> {
        if self.health == Health::Unclean {
            self.scan(disk, true)?;
        }
        match self.health {
            Health::Good if self.table.generation == u64::MAX => Err(Status::Full),
            Health::Good => Ok(()),
            Health::Uncertain => Err(Status::Unknown),
            _ => Err(Status::Corrupt),
        }
    }

    fn write_record(
        &mut self,
        disk: &mut impl Disk,
        change: &mut Change,
        document: u32,
        record: &Record,
    ) -> Result<(), Status> {
        let (page, range) = record_at(document);
        if page > self.table.root.records {
            return Err(Status::Range);
        }
        if page == self.table.root.records {
            self.page = [0; CHUNK];
        } else {
            self.current(disk, page)?;
        }
        debug_assert!(range.len() == RECORD);
        record.encode(&mut self.page[range]);
        self.write_page(disk, change, page, false)
    }

    /// Mark `new` used and `dropped` free, one page at a time by rising number.
    fn write_free(
        &mut self,
        disk: &mut impl Disk,
        change: &mut Change,
        new: &Blocks,
        dropped: &Blocks,
    ) -> Result<(), Status> {
        let mut from = 0;
        while let Some(free) = next_free(from, new, dropped) {
            self.free_page(disk, free)?;
            for (blocks, used) in [(new, true), (dropped, false)] {
                for block in blocks.as_slice() {
                    if block / BLOCKS_PER_PAGE == free {
                        if in_use(&self.page, *block) == used {
                            return Err(self.disagree());
                        }
                        mark(&mut self.page, *block, used);
                    }
                }
            }
            self.write_page(disk, change, self.layout.record_pages() + free, false)?;
            from = free + 1;
        }
        Ok(())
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
        let sum = seal(&mut self.page, kind, number, generation, volume);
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
            self.flush(disk)?;
            let end = match kind {
                Kind::Records => (&mut change.records, number + 1),
                Kind::Free => (&mut change.free, number + 1 - self.layout.record_pages()),
            };
            *end.0 = end.1.max(*end.0);
        }
        write_block(disk, self.layout.sector(number, second == stay), &self.page)
    }

    /// Make the content and the pages durable, then write the root that makes them count.
    fn publish(
        &mut self,
        disk: &mut impl Disk,
        change: &Change,
        request_id: u64,
    ) -> Result<(), Status> {
        if let Err(status) = self.flush(disk) {
            self.health = Health::Unclean;
            return Err(status);
        }
        let mut clocks = self.table.clocks;
        clocks[0] += 1;
        let next = Next {
            format: VERSION_V7,
            generation: self.table.generation + 1,
            request_id,
            clocks,
            objects: &[],
            collections: &self.table.collections,
            change: Some(change),
        };
        match self.table.write_next(disk, &next) {
            Ok(()) => {
                self.table.generation += 1;
                self.table.request_id = request_id;
                self.table.clocks = clocks;
                self.table.root.apply(change);
                Ok(())
            }
            Err(Some(status)) => {
                self.health = Health::Unclean;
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
