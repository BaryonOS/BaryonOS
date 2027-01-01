//! One FAT file system: its layout, its chains of clusters and the contents of files.

use crate::{le16, le32, Blocks, Disk, Entry, Error, Partition};

/// An open file system. It borrows the disk, so that only one walk reads at a time.
pub struct Volume<'d, B> {
    pub(crate) disk: &'d mut Disk<B>,
    /// First block of the allocation table that counts.
    fat: u64,
    /// Bytes for one cluster in the table: 2 in FAT16 and 4 in FAT32.
    pub(crate) width: u64,
    pub(crate) root: Root,
    /// Block of cluster 2, the first one.
    data: u64,
    clusters: u32,
    cluster_blocks: u32,
}

/// FAT16 has a fixed place for the root, FAT32 a chain of clusters.
#[derive(Clone, Copy)]
pub(crate) enum Root {
    Fixed { block: u64, entries: u32 },
    Chain(u32),
}

/// A file and how far its chain was followed, so that reading on does not start again.
/// Use it only with the volume that it came from.
#[derive(Clone, Debug)]
pub struct File {
    start: u32,
    size: u32,
    /// Cluster number `index` of the file. 0: not followed yet.
    cluster: u32,
    index: u32,
}

impl File {
    pub fn size(&self) -> u32 {
        self.size
    }
}

impl<B: Blocks> Disk<B> {
    /// Opens the file system in `partition`. The number of clusters decides between FAT16 and
    /// FAT32, as Microsoft's description demands; the text in the sector decides nothing.
    pub fn open(&mut self, partition: &Partition) -> Result<Volume<'_, B>, Error> {
        let size = self.size as u64;
        let sector = self.load(partition.start)?;
        let (bytes, cluster_blocks) = (u64::from(le16(sector, 11)), u32::from(sector[13]));
        let (reserved, fats) = (u64::from(le16(sector, 14)), u64::from(sector[16]));
        // NTFS has no reserved sectors and exFAT has zeros here, so both end at this check.
        if sector[510..512] != [0x55, 0xaa]
            || !matches!(sector[0], 0xeb | 0xe9)
            || !matches!(bytes, 512 | 1024 | 2048 | 4096)
            || !cluster_blocks.is_power_of_two()
            || reserved == 0
            || fats == 0
        {
            return Err(Error::NotFat);
        }
        if bytes != size {
            return Err(Error::SectorSize);
        }

        let entries = u32::from(le16(sector, 17));
        let short = |at| u64::from(le16(sector, at));
        let long = |at| u64::from(le32(sector, at));
        let total = if short(19) != 0 { short(19) } else { long(32) };
        let fat_blocks = if short(22) != 0 { short(22) } else { long(36) };
        let root = reserved + fats * fat_blocks;
        let data = root + (u64::from(entries) * 32).div_ceil(size);
        if total > partition.blocks || data >= total {
            return Err(Error::Volume);
        }
        let clusters = (total - data) / u64::from(cluster_blocks);
        let fat32 = clusters >= 65525;
        if clusters < 4085 {
            return Err(Error::Fat12);
        }
        // Each kind has its own fields for the root and the table. Numbers from 0x0fff_fff7
        // are marks, and the table needs room for every cluster and the two before the first.
        let width = if fat32 { 4 } else { 2 };
        if fat32 != (short(22) == 0)
            || fat32 != (entries == 0)
            || clusters > 0x0fff_fff5
            || (clusters + 2) * width > fat_blocks * size
        {
            return Err(Error::Volume);
        }
        let mut active = 0;
        if fat32 {
            // Bit 7: only the table with this number is kept up to date.
            if short(40) & 0x80 != 0 {
                active = short(40) & 0x0f;
            }
            if short(42) != 0 || active >= fats {
                return Err(Error::Volume);
            }
        }
        let root = if fat32 {
            Root::Chain(le32(sector, 44))
        } else {
            Root::Fixed {
                block: partition.start + root,
                entries,
            }
        };
        let volume = Volume {
            fat: partition.start + reserved + active * fat_blocks,
            width,
            root,
            data: partition.start + data,
            clusters: clusters as u32,
            cluster_blocks,
            disk: self,
        };
        if let Root::Chain(cluster) = root {
            volume.check(cluster).map_err(|_| Error::Volume)?;
        }
        Ok(volume)
    }
}

