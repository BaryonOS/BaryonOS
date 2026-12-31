//! Table v7 on a disk: saves, power cuts, broken-off attempts and lost pages.
mod common;
#[path = "common/sparse.rs"]
mod sparse;
use sparse::{Image, Sparse};
use volume_core::client::Client;
use volume_core::page::{mark, record_at, seal, Kind, State, Version, BLOCKS_PER_PAGE};
use volume_core::service::Service;
use volume_core::store::{Edit, Health, Store, ONE_COMMIT};
use volume_core::table::{self, Next, Table};
use volume_core::{Status, CHUNK, SECTOR, VOLUME_SECTORS_V5};

const SMALL: u64 = 16 * 2048 - 4;
const VOLUME: [u8; 16] = [7; 16];

fn content(seed: u64, length: u64) -> Vec<u8> {
    (0..length)
        .map(|at| (at.wrapping_mul(31) ^ at >> 9 ^ seed.wrapping_mul(97)) as u8)
        .collect()
}

fn save(
    store: &mut Store,
    disk: &mut Sparse,
    document: u32,
    expected: u64,
    bytes: &[u8],
) -> Result<u64, Status> {
    let length = bytes.len() as u64;
    let mut upload = store.begin(disk, &[], document, expected, b"winter plan", length)?;
    for part in bytes.chunks(1000) {
        store.append(disk, &mut upload, part)?;
    }
    store.commit(disk, &upload, 5)
}

fn read(store: &Store, disk: &mut Sparse, version: &Version) -> Result<Vec<u8>, Status> {
    let (mut out, mut block) = (Vec::new(), [0; CHUNK]);
    for index in 0..version.length.div_ceil(CHUNK as u64) {
        let count = store.read(disk, version, index, &mut block)?;
        out.extend_from_slice(&block[..count]);
    }
    Ok(out)
}

/// The content of the newest version and the two before it.
fn versions(store: &mut Store, disk: &mut Sparse, document: u32) -> Vec<Vec<u8>> {
    let record = store.record(disk, document).unwrap().0;
    let versions: Vec<_> = record.versions().copied().collect();
    versions
        .iter()
        .map(|version| read(store, disk, version).unwrap())
        .collect()
}

fn open_with(disk: &mut Sparse, sectors: u64, read_only: bool) -> Result<Store, Status> {
    let mut store = Store::EMPTY;
    store.open(disk, sectors, read_only).map(|()| store)
}

fn create_with(disk: &mut Sparse, sectors: u64, volume: [u8; 16]) -> Result<Store, Status> {
    let mut store = Store::EMPTY;
    store.create(disk, sectors, volume).map(|()| store)
}

fn created() -> (Store, Sparse) {
    let mut disk = Sparse::default();
    let store = create_with(&mut disk, SMALL, VOLUME).unwrap();
    (store, disk)
}

fn open(disk: &mut Sparse) -> Store {
    open_with(disk, SMALL, false).unwrap()
}

#[test]
fn a_document_of_every_depth_comes_back_with_two_earlier_versions() {
    let (mut store, mut disk) = created();
    let one_map = 201 * 4096;
    let lengths = [
        0,
        1,
        4096,
        4097,
        one_map - 1,
        one_map,
        one_map + 1,
        ONE_COMMIT,
    ];
    for (revision, length) in lengths.into_iter().enumerate() {
        let bytes = content(revision as u64, length);
        let saved = save(&mut store, &mut disk, 3, revision as u64, &bytes);
        assert_eq!(saved, Ok(revision as u64 + 1));
        store = open(&mut disk);
        assert_eq!(store.health(), Health::Good);
        let first = (revision + 1).saturating_sub(3);
        let expected: Vec<_> = (first..=revision)
            .rev()
            .map(|at| content(at as u64, lengths[at]))
            .collect();
        assert!(versions(&mut store, &mut disk, 3) == expected, "{length}");
    }
    let long = store.begin(&mut disk, &[], 3, 8, b"a", ONE_COMMIT + 1);
    assert_eq!(long.err(), Some(Status::Range));
    assert_eq!(save(&mut store, &mut disk, 3, 7, b"x"), Err(Status::Stale));
}

#[test]
fn a_dropped_version_frees_its_blocks_and_a_full_volume_is_refused_before_a_write() {
    let (mut store, mut disk) = created();
    let bytes = content(1, ONE_COMMIT);
    // 16 MiB: far more saves than fit when nothing is freed.
    for revision in 0..40 {
        save(&mut store, &mut disk, 0, revision, &bytes).unwrap();
    }
    let mut document = 32;
    let refused = loop {
        let before = disk.changes;
        match save(&mut store, &mut disk, document, 0, &bytes) {
            Ok(_) => document += 1,
            Err(status) => break (status, disk.changes - before),
        }
    };
    assert_eq!(refused, (Status::Full, 0));
    assert!(document > 32 + 5);
    store = open(&mut disk);
    assert_eq!(store.health(), Health::Good);
    assert!(versions(&mut store, &mut disk, document - 1) == [bytes]);
    assert_eq!(versions(&mut store, &mut disk, 0).len(), 3);
}

#[test]
fn uploads_at_the_same_time_never_share_a_block() {
    let (mut store, mut disk) = created();
    let (one, two) = (content(1, 9000), content(2, 9000));
    let mut first = store.begin(&mut disk, &[], 0, 0, b"one", 9000).unwrap();
    let mut second = store
        .begin(&mut disk, &[&first], 1, 0, b"two", 9000)
        .unwrap();
    store.append(&mut disk, &mut first, &one).unwrap();
    store.append(&mut disk, &mut second, &two).unwrap();
    store.commit(&mut disk, &second, 1).unwrap();
    store.commit(&mut disk, &first, 2).unwrap();
    store = open(&mut disk);
    assert_eq!(versions(&mut store, &mut disk, 0), [one]);
    assert_eq!(versions(&mut store, &mut disk, 1), [two]);
}

/// Every image that a cut at every write of `action` can leave on `before`.
fn cuts(before: &Sparse, action: impl Fn(&mut Sparse), mut check: impl FnMut(Image)) -> usize {
    let mut whole = before.clone();
    whole.changes = 0;
    action(&mut whole);
    for cut in 0..whole.changes {
        let mut disk = before.clone();
        (disk.changes, disk.cut) = (0, Some(cut));
        action(&mut disk);
        let last = disk.pending.len();
        check(disk.after(|_| true, None));
        check(disk.after(|_| false, None));
        // The drive wrote in another order, or half a sector.
        check(disk.after(|at| at % 2 == 0, None));
        check(disk.after(|at| at + 1 == last, None));
        if last != 0 {
            check(disk.after(|at| at + 1 < last, Some((last - 1, 200))));
        }
    }
    whole.changes
}

#[test]
fn a_power_cut_at_every_write_leaves_the_document_before_or_after_the_save() {
    let (mut store, mut disk) = created();
    let texts: Vec<_> = (0..4).map(|seed| content(seed, 9000)).collect();
    for revision in 0..3 {
        save(
            &mut store,
            &mut disk,
            0,
            revision,
            &texts[revision as usize],
        )
        .unwrap();
    }
    save(&mut store, &mut disk, 32, 0, b"another").unwrap();
    let old: Vec<_> = texts[..3].iter().rev().cloned().collect();
    let new: Vec<_> = texts[1..].iter().rev().cloned().collect();
    let (mut before, mut after, mut good) = (0, 0, 0);
    let action = |disk: &mut Sparse| {
        let mut store = open_with(disk, SMALL, true).unwrap();
        let _ = save(&mut store, disk, 0, 3, &texts[3]);
    };
    cuts(&disk, action, |image| {
        let mut disk = Sparse::of(image);
        let mut store = open(&mut disk);
        let found = versions(&mut store, &mut disk, 0);
        assert!(found == old || found == new);
        *(if found == old {
            &mut before
        } else {
            &mut after
        }) += 1;
        assert_eq!(versions(&mut store, &mut disk, 32), [b"another".to_vec()]);
        // A root that broke off looks like a damaged newest root: read-only.
        if store.health() == Health::Good {
            good += 1;
            let revision = store.record(&mut disk, 0).unwrap().0.revision;
            save(&mut store, &mut disk, 0, revision, b"later").unwrap();
            let mut store = open(&mut disk);
            assert_eq!(store.health(), Health::Good);
            assert_eq!(versions(&mut store, &mut disk, 0)[1], found[0]);
            assert_eq!(versions(&mut store, &mut disk, 32), [b"another".to_vec()]);
        } else {
            assert_eq!(store.health(), Health::Damaged);
            assert!(store.table().root.suspect);
            assert_eq!(
                save(&mut store, &mut disk, 1, 0, b"x"),
                Err(Status::Corrupt)
            );
            // Nothing is lost, so the repair is one commit without a page.
            store.repair(&mut disk, &mut [[0; CHUNK]], false).unwrap();
            assert_eq!(store.table().root.count, 0);
            for number in 0..3 {
                save(&mut store, &mut disk, 1, number, b"later").unwrap();
            }
            let mut store = open(&mut disk);
            assert_eq!(store.health(), Health::Good);
            assert_eq!(versions(&mut store, &mut disk, 0), found);
            assert_eq!(versions(&mut store, &mut disk, 32), [b"another".to_vec()]);
        }
    });
    assert!(
        before > 50 && after > 0 && good > 50,
        "{before} {after} {good}"
    );
}

