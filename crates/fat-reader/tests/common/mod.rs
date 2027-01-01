//! Writes small FAT disks in memory, so that the tests need no tools. Blocks that nobody
//! wrote are zero and take no room.
#![allow(dead_code)]

use fat_reader::{Blocks, Directory, Disk, Entry, Error, ReadFailed, Volume};
use std::collections::BTreeMap;

pub const END: u32 = 0x0fff_ffff;

#[derive(Clone)]
pub struct Image {
    pub size: usize,
    pub count: u64,
    pub blocks: BTreeMap<u64, Vec<u8>>,
    pub reads: u64,
    /// This block cannot be read.
    pub bad: Option<u64>,
}

impl Image {
    pub fn new(size: usize, count: u64) -> Self {
        Self {
            size,
            count,
            blocks: BTreeMap::new(),
            reads: 0,
            bad: None,
        }
    }
    pub fn block(&mut self, block: u64) -> &mut Vec<u8> {
        let size = self.size;
        self.blocks.entry(block).or_insert_with(|| vec![0; size])
    }
    pub fn put(&mut self, block: u64, at: usize, bytes: &[u8]) {
        self.block(block)[at..at + bytes.len()].copy_from_slice(bytes);
    }
}

impl Blocks for &mut Image {
    fn size(&self) -> usize {
        self.size
    }
    fn count(&self) -> u64 {
        self.count
    }
    fn read(&mut self, block: u64, into: &mut [u8]) -> Result<(), ReadFailed> {
        assert!(block < self.count, "block {block} is not on the disk");
        assert_eq!(into.len(), self.size);
        self.reads += 1;
        if self.bad == Some(block) {
            into.fill(0xee);
            return Err(ReadFailed);
        }
        match self.blocks.get(&block) {
            Some(bytes) => into.copy_from_slice(bytes),
            None => into.fill(0),
        }
        Ok(())
    }
}

/// An empty file system that starts at block `start`.
#[derive(Clone)]
pub struct Fat {
    pub image: Image,
    pub fat32: bool,
    pub start: u64,
    pub total: u64,
    pub fat: u64,
    pub fat_blocks: u64,
    pub root: u64,
    pub data: u64,
    pub clusters: u32,
    pub cluster_blocks: u64,
}

impl Fat {
    pub fn new(size: usize, fat32: bool, cluster_blocks: u64, start: u64) -> Self {
        // A few more than the lowest count of each kind.
        let clusters: u32 = if fat32 { 65600 } else { 4200 };
        Self::with(size, fat32, cluster_blocks, start, clusters)
    }

    pub fn with(size: usize, fat32: bool, each: u64, start: u64, clusters: u32) -> Self {
        let width = if fat32 { 4 } else { 2 };
        let fat_blocks = ((u64::from(clusters) + 2) * width).div_ceil(size as u64);
        let reserved = if fat32 { 32 } else { 1 };
        let entries = if fat32 { 0 } else { 512u16 };
        let root = reserved + 2 * fat_blocks;
        let data = root + (u64::from(entries) * 32).div_ceil(size as u64);
        let total = data + u64::from(clusters) * each;
        let mut image = Image::new(size, start + total + 64);
        let boot = image.block(start);
        boot[..3].copy_from_slice(&[0xeb, 0x58, 0x90]);
        boot[3..11].copy_from_slice(b"SYNTHET ");
        boot[11..13].copy_from_slice(&(size as u16).to_le_bytes());
        boot[13] = each as u8;
        boot[14..16].copy_from_slice(&(reserved as u16).to_le_bytes());
        boot[16] = 2;
        boot[17..19].copy_from_slice(&entries.to_le_bytes());
        boot[21] = 0xf8;
        boot[32..36].copy_from_slice(&(total as u32).to_le_bytes());
        if fat32 {
            boot[36..40].copy_from_slice(&(fat_blocks as u32).to_le_bytes());
            boot[44..48].copy_from_slice(&2u32.to_le_bytes());
        } else {
            boot[22..24].copy_from_slice(&(fat_blocks as u16).to_le_bytes());
        }
        let label = if fat32 { 66 } else { 38 };
        boot[label] = 0x29;
        boot[label + 5..label + 16].copy_from_slice(b"NO NAME    ");
        // Text at the place of a partition table, as in the sector that Windows writes.
        boot[446..510].fill(b'x');
        boot[510..512].copy_from_slice(&[0x55, 0xaa]);
        let mut made = Self {
            image,
            fat32,
            start,
            total,
            fat: start + reserved,
            fat_blocks,
            root: start + root,
            data: start + data,
            clusters,
            cluster_blocks: each,
        };
        made.link(0, 0x0fff_fff8);
        made.link(1, END);
        if fat32 {
            made.link(2, END);
        }
        made
    }

