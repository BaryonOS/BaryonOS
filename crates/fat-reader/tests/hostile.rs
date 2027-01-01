//! Disks that lie: every lie is an error, after a bounded number of reads.
mod common;
use common::*;
use fat_reader::{Blocks, Disk, Error, ReadFailed};

/// One file of three clusters and one directory.
fn sample(size: usize, fat32: bool, start: u64) -> Fat {
    let mut fat = Fat::new(size, fat32, 1, start);
    fat.fill(&[10, 11, 12], &bytes(3 * size, 5));
    let mut inside = vec![
        short(b".          ", 0x10, 20, 0),
        short(b"..         ", 0x10, 0, 0),
    ];
    inside.extend(named(
        "something inside",
        b"SOMETH~1   ",
        10,
        3 * size as u32,
    ));
    fat.directory(&[20, 21], &inside);
    let mut root = named("a file.bin", b"AFILE~1 BIN", 10, 3 * size as u32);
    root.push(short(b"SUB        ", 0x10, 20, 0));
    fat.root(&root);
    fat
}

fn file(image: &mut Image) -> Result<Vec<u8>, Error> {
    with(image, |volume| {
        let root = volume.root();
        let entries = list(volume, root)?;
        contents(volume, &entries[0], 100)
    })
}

#[test]
fn a_broken_chain_is_an_error() {
    for size in [512, 4096] {
        for fat32 in [false, true] {
            let fat = sample(size, fat32, 0);
            assert_eq!(file(&mut fat.image.clone()).unwrap(), bytes(3 * size, 5));
            let bad = if fat32 { 0x0fff_fff7 } else { 0xfff7 };
            for (cluster, next) in [
                (10, 0),
                (10, 1),
                (10, bad),
                (10, fat.clusters + 2),
                // Shorter than the file: no zeros instead.
                (10, END),
                (11, END),
                (11, 0),
            ] {
                let mut fat = fat.clone();
                fat.link(cluster, next);
                let got = file(&mut fat.image);
                assert_eq!(got, Err(Error::Chain), "{cluster} to {next:#x}");
            }
            // The size ends the walk, whatever stands after it, and also in a circle.
            let (one, all) = (bytes(3 * size, 5)[..size].to_vec(), bytes(3 * size, 5));
            for (cluster, next, expected) in [
                (12, 13, all.clone()),
                (12, 0, all.clone()),
                (12, 10, all.clone()),
                (10, 10, one.repeat(3)),
                (11, 10, [&all[..2 * size], &one].concat()),
            ] {
                let mut fat = fat.clone();
                fat.link(cluster, next);
                fat.image.reads = 0;
                assert_eq!(file(&mut fat.image), Ok(expected), "{cluster} to {next}");
                assert!(fat.image.reads < 20);
            }
            for start in [0, 1, fat.clusters + 2] {
                let mut fat = fat.clone();
                fat.root(&[short(NAME, 0x20, start, 1), short(NAME, 0x10, start, 0)]);
                with(&mut fat.image, |volume| {
                    let root = volume.root();
                    let entries = list(volume, root).unwrap();
                    assert_eq!(volume.file(&entries[0]).unwrap_err(), Error::Chain);
                    assert_eq!(volume.directory(&entries[1]).unwrap_err(), Error::Chain);
                });
            }
            // A size that the file system cannot hold.
            let mut fat = fat.clone();
            let most = fat.clusters * size as u32;
            fat.root(&[short(NAME, 0x20, 10, most + 1), short(NAME, 0x20, 10, most)]);
            with(&mut fat.image, |volume| {
                let root = volume.root();
                let entries = list(volume, root).unwrap();
                assert_eq!(volume.file(&entries[0]).unwrap_err(), Error::Chain);
                assert!(volume.file(&entries[1]).is_ok());
            });
        }
    }
}

const NAME: &[u8; 11] = b"NAME    TXT";