#[test]
fn a_power_cut_while_the_volume_is_made_leaves_none_or_an_empty_one() {
    let action = |disk: &mut Sparse| {
        let _ = create_with(disk, SMALL, VOLUME);
    };
    let (mut none, mut empty) = (0, 0);
    cuts(&Sparse::default(), action, |image| {
        // The second mark is durable before the first root is written.
        if image.contains_key(&table::address_v7(1, 0))
            && image[&table::address_v7(1, 0)] != [0; SECTOR]
            && image[&0].starts_with(b"BRYNMAKE")
        {
            assert_eq!(image[&0][8], 2);
        }
        let mut disk = Sparse::of(image);
        match open_with(&mut disk, SMALL, false) {
            Ok(mut store) => {
                empty += 1;
                if store.health() == Health::Damaged {
                    repair(&mut store, &mut disk).unwrap();
                }
                assert_eq!(save(&mut store, &mut disk, 0, 0, b"first"), Ok(1));
            }
            Err(status) => {
                none += 1;
                assert_eq!(status, Status::NotFound);
                assert_eq!(disk.changes, 0);
                if none % 50 == 0 {
                    let mut store = create_with(&mut disk, SMALL, VOLUME).unwrap();
                    assert_eq!(save(&mut store, &mut disk, 0, 0, b"first"), Ok(1));
                }
            }
        }
    });
    assert!(none > 100 && empty > 100);
}

/// A volume with documents 0 (page P) and 40 (page Q), and the image of a save of 0 that
/// broke off after its pages were written.
fn broken_off() -> (Image, [Vec<u8>; 2]) {
    let (mut store, mut disk) = created();
    let texts = [content(1, 5000), content(2, 5000)];
    save(&mut store, &mut disk, 0, 0, &texts[0]).unwrap();
    save(&mut store, &mut disk, 32, 0, &texts[1]).unwrap();
    let durable = disk.durable.clone();
    // The root is the last thing that is written: 66 sectors and a flush.
    let mut whole = disk.clone();
    whole.changes = 0;
    save(&mut store, &mut whole, 0, 1, b"never answered").unwrap();
    let mut disk = Sparse::of(durable);
    let mut store = open(&mut disk);
    (disk.changes, disk.cut) = (0, Some(whole.changes - 67));
    let _ = save(&mut store, &mut disk, 0, 1, b"never answered");
    assert!(disk.off && disk.pending.is_empty());
    (disk.durable, texts)
}

#[test]
fn a_broken_off_save_never_replaces_the_confirmed_one() {
    let (image, texts) = broken_off();
    let mut disk = Sparse::of(image);
    assert_eq!(
        open_with(&mut disk, SMALL, true).unwrap().health(),
        Health::Unclean,
        "the case is really there"
    );
    assert_eq!(disk.changes, 0, "read-only");
    let mut store = open(&mut disk);
    // Two commits that do not touch the record page of document 0. They do change the
    // free map page, whose other place was above the root as well.
    for revision in 1..3 {
        save(&mut store, &mut disk, 32, revision, b"other").unwrap();
    }
    let mut store = open(&mut disk);
    assert_eq!(store.health(), Health::Good);
    let (record, recovered) = store.record(&mut disk, 0).unwrap();
    assert_eq!((record.revision, recovered), (1, false));
    assert_eq!(versions(&mut store, &mut disk, 0), [texts[0].clone()]);
    assert_eq!(versions(&mut store, &mut disk, 32)[2], texts[1]);
}

#[test]
fn a_power_cut_in_the_cleaning_is_cleaned_again() {
    let (image, texts) = broken_off();
    let action = |disk: &mut Sparse| {
        let _ = open_with(disk, SMALL, false);
    };
    let writes = cuts(&Sparse::of(image), action, |image| {
        let mut disk = Sparse::of(image);
        let mut store = open(&mut disk);
        for revision in 1..3 {
            save(&mut store, &mut disk, 32, revision, b"other").unwrap();
        }
        let mut store = open(&mut disk);
        assert_eq!(store.health(), Health::Good);
        assert_eq!(versions(&mut store, &mut disk, 0), [texts[0].clone()]);
    });
    // A flush, and for the record page and the free map page two more around eight writes.
    assert_eq!(writes, 1 + 2 * 10);
}

#[test]
fn no_commit_begins_when_the_cleaning_fails() {
    let (image, _) = broken_off();
    let mut disk = Sparse::of(image);
    disk.cut = Some(2);
    let mut store = open_with(&mut disk, SMALL, false).unwrap();
    assert_eq!(store.health(), Health::Unclean);
    (disk.off, disk.cut, disk.refuse_writes) = (false, None, true);
    let refused = save(&mut store, &mut disk, 32, 1, b"other");
    assert_eq!(refused, Err(Status::Io));
    assert_eq!(store.health(), Health::Unclean);
    // The disk works again: the same service cleans and saves.
    disk.refuse_writes = false;
    assert_eq!(save(&mut store, &mut disk, 32, 1, b"other"), Ok(2));
    assert_eq!(open(&mut disk).health(), Health::Good);
}

#[test]
fn a_place_that_cannot_be_read_is_cleaned_too() {
    let (image, texts) = broken_off();
    let mut disk = Sparse::of(image);
    let store = open_with(&mut disk, SMALL, true).unwrap();
    let other = !store.table().root.second(0);
    disk.unreadable.insert(store.layout().sector(0, other) + 3);
    let mut store = open(&mut disk);
    assert_eq!(store.health(), Health::Good);
    for revision in 1..3 {
        save(&mut store, &mut disk, 32, revision, b"other").unwrap();
    }
    // It can be read again at a later start.
    disk.unreadable.clear();
    let mut store = open(&mut disk);
    assert_eq!(store.health(), Health::Good);
    assert_eq!(versions(&mut store, &mut disk, 0), [texts[0].clone()]);
}

#[test]
fn an_attempt_that_failed_is_cleaned_before_the_next_commit() {
    let (mut store, mut disk) = created();
    save(&mut store, &mut disk, 0, 0, b"first").unwrap();
    save(&mut store, &mut disk, 32, 0, b"other").unwrap();
    let mut upload = store.begin(&mut disk, &[], 0, 1, b"a", 3).unwrap();
    store.append(&mut disk, &mut upload, b"new").unwrap();
    // The record page is written, the free map page is not.
    disk.cut = Some(disk.changes + 10);
    assert_eq!(store.commit(&mut disk, &upload, 9), Err(Status::Io));
    assert_eq!(store.health(), Health::Unclean);
    (disk.off, disk.cut) = (false, None);
    for revision in 1..3 {
        save(&mut store, &mut disk, 32, revision, b"other").unwrap();
    }
    let mut store = open(&mut disk);
    assert_eq!(store.health(), Health::Good);
    assert_eq!(versions(&mut store, &mut disk, 0), [b"first".to_vec()]);
}

/// Put the sectors of `from` back at `first`: the drive confirmed a page and lost it.
fn lose(disk: &mut Sparse, from: &Image, first: u64) {
    for sector in first..first + 8 {
        let old = from.get(&sector).copied().unwrap_or([0; SECTOR]);
        disk.durable.insert(sector, old);
    }
}

#[test]
fn a_lost_page_opens_from_its_other_place_and_stops_saving() {
    for later in [0, 3] {
        let (mut store, mut disk) = created();
        save(&mut store, &mut disk, 0, 0, b"first").unwrap();
        save(&mut store, &mut disk, 32, 0, b"other").unwrap();
        let before = disk.durable.clone();
        save(&mut store, &mut disk, 0, 1, b"second").unwrap();
        let place = store.layout().sector(0, store.table().root.second(0));
        for revision in 0..later {
            save(&mut store, &mut disk, 32, revision + 1, b"other").unwrap();
        }
        lose(&mut disk, &before, place);
        let mut store = open(&mut disk);
        assert_eq!(store.health(), Health::Damaged);
        let (record, recovered) = store.record(&mut disk, 0).unwrap();
        assert_eq!((record.revision, recovered), (1, true));
        assert_eq!(versions(&mut store, &mut disk, 0), [b"first".to_vec()]);
        assert!(!store.record(&mut disk, 32).unwrap().1);
        let changes = disk.changes;
        let refused = save(&mut store, &mut disk, 32, later + 1, b"x");
        assert_eq!((refused, disk.changes), (Err(Status::Corrupt), changes));
    }
}

#[test]
fn two_damaged_places_cost_only_the_documents_of_that_page() {
    let (mut store, mut disk) = created();
    save(&mut store, &mut disk, 0, 0, b"first").unwrap();
    save(&mut store, &mut disk, 32, 0, b"other").unwrap();
    for second in [false, true] {
        disk.durable
            .insert(store.layout().sector(0, second) + 2, [9; SECTOR]);
    }
    let mut store = open(&mut disk);
    assert_eq!(store.health(), Health::Damaged);
    assert_eq!(store.record(&mut disk, 0), Err(Status::Corrupt));
    assert_eq!(versions(&mut store, &mut disk, 32), [b"other".to_vec()]);
}

#[test]
fn a_damaged_block_is_never_shown() {
    let (mut store, mut disk) = created();
    let bytes = content(1, 201 * 4096 + 1);
    save(&mut store, &mut disk, 0, 0, &bytes).unwrap();
    save(&mut store, &mut disk, 1, 0, &bytes).unwrap();
    let version = store.record(&mut disk, 0).unwrap().0.current;
    let other = store.record(&mut disk, 1).unwrap().0.current;
    // The map block of another document with the same content and length.
    let sector = |block| store.layout().block(block);
    for at in 0..8 {
        let wrong = disk.durable[&(sector(other.top) + at)];
        disk.durable.insert(sector(version.top) + at, wrong);
    }
    let found = store.read(&mut disk, &version, 0, &mut [0; CHUNK]);
    assert_eq!(found, Err(Status::Corrupt));
    assert!(read(&store, &mut disk, &other).unwrap() == bytes);
    // A content block.
    let mut changed = disk.durable[&sector(0)];
    changed[0] ^= 1;
    disk.durable.insert(sector(0), changed);
    assert!(open(&mut disk).health() == Health::Good);
}

