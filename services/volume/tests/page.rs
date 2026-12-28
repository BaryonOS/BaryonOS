//! Table v7: pages, records, map blocks and the place of everything on a partition.
use volume_core::page::*;
use volume_core::{Disk, Status, CHUNK, SECTOR};

const VOLUME: Volume = [7; 16];

/// The bytes, and a sector that cannot be read.
struct Memory(Vec<u8>, Option<u64>);
impl Disk for Memory {
    fn read(&mut self, sector: u64, buffer: &mut [u8; SECTOR]) -> Result<(), Status> {
        if self.1 == Some(sector) {
            return Err(Status::Io);
        }
        let at = sector as usize * SECTOR;
        buffer.copy_from_slice(self.0.get(at..at + SECTOR).ok_or(Status::Range)?);
        Ok(())
    }
    fn write(&mut self, sector: u64, buffer: &[u8; SECTOR]) -> Result<(), Status> {
        let at = sector as usize * SECTOR;
        self.0[at..at + SECTOR].copy_from_slice(buffer);
        Ok(())
    }
    fn flush(&mut self) -> Result<(), Status> {
        Ok(())
    }
}

fn name(text: &str) -> ([u8; 32], usize) {
    let mut name = [0; 32];
    name[..text.len()].copy_from_slice(text.as_bytes());
    (name, text.len())
}

fn version(revision: u64, length: u64) -> Version {
    let (name, name_length) = name("winter plan");
    Version {
        revision,
        length,
        remaining: length,
        content_sum: 5,
        origin: 0,
        name,
        name_length,
        top: 3,
        check: 9,
        damaged: false,
        wrong: false,
    }
}

fn record() -> Record {
    Record {
        revision: 6,
        request_id: 1,
        created: 2,
        modified: 8,
        present: true,
        collection: 1,
        history_count: 2,
        current: version(6, 5000),
        history: [version(4, 804 * 1024 + 1), version(3, 1)],
        ..Record::default()
    }
}

#[test]
fn the_layout_follows_from_the_size() {
    // 64 MiB, 1 GiB, 4 TiB and more than 16 TiB.
    for (mib, documents) in [
        (64, 1024),
        (1024, 16_384),
        (4 << 20, 65_535),
        (20 << 20, 65_535),
    ] {
        let sectors = mib * 2048;
        let layout = Layout::of(sectors).unwrap();
        assert_eq!(layout.documents, documents);
        assert!(layout.pages() <= PAGES);
        // Every block has a bit, and the end lies inside the partition.
        assert!(u64::from(layout.blocks) <= u64::from(layout.free_pages) * 32_256);
        assert!(layout.block(layout.blocks - 1) + 8 <= sectors);
        assert_eq!(layout.sector(layout.pages() - 1, true) + 8, layout.block(0));
        // The range starts at sector 4 of the partition, so pages lie on 4 KiB.
        assert_eq!(layout.sector(0, false), 7_236);
        assert_eq!((layout.sector(0, false) + 4) % 8, 0);
    }
    let four = Layout::of((4u64 << 40) / 512).unwrap();
    assert!((four.content + u64::from(four.blocks)) * 4096 > (4u64 << 40) - 65_536);
    assert_eq!(Layout::of(7_240), None);
}

#[test]
fn a_page_belongs_to_one_volume_one_kind_and_one_number() {
    let mut page = [0; CHUNK];
    seal(&mut page, Kind::Records, 4, 9, &VOLUME);
    assert_eq!(check(&page, Kind::Records, 4, &VOLUME), Some(9));
    assert_eq!(check(&page, Kind::Records, 5, &VOLUME), None);
    assert_eq!(check(&page, Kind::Free, 4, &VOLUME), None);
    assert_eq!(check(&page, Kind::Records, 4, &[8; 16]), None);
    // The checksum is right, but there is something behind the last record.
    let mut behind = page;
    behind[24 + 5 * RECORD] = 1;
    seal(&mut behind, Kind::Records, 4, 9, &VOLUME);
    assert_eq!(check(&behind, Kind::Records, 4, &VOLUME), None);
    for at in 0..CHUNK {
        let mut damaged = page;
        damaged[at] ^= 1;
        assert_eq!(check(&damaged, Kind::Records, 4, &VOLUME), None, "{at}");
    }
}