    pub fn cluster_bytes(&self) -> usize {
        self.cluster_blocks as usize * self.image.size
    }

    /// Writes what follows `cluster` in both tables.
    pub fn link(&mut self, cluster: u32, next: u32) {
        let width = if self.fat32 { 4 } else { 2 };
        let at = cluster as usize * width;
        let (block, at) = (at / self.image.size, at % self.image.size);
        for table in 0..2 {
            let block = self.fat + table * self.fat_blocks + block as u64;
            self.image.put(block, at, &next.to_le_bytes()[..width]);
        }
    }

    pub fn chain(&mut self, clusters: &[u32]) {
        for pair in clusters.windows(2) {
            self.link(pair[0], pair[1]);
        }
        self.link(*clusters.last().unwrap(), END);
    }

    /// Puts bytes in these clusters. Behind the end stands what nobody may see.
    pub fn fill(&mut self, clusters: &[u32], bytes: &[u8]) {
        let each = self.cluster_bytes();
        assert!(bytes.len() <= clusters.len() * each);
        self.chain(clusters);
        let mut bytes = bytes.to_vec();
        bytes.resize(clusters.len() * each, b'!');
        for (cluster, part) in clusters.iter().zip(bytes.chunks(each)) {
            let first = self.data + u64::from(cluster - 2) * self.cluster_blocks;
            for (block, part) in (first..).zip(part.chunks(self.image.size)) {
                self.image.put(block, 0, part);
            }
        }
    }

    pub fn directory(&mut self, clusters: &[u32], entries: &[[u8; 32]]) {
        let mut bytes = entries.concat();
        bytes.resize(clusters.len() * self.cluster_bytes(), 0);
        self.fill(clusters, &bytes);
    }

    /// The root directory. For FAT32 it uses cluster 2 and, if that is full, 3000 and on.
    pub fn root(&mut self, entries: &[[u8; 32]]) {
        if self.fat32 {
            let more = (entries.len() * 32).div_ceil(self.cluster_bytes()).max(1) as u32 - 1;
            let clusters: Vec<u32> = [2].into_iter().chain(3000..3000 + more).collect();
            self.directory(&clusters, entries);
        } else {
            let size = self.image.size;
            for (block, part) in (self.root..).zip(entries.concat().chunks(size)) {
                self.image.put(block, 0, part);
            }
        }
    }
}

pub fn short(name: &[u8; 11], attributes: u8, start: u32, size: u32) -> [u8; 32] {
    let mut raw = [0; 32];
    raw[..11].copy_from_slice(name);
    raw[11] = attributes;
    raw[20..22].copy_from_slice(&((start >> 16) as u16).to_le_bytes());
    raw[26..28].copy_from_slice(&(start as u16).to_le_bytes());
    raw[28..].copy_from_slice(&size.to_le_bytes());
    raw
}

/// The entries of a long name that belong before the short name `short`.
pub fn long(units: &[u16], short: &[u8; 11]) -> Vec<[u8; 32]> {
    let sum = short.iter().fold(0u8, |sum, byte| {
        ((sum & 1) << 7).wrapping_add(sum >> 1).wrapping_add(*byte)
    });
    let mut units = units.to_vec();
    if units.len() % 13 != 0 {
        units.push(0);
    }
    units.resize(units.len().next_multiple_of(13), 0xffff);
    let count = units.len() / 13;
    let mut parts: Vec<[u8; 32]> = Vec::new();
    for (number, part) in units.chunks(13).enumerate() {
        let mut raw = [0; 32];
        raw[0] = number as u8 + 1;
        if number + 1 == count {
            raw[0] |= 0x40;
        }
        raw[11] = 0x0f;
        raw[13] = sum;
        let places = [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];
        for (at, unit) in places.into_iter().zip(part) {
            raw[at..at + 2].copy_from_slice(&unit.to_le_bytes());
        }
        parts.insert(0, raw);
    }
    parts
}