#[test]
fn a_range_keeps_its_kind_of_table() {
    // A v5 table in a range that is large enough for v7, and the reverse.
    let mut old = common::SimDisk::v5();
    let mut service = Service::new(1, Table::EMPTY, false);
    service.mount(&mut old).unwrap();
    let local = common::Local {
        service: &mut service,
        disk: &mut old,
        domain: 0,
    };
    Client::new(local, 1, 1)
        .write(0, 0, b"old", 100, common::fill(0, 1))
        .unwrap();
    let mut disk = Sparse::of((0..).zip(old.settled()).collect());
    let before = disk.clone();
    assert_eq!(
        open_with(&mut disk, SMALL, false).err(),
        Some(Status::Corrupt)
    );
    assert!(disk.durable == before.durable && disk.changes == before.changes);

    let (_, mut disk) = created();
    let changes = disk.changes;
    let mut service = Service::new(1, Table::EMPTY, false);
    assert!(service.mount_scoped(&mut disk, VOLUME_SECTORS_V5).is_err());
    assert_eq!(disk.changes, changes);
    // A smaller range than the volume was made for, and a larger one.
    let smaller = open_with(&mut disk, SMALL - 2048, false);
    assert_eq!(smaller.err(), Some(Status::Corrupt));
    let larger = open_with(&mut disk, SMALL * 4, false).unwrap();
    assert_eq!(larger.layout().documents, 512);
}

#[test]
fn a_volume_of_four_tebibytes_opens_and_uses_its_last_map_page() {
    let sectors = (4u64 << 40) / 512 - 4;
    let mut disk = Sparse::default();
    let mut store = create_with(&mut disk, sectors, VOLUME).unwrap();
    assert!(store.layout().free_pages > 33_000);
    save(&mut store, &mut disk, 0, 0, b"small").unwrap();
    // Fill the first free map page, so that a save lies under two of them.
    let first = store.layout().record_pages();
    assert_eq!(store.table().root.free, 1);
    let left = u64::from(BLOCKS_PER_PAGE) - 2;
    let big = content(1, ONE_COMMIT);
    let mut document = 32;
    let mut used = 0;
    while used + 259 <= left {
        save(&mut store, &mut disk, document, 0, &big[..]).unwrap();
        used += 259;
        document += 1;
    }
    save(&mut store, &mut disk, document, 0, &big).unwrap();
    assert_eq!(store.table().root.free, 2);
    assert!(store.table().root.listed(first).is_some());
    assert!(store.table().root.listed(first + 1).is_some());
    let mut store = open_with(&mut disk, sectors, false).unwrap();
    assert_eq!(store.health(), Health::Good);
    assert!(versions(&mut store, &mut disk, document) == [big]);
}

fn place_now(store: &Store, page: u32) -> u64 {
    store.layout().sector(page, store.table().root.second(page))
}

#[test]
fn a_free_map_page_lost_while_open_stops_the_next_save_before_a_write() {
    // Lost before the next save begins, and while it is received.
    for late in [false, true] {
        let (mut store, mut disk) = created();
        save(&mut store, &mut disk, 0, 0, b"first").unwrap();
        let before = disk.durable.clone();
        let text = content(9, 9000);
        save(&mut store, &mut disk, 32, 0, &text).unwrap();
        let at = place_now(&store, store.layout().record_pages());
        let result = if late {
            let mut upload = store.begin(&mut disk, &[], 1, 0, b"a", 3).unwrap();
            store.append(&mut disk, &mut upload, b"new").unwrap();
            lose(&mut disk, &before, at);
            let changes = disk.changes;
            let result = store.commit(&mut disk, &upload, 9);
            assert_eq!(disk.changes, changes);
            result
        } else {
            lose(&mut disk, &before, at);
            let changes = disk.changes;
            let result = save(&mut store, &mut disk, 1, 0, &content(3, 9000));
            assert_eq!(disk.changes, changes);
            result
        };
        assert_eq!(result, Err(Status::Corrupt));
        assert_eq!(store.health(), Health::Damaged);
        assert_eq!(versions(&mut store, &mut disk, 32), [text]);
    }
}

#[test]
fn a_record_page_lost_while_open_is_not_built_upon() {
    for late in [false, true] {
        let (mut store, mut disk) = created();
        save(&mut store, &mut disk, 0, 0, b"first").unwrap();
        let before = disk.durable.clone();
        save(&mut store, &mut disk, 0, 1, b"second").unwrap();
        let at = place_now(&store, 0);
        // Document 1 has its record on the same page.
        let result = if late {
            let mut upload = store.begin(&mut disk, &[], 1, 0, b"a", 3).unwrap();
            store.append(&mut disk, &mut upload, b"new").unwrap();
            lose(&mut disk, &before, at);
            store.commit(&mut disk, &upload, 9)
        } else {
            lose(&mut disk, &before, at);
            save(&mut store, &mut disk, 1, 0, b"new")
        };
        assert_eq!(result, Err(Status::Corrupt));
        assert_eq!(store.health(), Health::Damaged);
        let mut store = open(&mut disk);
        assert_eq!(store.health(), Health::Damaged);
        let (record, recovered) = store.record(&mut disk, 0).unwrap();
        assert_eq!((record.revision, recovered), (1, true));
    }
}

#[test]
fn an_upload_ends_at_its_first_error() {
    let (mut store, mut disk) = created();
    save(&mut store, &mut disk, 0, 0, b"first").unwrap();
    let mut upload = store.begin(&mut disk, &[], 0, 1, b"a", 3).unwrap();
    disk.refuse_writes = true;
    let refused = store.append(&mut disk, &mut upload, b"new");
    assert_eq!(refused, Err(Status::Io));
    disk.refuse_writes = false;
    let again = store.append(&mut disk, &mut upload, b"");
    assert_eq!(again, Err(Status::Io));
    assert_eq!(store.commit(&mut disk, &upload, 9), Err(Status::Io));
    assert_eq!(versions(&mut store, &mut disk, 0), [b"first".to_vec()]);
    assert_eq!(save(&mut store, &mut disk, 0, 1, b"new"), Ok(2));
}

#[test]
fn a_failed_flush_ends_every_running_upload() {
    let (mut store, mut disk) = created();
    save(&mut store, &mut disk, 0, 0, b"first").unwrap();
    let mut one = store.begin(&mut disk, &[], 0, 1, b"a", 3).unwrap();
    store.append(&mut disk, &mut one, b"new").unwrap();
    let mut two = store.begin(&mut disk, &[&one], 32, 0, b"b", 3).unwrap();
    store.append(&mut disk, &mut two, b"two").unwrap();
    // The writes of two pages, then the flush. The drive drops all that it held.
    disk.cut = Some(disk.changes + 16);
    assert_eq!(store.commit(&mut disk, &two, 9), Err(Status::Io));
    assert!(disk.off);
    (disk.off, disk.cut) = (false, None);
    disk.pending.clear();
    assert_eq!(store.commit(&mut disk, &one, 10), Err(Status::Io));
    assert_eq!(versions(&mut store, &mut disk, 0), [b"first".to_vec()]);
    assert_eq!(save(&mut store, &mut disk, 0, 1, b"new"), Ok(2));
    let mut store = open(&mut disk);
    assert_eq!(store.health(), Health::Good);
    assert_eq!(versions(&mut store, &mut disk, 0)[0], b"new");
}

#[test]
fn an_upload_of_another_store_is_refused() {
    let (mut store, mut disk) = created();
    let mut upload = store.begin(&mut disk, &[], 0, 0, b"name", 4).unwrap();
    let mut other = open(&mut disk);
    assert_eq!(
        other.append(&mut disk, &mut upload, b"text"),
        Err(Status::Io)
    );
}

#[test]
fn a_volume_made_over_an_older_one_is_the_only_one() {
    for saves in 0..4 {
        let (mut store, mut disk) = created();
        for revision in 0..saves {
            save(&mut store, &mut disk, 0, revision, b"private").unwrap();
        }
        let action = |disk: &mut Sparse| {
            let _ = create_with(disk, SMALL, [8; 16]);
        };
        let (mut old, mut none, mut new) = (0, 0, 0);
        let known = store.record(&mut disk, 0).unwrap().0.current.revision;
        cuts(&disk, action, |image| {
            // The older volume stays until its copies are gone. Then the range has no
            // volume, and never a damaged one.
            let mut disk = Sparse::of(image);
            let mut store = match open_with(&mut disk, SMALL, false) {
                Ok(store) => store,
                Err(status) => {
                    assert_eq!(status, Status::NotFound);
                    none += 1;
                    return;
                }
            };
            let record = store.record(&mut disk, 0).unwrap().0;
            if store.table().root.volume == [8; 16] {
                assert!(!record.present);
                new += 1;
            } else {
                assert!(record.current.revision + 1 >= known);
                old += 1;
            }
        });
        assert!(old > 0 && none > 100 && new > 100, "{old} {none} {new}");
        create_with(&mut disk, SMALL, [8; 16]).unwrap();
        let mut store = open(&mut disk);
        assert_eq!(store.table().root.volume, [8; 16]);
        assert_eq!(store.health(), Health::Good);
        assert_eq!(save(&mut store, &mut disk, 0, 0, b"first"), Ok(1));
        assert_eq!(versions(&mut store, &mut disk, 0), [b"first".to_vec()]);
    }
}

#[test]
fn a_damaged_oldest_version_does_not_stop_the_next_save() {
    let (mut store, mut disk) = created();
    for revision in 0..3 {
        save(&mut store, &mut disk, 0, revision, b"text").unwrap();
    }
    let old = store.record(&mut disk, 0).unwrap().0.history[1];
    disk.durable
        .insert(store.layout().block(old.top), [9; SECTOR]);
    assert_eq!(save(&mut store, &mut disk, 0, 3, b"new"), Ok(4));
    assert_eq!(open(&mut disk).health(), Health::Good);
    assert_eq!(versions(&mut store, &mut disk, 0)[0], b"new");
}

#[test]
fn a_document_beyond_the_next_record_page_is_refused_at_once() {
    let (mut store, mut disk) = created();
    let far = store.layout().documents - 1;
    let refused = store.begin(&mut disk, &[], far, 0, b"a", 3);
    assert_eq!(refused.err(), Some(Status::Range));
}

fn repair(store: &mut Store, disk: &mut Sparse) -> Result<(), Status> {
    store.repair(disk, &mut [[0; CHUNK]; 2], false)
}