/// The two places of page 0: the generation each holds, 0 for damage or `UNREADABLE`.
const UNREADABLE: u64 = u64::MAX;
fn load_from(current: u64, other: u64, root: u64) -> Result<(Found, u64), Status> {
    let layout = Layout::of(131_072).unwrap();
    let generation = root;
    let mut root = Root {
        volume: VOLUME,
        ..Root::EMPTY
    };
    root.places[0] = 1;
    let mut disk = Memory(vec![0; layout.sector(1, false) as usize * SECTOR], None);
    for (second, generation) in [(true, current), (false, other)] {
        if generation == UNREADABLE {
            disk.1 = Some(layout.sector(0, second) + 7);
        } else if generation != 0 {
            let mut page = [0; CHUNK];
            seal(&mut page, Kind::Records, 0, generation, &VOLUME);
            let at = layout.sector(0, second) as usize * SECTOR;
            disk.0[at..at + CHUNK].copy_from_slice(&page);
        }
    }
    let (mut page, mut spare) = ([0; CHUNK], [0; CHUNK]);
    let found = load(
        &mut disk, &layout, &root, generation, 0, &mut page, &mut spare,
    )?;
    Ok((found, check(&page, Kind::Records, 0, &VOLUME).unwrap()))
}

#[test]
fn a_damaged_or_lost_page_comes_from_its_other_place() {
    assert_eq!(load_from(5, 4, 6), Ok((Found::Current, 5)));
    assert_eq!(load_from(5, 0, 6), Ok((Found::Current, 5)));
    assert_eq!(load_from(0, 4, 6), Ok((Found::Recovered, 4)), "damaged");
    // The drive lost the write of the current place, which still holds older content.
    assert_eq!(load_from(3, 4, 6), Ok((Found::Recovered, 4)), "lost");
    // A broken-off attempt in the other place is newer than the root.
    assert_eq!(load_from(5, 7, 6), Ok((Found::CurrentUnclean, 5)));
    assert_eq!(load_from(5, UNREADABLE, 6), Ok((Found::CurrentUnclean, 5)));
    assert_eq!(load_from(UNREADABLE, 4, 6), Ok((Found::Unread, 4)));
    assert_eq!(load_from(UNREADABLE, 7, 6), Err(Status::Io));
    assert_eq!(load_from(0, 7, 6), Err(Status::Corrupt));
    assert_eq!(load_from(0, 0, 6), Err(Status::Corrupt));
}

#[test]
fn a_record_keeps_every_field_and_refuses_the_rest() {
    let mut bytes = [0; RECORD];
    let mut hidden = Record {
        state: State::Uploading,
        ..record()
    };
    hidden.current.remaining = 4096;
    let mut repaired = Record {
        recovered: true,
        ..record()
    };
    let old = &mut repaired.history[1];
    (old.damaged, old.top, old.check) = (true, 0, 0);
    let lost = Record {
        revision: 8,
        request_id: 1,
        created: 8,
        modified: 8,
        state: State::Lost,
        ..Record::default()
    };
    for case in [Record::default(), record(), hidden, repaired, lost] {
        case.encode(&mut bytes);
        assert_eq!(Record::decode(&bytes, 8, 100), Ok(case));
    }
    // An ordinary document never holds a part of its content.
    let mut part = record();
    part.current.remaining -= 1;
    part.encode(&mut bytes);
    assert_eq!(Record::decode(&bytes, 8, 100), Err(Status::Corrupt));

    record().encode(&mut bytes);
    assert_eq!(
        Record::decode(&bytes, 7, 100),
        Err(Status::Corrupt),
        "newer"
    );
    assert_eq!(Record::decode(&bytes, 8, 3), Err(Status::Corrupt), "block");
    // The owner, the fields for encryption and the room behind the fields.
    let versions = (0..3).flat_map(|n| {
        let at = 128 + n * 224;
        (at + 84..at + 92).chain(at + 94..at + 224)
    });
    for at in (56..64).chain(75..128).chain(versions) {
        let mut other = bytes;
        other[at] = 4;
        assert_eq!(Record::decode(&other, 8, 100), Err(Status::Corrupt), "{at}");
    }
    // A damaged version has no blocks, and a lost document no versions.
    for at in [128 + 94, 73] {
        let mut other = bytes;
        other[at] = [3, 1][usize::from(at != 73)];
        assert_eq!(Record::decode(&other, 8, 100), Err(Status::Corrupt), "{at}");
    }
}

