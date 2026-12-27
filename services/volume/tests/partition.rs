//! Selecting the table layout on a large partition precedes mounting it.
mod common;
#[path = "common/sparse.rs"]
mod sparse;

use sparse::Sparse;
use volume_core::client::Client;
use volume_core::service::Service;
use volume_core::store::Store;
use volume_core::table::{address, address_v7, select_v7, write_format_marker, Table, VERSION_V7};
use volume_core::Status;

const SECTORS: u64 = 16 * 2048 - 4;

fn check(disk: &mut Sparse, expected: Result<bool, Status>) {
    let before = disk.changes;
    let result = select_v7(disk, SECTORS);
    assert_eq!(disk.changes, before, "selection wrote or flushed the disk");
    assert_eq!(result, expected);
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
    check(&mut disk, Ok(true));
    write_format_marker(&mut disk).unwrap();
    check(&mut disk, Ok(false));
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
        check(&mut disk, Ok(false));
        if expected == 0 {
            // The first save survives the loss of the format marker.
            disk.durable.remove(&address(0, 0));
            check(&mut disk, Ok(false));
            let slot = address(1, 0);
            let mut mixed = large();
            mixed.durable.insert(slot, disk.durable[&slot]);
            check(&mut mixed, Err(Status::Corrupt));
        } else {
            // The second save must still be recognised without the first.
            disk.durable.remove(&address(1, 0));
            check(&mut disk, Ok(false));
        }
    }
}

#[test]
fn either_sealed_v7_header_identifies_the_layout() {
    let mut disk = large();
    check(&mut disk, Ok(true));
    for slot in 0..2 {
        let mut single = disk.clone();
        single.durable.remove(&address_v7(slot, 0)).unwrap();
        check(&mut single, Ok(true));
    }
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
}