/// Every block of every document has one owner and is marked used, and no other is.
fn assert_free_map(store: &mut Store, disk: &mut Sparse) {
    let mut owned = std::collections::BTreeSet::new();
    for document in (0..8).chain(32..60) {
        for version in store.record(disk, document).unwrap().0.versions() {
            if version.damaged || version.length == 0 {
                continue;
            }
            // These tests use one map block at most.
            assert!(version.length <= 201 * 4096);
            assert!(owned.insert(version.top));
            let map = store.layout().block(version.top);
            let sectors = (map..map + 8).map(|at| disk.durable.get(&at).copied());
            let bytes: Vec<u8> = sectors.flat_map(|s| s.unwrap_or([0; SECTOR])).collect();
            let count = version.length.div_ceil(CHUNK as u64) as usize;
            for entry in bytes.chunks(20).take(count) {
                let block = u32::from_le_bytes(entry[..4].try_into().unwrap());
                assert!(owned.insert(block), "two owners of {block}");
            }
        }
    }
    let at = place_now(store, store.layout().record_pages());
    let page: Vec<u8> = (at..at + 8).flat_map(|s| disk.durable[&s]).collect();
    for block in 0..store.layout().blocks {
        let used = page[24 + block as usize / 8] >> (block % 8) & 1 == 1;
        assert_eq!(used, owned.contains(&block), "{block}");
    }
}

/// Documents 0 and 32, where the drive lost the last write of the page of document 0 and
/// another document has the blocks that this write set free.
fn lost_page() -> Sparse {
    let (mut store, mut disk) = created();
    for revision in 0..3 {
        save(&mut store, &mut disk, 0, revision, &content(revision, 9000)).unwrap();
    }
    save(&mut store, &mut disk, 1, 0, b"neighbour").unwrap();
    let before = disk.durable.clone();
    save(&mut store, &mut disk, 0, 3, &content(3, 9000)).unwrap();
    let place = place_now(&store, 0);
    for revision in 0..3 {
        let other = content(50 + revision, 9000);
        save(&mut store, &mut disk, 32, revision, &other).unwrap();
    }
    lose(&mut disk, &before, place);
    disk
}

fn assert_lost_page_repaired(store: &mut Store, disk: &mut Sparse) {
    assert_eq!(store.health(), Health::Good);
    let (record, recovered) = store.record(disk, 0).unwrap();
    assert_eq!((record.revision, recovered), (3, true));
    assert_eq!(read(store, disk, &record.current), Ok(content(2, 9000)));
    assert_eq!(read(store, disk, &record.history[0]), Ok(content(1, 9000)));
    // Document 32 has its blocks now.
    assert!(record.history[1].damaged && record.history[1].length == 9000);
    let gone = read(store, disk, &record.history[1]);
    assert_eq!(gone, Err(Status::Corrupt));
    assert!(store.record(disk, 1).unwrap().1);
    let (other, recovered) = store.record(disk, 32).unwrap();
    assert!(!recovered);
    let texts: Vec<_> = other.versions().map(|v| read(store, disk, v)).collect();
    assert_eq!(texts, [52, 51, 50].map(|seed| Ok(content(seed, 9000))));
    assert_free_map(store, disk);
}

#[test]
fn a_repair_gives_every_block_one_owner_and_says_what_was_recovered() {
    let mut disk = lost_page();
    let mut store = open(&mut disk);
    assert_eq!(store.health(), Health::Damaged);
    repair(&mut store, &mut disk).unwrap();
    assert_lost_page_repaired(&mut store, &mut disk);
    let mut store = open(&mut disk);
    assert_lost_page_repaired(&mut store, &mut disk);
    // Saving goes on, and a save takes the mark away from its own document only.
    for revision in 3..7 {
        save(&mut store, &mut disk, 0, revision, b"later").unwrap();
    }
    assert!(!store.record(&mut disk, 0).unwrap().1);
    assert!(store.record(&mut disk, 1).unwrap().1);
    assert_free_map(&mut store, &mut disk);
}

#[test]
fn a_power_cut_at_every_write_of_a_repair_ends_in_the_same_repair() {
    let disk = lost_page();
    let action = |disk: &mut Sparse| {
        if let Ok(mut store) = open_with(disk, SMALL, false) {
            let _ = repair(&mut store, disk);
        }
    };
    let (mut again, mut done) = (0, 0);
    // Recovery starts from the complete sector map alone. Bound retained images to a small batch.
    let mut checked = std::collections::BTreeMap::new();
    cuts(&disk, action, |image| {
        if checked.len() == 16 {
            checked.clear();
        }
        let good = checked.entry(image).or_insert_with_key(|image| {
            let mut disk = Sparse::of(image.clone());
            let mut store = open(&mut disk);
            let good = store.health() == Health::Good;
            if !good {
                assert!(save(&mut store, &mut disk, 1, 1, b"x").is_err());
                repair(&mut store, &mut disk).unwrap();
            }
            assert_lost_page_repaired(&mut store, &mut disk);
            good
        });
        if *good {
            done += 1;
        } else {
            again += 1;
        }
    });
    assert!(again > 100 && done > 0, "{again} {done}");
}

#[test]
fn documents_of_a_page_that_is_gone_are_named_as_lost() {
    let (mut store, mut disk) = created();
    save(&mut store, &mut disk, 0, 0, b"first").unwrap();
    save(&mut store, &mut disk, 32, 0, b"other").unwrap();
    for second in [false, true] {
        let sector = store.layout().sector(0, second) + 2;
        disk.durable.insert(sector, [9; SECTOR]);
    }
    let mut store = open(&mut disk);
    repair(&mut store, &mut disk).unwrap();
    let mut store = open(&mut disk);
    assert_eq!(store.health(), Health::Good);
    let (lost, _) = store.record(&mut disk, 0).unwrap();
    assert_eq!((lost.state, lost.present), (State::Lost, false));
    assert_eq!(versions(&mut store, &mut disk, 32), [b"other".to_vec()]);
    assert_free_map(&mut store, &mut disk);
    // An old change to the lost document does not fit the new one.
    let stale = save(&mut store, &mut disk, 0, 1, b"late");
    assert_eq!(stale, Err(Status::Stale));
    let revision = lost.revision;
    save(&mut store, &mut disk, 0, revision, b"new").unwrap();
    let record = store.record(&mut disk, 0).unwrap().0;
    assert_eq!((record.state, record.history_count), (State::Ordinary, 0));
    assert!(record.created > revision);
}

#[test]
fn two_documents_with_one_block_are_told_apart_by_its_content() {
    // Both writes of page 0 since `before` were lost, so both of its places are old and
    // look right.
    let (mut store, mut disk) = created();
    for revision in 0..3 {
        save(&mut store, &mut disk, 0, revision, &content(revision, 9000)).unwrap();
    }
    let before = disk.durable.clone();
    for revision in 3..5 {
        save(&mut store, &mut disk, 0, revision, &content(revision, 9000)).unwrap();
    }
    for revision in 0..3 {
        // Shorter, so that the old map block stays and names used blocks.
        let other = content(50 + revision, if revision == 0 { 5000 } else { 0 });
        save(&mut store, &mut disk, 32, revision, &other).unwrap();
    }
    for second in [false, true] {
        let place = store.layout().sector(0, second);
        lose(&mut disk, &before, place);
    }
    // A damaged free map page is what makes the volume count its blocks.
    let free = place_now(&store, store.layout().record_pages());
    disk.durable.insert(free, [9; SECTOR]);
    let mut store = open(&mut disk);
    assert!(!store.record(&mut disk, 0).unwrap().1, "nobody can see it");
    repair(&mut store, &mut disk).unwrap();
    let mut store = open(&mut disk);
    assert_eq!(store.health(), Health::Good);
    let record = store.record(&mut disk, 0).unwrap().0;
    assert_eq!(
        read(&store, &mut disk, &record.current),
        Ok(content(2, 9000))
    );
    assert!(record.history.iter().any(|version| version.damaged));
    let other = versions(&mut store, &mut disk, 32);
    assert_eq!(other, [vec![], vec![], content(50, 5000)]);
    assert_free_map(&mut store, &mut disk);
}

#[test]
fn a_free_map_that_disagrees_is_counted_again() {
    let (mut store, mut disk) = created();
    let free = store.layout().record_pages();
    let empty = place_now(&store, free);
    let old: Vec<_> = (0..8).map(|at| disk.durable[&(empty + at)]).collect();
    for revision in 0..3 {
        save(&mut store, &mut disk, 0, revision, b"text").unwrap();
    }
    save(&mut store, &mut disk, 32, 0, b"").unwrap();
    // Both places of the free map page are old, and the root no longer lists it.
    for second in [false, true] {
        for (at, bytes) in (store.layout().sector(free, second)..).zip(&old) {
            disk.durable.insert(at, *bytes);
        }
    }
    let before = disk.changes;
    let mut store = open(&mut disk);
    let changes = disk.changes;
    assert_eq!(changes, before + 1, "only the flush on writable open");
    assert!(disk.pending.is_empty());
    assert_eq!(store.health(), Health::Damaged);
    assert_eq!(store.allocation(), None);
    let refused = save(&mut store, &mut disk, 0, 3, b"new");
    assert_eq!((refused, disk.changes), (Err(Status::Corrupt), changes));
    repair(&mut store, &mut disk).unwrap();
    assert_eq!(store.allocation(), Some((6, store.layout().blocks)));
    assert_free_map(&mut store, &mut disk);
    save(&mut store, &mut disk, 0, 3, b"new").unwrap();
    assert_eq!(versions(&mut store, &mut disk, 0)[1], b"text");
    assert_free_map(&mut store, &mut disk);
}

#[test]
fn a_repair_that_cannot_write_leaves_the_volume_read_only() {
    let mut disk = lost_page();
    let mut store = open(&mut disk);
    disk.refuse_writes = true;
    assert_eq!(repair(&mut store, &mut disk), Err(Status::Io));
    assert_ne!(store.health(), Health::Good);
    assert!(store.record(&mut disk, 0).unwrap().1);
    disk.refuse_writes = false;
    repair(&mut store, &mut disk).unwrap();
    assert_lost_page_repaired(&mut store, &mut disk);
}