#[test]
fn the_depth_is_the_smallest_that_carries_the_length() {
    const ONE: u64 = 201 * 4096;
    for (length, levels) in [
        (0, Some(0)),
        (1, Some(1)),
        (ONE, Some(1)),
        (ONE + 1, Some(2)),
        (ONE * 201, Some(2)),
        (ONE * 201 + 1, Some(3)),
        (ONE * 201 * 201, Some(3)),
        (ONE * 201 * 201 + 1, None),
    ] {
        assert_eq!(depth(length), levels, "{length}");
    }
    let mut bytes = [0; RECORD];
    record().encode(&mut bytes);
    bytes[128 + 93] = 2;
    assert_eq!(
        Record::decode(&bytes, 8, 100),
        Err(Status::Corrupt),
        "deeper"
    );
}

#[test]
fn a_map_block_and_the_free_map_name_only_blocks_of_the_volume() {
    let mut map = [0; CHUNK];
    empty_map(&mut map);
    assert!(map_end(&map));
    assert_eq!(map_entry(&map, 200, 10), Ok(None));
    put_map_entry(&mut map, 200, 9, 77);
    assert_eq!(map_entry(&map, 200, 10), Ok(Some((9, 77))));
    assert_eq!(map_entry(&map, 199, 10), Ok(None));
    assert_eq!(map_entry(&map, 200, 9), Err(Status::Corrupt));
    map[200 * 20 + 12] = 1;
    assert_eq!(map_entry(&map, 200, 10), Err(Status::Corrupt));

    map[201 * 20] = 1;
    assert!(!map_end(&map));

    let mut free = [0; CHUNK];
    for block in [0, 7, 8, BLOCKS_PER_PAGE - 1] {
        mark(&mut free, block, true);
        assert!(in_use(&free, block));
        assert!(!in_use(&free, block ^ 1));
        mark(&mut free, block, false);
    }
    assert_eq!(free, [0; CHUNK]);
}

struct Batches {
    memory: Memory,
    maximum: usize,
    error: Option<Status>,
    calls: Vec<(u64, usize)>,
}

impl Disk for Batches {
    fn read_batch_max(&self) -> usize {
        self.maximum
    }
    fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> Result<(), Status> {
        self.memory.read(sector, out)
    }
    fn read_run(&mut self, first: u64, out: &mut [u8]) -> Result<(), Status> {
        self.calls.push((first, out.len()));
        if out.len() == 2 * CHUNK {
            if let Some(error) = self.error {
                // A failed combined read may already have modified its output.
                out.fill(0xff);
                return Err(error);
            }
        }
        self.memory.read_run(first, out)
    }
    fn write(&mut self, sector: u64, out: &[u8; SECTOR]) -> Result<(), Status> {
        self.memory.write(sector, out)
    }
    fn flush(&mut self) -> Result<(), Status> {
        self.memory.flush()
    }
}

