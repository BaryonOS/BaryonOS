//! Another program with a right on the same disk makes the kernel reset it. The disk is the
//! host-only model; `reset-data` of `tools/run_volume.py` has the native reset.
mod common;
use common::{fill, pattern, recover, Local, SimDisk};
use volume_core::{
    client::Client, service::Service, table, table::Table, wire, wire::Header, Disk, Status,
    SECTOR, TABLE_SECTORS,
};

const EPOCH: u64 = 7;

fn shared() -> (Service, SimDisk) {
    let mut disk = SimDisk::new();
    disk.shared = true;
    (Service::new(EPOCH, Table::EMPTY, false), disk)
}

fn client<'a>(service: &'a mut Service, disk: &'a mut SimDisk, epoch: u64) -> Client<Local<'a>> {
    client_of(service, disk, epoch, 0)
}

fn domain_client<'a>(
    service: &'a mut Service,
    disk: &'a mut SimDisk,
    domain: usize,
) -> Client<Local<'a>> {
    client_of(service, disk, EPOCH, domain)
}

fn client_of<'a>(
    service: &'a mut Service,
    disk: &'a mut SimDisk,
    epoch: u64,
    domain: usize,
) -> Client<Local<'a>> {
    Client::new(
        Local {
            service,
            disk,
            domain,
        },
        epoch,
        1000 * (domain as u64 + 1),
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

/// The abort in `settle` has to end the uploads of every domain, because the reset dropped
/// their content while the disk accepts the next flush.
#[test]
fn a_reset_before_a_new_name_ends_the_uploads_of_the_others() {
    let (mut service, mut disk) = shared();
    let mut c = client(&mut service, &mut disk, EPOCH);
    c.write(0, 0, b"Doc", 700, fill(0, 1)).unwrap();
    let mut other = domain_client(&mut service, &mut disk, 1);
    let first = other.transport.service.table().entries[8].revision;
    let upload = other.write_partial(8, first, b"Other", 600, 600, fill(8, 1));
    let upload = upload.unwrap();
    other.transport.disk.reset();
    let mut c = client(&mut service, &mut disk, EPOCH);
    assert_eq!(c.rename(0, 1, b"New"), Err(Status::Io));
    let mut other = domain_client(&mut service, &mut disk, 1);
    let mut commit = Header::new(wire::COMMIT, upload, EPOCH, 8);
    commit.revision = first;
    commit.aux = 600;
    let (answer, _) = other.exchange(&commit, &[]).unwrap();
    assert_eq!(answer.status, Status::Io as i32);
    assert_eq!(service.table().entries[8].revision, 0);
}

/// A failed comparison prints its two sides, and a table is long.
#[derive(PartialEq)]
struct Found(Table);
impl core::fmt::Debug for Found {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "generation {}", self.0.generation)
    }
}

fn mounted(disk: &mut SimDisk) -> Result<Found, Status> {
    Service::recover(EPOCH + 1, false, disk).map(|service| Found(*service.table()))
}

/// Reading ahead in a torn copy reaches a sector that cannot be read, which the scan itself
/// does not need, and that resets the disk at every mount.
#[test]
fn a_sector_that_only_reading_ahead_needs_never_closes_the_volume() {
    let mut disk = SimDisk::v4();
    disk.shared = true;
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    domain_client(&mut service, &mut disk, 0)
        .write(0, 0, b"Doc", 10, fill(0, 1))
        .unwrap();
    for (object, revision) in [(16, 0), (16, 1)] {
        domain_client(&mut service, &mut disk, 2)
            .write(
                object,
                revision,
                b"Settings",
                10,
                fill(object, revision + 1),
            )
            .unwrap();
    }
    let known = *service.table();
    let newest = table::address(Table::slot(known.generation), TABLE_SECTORS);
    let mut image = disk.durable;
    image[newest as usize] = [0; SECTOR];
    let older = Ok(Found(recover(image.clone()).unwrap()));
    assert_eq!(older.as_ref().unwrap().0.generation, known.generation - 1);
    let mut disk = SimDisk::from_image(image);
    disk.shared = true;
    disk.bad_sector = Some(newest + 1);
    for _ in 0..3 {
        assert_eq!(mounted(&mut disk), older);
    }
}

/// A reset at every place of a mount, on a disk that still holds the last save only in its
/// cache. The mount never goes on with tables that the reset dropped.
#[test]
fn a_reset_during_a_mount_never_keeps_tables_that_are_gone() {
    let (mut service, mut disk) = shared();
    let mut c = client(&mut service, &mut disk, EPOCH);
    c.write(0, 0, b"Doc", 700, fill(0, 1)).unwrap();
    c.write(0, 1, b"Doc", 700, fill(0, 2)).unwrap();
    let before = disk.durable.clone();
    let confirmed = Ok(Found(*service.table()));
    client(&mut service, &mut disk, EPOCH)
        .rename(0, 2, b"New")
        .unwrap();
    let newest = Found(*service.table());
    let cached: Vec<_> = (0u64..)
        .zip(before.iter().zip(&disk.durable))
        .filter(|(_, (old, new))| old != new)
        .map(|(sector, (_, new))| (sector, *new))
        .collect();
    let start = |cached: &[(u64, [u8; SECTOR])]| {
        let mut disk = SimDisk::from_image(before.clone());
        disk.shared = true;
        disk.pending = cached.to_vec();
        disk
    };
    let mut quiet = start(&cached);
    assert_eq!(mounted(&mut quiet), Ok(newest));
    let (mut open, mut closed) = (0, 0);
    for at in 0..=quiet.ops {
        let mut disk = start(&cached);
        disk.reset_at_read = Some(at);
        // The flush of the mount.
        disk.reset_at = (at == quiet.ops).then_some(0);
        match mounted(&mut disk) {
            Ok(table) => {
                assert_eq!(recover(disk.durable.clone()).map(Found), Ok(table), "{at}");
                open += 1;
            }
            Err(_) => closed += 1,
        }
        // With everything on the disk already, one reset costs nothing.
        let mut disk = start(&[]);
        disk.reset_at_read = Some(at);
        disk.reset_at = (at == quiet.ops).then_some(0);
        assert_eq!(mounted(&mut disk), confirmed, "{at}");
    }
    assert!(open >= 1 && closed >= 1, "{open} {closed}");
}

/// A drive may still show what a failed flush lost, so reading that again proves nothing.
#[test]
fn a_mount_never_repeats_a_flush_that_failed() {
    let (mut service, mut disk) = shared();
    let mut c = client(&mut service, &mut disk, EPOCH);
    c.write(0, 0, b"Doc", 700, fill(0, 1)).unwrap();
    disk.keeps_unflushed = true;
    disk.fail_once_at = Some(disk.mutating_ops);
    let first = disk.mutating_ops;
    assert_eq!(mounted(&mut disk), Err(Status::Io));
    assert_eq!(disk.mutating_ops, first + 1);
}

#[test]
fn a_shutdown_never_hides_a_flush_that_failed() {
    let (mut service, mut disk) = shared();
    let mut c = client(&mut service, &mut disk, EPOCH);
    c.write(0, 0, b"Doc", 700, fill(0, 1)).unwrap();
    c.write_partial(1, 0, b"Half", 900, 600, fill(1, 1))
        .unwrap();
    c.transport.disk.fail_once_at = Some(c.transport.disk.mutating_ops);
    assert_eq!(c.shutdown(0), Err(Status::Unknown));
    assert!(service.uncertain());
}