#[test]
fn a_recovered_version_whose_blocks_were_used_and_set_free_is_damaged() {
    let mut disk = lost_page();
    // The blocks of document 32 are free again, so nobody claims them.
    let mut store = open(&mut disk);
    repair(&mut store, &mut disk).unwrap();
    let old = store.record(&mut disk, 0).unwrap().0.history[1];
    assert!(old.damaged);

    // One of its three blocks is still its own, or none.
    for (length, gone) in [(4000, false), (5000, true)] {
        let (mut store, mut disk) = created();
        for revision in 0..3 {
            save(&mut store, &mut disk, 0, revision, &content(revision, 9000)).unwrap();
        }
        let before = disk.durable.clone();
        save(&mut store, &mut disk, 0, 3, &content(3, 9000)).unwrap();
        let place = place_now(&store, 0);
        for revision in 0..5 {
            let other = content(50 + revision, if revision == 0 { length } else { 0 });
            save(&mut store, &mut disk, 32, revision, &other).unwrap();
        }
        lose(&mut disk, &before, place);
        let mut store = open(&mut disk);
        repair(&mut store, &mut disk).unwrap();
        let record = store.record(&mut disk, 0).unwrap().0;
        assert_eq!(record.history.map(|version| version.damaged), [false, gone]);
        let mut out = [0; CHUNK];
        let old = record.history[1];
        let good = (0..3).filter(|at| store.read(&mut disk, &old, *at, &mut out).is_ok());
        assert_eq!(good.count(), usize::from(!gone));
        assert_free_map(&mut store, &mut disk);
    }
}

#[test]
fn more_bad_pages_than_one_commit_can_name_are_repaired() {
    let (mut store, mut disk) = created();
    let last = 32 + 5 * 60;
    for document in 32..=last {
        save(&mut store, &mut disk, document, 0, b"old").unwrap();
    }
    for document in (35..=last).step_by(5) {
        save(&mut store, &mut disk, document, 1, b"new").unwrap();
    }
    let before = disk.durable.clone();
    save(&mut store, &mut disk, last - 1, 1, b"lost").unwrap();
    // The newest commit lost its page: the place holds an older page that looks right.
    let page = (last - 1) / 5;
    let place = place_now(&store, page);
    let current = store.table().root.second(page);
    let good = store.layout().sector(page, !current);
    lose(&mut disk, &before, place);
    assert!(disk.durable[&good] != disk.durable[&place]);
    for page in 7..page {
        disk.durable
            .insert(place_now(&store, page) + 1, [9; SECTOR]);
    }
    let action = |disk: &mut Sparse| {
        if let Ok(mut store) = open_with(disk, SMALL, false) {
            let _ = repair(&mut store, disk);
        }
    };
    // Broken off after the first of the two commits, and not broken off.
    let mut whole = disk.clone();
    whole.changes = 0;
    action(&mut whole);
    for cut in [None, Some(whole.changes * 2 / 3)] {
        let mut disk = disk.clone();
        (disk.changes, disk.cut) = (0, cut);
        action(&mut disk);
        let mut disk = Sparse::of(disk.durable);
        let mut store = open(&mut disk);
        if cut.is_some() {
            assert!(store.table().root.repairing);
            repair(&mut store, &mut disk).unwrap();
        }
        assert_eq!(store.health(), Health::Good);
        for page in 7..=page {
            let (record, recovered) = store.record(&mut disk, page * 5).unwrap();
            assert!(recovered && record.present, "{page}");
        }
        // From the good place, not from the one that looks right.
        let revision = |store: &mut Store, disk: &mut Sparse, document| {
            store.record(disk, document).unwrap().0.revision
        };
        assert_eq!(revision(&mut store, &mut disk, last - 1), 1);
        assert_eq!(revision(&mut store, &mut disk, last - 2), 2);
    }
}

const TEXT: [&[u8]; 4] = [b"one", b"two", b"three", b"four"];

#[test]
fn a_document_is_deleted_restored_renamed_and_purged() {
    let (mut store, mut disk) = created();
    for revision in 0..3 {
        save(&mut store, &mut disk, 0, revision, TEXT[revision as usize]).unwrap();
    }
    let edit = |store: &mut Store, disk: &mut Sparse, revision, edit| {
        let result = store.change(disk, &[(0, revision, edit)], 9);
        *store = open(disk);
        assert_eq!(store.health(), Health::Good);
        assert_free_map(store, disk);
        result
    };
    let tagged = Edit::Meta {
        tags: 5,
        kind: 2,
        collection: 0,
    };
    assert_eq!(edit(&mut store, &mut disk, 3, tagged), Ok(4));
    let renamed = Edit::Rename(b"summer plan");
    assert_eq!(edit(&mut store, &mut disk, 4, renamed), Ok(5));
    let record = store.record(&mut disk, 0).unwrap().0;
    assert_eq!((record.tags, record.kind), (5, 2));
    assert_eq!(record.current.name[..11], *b"summer plan");
    assert_eq!(
        versions(&mut store, &mut disk, 0),
        [b"three" as &[u8], b"two", b"one"]
    );

    // A deleted document is its own newest earlier version, and the oldest one goes.
    assert_eq!(edit(&mut store, &mut disk, 5, Edit::Delete), Ok(6));
    let record = store.record(&mut disk, 0).unwrap().0;
    assert_eq!(
        (record.present, record.tags, record.history_count),
        (false, 0, 2)
    );
    assert_eq!(
        edit(&mut store, &mut disk, 6, Edit::Delete),
        Err(Status::NotFound)
    );
    assert_eq!(
        edit(&mut store, &mut disk, 6, Edit::Restore(2)),
        Err(Status::NotFound)
    );
    assert_eq!(edit(&mut store, &mut disk, 6, Edit::Restore(0)), Ok(7));
    assert_eq!(
        versions(&mut store, &mut disk, 0),
        [b"three" as &[u8], b"two"]
    );
    // The current version and the restored one change places.
    assert_eq!(edit(&mut store, &mut disk, 7, Edit::Restore(0)), Ok(8));
    assert_eq!(
        versions(&mut store, &mut disk, 0),
        [b"two" as &[u8], b"three"]
    );
    assert_eq!(
        edit(&mut store, &mut disk, 7, Edit::Delete),
        Err(Status::Stale)
    );

    // Only the earlier versions, and then everything: no place keeps the name.
    assert_eq!(edit(&mut store, &mut disk, 8, Edit::Purge), Ok(9));
    assert_eq!(versions(&mut store, &mut disk, 0), [b"two"]);
    assert_eq!(edit(&mut store, &mut disk, 9, Edit::Delete), Ok(10));
    assert_eq!(edit(&mut store, &mut disk, 10, Edit::Purge), Ok(11));
    let record = store.record(&mut disk, 0).unwrap().0;
    assert_eq!((record.revision, record.versions().count()), (11, 0));
    for second in [false, true] {
        let first = store.layout().sector(0, second);
        let page: Vec<u8> = (first..first + 8).flat_map(|s| disk.durable[&s]).collect();
        for name in [b"winter plan", b"summer plan"] {
            assert!(!page.windows(11).any(|bytes| bytes == name));
        }
    }
    assert_eq!(save(&mut store, &mut disk, 0, 0, b"x"), Err(Status::Stale));
    assert_eq!(save(&mut store, &mut disk, 0, 11, b"x"), Ok(12));
}

#[test]
fn a_change_that_is_refused_writes_nothing() {
    let (mut store, mut disk) = created();
    save(&mut store, &mut disk, 0, 0, b"one").unwrap();
    save(&mut store, &mut disk, 32, 0, b"two").unwrap();
    let changes = disk.changes;
    let meta = |collection| Edit::Meta {
        tags: 0,
        kind: 0,
        collection,
    };
    for (edits, status) in [
        (vec![], Status::Range),
        (vec![(0, 1, Edit::Delete); 5], Status::Range),
        (vec![(0, 1, Edit::Delete); 2], Status::Invalid),
        (
            vec![(32, 1, Edit::Delete), (0, 2, Edit::Delete)],
            Status::Stale,
        ),
        (
            vec![(32, 1, Edit::Delete), (1, 0, Edit::Purge)],
            Status::NotFound,
        ),
        (
            vec![(32, 1, Edit::Delete), (9, 0, Edit::Delete)],
            Status::Range,
        ),
        (vec![(0, 1, Edit::Rename(b""))], Status::Range),
        (vec![(0, 1, meta(1))], Status::Range),
        (vec![(0, 1, meta(5))], Status::Range),
    ] {
        assert_eq!(store.change(&mut disk, &edits, 1), Err(status));
    }
    assert_eq!(disk.changes, changes);
    assert_eq!(store.health(), Health::Good);
}

#[test]
fn a_power_cut_changes_all_documents_or_none() {
    let (mut store, mut disk) = created();
    for document in [0, 1, 32, 36] {
        for revision in 0..3 {
            save(
                &mut store,
                &mut disk,
                document,
                revision,
                &content(revision, 5000),
            )
            .unwrap();
        }
    }
    store.change(&mut disk, &[(1, 3, Edit::Delete)], 1).unwrap();
    // Two of the documents share a page, and the order is not that of the pages.
    let edits = [
        (36, 3, Edit::Purge),
        (1, 4, Edit::Purge),
        (32, 3, Edit::Delete),
        (0, 3, Edit::Rename(b"new name")),
    ];
    let action = |disk: &mut Sparse| {
        let mut store = open_with(disk, SMALL, true).unwrap();
        let _ = store.change(disk, &edits, 7);
    };
    let (mut before, mut after) = (0, 0);
    cuts(&disk, action, |image| {
        let mut disk = Sparse::of(image);
        let mut store = open(&mut disk);
        if store.health() == Health::Damaged {
            repair(&mut store, &mut disk).unwrap();
        }
        let done = [0, 1, 32, 36].map(|document| {
            let (record, recovered) = store.record(&mut disk, document).unwrap();
            assert!(!recovered);
            let old = if document == 1 { 4 } else { 3 };
            assert!(record.revision == old || record.revision == old + 1);
            record.revision != old
        });
        assert!(done == [true; 4] || done == [false; 4], "{done:?}");
        *(if done[0] { &mut after } else { &mut before }) += 1;
        assert_free_map(&mut store, &mut disk);
        if done[0] {
            assert_eq!(store.record(&mut disk, 1).unwrap().0.versions().count(), 0);
            assert_eq!(versions(&mut store, &mut disk, 36), [content(2, 5000)]);
        }
        save(&mut store, &mut disk, 37, 0, b"later").unwrap();
    });
    assert!(before > 100 && after > 100, "{before} {after}");
}