impl<B: Blocks> Volume<'_, B> {
    /// A cluster that can hold data: 0 and 1 do not exist and the count has an end.
    pub(crate) fn check(&self, cluster: u32) -> Result<u32, Error> {
        // `clusters` is below 2^28.
        if (2..self.clusters + 2).contains(&cluster) {
            Ok(cluster)
        } else {
            Err(Error::Chain)
        }
    }

    /// The cluster after `cluster`. `None`: this was the last one. A free cluster, a bad one
    /// and one that does not exist are no part of a chain.
    pub(crate) fn following(&mut self, cluster: u32) -> Result<Option<u32>, Error> {
        let at = u64::from(self.check(cluster)?) * self.width;
        let size = self.disk.size as u64;
        let block = self.disk.load(self.fat + at / size)?;
        let at = (at % size) as usize;
        let (next, end) = if self.width == 4 {
            // The four highest bits have no meaning.
            (le32(block, at) & 0x0fff_ffff, 0x0fff_fff8)
        } else {
            (u32::from(le16(block, at)), 0xfff8)
        };
        if next >= end {
            return Ok(None);
        }
        self.check(next).map(Some)
    }

    pub(crate) fn cluster_bytes(&self) -> u32 {
        self.cluster_blocks * self.disk.size as u32
    }

    /// The block with byte `at` of a cluster that was checked.
    pub(crate) fn block(&self, cluster: u32, at: u32) -> u64 {
        self.data
            + u64::from(cluster - 2) * u64::from(self.cluster_blocks)
            + u64::from(at) / self.disk.size as u64
    }

    /// Opens the file of an entry. Nothing is looked up by name, because names can be double.
    pub fn file(&self, entry: &Entry) -> Result<File, Error> {
        if entry.directory {
            return Err(Error::WrongKind);
        }
        if entry.size > 0 {
            self.check(entry.start)?;
            if entry.size.div_ceil(self.cluster_bytes()) > self.clusters {
                return Err(Error::Chain);
            }
        }
        Ok(File {
            start: entry.start,
            size: entry.size,
            cluster: 0,
            index: 0,
        })
    }

    /// Reads from `offset` until `into` is full or the file ends, and returns the number of
    /// bytes. After an error `into` can hold a part, which does not count.
    ///
    /// A chain that runs in a circle has no end. So the last bytes of a file come only if its
    /// chain ends there: who read a file to its end without an error saw no cluster twice.
    pub fn read(&mut self, file: &mut File, offset: u64, into: &mut [u8]) -> Result<usize, Error> {
        let left = u64::from(file.size).saturating_sub(offset);
        let wanted = left.min(into.len() as u64) as usize;
        let size = self.disk.size;
        let mut done = 0;
        while done < wanted {
            // Below the size of the file, so it fits.
            let at = (offset + done as u64) as u32;
            let (index, within) = (at / self.cluster_bytes(), at % self.cluster_bytes());
            if file.cluster == 0 || index < file.index {
                self.arrive(file, file.start, 0)?;
            }
            while file.index < index {
                let next = self.following(file.cluster)?.ok_or(Error::Chain)?;
                self.arrive(file, next, file.index + 1)?;
            }
            let block = self.disk.load(self.block(file.cluster, within))?;
            let from = within as usize % size;
            let part = (size - from).min(wanted - done);
            into[done..done + part].copy_from_slice(&block[from..from + part]);
            done += part;
        }
        Ok(done)
    }

    fn arrive(&mut self, file: &mut File, cluster: u32, index: u32) -> Result<(), Error> {
        let last = (file.size - 1) / self.cluster_bytes();
        if index == last && self.following(cluster)?.is_some() {
            return Err(Error::Chain);
        }
        (file.cluster, file.index) = (cluster, index);
        Ok(())
    }
}