#[test]
fn paired_reads_preserve_both_places_and_recovery_decisions() {
    let layout = Layout::of(131_072).unwrap();
    for second in [false, true] {
        for (current, other) in [
            (5, 4),
            (0, 4),
            (5, 0),
            (3, 4),
            (5, 7),
            (0, 0),
            (UNREADABLE, 4),
            (5, UNREADABLE),
        ] {
            let mut root = Root {
                volume: VOLUME,
                ..Root::EMPTY
            };
            root.places[0] = u8::from(second);
            let mut bytes = vec![0; layout.sector(1, false) as usize * SECTOR];
            let mut unreadable = None;
            for (place, generation) in [(second, current), (!second, other)] {
                if generation == UNREADABLE {
                    unreadable = Some(layout.sector(0, place) + 7);
                } else if generation != 0 {
                    let mut page = [0; CHUNK];
                    seal(&mut page, Kind::Records, 0, generation, &VOLUME);
                    let at = layout.sector(0, place) as usize * SECTOR;
                    bytes[at..at + CHUNK].copy_from_slice(&page);
                }
            }
            let mut baseline = None;
            for (maximum, error) in [
                (CHUNK, None),
                (2 * CHUNK, None),
                (2 * CHUNK, Some(Status::Io)),
            ] {
                let mut disk = Batches {
                    memory: Memory(bytes.clone(), unreadable),
                    maximum,
                    error,
                    calls: Vec::new(),
                };
                let (mut page, mut spare) = ([0; CHUNK], [0; CHUNK]);
                // The borrowed adapter must forward the negotiated read size.
                let result = load(&mut &mut disk, &layout, &root, 6, 0, &mut page, &mut spare);
                let outcome = (result, page, spare);
                if let Some(expected) = &baseline {
                    assert_eq!(&outcome, expected);
                } else {
                    baseline = Some(outcome);
                }
                let individual = [
                    (layout.sector(0, second), CHUNK),
                    (layout.sector(0, !second), CHUNK),
                ];
                let mut expected = Vec::new();
                if maximum == 2 * CHUNK {
                    expected.push((layout.sector(0, false), 2 * CHUNK));
                }
                if maximum == CHUNK || error.is_some() || unreadable.is_some() {
                    for (sector, length) in individual {
                        expected.push((sector, length));
                        if unreadable == Some(sector + 7) {
                            expected.push((sector, length));
                        }
                    }
                }
                assert_eq!(disk.calls, expected);
            }
        }
    }
}

#[test]
fn combined_read_errors_other_than_io_are_terminal() {
    let layout = Layout::of(131_072).unwrap();
    let root = Root {
        volume: VOLUME,
        ..Root::EMPTY
    };
    for error in [
        Status::Access,
        Status::Range,
        Status::Invalid,
        Status::Stale,
        Status::Timeout,
        Status::Protocol,
        Status::Quarantined,
    ] {
        let mut disk = Batches {
            memory: Memory(Vec::new(), None),
            maximum: 2 * CHUNK,
            error: Some(error),
            calls: Vec::new(),
        };
        let (mut page, mut spare) = ([9; CHUNK], [8; CHUNK]);
        assert_eq!(
            load(&mut disk, &layout, &root, 6, 0, &mut page, &mut spare),
            Err(error)
        );
        assert_eq!(disk.calls, [(layout.sector(0, false), 2 * CHUNK)]);
        assert_eq!(page, [9; CHUNK]);
        assert_eq!(spare, [8; CHUNK]);
    }
}

#[test]
fn allocated_counts_only_the_valid_bits_of_a_free_map_page() {
    let mut page = [0; CHUNK];
    seal(&mut page, Kind::Free, 17, 3, &VOLUME);
    assert_eq!(allocated(&page, BLOCKS_PER_PAGE), Some(0));

    let used = [0, 3, 7, 8, 63, 64, 70, BLOCKS_PER_PAGE - 1];
    for block in used {
        mark(&mut page, block, true);
    }
    seal(&mut page, Kind::Free, 17, 4, &VOLUME);
    for valid in [
        0,
        1,
        3,
        4,
        7,
        8,
        9,
        63,
        64,
        65,
        70,
        71,
        BLOCKS_PER_PAGE - 1,
        BLOCKS_PER_PAGE,
    ] {
        let expected = used.iter().filter(|&&block| block < valid).count() as u32;
        assert_eq!(
            allocated(&page, valid),
            Some(expected),
            "{valid} valid bits"
        );
    }
    assert_eq!(
        allocated(&[0xff; CHUNK], BLOCKS_PER_PAGE),
        Some(BLOCKS_PER_PAGE)
    );
    assert_eq!(allocated(&page, BLOCKS_PER_PAGE + 1), None);
    assert_eq!(allocated(&page, u32::MAX), None);
}