#[test]
fn a_full_volume_can_still_be_cleaned_up() {
    let (mut store, mut disk) = created();
    let bytes = content(1, 200 * 1024);
    let mut document = 32;
    while save(&mut store, &mut disk, document, 0, &bytes).is_ok() {
        document += 1;
    }
    assert_eq!(store.health(), Health::Good);
    let refused = save(&mut store, &mut disk, 0, 0, &bytes);
    assert_eq!(refused, Err(Status::Full));
    store
        .change(&mut disk, &[(32, 1, Edit::Delete)], 1)
        .unwrap();
    assert_eq!(save(&mut store, &mut disk, 0, 0, &bytes), Err(Status::Full));
    store.change(&mut disk, &[(32, 2, Edit::Purge)], 1).unwrap();
    save(&mut store, &mut disk, 0, 0, &bytes).unwrap();
    let mut store = open(&mut disk);
    assert!(versions(&mut store, &mut disk, 0) == [bytes.clone()]);
    assert!(versions(&mut store, &mut disk, document - 1) == [bytes]);
}

/// Every version of document 0 of `store` is as it was saved: `content(revision, 9000)`.
fn assert_first_document(store: &mut Store, disk: &mut Sparse) {
    let expected = [content(2, 9000), content(1, 9000), content(0, 9000)];
    assert!(versions(store, disk, 0) == expected);
}

fn three_versions() -> (Store, Sparse) {
    let (mut store, mut disk) = created();
    for revision in 0..3 {
        save(&mut store, &mut disk, 0, revision, &content(revision, 9000)).unwrap();
    }
    (store, disk)
}

#[test]
fn a_root_that_the_drive_lost_does_not_stop_the_newer_one() {
    // One sector, a few, or all of them.
    for lost in [0..1, 5..6, 0..66] {
        let (mut store, mut disk) = three_versions();
        let next = store.table().generation + 1;
        disk.lost
            .extend(lost.map(|index| table::address_v7(Table::slot(next), index)));
        save(&mut store, &mut disk, 32, 0, b"one").unwrap();
        disk.lost.clear();
        save(&mut store, &mut disk, 33, 0, b"two").unwrap();
        let mut store = open(&mut disk);
        if store.health() == Health::Damaged {
            repair(&mut store, &mut disk).unwrap();
        }
        assert_first_document(&mut store, &mut disk);
        assert_eq!(versions(&mut store, &mut disk, 33), [b"two"]);
        assert_free_map(&mut store, &mut disk);
        assert_eq!(open(&mut disk).health(), Health::Good);
    }
}

#[test]
fn a_root_that_cannot_be_read_leaves_the_volume_readable() {
    let (store, disk) = three_versions();
    let generation = store.table().generation;
    // The newest root may be the one that cannot be read, so nothing writes here.
    for (bad, revisions) in [(generation - 1, 3), (generation, 2)] {
        let mut disk = disk.clone();
        disk.unreadable
            .insert(table::address_v7(Table::slot(bad), 5));
        let mut store = open(&mut disk);
        assert_eq!(store.health(), Health::Damaged);
        assert_eq!(versions(&mut store, &mut disk, 0).len(), revisions);
        let changes = disk.changes;
        assert_eq!(repair(&mut store, &mut disk), Err(Status::Io));
        assert_eq!(disk.changes, changes);
        // Readable again: nothing is lost.
        disk.unreadable.clear();
        assert_eq!(open(&mut disk).health(), Health::Good);
        // A retry within the same service must not clear a warning already observed.
        store.open(&mut disk, SMALL, false).unwrap();
        assert_eq!(store.change_lost, bad == generation);
        // Or the person gives it up.
        let mut store = open(&mut disk);
        assert_first_document(&mut store, &mut disk);
    }
    // Two unreadable roots are no volume to write to.
    let mut disk = disk.clone();
    for slot in 0..2 {
        disk.unreadable.insert(table::address_v7(slot, 5));
    }
    let writes = disk.changes;
    assert_eq!(open_with(&mut disk, SMALL, false).err(), Some(Status::Io));
    // Once neither root is readable, do not keep scanning a failing drive.
    assert_eq!(disk.last_read, Some(table::address_v7(1, 5)));
    assert_eq!(disk.changes, writes);
}

#[test]
fn an_old_version_that_cannot_be_read_does_not_hold_the_document() {
    let (mut store, disk) = three_versions();
    let old = {
        let mut disk = disk.clone();
        store.record(&mut disk, 0).unwrap().0.history[1]
    };
    let bad = store.layout().block(old.top);
    for edit in [None, Some(Edit::Delete), Some(Edit::Purge)] {
        let mut disk = disk.clone();
        disk.unreadable.insert(bad);
        let mut store = open(&mut disk);
        let done = match edit {
            None => save(&mut store, &mut disk, 0, 3, b"new"),
            Some(edit) => store.change(&mut disk, &[(0, 3, edit)], 9),
        };
        assert_eq!(done, Ok(4));
        assert_eq!(store.health(), Health::Good);
    }
}

/// The old version becomes unreadable after the save began. The reset may have taken the new
/// text, so this save fails; the next one knows, and counts.
#[test]
fn a_save_does_not_trust_its_text_after_the_reset_of_an_old_version() {
    let (mut store, mut disk) = three_versions();
    let old = store.record(&mut disk, 0).unwrap().0.history[1];
    let mut upload = store.begin(&mut disk, &[], 0, 3, b"plan", 3).unwrap();
    store.append(&mut disk, &mut upload, b"new").unwrap();
    disk.unreadable.insert(store.layout().block(old.top));
    assert_eq!(store.commit(&mut disk, &upload, 5), Err(Status::Io));
    assert_eq!(store.record(&mut disk, 0).unwrap().0.revision, 3);
    assert_eq!(save(&mut store, &mut disk, 0, 3, b"new"), Ok(4));
}

/// The repair stops with an error at every write in turn; the volume must not take a
/// save before a repair has ended.
#[test]
fn a_repair_that_failed_leaves_the_volume_read_only() {
    let (mut store, mut disk) = created();
    let free = store.layout().record_pages();
    let empty = place_now(&store, free);
    let old: Vec<_> = (0..8).map(|at| disk.durable[&(empty + at)]).collect();
    for revision in 0..3 {
        save(&mut store, &mut disk, 0, revision, &content(revision, 9000)).unwrap();
    }
    save(&mut store, &mut disk, 32, 0, b"").unwrap();
    // The free map forgot the blocks of document 0.
    for second in [false, true] {
        for (at, bytes) in (store.layout().sector(free, second)..).zip(&old) {
            disk.durable.insert(at, *bytes);
        }
    }
    // The other place of the page of document 32 cannot be read, behind its first sector.
    let other = store.layout().sector(6, !store.table().root.second(6)) + 3;
    disk.unreadable.insert(other);
    let mut failed = 0;
    for cut in 0..400 {
        let mut disk = disk.clone();
        let mut store = open(&mut disk);
        assert!(save(&mut store, &mut disk, 0, 3, b"new").is_err());
        assert_eq!(store.health(), Health::Damaged);
        (disk.changes, disk.cut) = (0, Some(cut));
        let result = repair(&mut store, &mut disk);
        (disk.off, disk.cut) = (false, None);
        if result.is_ok() {
            assert_first_document(&mut store, &mut disk);
            assert_free_map(&mut store, &mut disk);
            break;
        }
        failed += 1;
        assert!(save(&mut store, &mut disk, 1, 0, &content(9, 30000)).is_err());
        assert_first_document(&mut store, &mut disk);
    }
    assert!((10..400).contains(&failed), "{failed}");
}

#[test]
fn a_repair_notices_a_free_map_page_that_the_drive_lost() {
    let (mut store, mut disk) = three_versions();
    save(&mut store, &mut disk, 32, 0, &content(7, 9000)).unwrap();
    let free = store.layout().record_pages();
    let second = store.table().root.second(free);
    disk.durable
        .insert(store.layout().sector(free, second) + 1, [9; SECTOR]);
    let mut store = open(&mut disk);
    assert_eq!(store.health(), Health::Damaged);
    let other = store.layout().sector(free, !second);
    disk.lost.extend(other..other + 8);
    assert!(repair(&mut store, &mut disk).is_err());
    assert!(save(&mut store, &mut disk, 33, 0, b"x").is_err());
    disk.lost.clear();
    let mut store = open(&mut disk);
    repair(&mut store, &mut disk).unwrap();
    assert_free_map(&mut store, &mut disk);
    save(&mut store, &mut disk, 33, 0, &content(3, 9000)).unwrap();
    assert_first_document(&mut store, &mut disk);
    assert!(versions(&mut store, &mut disk, 32) == [content(7, 9000)]);
}