pub fn utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

pub fn named(text: &str, name: &[u8; 11], start: u32, size: u32) -> Vec<[u8; 32]> {
    let mut entries = long(&utf16(text), name);
    entries.push(short(name, 0x20, start, size));
    entries
}

/// Contents that differ in every block.
pub fn bytes(length: usize, seed: usize) -> Vec<u8> {
    (0..length)
        .map(|at| (at ^ (at >> 8) ^ (at >> 16) ^ seed) as u8)
        .collect()
}

pub fn mbr(image: &mut Image, entries: &[(u8, u32, u32)]) {
    for (place, (kind, start, blocks)) in entries.iter().enumerate() {
        let at = 446 + 16 * place;
        image.put(0, at + 4, &[*kind]);
        image.put(0, at + 8, &start.to_le_bytes());
        image.put(0, at + 12, &blocks.to_le_bytes());
    }
    image.put(0, 510, &[0x55, 0xaa]);
}

pub fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |crc, _| match crc & 1 {
            0 => crc >> 1,
            _ => crc >> 1 ^ 0xedb8_8320,
        })
    })
}

/// A table for 128 partitions with these first and last blocks.
pub fn gpt(image: &mut Image, ranges: &[(u64, u64)]) {
    mbr(image, &[(0xee, 1, u32::MAX)]);
    for (place, (first, last)) in ranges.iter().enumerate() {
        let (block, at) = (128 * place / image.size, 128 * place % image.size);
        image.put(2 + block as u64, at, &[7; 32]);
        image.put(2 + block as u64, at + 32, &first.to_le_bytes());
        image.put(2 + block as u64, at + 40, &last.to_le_bytes());
    }
    let table = (128 * 128 / image.size) as u64;
    let count = image.count;
    image.put(1, 0, b"EFI PART");
    image.put(1, 8, &0x10000u32.to_le_bytes());
    image.put(1, 12, &92u32.to_le_bytes());
    for (at, value) in [
        (24, 1),
        (32, count - 1),
        (40, 2 + table),
        (48, count - 2 - table),
        (72, 2),
    ] {
        image.put(1, at, &u64::to_le_bytes(value));
    }
    image.put(1, 56, &[9; 16]);
    image.put(1, 80, &128u32.to_le_bytes());
    image.put(1, 84, &128u32.to_le_bytes());
    seal(image);
}

/// Makes both checksums right again after a change.
pub fn seal(image: &mut Image) {
    let blocks = (128 * 128 / image.size) as u64;
    let table: Vec<u8> = (2..2 + blocks)
        .flat_map(|at| image.block(at).clone())
        .collect();
    image.put(1, 88, &crc32(&table).to_le_bytes());
    image.put(1, 16, &[0; 4]);
    let header = crc32(&image.block(1)[..92]);
    image.put(1, 16, &header.to_le_bytes());
}

/// Opens the file system in the first place of the table.
pub fn with<T>(image: &mut Image, work: impl FnOnce(&mut Volume<&mut Image>) -> T) -> T {
    try_with(image, work).unwrap()
}

pub fn try_with<T>(
    image: &mut Image,
    work: impl FnOnce(&mut Volume<&mut Image>) -> T,
) -> Result<T, Error> {
    let mut disk = Disk::new(image)?;
    let table = disk.table()?;
    let partition = disk.partition(&table, 0)?.expect("an empty place");
    let mut volume = disk.open(&partition)?;
    Ok(work(&mut volume))
}

pub fn list<B: Blocks>(
    volume: &mut Volume<B>,
    mut directory: Directory,
) -> Result<Vec<Entry>, Error> {
    let mut entries = Vec::new();
    while let Some(entry) = volume.next(&mut directory)? {
        entries.push(entry);
    }
    Ok(entries)
}

/// The whole file, in parts of `part` bytes.
pub fn contents<B: Blocks>(
    volume: &mut Volume<B>,
    entry: &Entry,
    part: usize,
) -> Result<Vec<u8>, Error> {
    let mut file = volume.file(entry)?;
    let (mut all, mut buffer) = (Vec::new(), vec![0; part]);
    loop {
        match volume.read(&mut file, all.len() as u64, &mut buffer)? {
            0 => return Ok(all),
            count => all.extend_from_slice(&buffer[..count]),
        }
    }
}
