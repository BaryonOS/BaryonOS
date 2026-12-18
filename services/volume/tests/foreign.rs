//! #1209: a device whose sectors 0 to 2 show a partition table or file system
//! is never formatted. The refusal holds for every mutating request on an
//! unmarked scope, with no write or flush; a blank device still formats, and
//! a device that already carries the format marker still mounts and saves.
mod common;

use common::{fill, Local, SimDisk};
use volume_core::{client::Client, service::Service, table::Table, Status};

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
        service.refuse_format();
    }
    service.mount(disk).unwrap();
    service
}

#[test]
fn a_foreign_unmarked_device_is_never_written_and_a_blank_one_still_formats() {
    let mut disk = SimDisk::new();
    let mut service = mounted(true, &mut disk);
    assert!(service.format_refused());
    assert_eq!(save(&mut service, &mut disk, 0), Err(Status::Foreign));
    assert_eq!(
        disk.mutating_ops, 0,
        "mount and save must not write or flush"
    );
    assert_eq!(disk.settled(), SimDisk::new().durable);

    // Control: the same blank device without a foreign signature formats.
    let mut blank = SimDisk::new();
    let mut service = mounted(false, &mut blank);
    assert!(!service.format_refused());
    assert_eq!(save(&mut service, &mut blank, 0), Ok(()));
    assert!(blank.mutating_ops > 0);

    // Control: a marked volume is ours; a foreign signature does not block it.
    let mut ours = SimDisk::from_image(blank.settled());
    let mut service = mounted(true, &mut ours);
    assert!(!service.format_refused());
    assert_eq!(save(&mut service, &mut ours, 1), Ok(()));
}

/// Every other mutating path is refused with `Foreign`, not `Access`, so the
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
    assert_eq!(disk.mutating_ops, 0);
    assert_eq!(disk.settled(), SimDisk::new().durable);
}