#[test]
fn a_repair_gives_an_unreadable_place_up_only_when_asked() {
    for what in 0..3 {
        let (mut store, mut disk) = three_versions();
        // Damage elsewhere: the free map.
        let free = place_now(&store, store.layout().record_pages());
        disk.durable.insert(free + 1, [9; SECTOR]);
        let top = store.record(&mut disk, 0).unwrap().0.current.top;
        let layout = *store.layout();
        let bad = match what {
            0 => vec![layout.sector(0, false), layout.sector(0, true)],
            1 => vec![place_now(&store, 0)],
            _ => vec![layout.block(top)],
        };
        disk.unreadable.extend(bad);
        let mut store = open(&mut disk);
        assert_eq!(repair(&mut store, &mut disk), Err(Status::Io));
        assert!(save(&mut store, &mut disk, 1, 0, b"x").is_err());

        // Readable again: everything is still there.
        let mut later = disk.clone();
        later.unreadable.clear();
        let mut store = open(&mut later);
        repair(&mut store, &mut later).unwrap();
        assert_first_document(&mut store, &mut later);

        let mut store = open(&mut disk);
        // No program gives a place up yet. On a disk that resets, that repair answers `Io`.
        (disk.never_resets, disk.stale) = (true, false);
        store.repair(&mut disk, &mut [[0; CHUNK]; 2], true).unwrap();
        assert_eq!(store.health(), Health::Good);
        let record = store.record(&mut disk, 0).unwrap().0;
        match what {
            0 => assert_eq!(record.state, State::Lost),
            1 => assert!(record.recovered),
            _ => assert!(record.current.damaged),
        }
        disk.unreadable.clear();
        assert_free_map(&mut store, &mut disk);
    }
}

#[test]
fn a_damaged_block_does_not_cost_the_rest_of_a_document() {
    let (mut store, mut disk) = three_versions();
    save(&mut store, &mut disk, 32, 0, b"").unwrap();
    let large = content(77, 400_000);
    save(&mut store, &mut disk, 36, 0, &large).unwrap();
    let before = disk.durable.clone();
    for revision in 3..5 {
        save(&mut store, &mut disk, 0, revision, &content(revision, 9000)).unwrap();
    }
    for revision in 1..4 {
        let other = content(50 + revision, if revision == 1 { 5000 } else { 0 });
        save(&mut store, &mut disk, 32, revision, &other).unwrap();
    }
    // Document 0 goes back to blocks that document 32 has now.
    for second in [false, true] {
        let place = store.layout().sector(0, second);
        lose(&mut disk, &before, place);
    }
    let free = place_now(&store, store.layout().record_pages());
    disk.durable.insert(free, [9; SECTOR]);
    // One block of document 36 is damaged. No other document has it.
    let current = store.record(&mut disk, 36).unwrap().0.current;
    let map = disk.durable[&store.layout().block(current.top)];
    let block = u32::from_le_bytes(map[..4].try_into().unwrap());
    disk.durable
        .insert(store.layout().block(block), [9; SECTOR]);
    let mut store = open(&mut disk);
    repair(&mut store, &mut disk).unwrap();
    let current = store.record(&mut disk, 36).unwrap().0.current;
    let mut out = [0; CHUNK];
    let good = (0..98).filter(|at| store.read(&mut disk, &current, *at, &mut out).is_ok());
    assert_eq!(good.count(), 97);
    assert_free_map(&mut store, &mut disk);
}

#[test]
fn a_purge_of_scattered_versions_takes_more_commits() {
    let sectors = (4u64 << 40) / 512 - 4;
    let mut disk = Sparse::default();
    let store = create_with(&mut disk, sectors, VOLUME).unwrap();
    let layout = *store.layout();
    let mut table = *store.table();
    (table.root.free, table.root.count) = (200, 0);
    table.root.listed = [(0, 0); 48];
    // Four free blocks under each of 200 free map pages.
    for free in 0..200 {
        let number = layout.record_pages() + free;
        let mut page = [0; CHUNK];
        (4..BLOCKS_PER_PAGE).for_each(|block| mark(&mut page, block, true));
        seal(&mut page, Kind::Free, number, 1, &VOLUME);
        let first = layout.sector(number, table.root.second(number));
        for (at, sector) in (first..).zip(page.as_chunks::<SECTOR>().0) {
            disk.durable.insert(at, *sector);
        }
    }
    for generation in 1..3 {
        (table.generation, table.request_id) = (generation, 1);
        table.clocks = [generation, 0, 0, 0];
        for index in 0..table::copy_sectors(table.format) {
            let at = table::address_v7(Table::slot(generation), index);
            disk.durable.insert(at, table.encode_sector(index));
        }
    }
    let mut store = open_with(&mut disk, sectors, false).unwrap();
    assert_eq!(store.health(), Health::Good);
    for revision in 0..3 {
        save(&mut store, &mut disk, 0, revision, &content(1, 99 * 4096)).unwrap();
    }
    store.change(&mut disk, &[(0, 3, Edit::Delete)], 1).unwrap();
    store.change(&mut disk, &[(0, 4, Edit::Purge)], 1).unwrap();
    let record = store.record(&mut disk, 0).unwrap().0;
    assert_eq!(record.versions().count(), 0);
}

#[test]
fn a_repair_notices_a_record_page_that_the_drive_loses_again() {
    let mut disk = lost_page();
    let mut store = open(&mut disk);
    assert_eq!(store.health(), Health::Damaged);
    let place = place_now(&store, 0);
    disk.lost.extend(place..place + 8);
    assert_eq!(repair(&mut store, &mut disk), Err(Status::Io));
    assert!(save(&mut store, &mut disk, 33, 0, b"x").is_err());
    disk.lost.clear();
    let mut store = open(&mut disk);
    repair(&mut store, &mut disk).unwrap();
    assert!(store.record(&mut disk, 0).unwrap().1);
    assert_free_map(&mut store, &mut disk);
}

/// No commit writes this; a crafted disk may have it.
#[test]
fn a_record_without_meaning_does_not_stop_every_repair() {
    let (mut store, mut disk) = three_versions();
    save(&mut store, &mut disk, 1, 0, b"neighbour").unwrap();
    save(&mut store, &mut disk, 32, 0, b"later").unwrap();
    let place = place_now(&store, 0);
    let mut page = [0; CHUNK];
    for (at, sector) in (place..).zip(page.as_chunks_mut::<SECTOR>().0) {
        *sector = disk.durable[&at];
    }
    let generation = u64::from_le_bytes(page[16..24].try_into().unwrap());
    page[record_at(0).1].fill(0xff);
    seal(&mut page, Kind::Records, 0, generation, &VOLUME);
    for (at, sector) in (place..).zip(page.as_chunks::<SECTOR>().0) {
        disk.durable.insert(at, *sector);
    }
    let mut store = open(&mut disk);
    assert_eq!(store.health(), Health::Damaged);
    repair(&mut store, &mut disk).unwrap();
    assert_eq!(store.record(&mut disk, 0).unwrap().0.state, State::Lost);
    assert_eq!(versions(&mut store, &mut disk, 1), [b"neighbour"]);
    assert_free_map(&mut store, &mut disk);
}

#[test]
fn a_mark_never_hides_a_volume() {
    // A whole volume without a usable copy is damaged, also when the drive lost the write
    // that replaced the mark.
    let (mut store, mut disk) = three_versions();
    assert_eq!(store.health(), Health::Good);
    save(&mut store, &mut disk, 32, 0, b"x").unwrap();
    let mut mark = [0; SECTOR];
    mark[..8].copy_from_slice(b"BRYNMAKE");
    mark[8] = 2;
    disk.durable.insert(0, mark);
    disk.durable.insert(table::address_v7(1, 5), [9; SECTOR]);
    let opened = open_with(&mut disk, SMALL, false);
    assert_eq!(opened.err(), Some(Status::Corrupt));
    // The first write of all, torn on an empty disk.
    for length in 1..=8 {
        let mut torn = [0; SECTOR];
        torn[..length].copy_from_slice(&b"BRYNMAKE"[..length]);
        let mut disk = Sparse::of(Image::from([(0, torn)]));
        let opened = open_with(&mut disk, SMALL, false);
        assert_eq!(opened.err(), Some(Status::NotFound));
        disk.durable.insert(900, [1; SECTOR]);
        let opened = open_with(&mut disk, SMALL, false);
        assert_eq!(opened.err(), Some(Status::Foreign));
    }
    // A newer version whose first copy is already gone.
    let (store, mut disk) = three_versions();
    let mut newer = *store.table();
    (newer.format, newer.generation) = (8, newer.generation | 1);
    mark[8] = 1;
    disk.durable.insert(0, mark);
    disk.durable
        .insert(table::address_v7(1, 0), newer.encode_sector(0));
    let opened = open_with(&mut disk, SMALL, false);
    assert_eq!(opened.err(), Some(Status::Newer));
    // Even a single sealed header takes precedence over an interrupted first write.
    mark[8] = 2;
    newer.generation = 1;
    let mut disk = Sparse::of(Image::from([
        (0, mark),
        (table::address_v7(1, 0), newer.encode_sector(0)),
    ]));
    assert_eq!(
        open_with(&mut disk, SMALL, false).err(),
        Some(Status::Newer)
    );
    assert_eq!(disk.changes, 0);
    // Something else on the range is not a volume that broke off.
    for (sector, data) in [(0, *b"BRYNMAKX"), (0, *b"XRYNMAKE"), (40, *b"BRYNMAKE")] {
        let mut other = [0; SECTOR];
        other[..8].copy_from_slice(&data);
        let mut disk = Sparse::of(Image::from([(sector, other)]));
        let opened = open_with(&mut disk, SMALL, false);
        assert_eq!(opened.err(), Some(Status::Foreign));
    }
}

