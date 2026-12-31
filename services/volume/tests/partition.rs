//! Selecting the table layout on a large partition precedes mounting it.
mod common;
#[path = "common/sparse.rs"]
mod sparse;

use sparse::Sparse;
use volume_core::client::Client;
use volume_core::service::Service;
use volume_core::store::Store;
use volume_core::table::Selection::{self, ExistingLarge, Large, Legacy};
use volume_core::table::{address, address_v7, select_v7, write_format_marker, Table, VERSION_V7};
use volume_core::{Disk, Status, SECTOR, VOLUME_SECTORS_V5};

const SECTORS: u64 = 16 * 2048 - 4;
// Volume-relative sectors of the shared, legacy and v7 headers.
const HEADERS: [u64; 3] = [0, 34, 4164];

fn check(disk: &mut Sparse, expected: Result<Selection, Status>) {
    let before = disk.changes;
    let mut reads = Vec::new();
    let result = select_v7(SECTORS, |sector| {
        reads.push(sector);
        let mut header = [0; SECTOR];
        disk.read(sector, &mut header)?;
        Ok(header)
    });
    // The newer-format fixture has its header in legacy slot one.
    let count = if expected == Err(Status::Newer) { 2 } else { 3 };
    assert_eq!(reads, HEADERS[..count]);
    assert_eq!(disk.changes, before, "selection wrote or flushed the disk");
    assert_eq!(result, expected);
}

#[test]
fn a_short_range_needs_no_read_and_access_denial_stops_selection() {
    assert_eq!(
        select_v7(VOLUME_SECTORS_V5, |_| panic!("read on short range")),
        Err(Status::Range)
    );
    let mut reads = Vec::new();
    let result = select_v7(SECTORS, |sector| {
        reads.push(sector);
        Err(Status::Access)
    });
    assert_eq!(result, Err(Status::Access));
    assert_eq!(reads, [0]);
}

fn large() -> Sparse {
    let mut disk = Sparse::default();
    let mut store = Store::EMPTY;
    store.create(&mut disk, SECTORS, [7; 16]).unwrap();
    Sparse::of(disk.durable)
}

#[test]
fn blank_is_a_candidate_but_a_legacy_format_marker_keeps_its_layout() {
    let mut disk = Sparse::default();
    check(&mut disk, Ok(Large));
    write_format_marker(&mut disk).unwrap();
    check(&mut disk, Ok(Legacy));
}

#[test]
fn both_legacy_saves_keep_the_old_layout_and_conflicting_headers_are_refused() {
    let mut old = common::SimDisk::v5();
    let mut service = Service::new(1, Table::EMPTY, false);
    service.mount(&mut old).unwrap();
    for expected in [0, 1] {
        let local = common::Local {
            service: &mut service,
            disk: &mut old,
            domain: 0,
        };
        let revision = expected + 1;
        Client::new(local, 1, revision * 100)
            .write(0, expected, b"old", 100, common::fill(0, revision))
            .unwrap();
        let mut disk = Sparse::of((0..).zip(old.settled()).collect());
        check(&mut disk, Ok(Legacy));
        if expected == 0 {
            // The first save survives the loss of the format marker.
            disk.durable.remove(&address(0, 0));
            check(&mut disk, Ok(Legacy));
            let slot = address(1, 0);
            let mut mixed = large();
            mixed.durable.insert(slot, disk.durable[&slot]);
            check(&mut mixed, Err(Status::Corrupt));
            mixed.unreadable.insert(0);
            check(&mut mixed, Err(Status::Corrupt));
        } else {
            // The second save must still be recognised without the first.
            disk.durable.remove(&address(1, 0));
            check(&mut disk, Ok(Legacy));
        }
    }
}

#[test]
fn either_sealed_v7_header_identifies_the_layout() {
    let mut disk = large();
    check(&mut disk, Ok(Large));
    for slot in 0..2 {
        let mut single = disk.clone();
        single.durable.remove(&address_v7(slot, 0)).unwrap();
        check(&mut single, Ok(Large));
    }
}

#[test]
fn a_surviving_v7_copy_can_be_opened_despite_a_header_read_error() {
    for sector in [address(0, 0), address(1, 0), address_v7(1, 0)] {
        let mut disk = large();
        disk.unreadable.insert(sector);
        check(&mut disk, Ok(ExistingLarge));
        let mut service = Service::new(1, Table::EMPTY, true);
        service.expect_volume();
        assert_eq!(service.mount_large(&mut disk, SECTORS, [0; 16]), Ok(false));
        assert_eq!(disk.changes, 0);
    }
}

#[test]
fn a_sealed_header_without_its_table_is_not_a_recovered_volume() {
    let mut disk = large();
    disk.unreadable.insert(0);
    disk.durable.retain(|&sector, _| sector == address_v7(1, 0));
    check(&mut disk, Ok(ExistingLarge));
    let mut service = Service::new(1, Table::EMPTY, false);
    service.expect_volume();
    assert_eq!(
        service.mount_large(&mut disk, SECTORS, [7; 16]),
        Err(Status::Io)
    );
    assert_eq!(disk.changes, 0);
}

#[test]
fn a_read_error_never_allows_formatting_even_if_the_root_disappears() {
    let mut disk = large();
    disk.unreadable.insert(address(1, 0));
    check(&mut disk, Ok(ExistingLarge));
    disk.unreadable.clear();
    disk.durable.clear();
    let mut service = Service::new(1, Table::EMPTY, false);
    service.expect_volume();
    assert_eq!(
        service.mount_large(&mut disk, SECTORS, [7; 16]),
        Err(Status::Corrupt)
    );
    assert_eq!(disk.changes, 0);
}

#[test]
fn markers_alone_cannot_cover_a_read_error() {
    let mut disk = Sparse {
        never_resets: true,
        ..Sparse::default()
    };
    disk.unreadable.insert(address(1, 0));
    write_format_marker(&mut disk).unwrap();
    check(&mut disk, Err(Status::Io));
    volume_core::table::Making::Writing
        .write(&mut disk)
        .unwrap();
    check(&mut disk, Err(Status::Io));
}

#[test]
fn unreadable_headers_cannot_be_treated_as_absent() {
    for sector in [address(0, 0), address(1, 0), address_v7(1, 0)] {
        let mut disk = Sparse::default();
        disk.unreadable.insert(sector);
        check(&mut disk, Err(Status::Io));
    }
}

#[test]
fn a_sealed_newer_header_is_not_a_blank_partition() {
    let mut disk = Sparse::default();
    let newer = Table {
        format: VERSION_V7 + 1,
        generation: 1,
        ..Table::EMPTY
    };
    disk.durable.insert(address(1, 0), newer.encode_sector(0));
    check(&mut disk, Err(Status::Newer));
    disk.unreadable.insert(0);
    check(&mut disk, Err(Status::Newer));
}