#[test]
fn a_directory_that_does_not_end_is_an_error() {
    for fat32 in [false, true] {
        let mut fat = sample(512, fat32, 0);
        let full = [short(NAME, 0x20, 0, 0); 16];
        fat.directory(&[20], &full);
        for (next, expected, most) in [
            (20, Error::DirectoryTooLong, 65536),
            (0, Error::Chain, 16),
            (1, Error::Chain, 16),
            (fat.clusters + 2, Error::Chain, 16),
        ] {
            fat.link(20, next);
            with(&mut fat.image, |volume| {
                let root = volume.root();
                let entries = list(volume, root).unwrap();
                let mut sub = volume.directory(&entries[1]).unwrap();
                let mut count = 0;
                let error = loop {
                    match volume.next(&mut sub) {
                        Ok(entry) => count += usize::from(entry.is_some()),
                        Err(error) => break error,
                    }
                };
                assert_eq!((error, count), (expected, most));
                assert_eq!(volume.next(&mut sub).unwrap_err(), expected);
            });
        }
        // Only deleted entries: one call walks all of it, and ends.
        fat.directory(&[20], &[short(b"\xe5          ", 0x20, 0, 0); 16]);
        fat.link(20, 20);
        fat.image.reads = 0;
        with(&mut fat.image, |volume| {
            let root = volume.root();
            let entries = list(volume, root).unwrap();
            let mut sub = volume.directory(&entries[1]).unwrap();
            let error = volume.next(&mut sub).unwrap_err();
            assert_eq!(error, Error::DirectoryTooLong);
        });
        assert!(fat.image.reads <= 2 * 65536 / 16 + 10);
    }
}

#[test]
fn a_first_sector_that_contradicts_itself_is_refused() {
    let word = |value: u32| value.to_le_bytes().to_vec();
    let both = |cases: Vec<(usize, Vec<u8>, Error)>| {
        for fat32 in [false, true] {
            for (at, value, expected) in &cases {
                let mut fat = sample(512, fat32, 0);
                fat.image.put(0, *at, value);
                let got = try_with(&mut fat.image, |_| ());
                assert_eq!(got, Err(*expected), "{fat32} {at} {value:x?}");
            }
        }
    };
    both(vec![
        (0, vec![0], Error::NotFat),
        (510, vec![0], Error::NotFat),
        (11, vec![0, 0], Error::NotFat),
        (11, vec![1, 2], Error::NotFat),
        (11, vec![0, 16], Error::SectorSize),
        (13, vec![0], Error::NotFat),
        (13, vec![3], Error::NotFat),
        (14, vec![0, 0], Error::NotFat),
        (16, vec![0], Error::NotFat),
        // More blocks than the partition, none, and fewer than the tables take.
        (32, word(u32::MAX), Error::Volume),
        (32, word(0), Error::Volume),
        (32, word(20), Error::Volume),
        (19, vec![9, 0], Error::Volume),
    ]);
    let one = |fat32, cases: Vec<(usize, Vec<u8>)>| {
        for (at, value) in cases {
            let mut fat = sample(512, fat32, 0);
            fat.image.put(0, at, &value);
            let got = try_with(&mut fat.image, |_| ());
            assert_eq!(got, Err(Error::Volume), "{fat32} {at} {value:x?}");
        }
    };
    one(
        true,
        vec![
            (36, word(0)),
            (36, word(u32::MAX)),
            // One block too few for all clusters.
            (36, word(Fat::new(512, true, 1, 0).fat_blocks as u32 - 1)),
            (17, vec![1, 0]),
            // A right size, in the field of FAT16.
            (22, vec![1, 2]),
            (42, vec![1]),
            (44, word(0)),
            (44, word(1)),
            (44, word(65602)),
        ],
    );
    one(
        false,
        vec![(22, vec![0, 0]), (22, vec![16, 0]), (17, vec![0, 0])],
    );
    // The disk has 4096, the file system 512.
    let mut fat = sample(4096, true, 0);
    fat.image.put(0, 11, &[0, 2]);
    let got = try_with(&mut fat.image, |_| ());
    assert_eq!(got, Err(Error::SectorSize));
}