/// Each read in turn fails during a repair, also twice in a row. Nothing may be lost
/// without `give_up`, and with it no block may get two owners.
#[test]
fn a_read_that_fails_once_costs_nothing() {
    let lost = lost_page();
    let mut damaged = lost.clone();
    let place = place_now(&open(&mut damaged.clone()), 0);
    damaged.durable.insert(place + 1, [9; SECTOR]);
    let cases = [(&lost, 0), (&damaged, 1)];
    for ((base, more), give_up) in cases
        .iter()
        .flat_map(|case| [(*case, false), (*case, true)])
    {
        let mut whole = base.clone();
        let mut store = open(&mut whole);
        store
            .repair(&mut whole, &mut [[0; CHUNK]; 2], give_up)
            .unwrap();
        let all = |store: &mut Store, disk: &mut Sparse| {
            [0, 1, 32].map(|document| {
                let record = store.record(disk, document).unwrap().0;
                [record.current, record.history[0], record.history[1]]
                    .map(|version| (version.damaged, read(store, disk, &version)))
            })
        };
        let good = all(&mut store, &mut whole);
        let mut ended = 0;
        // Every read of the first ones, and then a part of the many.
        for at in (0..60).chain((60..).step_by(37)) {
            let mut disk = base.clone();
            let mut store = open(&mut disk);
            (disk.fail_read, disk.fail_more) = (Some(at), more);
            let result = store.repair(&mut disk, &mut [[0; CHUNK]; 2], give_up);
            let last = disk.fail_read.take().is_some_and(|left| left > 0);
            if result.is_ok() {
                // No live block may be free, also when something was given up.
                assert_free_map(&mut store, &mut disk);
                ended += 1;
            }
            if !give_up {
                if result.is_err() {
                    store = open(&mut disk);
                    if store.health() == Health::Damaged {
                        repair(&mut store, &mut disk).unwrap();
                    }
                }
                let found = all(&mut store, &mut disk);
                assert!(found == good, "read {at}");
            }
            if last {
                break;
            }
        }
        assert!(ended > 0);
    }
}

#[test]
fn a_root_place_that_stays_bad_never_costs_the_other_root() {
    let (store, disk) = three_versions();
    let generation = store.table().generation;
    let mut disk = disk.clone();
    disk.broken
        .insert(table::address_v7(Table::slot(generation - 1), 5));
    for _ in 0..3 {
        let mut store = open(&mut disk);
        assert_eq!(store.health(), Health::Damaged);
        for _ in 0..2 {
            assert!(store.repair(&mut disk, &mut [[0; CHUNK]; 2], true).is_err());
            assert!(save(&mut store, &mut disk, 1, 0, b"x").is_err());
        }
        assert_eq!(open(&mut disk).table().generation, generation);
        assert_first_document(&mut store, &mut disk);
    }
}

#[test]
fn the_mark_of_the_installer_is_enough_for_a_new_volume() {
    let mut disk = Sparse::default();
    table::write_format_marker(&mut disk).unwrap();
    // What lay further on the disk is not looked at.
    disk.durable.insert(9000, [1; SECTOR]);
    let opened = open_with(&mut disk, SMALL, false);
    assert_eq!(opened.err(), Some(Status::NotFound));
    let mut store = create_with(&mut disk, SMALL, VOLUME).unwrap();
    assert_eq!(save(&mut store, &mut disk, 0, 0, b"first"), Ok(1));
    assert_eq!(open(&mut disk).health(), Health::Good);
}

fn scattered(pages: u32, available: u32) -> (Store, Sparse) {
    let sectors = u64::from(pages + 3) * u64::from(BLOCKS_PER_PAGE) * 8;
    let mut disk = Sparse::default();
    let store = create_with(&mut disk, sectors, VOLUME).unwrap();
    // As after many saves and removals: a few free blocks under each of the first pages.
    let mut old = *store.table();
    old.root.free = pages;
    let (generation, mut clocks) = (old.generation + 1, old.clocks);
    clocks[0] += 1;
    for free in 0..pages {
        let mut map = [0; CHUNK];
        let first = free * BLOCKS_PER_PAGE;
        (first + available..first + BLOCKS_PER_PAGE).for_each(|block| mark(&mut map, block, true));
        let number = store.layout().record_pages() + free;
        seal(&mut map, Kind::Free, number, generation, &VOLUME);
        for second in [false, true] {
            for (at, bytes) in (store.layout().sector(number, second)..).zip(map.chunks(SECTOR)) {
                disk.durable.insert(at, bytes.try_into().unwrap());
            }
        }
    }
    let next = Next {
        format: old.format,
        generation,
        request_id: old.request_id,
        clocks,
        objects: &[],
        collections: &old.collections,
        change: None,
    };
    old.write_next(&mut disk, &next).unwrap();
    (open_with(&mut disk, sectors, false).unwrap(), disk)
}

#[test]
fn failed_bitmap_load_cannot_reuse_the_previous_pages_cache_entry() {
    struct Fault {
        disk: Sparse,
        first: u64,
        second: u64,
        armed: bool,
        failures: u8,
    }
    impl volume_core::Disk for Fault {
        fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> Result<(), Status> {
            self.armed |= sector == self.first;
            // Both attempts replace the first sector of the cached bitmap before failing.
            if self.armed && sector == self.second + 1 && self.failures < 2 {
                self.failures += 1;
                return Err(Status::Io);
            }
            self.disk.read(sector, out)
        }
        fn write(&mut self, _: u64, _: &[u8; SECTOR]) -> Result<(), Status> {
            panic!("read-only mount")
        }
        fn flush(&mut self) -> Result<(), Status> {
            panic!("read-only mount")
        }
    }

    // In record order, documents 0 and 2 use the first bitmap. The map block
    // of document 1 lies under the second. Its commit lists both bitmaps.
    let (mut store, mut disk) = scattered(1, 6);
    for id in [0, 2] {
        save(&mut store, &mut disk, id, 0, b"x").unwrap();
    }
    save(&mut store, &mut disk, 1, 0, &[1; 6 * CHUNK]).unwrap();
    let free = store.layout().record_pages();
    let root = &store.table().root;
    assert_eq!(root.free, 2);
    assert!((free..free + 2).all(|page| root.listed(page).is_some()));
    let sectors = root.sectors;
    let mut fault = Fault {
        disk,
        first: place_now(&store, free),
        second: place_now(&store, free + 1),
        armed: false,
        failures: 0,
    };
    store.open(&mut fault, sectors, true).unwrap();
    assert_eq!(fault.failures, 2);
    assert_eq!(store.health(), Health::Damaged);
    store.open(&mut fault.disk, sectors, true).unwrap();
    assert_eq!(store.health(), Health::Good);
}

#[test]
fn losing_a_version_in_a_later_window_releases_its_earlier_blocks() {
    let (mut store, mut disk) = scattered(1, 4);
    save(&mut store, &mut disk, 0, 0, &[1; 6 * CHUNK]).unwrap();
    save(&mut store, &mut disk, 32, 0, b"").unwrap();
    // A stale free map lets the next document reuse two blocks in the second window.
    let free = store.layout().record_pages();
    let at = place_now(&store, free + 1);
    let mut map = [0; CHUNK];
    seal(
        &mut map,
        Kind::Free,
        free + 1,
        store.table().generation,
        &VOLUME,
    );
    for (sector, bytes) in (at..).zip(map.as_chunks::<SECTOR>().0) {
        disk.durable.insert(sector, *bytes);
    }
    save(&mut store, &mut disk, 1, 0, b"keeper").unwrap();
    disk.durable.insert(place_now(&store, free), [9; SECTOR]);
    let mut store = open_with(&mut disk, store.table().root.sectors, false).unwrap();
    store
        .repair(&mut disk, &mut [[0; CHUNK]; 1], false)
        .unwrap();
    assert!(store.record(&mut disk, 0).unwrap().0.current.damaged);
    assert_eq!(versions(&mut store, &mut disk, 1), [b"keeper"]);
    let first = place_now(&store, free);
    assert_eq!(disk.durable[&first][24], 0);
}

/// The free blocks at the start lie under more map pages than one commit can write.
#[test]
fn scattered_free_blocks_at_the_start_do_not_make_an_empty_volume_full() {
    let (mut store, mut disk) = scattered(60, 4);
    // Three versions stay and a fourth pushes one out, each as large as a save can be.
    for revision in 0..4 {
        let text = content(revision, ONE_COMMIT);
        save(&mut store, &mut disk, 0, revision, &text).unwrap();
    }
    // A small one still uses the scattered blocks.
    save(&mut store, &mut disk, 1, 0, b"small").unwrap();
    assert_eq!(versions(&mut store, &mut disk, 1), [b"small"]);
    let kept = versions(&mut store, &mut disk, 0);
    assert!(kept[0] == content(3, ONE_COMMIT));
}

#[test]
fn a_duplicate_block_in_one_map_does_not_discard_its_real_owner() {
    use volume_core::{page, Disk};
    let (mut store, mut disk) = created();
    save(&mut store, &mut disk, 0, 0, &[1; 2 * CHUNK]).unwrap();
    save(&mut store, &mut disk, 1, 0, b"keeper").unwrap();
    save(&mut store, &mut disk, 32, 0, b"").unwrap();
    let mut bad = store.record(&mut disk, 0).unwrap().0;
    let mut good = store.record(&mut disk, 1).unwrap().0;
    good.recovered = true;
    // The broken map names the same block twice, before its owner gets a turn.
    let mut bytes = [0; CHUNK];
    disk.read_run(store.layout().block(good.current.top), &mut bytes)
        .unwrap();
    let (block, sum) = page::map_entry(&bytes, 0, store.layout().blocks)
        .unwrap()
        .unwrap();
    page::put_map_entry(&mut bytes, 1, block, sum);
    bad.current.check = page::block_sum(&VOLUME, &bytes);
    let at = store.layout().block(bad.current.top);
    for (sector, part) in (at..).zip(bytes.as_chunks::<SECTOR>().0) {
        disk.durable.insert(sector, *part);
    }
    let at = place_now(&store, 0);
    disk.read_run(at, &mut bytes).unwrap();
    let generation = u64::from_le_bytes(bytes[16..24].try_into().unwrap());
    bad.encode(&mut bytes[record_at(0).1]);
    good.encode(&mut bytes[record_at(1).1]);
    seal(&mut bytes, Kind::Records, 0, generation, &VOLUME);
    for (sector, part) in (at..).zip(bytes.as_chunks::<SECTOR>().0) {
        disk.durable.insert(sector, *part);
    }
    let free = place_now(&store, store.layout().record_pages());
    disk.durable.insert(free, [9; SECTOR]);
    let mut store = open(&mut disk);
    repair(&mut store, &mut disk).unwrap();
    assert!(store.record(&mut disk, 0).unwrap().0.current.damaged);
    assert_eq!(versions(&mut store, &mut disk, 1), [b"keeper"]);
    assert_free_map(&mut store, &mut disk);
}
