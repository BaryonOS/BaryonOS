//! #1209 and #1623: a device whose sectors 0 to 3 are not blank is neither
//! formatted nor mounted, also when its scope carries the format marker. The
//! refusal holds for every request, with no write or flush; a blank device
//! still formats.
mod common;

use common::{fill, Local, SimDisk};
use volume_core::{
    client::Client, service::Service, table::Table, wire::ListEntry, Status, PER_DOMAIN, SECTOR,
    TABLE_SECTORS,
};

const EPOCH: u64 = 7;

fn save(service: &mut Service, disk: &mut SimDisk, expected: u64) -> Result<(), Status> {
    Client::new(
        Local {
            service,
            disk,
            domain: 0,
        },
        EPOCH,
        100,
    )
    .write(0, expected, b"Doc", 5, fill(0, expected + 1))
    .map(|_| ())
}

fn mounted(refused: bool, disk: &mut SimDisk) -> Service {
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    if refused {
        service.refuse(Status::Foreign);
    }
    service.mount(disk).unwrap();
    service
}

/// A head that cannot be read is a failed disk, not one with other data.
#[test]
fn a_device_with_an_unreadable_head_answers_with_a_read_error() {
    let mut disk = SimDisk::new();
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    service.refuse(Status::Io);
    service.mount(&mut disk).unwrap();
    assert!(service.refused());
    assert_eq!(list(&mut service, &mut disk), Err(Status::Io));
    assert_eq!(save(&mut service, &mut disk, 0), Err(Status::Io));
    assert_eq!(disk.mutating_ops, 0);
}

#[test]
fn a_foreign_unmarked_device_is_never_written_and_a_blank_one_still_formats() {
    let mut disk = SimDisk::new();
    let mut service = mounted(true, &mut disk);
    assert!(service.refused());
    assert_eq!(save(&mut service, &mut disk, 0), Err(Status::Foreign));
    assert_eq!(
        disk.mutating_ops, 0,
        "mount and save must not write or flush"
    );
    assert_eq!(disk.settled(), SimDisk::new().durable);

    // Control: the same blank device without a foreign signature formats.
    let mut blank = SimDisk::new();
    let mut service = mounted(false, &mut blank);
    assert!(!service.refused());
    assert_eq!(save(&mut service, &mut blank, 0), Ok(()));
    assert!(blank.mutating_ops > 0);
}

/// A partition tool ran on the disk of a volume with a document: it wrote the
/// head, and in the second case also zeros over the first copy of our table.
/// The other copy is valid, but the next commit could reach a partition entry.
#[test]
fn a_volume_under_a_later_partition_table_is_refused_and_never_empty() {
    let mut disk = SimDisk::new();
    let mut service = mounted(false, &mut disk);
    assert_eq!(save(&mut service, &mut disk, 0), Ok(()));
    let whole = disk.settled();
    let mut second_copy = whole.clone();
    second_copy[..TABLE_SECTORS as usize].fill([0; SECTOR]);
    for image in [whole, second_copy] {
        // Control: without the head the document is there.
        let mut disk = SimDisk::from_image(image.clone());
        assert_eq!(list(&mut mounted(false, &mut disk), &mut disk), Ok(1));

        let mut disk = SimDisk::from_image(image.clone());
        let mut service = mounted(true, &mut disk);
        assert!(service.refused());
        assert_eq!(list(&mut service, &mut disk), Err(Status::Foreign));
        assert_eq!(save(&mut service, &mut disk, 1), Err(Status::Foreign));
        assert_eq!(disk.mutating_ops, 0);
        assert_eq!(disk.settled(), image);
    }
}

/// Without a disk the head cannot be read either. That is a failed volume: a
/// refusal would tell the user that the disk holds other data, and would count
/// as a working volume in the trial of an update.
#[test]
fn a_disk_that_does_not_answer_is_an_error_and_not_a_refusal() {
    let mut disk = SimDisk::new();
    disk.fail_reads_from = Some(0);
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    service.refuse(Status::Foreign);
    assert_eq!(service.mount(&mut disk), Err(Status::Io));
    assert_eq!(disk.mutating_ops, 0);
}

fn list(service: &mut Service, disk: &mut SimDisk) -> Result<usize, Status> {
    let transport = Local {
        service,
        disk,
        domain: 0,
    };
    let mut out = [ListEntry::EMPTY; PER_DOMAIN];
    Client::new(transport, EPOCH, 300)
        .list(0, &mut out)
        .map(|(count, _)| count)
}

/// Every other path is refused with `Foreign`, not `Access`, so the
/// user sees the real reason. SHUTDOWN is refused too (init ignores its
/// result), so it issues no barrier.
#[test]
fn rename_delete_and_shutdown_leave_a_foreign_device_untouched() {
    let mut disk = SimDisk::new();
    let mut service = mounted(true, &mut disk);
    let mut client = Client::new(
        Local {
            service: &mut service,
            disk: &mut disk,
            domain: 0,
        },
        EPOCH,
        200,
    );
    assert_eq!(client.rename(0, 0, b"New").err(), Some(Status::Foreign));
    assert_eq!(
        client.delete(0, 0).err().map(|e| e.0),
        Some(Status::Foreign)
    );
    assert_eq!(client.shutdown(0), Err(Status::Foreign));
    assert_eq!(client.stat(0).err().map(|e| e.0), Some(Status::Foreign));
    assert_eq!(disk.mutating_ops, 0);
    assert_eq!(disk.settled(), SimDisk::new().durable);
}