#[test]
fn other_file_systems_are_not_fat() {
    for name in [b"NTFS    ", b"EXFAT   "] {
        let mut image = Image::new(512, 100_000);
        image.put(0, 0, &[0xeb, 0x52, 0x90]);
        image.put(0, 3, name);
        if name == b"NTFS    " {
            image.put(0, 11, &[0, 2, 8]);
        }
        image.put(0, 446, &[b'x'; 64]);
        image.put(0, 510, &[0x55, 0xaa]);
        assert_eq!(try_with(&mut image, |_| ()), Err(Error::NotFat));
    }
    let mut empty = Image::new(512, 100);
    assert_eq!(try_with(&mut empty, |_| ()), Err(Error::NotFat));
}

#[test]
fn a_partition_outside_the_disk_is_refused() {
    let mut fat = sample(512, false, 100);
    let count = fat.image.count as u32;
    mbr(
        &mut fat.image,
        &[
            (6, 100, count - 100),
            (6, 100, count - 99),
            (6, u32::MAX, u32::MAX),
            (6, 100, 0),
        ],
    );
    // An entry from block 0 is one bad place, not the end of the table.
    let mut other = fat.image.clone();
    mbr(&mut other, &[(0x17, 0, 50), (6, 100, count - 100)]);
    let mut disk = Disk::new(&mut other).unwrap();
    let table = disk.table().unwrap();
    assert_eq!(table.places(), 4);
    assert_eq!(disk.partition(&table, 0), Err(Error::Table));
    assert!(disk.partition(&table, 1).unwrap().is_some());

    let mut disk = Disk::new(&mut fat.image).unwrap();
    let table = disk.table().unwrap();
    assert!(disk.partition(&table, 0).unwrap().is_some());
    assert_eq!(disk.partition(&table, 1), Err(Error::Outside));
    assert_eq!(disk.partition(&table, 2), Err(Error::Outside));
    assert_eq!(disk.partition(&table, 3), Err(Error::Table));
    // The file system is larger than its partition.
    let total = fat.total as u32;
    mbr(&mut fat.image, &[(6, 100, total - 1)]);
    assert_eq!(try_with(&mut fat.image, |_| ()), Err(Error::Volume));
}

#[test]
fn a_gpt_needs_both_checksums_and_ranges_inside_the_disk() {
    for size in [512, 4096] {
        let mut fat = sample(size, false, 100);
        let end = fat.start + fat.total - 1;
        gpt(&mut fat.image, &[(100, end)]);
        assert!(file(&mut fat.image.clone()).is_ok());
        let table = (128 * 128 / size) as u64;
        let count = fat.image.count;
        let usable = count - 2 - table;
        // (block, place, value, checksums made right again)
        for (block, at, value, sealed) in [
            (1, 0, 0, false),
            (1, 16, 0, false),
            (1, 88, 0, false),
            (1, 56, 1, false),
            (2, 32, 101, false),
            // The last entry, which is empty.
            (1 + table, size - 8, 1, false),
            (1, 24, 2, true),
            (1, 32, count, true),
            (1, 40, 3, true),
            (1, 48, count, true),
            (1, 72, 1, true),
            (1, 72, count, true),
            (1, 72, u64::MAX, true),
            // Number and size of the entries.
            (1, 80, 128 << 32, true),
            (1, 80, 128 | 64 << 32, true),
            (1, 80, 128 | 192 << 32, true),
            (1, 80, u64::MAX, true),
            (2, 32, 1, true),
            (2, 32, end + 1, true),
            (2, 32, u64::MAX, true),
            (2, 40, 99, true),
            (2, 40, usable + 1, true),
            (2, 40, u64::MAX, true),
        ] {
            let mut image = fat.image.clone();
            image.put(block, at, &value.to_le_bytes());
            if sealed {
                seal(&mut image);
            }
            let got = try_with(&mut image, |_| ());
            assert_eq!(got, Err(Error::Table), "{block} {at} {value:#x}");
            assert!(image.reads <= 2 + table + 1);
        }
    }
    // A table as large as the disk, with a right header: refused before it is read.
    let mut image = Image::new(512, 1 << 30);
    gpt(&mut image, &[]);
    image.put(1, 40, &(1u64 << 29).to_le_bytes());
    image.put(1, 80, &(1u32 << 20).to_le_bytes());
    seal(&mut image);
    assert_eq!(Disk::new(&mut image).unwrap().table(), Err(Error::Table));
    assert_eq!(image.reads, 2);
}

