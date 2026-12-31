#![allow(dead_code)]
//! Host-only simulated block device with volatile write cache, flush barrier,
//! fault injection and crash images. It models the guarantees the service
//! relies on: a completed write is visible to later reads, but only flushed
//! writes are durable; an unflushed suffix may be lost, kept partially, or
//! leave one torn sector.
use volume_core::{
    client::Transport, service::Service, table, wire, Disk, Status, SECTOR, VOLUME_SECTORS,
    VOLUME_SECTORS_V4, VOLUME_SECTORS_V5,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Read,
    Write,
    Flush,
}

#[derive(Clone)]
pub struct SimDisk {
    pub durable: Vec<[u8; SECTOR]>,
    pub pending: Vec<(u64, [u8; SECTOR])>,
    pub ops: usize,
    pub mutating_ops: usize,
    /// Fail the n-th mutating operation (write or flush) and every later op.
    pub crash_at: Option<usize>,
    pub crashed: bool,
    /// Fail exactly the n-th mutating operation, then keep working.
    pub fail_once_at: Option<usize>,
    /// A failed flush drops every write before it, the worst that a drive may do.
    /// With this the drive still has them.
    pub keeps_unflushed: bool,
    pub fail_reads_from: Option<u64>,
    /// This one sector cannot be read.
    pub bad_sector: Option<u64>,
    /// This one sector cannot be written.
    pub unwritable: Option<u64>,
    /// A smaller block scope: reads and writes at or beyond it fail with
    /// `Io` instead of reaching the image (no panic, nothing logged).
    pub scope: Option<u64>,
    /// The disk has another user, so it compares the number of resets at a flush, as the native
    /// adapter does, and its own failed read is a reset too. The other user causes one just before the n-th mutating operation.
    pub shared: bool,
    pub reset_at: Option<usize>,
    /// The same just before the n-th operation, when that is a read.
    pub reset_at_read: Option<usize>,
    resets: u32,
    oldest_use: Option<u32>,
    pub log: Vec<(Op, u64)>,
}

impl SimDisk {
    pub fn new() -> Self {
        Self::from_image(vec![[0; SECTOR]; VOLUME_SECTORS as usize])
    }
    /// A volume with room for the table v4 extension and domain 2's pool.
    pub fn v4() -> Self {
        Self::from_image(vec![[0; SECTOR]; VOLUME_SECTORS_V4 as usize])
    }
    /// A volume with room for domain 3's pool and its v5 extension as well.
    pub fn v5() -> Self {
        Self::from_image(vec![[0; SECTOR]; VOLUME_SECTORS_V5 as usize])
    }
    pub fn from_image(durable: Vec<[u8; SECTOR]>) -> Self {
        assert!([VOLUME_SECTORS, VOLUME_SECTORS_V4, VOLUME_SECTORS_V5]
            .contains(&(durable.len() as u64)));
        Self {
            durable,
            pending: Vec::new(),
            ops: 0,
            mutating_ops: 0,
            crash_at: None,
            crashed: false,
            fail_once_at: None,
            keeps_unflushed: false,
            fail_reads_from: None,
            bad_sector: None,
            unwritable: None,
            scope: None,
            shared: false,
            reset_at: None,
            reset_at_read: None,
            resets: 0,
            oldest_use: None,
            log: Vec::new(),
        }
    }
    fn current(&self, sector: u64) -> [u8; SECTOR] {
        self.pending
            .iter()
            .rev()
            .find(|(s, _)| *s == sector)
            .map(|(_, d)| *d)
            .unwrap_or(self.durable[sector as usize])
    }
    /// Another user of the disk made its own request fail.
    pub fn reset(&mut self) {
        self.resets += 1;
        self.pending.clear();
    }
    fn used(&mut self) {
        if self.shared {
            self.oldest_use.get_or_insert(self.resets);
        }
    }
    fn mutating(&mut self) -> Result<(), Status> {
        if self.crashed {
            return Err(Status::Io);
        }
        let index = self.mutating_ops;
        if self.reset_at == Some(index) {
            self.reset();
        }
        self.mutating_ops += 1;
        if self.crash_at == Some(index) {
            self.crashed = true;
            return Err(Status::Io);
        }
        if self.fail_once_at == Some(index) {
            return Err(Status::Io);
        }
        Ok(())
    }
    /// Durable image after a crash, keeping `keep` of the unflushed writes in
    /// submission order and optionally tearing the next one after `tear` bytes.
    pub fn crash_image(&self, keep: usize, tear: Option<usize>) -> Vec<[u8; SECTOR]> {
        let mut image = self.durable.clone();
        for (sector, data) in self.pending.iter().take(keep) {
            image[*sector as usize] = *data;
        }
        if let (Some(bytes), Some((sector, data))) = (tear, self.pending.get(keep)) {
            image[*sector as usize][..bytes].copy_from_slice(&data[..bytes]);
        }
        image
    }
    /// Durable image when the device persisted an arbitrary, possibly
    /// reordered subset of the unflushed writes.
    pub fn crash_subset(&self, keep: impl Fn(usize) -> bool) -> Vec<[u8; SECTOR]> {
        let mut image = self.durable.clone();
        for (index, (sector, data)) in self.pending.iter().enumerate() {
            if keep(index) {
                image[*sector as usize] = *data;
            }
        }
        image
    }
    /// The durable image if the machine stopped right now (flushed + all
    /// completed writes; QEMU keeps completed writes in this harness).
    pub fn settled(&self) -> Vec<[u8; SECTOR]> {
        self.crash_image(self.pending.len(), None)
    }
}

