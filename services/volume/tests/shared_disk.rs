//! Another program with a right on the same disk makes the kernel reset it. The disk is the
//! host-only model; `reset-data` of `tools/run_volume.py` has the native reset.
mod common;
use common::{fill, pattern, recover, Local, SimDisk};
use volume_core::{client::Client, service::Service, table::Table, Disk, Status, SECTOR};

const EPOCH: u64 = 7;

fn shared() -> (Service, SimDisk) {
    let mut disk = SimDisk::new();
    disk.shared = true;
    (Service::new(EPOCH, Table::EMPTY, false), disk)
}

fn client<'a>(service: &'a mut Service, disk: &'a mut SimDisk, epoch: u64) -> Client<Local<'a>> {
    let domain = 0;
    Client::new(
        Local {
            service,
            disk,
            domain,
        },
        epoch,
        1000,
    )
}

fn read_all(c: &mut Client<Local<'_>>, object: u64, revision: u64, length: usize) -> Vec<u8> {
    let mut out = vec![0; length];
    let n = c.read(object, revision, length, |offset, bytes| {
        out[offset..offset + bytes.len()].copy_from_slice(bytes)
    });
    assert_eq!(n, Ok(length));
    out
}

fn expected(object: u64, revision: u64, length: usize) -> Vec<u8> {
    (0..length).map(|i| pattern(object, revision, i)).collect()
}

/// Reading a saved document leaves a use of the disk behind that no flush followed.
#[test]
fn a_reset_with_nothing_at_stake_costs_one_attempt_and_never_the_service() {
    let (mut service, mut disk) = shared();
    let mut c = client(&mut service, &mut disk, EPOCH);
    c.write(0, 0, b"Doc", 700, fill(0, 1)).unwrap();
    assert_eq!(read_all(&mut c, 0, 1, 700), expected(0, 1, 700));
    c.transport.disk.reset();
    assert_eq!(c.rename(0, 1, b"New"), Err(Status::Io));
    assert!(!c.transport.service.uncertain());
    assert_eq!(c.rename(0, 1, b"New"), Ok(2));
    assert_eq!(read_all(&mut c, 0, 2, 700), expected(0, 1, 700));
    // The end of the session ends an upload that was not saved, and has nothing else to lose.
    c.write_partial(1, 0, b"Half", 900, 600, fill(1, 1))
        .unwrap();
    c.transport.disk.reset();
    assert_eq!(c.shutdown(0), Ok(()));
    let table = *service.table();
    assert_eq!(recover(disk.settled()).unwrap(), table);
}

#[test]
fn the_first_save_on_an_empty_volume_can_be_tried_again() {
    let (mut service, mut disk) = shared();
    disk.read(0, &mut [0; SECTOR]).unwrap();
    disk.reset();
    let mut c = client(&mut service, &mut disk, EPOCH);
    assert_eq!(c.write(0, 0, b"Doc", 10, fill(0, 1)), Err(Status::Io));
    assert!(!c.transport.service.uncertain());
    c.write(0, 0, b"Doc", 10, fill(0, 1)).unwrap();
}

/// A reset at every place of a save. Whatever is answered as saved is on the disk, and only a
/// reset among the table writes leaves an unknown outcome.
#[test]
fn a_reset_anywhere_in_a_save_never_gives_a_lost_save() {
    let (mut saved, mut failed, mut unknown) = (0, 0, 0);
    for at in 0.. {
        let (mut service, mut disk) = shared();
        let mut c = client(&mut service, &mut disk, EPOCH);
        c.write(0, 0, b"Doc", 700, fill(0, 1)).unwrap();
        let first = c.transport.disk.mutating_ops;
        c.transport.disk.reset_at = Some(first + at);
        let answer = c.write(0, 1, b"Doc", 1500, fill(0, 2));
        let end = first + at >= c.transport.disk.mutating_ops;
        let uncertain = c.transport.service.uncertain();
        match answer {
            Ok(_) => saved += 1,
            Err(Status::Io) => failed += 1,
            Err(Status::Unknown) => unknown += 1,
            Err(other) => panic!("reset before operation {at}: {other:?}"),
        }
        assert_eq!(uncertain, answer == Err(Status::Unknown));
        let known = *service.table();
        // The power fails. Only what a flush confirmed is there.
        let found = recover(disk.crash_image(0, None)).unwrap();
        if answer != Err(Status::Unknown) {
            assert_eq!(found, known, "reset before operation {at}");
        }
        let revision = found.entries[0].revision;
        assert!(revision == 2 || revision == 1 && answer.is_err());
        let mut disk = SimDisk::from_image(disk.durable);
        let mut again = Service::recover(EPOCH + 1, false, &mut disk).unwrap();
        let mut c = client(&mut again, &mut disk, EPOCH + 1);
        let length = if revision == 2 { 1500 } else { 700 };
        assert_eq!(
            read_all(&mut c, 0, revision, length),
            expected(0, revision, length)
        );
        if end {
            break;
        }
    }
    assert!(
        saved >= 1 && failed >= 3 && unknown >= 3,
        "{saved} {failed} {unknown}"
    );
}