#[test]
fn a_disk_without_blocks_or_with_another_size_is_refused() {
    struct Odd(usize);
    impl Blocks for Odd {
        fn size(&self) -> usize {
            self.0
        }
        fn count(&self) -> u64 {
            u64::MAX
        }
        fn read(&mut self, _: u64, _: &mut [u8]) -> Result<(), ReadFailed> {
            unreachable!()
        }
    }
    for size in [0, 1, 511, 1024, 2048, 8192, usize::MAX] {
        assert_eq!(Disk::new(Odd(size)).err(), Some(Error::BlockSize));
    }
    let mut none = Image::new(512, 0);
    assert_eq!(Disk::new(&mut none).unwrap().table(), Err(Error::Outside));
    // A GPT needs a second block.
    let mut one = Image::new(512, 1);
    mbr(&mut one, &[(0xee, 1, 1)]);
    assert_eq!(Disk::new(&mut one).unwrap().table(), Err(Error::Outside));
}

#[test]
fn a_block_that_cannot_be_read_is_never_used() {
    let fat = sample(512, true, 0);
    let all: Vec<u64> = fat.image.blocks.keys().copied().collect();
    let whole = bytes(3 * 512, 5);
    let mut failed = 0;
    for block in all {
        let mut image = fat.image.clone();
        image.bad = Some(block);
        let got = try_with(&mut image, |volume| {
            let root = volume.root();
            let entries = list(volume, root)?;
            let first = contents(volume, &entries[0], 100);
            // The second time must not find the failed block in the buffer.
            assert_eq!(contents(volume, &entries[0], 100), first);
            first
        });
        match got.and_then(|got| got) {
            Ok(got) => assert_eq!(got, whole),
            Err(error) => {
                assert_eq!(error, Error::Read);
                failed += 1;
            }
        }
    }
    // First sector, table, root and three blocks of the file.
    assert_eq!(failed, 6);
}

#[test]
fn a_failed_read_does_not_leave_its_bytes_under_another_number() {
    let mut fat = Fat::new(512, true, 1, 0);
    fat.fill(&[10, 11], &bytes(600, 1));
    fat.root(&[short(NAME, 0x20, 10, 600)]);
    fat.image.bad = Some(fat.data + 9);
    with(&mut fat.image, |volume| {
        let root = volume.root();
        let entries = list(volume, root).unwrap();
        // The second time starts with the table block that was read just before the failure.
        for _ in 0..2 {
            let mut file = volume.file(&entries[0]).unwrap();
            let got = volume.read(&mut file, 512, &mut [0; 9]);
            assert_eq!(got, Err(Error::Read));
        }
    });
}

