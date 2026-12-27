//! The service on a volume with table v7: the same answers as on a small one, one gate for
//! every root, and a repair without a restart.
#[path = "common/sparse.rs"]
mod sparse;
use sparse::Sparse;
use volume_core::client::{Client, Transport};
use volume_core::service::{Binding, Service};
use volume_core::table::{self, Table};
use volume_core::upload;
use volume_core::wire::{self, Header};
use volume_core::{Status, CHUNK, DOMAINS, MAX_LENGTH, PER_DOMAIN, SECTOR, VOLUME_SECTORS_V5};

const SMALL: u64 = 16 * 2048 - 4;
const VOLUME: [u8; 16] = [7; 16];
const EPOCH: u64 = 9;

fn mount(disk: &mut Sparse) -> Box<Service> {
    let mut service = Box::new(Service::new(EPOCH, Table::EMPTY, false));
    assert_eq!(service.mount_large(disk, SMALL, VOLUME), Ok(false));
    service
}

struct One<'a>(&'a mut Service, &'a mut Sparse, usize);
impl Transport for One<'_> {
    fn call(&mut self, request: &[u8; wire::SIZE]) -> Result<[u8; wire::SIZE], Status> {
        Ok(self.0.handle(self.2, request, self.1))
    }
}

fn client<'a>(
    service: &'a mut Service,
    disk: &'a mut Sparse,
    domain: usize,
    first: u64,
) -> Client<One<'a>> {
    Client::new(One(service, disk, domain), EPOCH, first)
}

fn save(
    client: &mut Client<impl Transport>,
    object: u64,
    expected: u64,
    length: usize,
) -> Result<u64, Status> {
    let fill = |offset: usize, out: &mut [u8]| {
        for (at, byte) in (offset..).zip(out) {
            *byte = (at / 7 + object as usize + expected as usize) as u8;
        }
    };
    client
        .write(object, expected, b"name", length, fill)
        .map(|(revision, _)| revision)
}

fn read(
    client: &mut Client<impl Transport>,
    object: u64,
    revision: u64,
    length: usize,
) -> Result<Vec<u8>, Status> {
    let mut content = Vec::new();
    client.read(object, revision, length, |_, bytes| {
        content.extend_from_slice(bytes)
    })?;
    Ok(content)
}

/// Sends every request to a small and a large volume and compares the answers.
struct Both<'a> {
    small: &'a mut Service,
    large: &'a mut Service,
    disks: &'a mut [Sparse; 2],
    domain: usize,
}
impl Transport for Both<'_> {
    fn call(&mut self, request: &[u8; wire::SIZE]) -> Result<[u8; wire::SIZE], Status> {
        let answers = [
            self.small.handle(self.domain, request, &mut self.disks[0]),
            self.large.handle(self.domain, request, &mut self.disks[1]),
        ];
        // A purge takes two commits on a large volume, so its clock runs ahead.
        let [mut small, mut large] = answers;
        for body in [&mut small, &mut large] {
            match wire::header(request).operation {
                wire::STAT => body[112..128].fill(0),
                wire::VERSION_STAT if wire::header(request).name_length == 0 => {
                    body[64..80].fill(0)
                }
                wire::DOMAIN_STAT => body[56..64].fill(0),
                _ => {}
            }
        }
        assert_eq!(wire::header(&small), wire::header(&large));
        assert_eq!(small[..], large[..]);
        Ok(answers[1])
    }
}

#[test]
fn a_large_volume_answers_like_a_small_one() {
    let mut disks = [Sparse::default(), Sparse::default()];
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut random = move |below: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % below
    };
    let mut done = [0; 9];
    for session in 1..6 {
        let mut small = Box::new(Service::new(EPOCH, Table::EMPTY, false));
        small
            .mount_scoped(&mut disks[0], VOLUME_SECTORS_V5)
            .unwrap();
        let mut large = mount(&mut disks[1]);
        for turn in 0..160 {
            let domain = (random(4) == 0) as usize;
            let mut both = Client::new(
                Both {
                    small: &mut small,
                    large: &mut large,
                    disks: &mut disks,
                    domain,
                },
                EPOCH,
                session * 100_000 + turn * 100,
            );
            let object = (domain * 8) as u64 + random(8);
            let stat = both.stat(object);
            let revision = match &stat {
                Ok(stat) => stat.revision,
                Err((_, revision)) => *revision,
            };
            // Now and then a revision that is out of date.
            let expected = revision.saturating_sub((random(12) == 0) as u64);
            let slot = 1 + random(2) as usize;
            let which = random(9) as usize;
            let ok = match which {
                0 | 1 => {
                    let length = random(4000) * (random(4) != 0) as u64;
                    save(&mut both, object, expected, length as usize).is_ok()
                }
                2 => both.rename(object, expected, b"other").is_ok(),
                3 => both.delete(object, expected).is_ok(),
                4 => both.purge(object, expected).is_ok(),
                5 => both.restore(object, expected, slot).is_ok(),
                6 => both.meta(object, expected, 3, 2, random(3) as u8).is_ok(),
                7 => {
                    let index = 1 + random(2) as usize;
                    let old = both.collection_stat(domain, index).unwrap().revision;
                    let name = &b"group"[..random(6) as usize];
                    both.collection(domain, index, old, name).is_ok()
                }
                _ => {
                    let op = [wire::SUB_META, wire::SUB_DELETE, wire::SUB_PURGE];
                    let subs = [wire::SubOp {
                        index: (object % 8) as u8,
                        op: op[random(3) as usize],
                        collection: 0,
                        tags: 0,
                        expected,
                        kind: 0,
                    }];
                    both.transact(domain, &subs).is_ok()
                }
            };
            done[which] += ok as usize;
            if let Ok(stat) = both.stat(object) {
                read(&mut both, object, stat.revision, stat.length).unwrap();
                let _ = both.version_stat(object, stat.revision, slot);
            }
            both.domain_stat(domain).unwrap();
            let mut out = [wire::ListEntry::EMPTY; 8];
            both.list(domain, &mut out).unwrap();
            both.search(domain, 0, b"name", &mut out).unwrap();
        }
    }
    assert!(done.iter().all(|count| *count > 9), "{done:?}");
}