impl Disk for SimDisk {
    fn read(&mut self, sector: u64, buffer: &mut [u8; SECTOR]) -> Result<(), Status> {
        if self.scope.is_some_and(|scope| sector >= scope) {
            return Err(Status::Io);
        }
        assert!(sector < self.durable.len() as u64, "read outside scope");
        if self.crashed {
            return Err(Status::Io);
        }
        if self.fail_reads_from.is_some_and(|from| sector >= from)
            || self.bad_sector == Some(sector)
        {
            if self.shared {
                self.reset();
            }
            return Err(Status::Io);
        }
        if self.reset_at_read == Some(self.ops) {
            self.reset();
        }
        self.ops += 1;
        self.log.push((Op::Read, sector));
        self.used();
        *buffer = self.current(sector);
        Ok(())
    }
    fn write(&mut self, sector: u64, buffer: &[u8; SECTOR]) -> Result<(), Status> {
        if self.scope.is_some_and(|scope| sector >= scope) {
            return Err(Status::Io);
        }
        assert!(sector < self.durable.len() as u64, "write outside scope");
        self.mutating()?;
        if self.unwritable == Some(sector) {
            return Err(Status::Io);
        }
        self.ops += 1;
        self.log.push((Op::Write, sector));
        self.pending.push((sector, *buffer));
        self.used();
        Ok(())
    }
    fn flush(&mut self) -> Result<(), Status> {
        if let Err(status) = self.mutating() {
            // After a crash `crash_image` tries every part of them.
            if !self.crashed && !self.keeps_unflushed {
                self.pending.clear();
            }
            self.oldest_use = None;
            return Err(status);
        }
        self.ops += 1;
        self.log.push((Op::Flush, 0));
        for (sector, data) in self.pending.drain(..) {
            self.durable[sector as usize] = data;
        }
        match self.oldest_use.take() {
            Some(oldest) if oldest != self.resets => Err(Status::Stale),
            _ => Ok(()),
        }
    }
    fn settle(&mut self) -> Result<(), Status> {
        if self.oldest_use.is_none() {
            return Ok(());
        }
        self.flush()
    }
}

pub struct Local<'a> {
    pub service: &'a mut Service,
    pub disk: &'a mut SimDisk,
    pub domain: usize,
}

impl Transport for Local<'_> {
    fn call(&mut self, request: &[u8; wire::SIZE]) -> Result<[u8; wire::SIZE], Status> {
        Ok(self.service.handle(self.domain, request, self.disk))
    }
}

pub fn pattern(object: u64, revision: u64, offset: usize) -> u8 {
    (object as usize * 31 + revision as usize * 7 + offset * 13 + offset / 251) as u8
}

pub fn fill(object: u64, revision: u64) -> impl FnMut(usize, &mut [u8]) {
    move |offset, buffer| {
        for (index, byte) in buffer.iter_mut().enumerate() {
            *byte = pattern(object, revision, offset + index);
        }
    }
}

pub fn recover(image: Vec<[u8; SECTOR]>) -> Result<table::Table, Status> {
    let mut disk = SimDisk::from_image(image);
    let mut table = table::Table::EMPTY;
    table::recover(&mut disk, &mut table)?;
    Ok(table)
}