#[test]
fn another_volume_refuses_what_is_not_its_own() {
    // The same place on another disk, and another place on the same disk.
    let (small, mut large) = (sample(512, false, 100), sample(512, true, 100));
    let take = |image: &mut Image| {
        with(image, |volume| {
            let root = volume.root();
            let entries = list(volume, root).unwrap();
            let mut file = volume.file(&entries[0]).unwrap();
            volume.read(&mut file, 0, &mut [0; 4]).unwrap();
            (root, file, entries)
        })
    };
    let both = |volume: &mut fat_reader::Volume<&mut Image>, taken| {
        let (mut root, mut file, entries): (_, _, Vec<fat_reader::Entry>) = taken;
        let other = Some(Error::OtherVolume);
        assert_eq!(volume.next(&mut root).err(), other);
        assert_eq!(volume.read(&mut file, 0, &mut [0; 4]).err(), other);
        assert_eq!(volume.file(&entries[0]).err(), other);
        assert_eq!(volume.directory(&entries[1]).err(), other);
    };
    let mut first = small.clone();
    mbr(&mut first.image, &[(6, 100, small.total as u32)]);
    mbr(&mut large.image, &[(6, 100, large.total as u32)]);
    let taken = take(&mut first.image);
    with(&mut large.image, |volume| both(volume, taken));
    let taken = take(&mut large.image);
    with(&mut first.image, |volume| both(volume, taken));

    let second = 100 + small.total;
    let mut image = small.image.clone();
    image.count += small.total;
    for (block, bytes) in &small.image.blocks {
        image.blocks.insert(block + small.total, bytes.clone());
    }
    let total = small.total as u32;
    mbr(&mut image, &[(6, 100, total), (6, second as u32, total)]);
    let mut disk = Disk::new(&mut image).unwrap();
    let table = disk.table().unwrap();
    let parts = [0, 1].map(|place| disk.partition(&table, place).unwrap().unwrap());
    let mut volume = disk.open(&parts[0]).unwrap();
    let root = volume.root();
    let entries = list(&mut volume, root).unwrap();
    let mut file = volume.file(&entries[0]).unwrap();
    both(
        &mut disk.open(&parts[1]).unwrap(),
        (root, file.clone(), entries),
    );
    // Its own volume takes it, also when that was opened again.
    let mut again = disk.open(&parts[0]).unwrap();
    assert_eq!(again.read(&mut file, 0, &mut [0; 4]), Ok(4));
}

#[test]
fn a_disk_that_changes_its_first_sector_gets_no_block_outside_the_partition() {
    struct Changing<'a>([&'a mut Image; 2], &'a std::cell::Cell<usize>);
    impl Blocks for Changing<'_> {
        fn size(&self) -> usize {
            512
        }
        fn count(&self) -> u64 {
            1 << 20
        }
        fn read(&mut self, block: u64, into: &mut [u8]) -> Result<(), ReadFailed> {
            (&mut *self.0[self.1.get()]).read(block, into)
        }
    }
    let (mut large, mut small) = (Fat::new(512, true, 1, 0), Fat::new(512, false, 1, 0));
    large.fill(&[60000], b"far");
    large.root(&[short(NAME, 0x20, 60000, 3)]);
    let now = std::cell::Cell::new(0);
    let mut disk = Disk::new(Changing([&mut large.image, &mut small.image], &now)).unwrap();
    let table = disk.table().unwrap();
    let partition = disk.partition(&table, 0).unwrap().unwrap();
    let mut volume = disk.open(&partition).unwrap();
    let mut root = volume.root();
    let entries = list(&mut volume, root).unwrap();
    let mut file = volume.file(&entries[0]).unwrap();
    assert_eq!(volume.read(&mut file, 0, &mut [0; 3]), Ok(3));
    let fixed = {
        now.set(1);
        let mut volume = disk.open(&partition).unwrap();
        assert_eq!(volume.read(&mut file, 0, &mut [0; 3]), Err(Error::Chain));
        // Another block takes the place of the first sector, so that it is read again.
        let root = volume.root();
        assert!(volume.next(&mut root.clone()).unwrap().is_none());
        root
    };
    // The fixed root of FAT16 has no cluster, which FAT32 must not count with.
    now.set(0);
    let mut volume = disk.open(&partition).unwrap();
    root = fixed;
    assert_eq!(volume.next(&mut root).err(), Some(Error::Chain));
}

/// A small fixed generator, so that a failure comes back.
struct Random(u64);

impl Random {
    fn below(&mut self, end: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % end
    }
}