#[test]
fn a_replacement_never_starts_over_when_a_large_volume_disappears() {
    let mut disk = Sparse::default();
    let mut service = mount(&mut disk);
    save(&mut client(&mut service, &mut disk, 0, 1), 32, 0, 1).unwrap();
    let mut present = Sparse::of(disk.durable);
    let mut replacement = Box::new(Service::new(EPOCH + 1, Table::EMPTY, false));
    replacement.expect_volume();
    assert_eq!(
        replacement.mount_large(&mut present, SMALL, VOLUME),
        Ok(false)
    );
    assert!(replacement.holds_volume());

    let mut blank = Sparse::default();
    let mut missing = Box::new(Service::new(EPOCH, Table::EMPTY, false));
    missing.expect_volume();
    assert_eq!(
        missing.mount_large(&mut blank, SMALL, VOLUME),
        Err(Status::Corrupt)
    );
    assert_eq!(
        save(&mut client(&mut missing, &mut blank, 0, 1), 32, 0, 1),
        Err(Status::Unknown)
    );
    assert_eq!(blank.changes, 0);
}

#[test]
fn a_ninth_personal_document_survives_a_restart() {
    const LENGTH: usize = 3 * 1024;
    let mut disk = Sparse::default();
    {
        let mut service = mount(&mut disk);
        let mut person = client(&mut service, &mut disk, 0, 1);
        for object in (0..8).chain([32]) {
            assert_eq!(save(&mut person, object, 0, LENGTH), Ok(1));
        }
        // Objects 8 to 31 still belong to apps, the system and projects.
        for object in 8..32 {
            assert_eq!(person.stat(object), Err((Status::Access, 0)));
        }
        assert_eq!(save(&mut person, 32, 1, LENGTH), Ok(2));
        assert_eq!(save(&mut person, 32, 1, 1), Err(Status::Stale));
    }

    let mut disk = Sparse::of(disk.durable);
    let mut service = mount(&mut disk);
    let mut person = client(&mut service, &mut disk, 0, 1);
    for object in (0..8).chain([32]) {
        let revision = if object == 32 { 2 } else { 1 };
        let stat = person.stat(object).unwrap();
        assert_eq!((stat.revision, stat.length), (revision, LENGTH));
        let data = read(&mut person, object, revision, LENGTH).unwrap();
        assert_eq!(data.len(), LENGTH);
        for (at, byte) in data.into_iter().enumerate() {
            assert_eq!(
                byte,
                (at / 7 + object as usize + revision as usize - 1) as u8
            );
        }
    }
    let stat = person.stat(32).unwrap();
    assert_eq!((stat.history_count, stat.history[0].revision), (1, 1));
    assert_eq!(read(&mut person, 32, 1, LENGTH), Err(Status::Stale));
    let mut previous = Vec::new();
    person
        .read_version(32, 2, 1, LENGTH, |_, part| previous.extend_from_slice(part))
        .unwrap();
    assert_eq!(
        previous,
        (0..LENGTH)
            .map(|at| (at / 7 + 32) as u8)
            .collect::<Vec<_>>()
    );
    assert_eq!(person.delete(32, 2), Ok(3));
    assert_eq!(person.stat(32), Err((Status::NotFound, 3)));
    assert_eq!(person.restore(32, 3, 1), Ok(4));
    assert_eq!(read(&mut person, 32, 4, LENGTH).unwrap()[0], 33);
    assert_eq!(person.purge(32, 4), Ok(5));
    assert_eq!(person.stat(32).unwrap().history_count, 0);
    assert_eq!(read(&mut person, 32, 5, LENGTH).unwrap()[0], 33);
}

#[test]