/// Does all that a caller can do. Each call has its own limit of reads.
fn explore(image: &mut Image, clusters: u64) -> u64 {
    let limit = |before: u64, after: u64, most: u64| assert!(after - before <= most);
    let reads = std::cell::Cell::new(0);
    // The blocks that may be read now.
    let allowed = std::cell::Cell::new((0, u64::MAX));
    let size = image.size;
    let mut opened = 0;
    struct Counted<'a>(
        &'a mut Image,
        &'a std::cell::Cell<u64>,
        &'a std::cell::Cell<(u64, u64)>,
    );
    impl Blocks for Counted<'_> {
        fn size(&self) -> usize {
            self.0.size
        }
        fn count(&self) -> u64 {
            self.0.count
        }
        fn read(&mut self, block: u64, into: &mut [u8]) -> Result<(), ReadFailed> {
            self.1.set(self.1.get() + 1);
            let (start, end) = self.2.get();
            assert!((start..end).contains(&block), "{block} is outside");
            (&mut *self.0).read(block, into)
        }
    }
    let mut disk = Disk::new(Counted(image, &reads, &allowed)).unwrap();
    let table = disk.table();
    limit(0, reads.get(), 2 + 256);
    let Ok(table) = table else { return 0 };
    for place in 0..table.places().min(8) {
        allowed.set((0, u64::MAX));
        let Ok(Some(partition)) = disk.partition(&table, place) else {
            continue;
        };
        allowed.set((partition.start(), partition.start() + partition.blocks()));
        let Ok(mut volume) = disk.open(&partition) else {
            continue;
        };
        let mut waiting = vec![(volume.root(), 0)];
        let mut left = 300;
        while let Some((mut directory, depth)) = waiting.pop() {
            while left > 0 {
                let before = reads.get();
                let next = volume.next(&mut directory);
                // Each block of 16 entries or more once, and one table block for each.
                limit(before, reads.get(), 2 * 65536 / 16 + 2);
                let Ok(Some(entry)) = next else { break };
                left -= 1;
                assert!(entry.name().len() <= 765);
                if let Ok(inside) = volume.directory(&entry) {
                    if depth < 3 {
                        waiting.push((inside, depth + 1));
                    }
                }
                let Ok(mut file) = volume.file(&entry) else {
                    continue;
                };
                opened += 1;
                for at in [
                    0,
                    u64::from(file.size()) / 2,
                    u64::from(file.size()).max(1) - 1,
                ] {
                    let before = reads.get();
                    let mut into = vec![0; 3 * size];
                    let count = volume.read(&mut file, at, &mut into);
                    let rest = u64::from(file.size()) - at.min(u64::from(file.size()));
                    if let Ok(count) = count {
                        assert_eq!(count as u64, rest.min(into.len() as u64));
                    }
                    // Each step of a chain once, and the blocks of the answer.
                    limit(before, reads.get(), clusters + 12);
                }
            }
        }
    }
    opened
}

#[test]
fn random_damage_never_panics_and_never_reads_without_end() {
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let mut opened = 0;
    for (size, fat32, layout) in (0..12).map(|n| ([512, 4096][n & 1], n & 2 != 0, n / 4)) {
        let mut fat = sample(size, fat32, if layout == 0 { 0 } else { 100 });
        let (start, total) = (fat.start, fat.total);
        match layout {
            1 => mbr(&mut fat.image, &[(0x0c, start as u32, total as u32)]),
            2 => gpt(&mut fat.image, &[(start, start + total - 1)]),
            _ => {}
        }
        // Damage where there is something: first sectors, tables and directories.
        let used: Vec<u64> = fat.image.blocks.keys().copied().collect();
        for _ in 0..1500 {
            let mut image = fat.image.clone();
            for _ in 0..1 + random.below(6) {
                let block = used[random.below(used.len() as u64) as usize];
                // Most of what counts stands at the start of a block.
                let end = [64, 256, size as u64][random.below(3) as usize];
                let at = random.below(end) as usize;
                let value = match random.below(4) {
                    0 => 0,
                    1 => 0xff,
                    2 => random.below(32) as u8,
                    _ => random.below(256) as u8,
                };
                image.put(block, at, &[value]);
            }
            if layout == 2 && random.below(2) == 0 {
                seal(&mut image);
            }
            // A damaged first sector can claim other numbers, never more than the disk.
            let most = image.count;
            opened += explore(&mut image, most);
        }
    }
    // Most damage must leave something to walk, otherwise this tests little.
    assert!(opened > 18_000, "{opened}");
}
