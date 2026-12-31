//! The service on a volume with table v7: the same answers as on a small one, one gate for
//! every root, and a repair without a restart.
#[path = "common/sparse.rs"]
mod sparse;
use sparse::Sparse;
use volume_core::client::{Client, Transport};
use volume_core::service::{Binding, Service};
use volume_core::table::{self, Table, RESERVED_BLOCKS};
use volume_core::upload;
use volume_core::wire::{self, Header};
use volume_core::{
    Status, CHUNK, CHUNK_SECTORS, DATA_START, DOMAINS, KEY_STATES, MAX_LENGTH, PER_DOMAIN, SECTOR,
    VOLUME_SECTORS_V5,
};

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

#[test]
fn missing_new_volume_id_refuses_creation_before_writes_but_preserves_existing_volumes() {
    for existing in [false, true] {
        let mut disk = Sparse::default();
        if existing {
            let mut store = volume_core::store::Store::EMPTY;
            store.create(&mut disk, SMALL, VOLUME).unwrap();
        }
        let mut service = Box::new(Service::new(EPOCH, Table::EMPTY, false));
        assert_eq!(service.mount_large(&mut disk, SMALL, [0; 16]), Ok(false));
        let before = disk.changes;
        let mut person = client(&mut service, &mut disk, 0, 100);
        let result = save(&mut person, 0, 0, 4);
        if existing {
            assert_eq!(result, Ok(1));
            assert_eq!(read(&mut person, 0, 1, 4), Ok(vec![0; 4]));
        } else {
            assert_eq!(result, Err(Status::Invalid));
            assert_eq!(disk.changes, before);
        }
    }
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
fn stream_limit_for_the_original_objects_stays_at_64_kib() {
    assert_eq!(MAX_LENGTH, 64 * 1024);
    let mut disk = Sparse::default();
    let mut service = mount(&mut disk);
    for domain in 0..DOMAINS {
        let mut owner = client(&mut service, &mut disk, domain, 1);
        for slot in 0..PER_DOMAIN {
            let object = (domain * PER_DOMAIN + slot) as u64;
            assert_eq!(
                save(&mut owner, object, 0, MAX_LENGTH + 1),
                Err(Status::Invalid)
            );
        }
        if domain != 0 {
            assert_eq!(
                save(&mut owner, volume_core::OBJECTS as u64, 0, MAX_LENGTH + 1),
                Err(Status::Range)
            );
        }
    }
    assert!(disk.durable.is_empty() && disk.pending.is_empty());
}

#[test]
fn stream_an_extended_document_and_read_both_versions_after_restart() {
    for keep_pending in [false, true] {
        check_stream_restart(keep_pending);
    }
}

fn check_stream_restart(keep_pending: bool) {
    const OBJECT: u64 = volume_core::OBJECTS as u64;
    const FIRST: usize = MAX_LENGTH + 1;
    const LAST: usize = volume_core::store::ONE_COMMIT as usize;
    let mut disk = Sparse::default();
    {
        let mut service = mount(&mut disk);
        let mut person = client(&mut service, &mut disk, 0, 1);
        assert_eq!(save(&mut person, OBJECT, 0, FIRST), Ok(1));
        assert_eq!(save(&mut person, OBJECT, 1, LAST), Ok(2));
        assert_eq!(save(&mut person, OBJECT, 2, LAST + 1), Err(Status::Invalid));

        // Cut power after crossing 64 KiB, before committing revision 3.
        person
            .write_partial(
                OBJECT,
                2,
                b"third",
                LAST,
                MAX_LENGTH + CHUNK + 1,
                |_, part| part.fill(0x55),
            )
            .unwrap();
    }
    assert!(!disk.pending.is_empty());

    let mut disk = Sparse::of(disk.after(|_| keep_pending, None));
    let mut service = mount(&mut disk);
    let mut person = client(&mut service, &mut disk, 0, 1);
    assert_eq!(save(&mut person, OBJECT, 1, LAST), Err(Status::Stale));
    let stat = person.stat(OBJECT).unwrap();
    assert_eq!(
        (stat.revision, stat.version_revision, stat.length),
        (2, 2, LAST)
    );
    assert_eq!(stat.history_count, 1);
    assert_eq!(
        (stat.history[0].revision, stat.history[0].length),
        (1, FIRST)
    );

    // A reply cannot advertise even one byte beyond the store's bound.
    let request = Header::new(wire::STAT, person.next_request_id(), EPOCH, OBJECT);
    let (_, body) = person.exchange(&request, &[]).unwrap();
    let mut invalid = body;
    volume_core::put64(&mut invalid, 56, LAST as u64 + 1);
    let mut bad_history = body;
    volume_core::put32(&mut bad_history, 64 + 80 + 8, LAST as u32 + 1);
    for malformed in [invalid, bad_history] {
        assert_eq!(
            volume_core::client::validate_reply(&request, &malformed, EPOCH),
            Err(Status::Protocol)
        );
    }

    for (selector, length) in [(0, LAST), (1, FIRST)] {
        let expected = |at: usize| (at / 7 + OBJECT as usize + 1 - selector) as u8;
        let mut seen = 0;
        let count = person.read_version(OBJECT, 2, selector, length, |offset, bytes| {
            assert_eq!(offset, seen);
            for &byte in bytes {
                assert_eq!(
                    byte,
                    expected(seen),
                    "version slot {selector}, offset {seen}"
                );
                seen += 1;
            }
        });
        assert_eq!(count, Ok(length));
        assert_eq!(seen, length);

        // A request crossing EOF stops there. At EOF it returns no data.
        for offset in [length - 1, length] {
            let mut request = Header::new(wire::READ, person.next_request_id(), EPOCH, OBJECT);
            request.revision = 2;
            request.name_length = selector as u32;
            request.aux = offset as u64;
            request.count = 2;
            let (reply, body) = person.exchange(&request, &[]).unwrap();
            assert_eq!(reply.status, Status::Ok as i32);
            assert_eq!(reply.length as usize, length - offset);
            if offset < length {
                assert_eq!(wire::data(&body, 1), &[expected(offset)]);
            }
        }
    }
}

#[test]
fn extended_objects_require_a_full_personal_binding_and_fit_the_layout() {
    let mut disk = Sparse::default();
    let mut service = mount(&mut disk);
    let end = u64::from(volume_core::page::Layout::of(SMALL).unwrap().documents);
    let mut person = client(&mut service, &mut disk, 0, 1);
    assert_eq!(save(&mut person, 32, 0, 1), Ok(1));
    for outside in [end, (1 << 32) + 32, u64::MAX] {
        assert_eq!(person.stat(outside), Err((Status::Range, 0)));
        assert_eq!(save(&mut person, outside, 0, 1), Err(Status::Range));
    }
    for domain in 1..DOMAINS {
        let mut other = client(&mut service, &mut disk, domain, 1);
        assert_eq!(other.stat(32), Err((Status::Range, 0)));
    }
    let mut grant = Header::new(wire::GRANT, 1, EPOCH, 32);
    grant.revision = 1;
    let reply = service.handle(0, &wire::encode(&grant, &[]), &mut disk);
    assert_eq!(wire::header(&reply).status, Status::Range as i32);
    let create = service.open_create_only(0).unwrap();
    let stat = wire::encode(&Header::new(wire::STAT, 1, EPOCH, 32), &[]);
    for binding in [
        Binding::Object(0),
        Binding::CreateOnly(create),
        Binding::ReadOnly,
    ] {
        let reply = service.handle_bound(0, binding, &stat, &mut disk);
        assert_eq!(wire::header(&reply).status, Status::Range as i32);
        let reply = service.handle_for_bound(0, 7, binding, &upload::wrap(stat, 0), &mut disk);
        assert_eq!(wire::header(&reply).status, Status::Range as i32);
    }
    assert_eq!(
        read(&mut client(&mut service, &mut disk, 0, 1), 32, 1, 1),
        Ok(vec![32])
    );
}

#[test]
fn a_token_upload_to_the_last_personal_object_remains_bound_to_its_sender() {
    let mut disk = Sparse::default();
    let mut service = mount(&mut disk);
    let last = u64::from(volume_core::page::Layout::of(SMALL).unwrap().documents) - 1;
    let mut begin = Header::new(wire::BEGIN, 1, EPOCH, last);
    (begin.length, begin.name_length, begin.aux) = (4, 4, 3);
    let before = disk.changes;
    let early = service.handle_for(0, 7, &upload::encode(&begin, b"name", 0), &mut disk);
    let refused = upload::validate_reply(&begin, 0, &early, EPOCH).unwrap();
    assert_eq!(refused.status, Status::Range as i32);
    assert!(!service.holds_volume());
    assert_eq!(disk.changes, before);
    assert!(disk.pending.is_empty() && disk.durable.is_empty());

    // Formatting covers FIRST_NEW. Each save can add only the next record page.
    let per_page = u64::from(volume_core::page::RECORDS_PER_PAGE);
    let first = u64::from(volume_core::store::FIRST_NEW) / per_page + 1;
    let mut person = client(&mut service, &mut disk, 0, 2);
    for page in first..last / per_page {
        assert_eq!(save(&mut person, page * per_page, 0, 1), Ok(1));
    }

    let mut call = |sender, request: Header, data: &[u8], token| {
        let body = upload::encode(&request, data, token);
        let answer = service.handle_for(0, sender, &body, &mut disk);
        let reply = upload::validate_reply(&request, token, &answer, EPOCH).unwrap();
        (
            Status::from_code(i64::from(reply.status)),
            upload::token(&answer),
        )
    };
    let (status, token) = call(7, begin, b"name", 0);
    assert_eq!(status, Status::Ok);
    assert_ne!(token, 0);
    let mut append = Header::new(wire::APPEND, 1, EPOCH, last);
    append.length = 3;
    assert_eq!(call(8, append, b"bad", token).0, Status::Access);
    assert_eq!(call(7, append, b"end", token).0, Status::Ok);
    let mut commit = Header::new(wire::COMMIT, 1, EPOCH, last);
    commit.aux = 3;
    assert_eq!(call(7, commit, &[], token).0, Status::Ok);

    let mut disk = Sparse::of(disk.durable);
    let mut service = mount(&mut disk);
    let mut person = client(&mut service, &mut disk, 0, 1);
    assert_eq!(read(&mut person, last, 1, 3).unwrap(), b"end");
}

/// Room for later accounts (#1765): making a volume and saving in it leave it alone.
#[test]
fn the_room_for_later_accounts_stays_unused() {
    let mut disk = Sparse::default();
    let mut service = mount(&mut disk);
    for (domain, objects) in [(0, 0..60), (1, 8..16), (2, 16..24), (3, 24..32)] {
        let mut client = client(&mut service, &mut disk, domain, 1);
        for object in objects.filter(|object| domain != 0 || !(8..32).contains(object)) {
            for (revision, length) in [(0, 900), (1, MAX_LENGTH)] {
                let saved = save(&mut client, object, revision, length);
                // The larger ones go on until the domain is full.
                let full = revision == 1 && saved == Err(Status::Quota);
                assert!(full || saved == Ok(revision + 1), "{object}: {saved:?}");
            }
        }
    }
    let mut service = mount(&mut disk);
    save(&mut client(&mut service, &mut disk, 3, 900), 24, 2, 900).unwrap();
    assert!(disk.pending.is_empty());
    for block in RESERVED_BLOCKS.into_iter().flatten() {
        let first = DATA_START + block * CHUNK_SECTORS;
        let used = disk.durable.range(first..first + CHUNK_SECTORS).next();
        assert_eq!(used, None, "block {block} is reserved");
    }

    // Only init reaches the places of the key states.
    for object in KEY_STATES {
        for domain in [0, 2, 3] {
            let mut client = client(&mut service, &mut disk, domain, 900);
            assert_eq!(save(&mut client, object, 2, 5), Err(Status::Access));
        }
    }
}

/// Every write and flush is a place where the power can go; the volume then opens with the
/// state before or after, in the documents and in the domains of the root.
#[test]
fn a_power_cut_keeps_every_domain_whole() {
    let mut first = Sparse::default();
    let mut service = mount(&mut first);
    let documents = [(0, 0), (1, 8), (2, 16), (3, 24), (0, 32)];
    for (domain, object) in documents {
        save(
            &mut client(&mut service, &mut first, domain, 1),
            object,
            0,
            900,
        )
        .unwrap();
    }
    for (domain, object) in documents {
        for cut in 0.. {
            let mut disk = Sparse {
                cut: Some(cut),
                ..Sparse::of(first.durable.clone())
            };
            let mut service = Box::new(Service::new(EPOCH, Table::EMPTY, false));
            let mounted = service.mount_large(&mut disk, SMALL, VOLUME);
            let saved = mounted.is_ok()
                && save(
                    &mut client(&mut service, &mut disk, domain, 50),
                    object,
                    1,
                    1200,
                )
                .is_ok();
            for keep in [0, 1, 2, usize::MAX] {
                let image = disk.after(|index| index % 3 < keep, None);
                let mut disk = Sparse::of(image);
                let mut service = mount(&mut disk);
                for (other, id) in documents {
                    let mut client = client(&mut service, &mut disk, other, 90);
                    let stat = client.stat(id).unwrap();
                    assert!(!saved || id != object || stat.revision == 2);
                    assert!(stat.revision == 1 || id == object && stat.revision == 2);
                    let length = [900, 1200][stat.revision as usize - 1];
                    let data = read(&mut client, id, stat.revision, length).unwrap();
                    assert_eq!(data.len(), length);
                    for (at, byte) in data.into_iter().enumerate() {
                        assert_eq!(
                            byte,
                            (at / 7 + id as usize + stat.revision as usize - 1) as u8
                        );
                    }
                    save(&mut client, id, stat.revision, 30).unwrap();
                }
            }
            if saved {
                break;
            }
        }
    }
}

/// Capture the current free map so both copies can be rolled back after later saves.
fn snapshot_free_map(disk: &Sparse) -> impl FnOnce(&mut Sparse) {
    let mut store = Box::new(volume_core::store::Store::EMPTY);
    store.open(&mut disk.clone(), SMALL, true).unwrap();
    let page = store.layout().record_pages();
    let good = store.layout().sector(page, store.table().root.second(page));
    let old: Vec<_> = (good..good + 8)
        .map(|at| disk.durable.get(&at).copied().unwrap_or([0; SECTOR]))
        .collect();
    let places = [false, true].map(|second| store.layout().sector(page, second));
    move |disk| {
        for at in places {
            for (sector, bytes) in (at..).zip(&old) {
                disk.durable.insert(sector, *bytes);
            }
        }
    }
}

#[test]
fn a_stale_map_with_the_right_count_cannot_release_live_blocks() {
    let mut disk = Sparse::default();
    let mut service = mount(&mut disk);
    let mut person = client(&mut service, &mut disk, 0, 1);
    for revision in 0..3 {
        save(&mut person, 0, revision, 9000).unwrap();
    }
    let rollback = snapshot_free_map(&disk);
    let mut person = client(&mut service, &mut disk, 0, 10);
    // Revision four replaces revision one. Both maps still mark twelve blocks.
    assert_eq!(save(&mut person, 0, 3, 9000), Ok(4));
    // Move the free map out of the latest root's list of changes.
    save(&mut person, 7, 0, 0).unwrap();
    rollback(&mut disk);

    let mut reopened = mount(&mut disk);
    let mut person = client(&mut reopened, &mut disk, 0, 20);
    assert_eq!(save(&mut person, 1, 0, 9000), Ok(1));
    assert_three_versions(&mut person, 4);
}

fn assert_three_versions(person: &mut Client<impl Transport>, revision: u64) {
    for selector in 0..3 {
        let mut seen = 0;
        let result = person.read_version(0, revision, selector, 9000, |offset, bytes| {
            assert_eq!(offset, seen);
            for &byte in bytes {
                assert_eq!(
                    byte,
                    (seen / 7 + revision as usize - 1 - selector) as u8,
                    "slot {selector}, offset {seen}"
                );
                seen += 1;
            }
        });
        assert_eq!(result, Ok(9000), "slot {selector}");
        assert_eq!(seen, 9000);
    }
}

#[test]
fn an_unreadable_oldest_map_without_a_listed_bitmap_prevents_allocation() {
    let mut disk = Sparse::default();
    let mut service = mount(&mut disk);
    let mut person = client(&mut service, &mut disk, 0, 1);
    for revision in 0..3 {
        save(&mut person, 0, revision, 9000).unwrap();
    }
    save(&mut person, 7, 0, 0).unwrap();

    let mut store = Box::new(volume_core::store::Store::EMPTY);
    store.open(&mut disk, SMALL, true).unwrap();
    let layout = *store.layout();
    assert_eq!(store.table().root.listed(layout.record_pages()), None);
    let oldest = store.record(&mut disk, 0).unwrap().0.history[1];
    assert_eq!(oldest.revision, 1);
    let map = layout.block(oldest.top);
    let before = disk.durable.clone();
    disk.unreadable.insert(map);
    let mut reopened = mount(&mut disk);
    let mut person = client(&mut reopened, &mut disk, 0, 20);
    assert_eq!(save(&mut person, 1, 0, 9000), Err(Status::Access));
    let first = layout.block(0);
    assert!(disk.durable.range(first..).eq(before.range(first..)));
    assert!(disk.pending.iter().all(|(sector, _)| *sector < first));
    assert!(disk.unreadable.remove(&map));

    let mut restored = mount(&mut disk);
    assert_three_versions(&mut client(&mut restored, &mut disk, 0, 30), 3);
}

/// Two lost writes of one free map page: the save that finds out repairs the volume, and no
/// later save takes a block that is in use, also after a restart.
#[test]
fn a_free_map_that_disagrees_is_repaired_at_once() {
    let mut disk = Sparse::default();
    let mut service = mount(&mut disk);
    save(&mut client(&mut service, &mut disk, 0, 1), 7, 0, 0).unwrap();
    let rollback = snapshot_free_map(&disk);
    for revision in 0..3 {
        save(
            &mut client(&mut service, &mut disk, 0, 10 + revision),
            0,
            revision,
            9000,
        )
        .unwrap();
    }
    // The latest root no longer names this page in its list of changes.
    save(&mut client(&mut service, &mut disk, 0, 30), 7, 1, 0).unwrap();
    rollback(&mut disk);
    // Both old copies still pass the page checksum. A read-only open cannot
    // repair the map and must not advertise those twelve blocks as free.
    let mut reader = Box::new(Service::new(EPOCH, Table::EMPTY, true));
    let changes = disk.changes;
    assert_eq!(reader.mount_large(&mut disk, SMALL, VOLUME), Ok(false));
    assert_eq!(
        client(&mut reader, &mut disk, 0, 35).personal_space(),
        Err(Status::Io)
    );
    assert_eq!(disk.changes, changes);
    // A writable remount must repair the deficit before another allocation.
    let mut reopened = disk.clone();
    let mut repaired = mount(&mut reopened);
    let mut person = client(&mut repaired, &mut reopened, 0, 36);
    assert_eq!(
        person.personal_space().unwrap().used_bytes,
        12 * CHUNK as u64
    );
    assert_eq!(save(&mut person, 1, 0, 9000), Ok(1));
    assert_three_versions(&mut person, 3);

    // The original mount has not rescanned and must still refuse this save.
    let refused = save(&mut client(&mut service, &mut disk, 0, 40), 0, 3, 5000);
    assert_eq!(refused, Err(Status::Corrupt));
    for _ in 0..2 {
        let mut client = client(&mut service, &mut disk, 0, 50);
        let revision = client
            .stat(1)
            .map_or_else(|(_, revision)| revision, |stat| stat.revision);
        save(&mut client, 1, revision, 9000).unwrap();
        assert_eq!(read(&mut client, 0, 3, 9000).unwrap().len(), 9000);
        for slot in 1..3 {
            client.read_version(0, 3, slot, 9000, |_, _| {}).unwrap();
        }
        service = mount(&mut disk);
    }
}

/// While a page cannot be read at all, no domain may write a root: a repair needs this one.
#[test]
fn no_domain_writes_a_root_on_a_volume_that_needs_a_repair() {
    let mut disk = Sparse::default();
    let mut service = mount(&mut disk);
    save(&mut client(&mut service, &mut disk, 0, 1), 0, 0, 700).unwrap();
    save(&mut client(&mut service, &mut disk, 0, 5), 6, 0, 700).unwrap();
    let generation = service.table().generation;
    let mut store = Box::new(volume_core::store::Store::EMPTY);
    store.open(&mut disk.clone(), SMALL, true).unwrap();
    for second in [false, true] {
        disk.broken.insert(store.layout().sector(0, second));
    }
    store.open(&mut disk.clone(), SMALL, true).unwrap();
    assert_eq!(store.allocation(), None);
    let mut service = mount(&mut disk);
    for domain in 0..4 {
        let mut client = client(&mut service, &mut disk, domain, 20);
        let object = domain as u64 * 8 + 6;
        let revision = (domain == 0) as u64;
        assert_eq!(save(&mut client, object, revision, 10), Err(Status::Access));
    }
    assert_eq!(service.table().generation, generation);
    // The lost record is never shown as a place that is free.
    let mut client_ = client(&mut service, &mut disk, 0, 40);
    assert_eq!(client_.stat(0).err(), Some((Status::Io, 0)));
    assert_eq!(read(&mut client_, 6, 1, 700).unwrap().len(), 700);
    client_.shutdown(0).unwrap();
    // The drive reads again: everything is back.
    disk.broken.clear();
    let mut service = mount(&mut disk);
    let mut client = client(&mut service, &mut disk, 0, 60);
    assert_eq!(read(&mut client, 0, 1, 700).unwrap().len(), 700);
    save(&mut client, 0, 1, 10).unwrap();
}

#[test]
fn personal_space_reports_only_the_personal_pool_without_disk_access() {
    for quota in [false, true] {
        let open = |disk: &mut Sparse| {
            if !quota {
                return mount(disk);
            }
            let mut service = Box::new(Service::new(EPOCH, Table::EMPTY, false));
            service.mount_scoped(disk, VOLUME_SECTORS_V5).unwrap();
            service
        };
        let capacity = if quota {
            volume_core::quota(0) as u64
        } else {
            u64::from(volume_core::page::Layout::of(SMALL).unwrap().blocks)
        };
        let check = |service: &mut Service, disk: &mut Sparse, used: u64| {
            disk.last_read = None;
            let changes = disk.changes;
            let space = client(service, disk, 0, 10).personal_space().unwrap();
            assert_eq!(space.quota, quota);
            assert_eq!(space.capacity_bytes, capacity * CHUNK as u64);
            assert_eq!(space.used_bytes, used * CHUNK as u64);
            assert_eq!((disk.last_read, disk.changes), (None, changes));
        };
        let mut disk = Sparse::default();
        let mut service = open(&mut disk);
        check(&mut service, &mut disk, 0);
        save(&mut client(&mut service, &mut disk, 1, 1), 8, 0, 1).unwrap();
        save(&mut client(&mut service, &mut disk, 0, 20), 0, 0, CHUNK + 1).unwrap();
        let used = if quota { 2 } else { 3 };
        check(&mut service, &mut disk, used);
        let mut disk = Sparse::of(disk.durable);
        check(&mut open(&mut disk), &mut disk, used);
    }
}

#[test]
fn personal_space_requires_full_access_and_bounded_counts() {
    let mut disk = Sparse::default();
    let mut service = mount(&mut disk);
    save(&mut client(&mut service, &mut disk, 0, 1), 0, 0, 1).unwrap();
    service.grant(0, 0, 1, true).unwrap();
    let create = Binding::CreateOnly(service.open_create_only(0).unwrap());
    let mut h = Header::new(wire::SPACE, 20, EPOCH, 0);
    let req = wire::encode(&h, &[]);
    for binding in [Binding::Object(0), Binding::ReadOnly, create] {
        let reply = service.handle_bound(0, binding, &req, &mut disk);
        assert_eq!(reply, wire::error_reply(&h, EPOCH, Status::Access, 0));
    }
    let other = client(&mut service, &mut disk, 1, 1).personal_space();
    assert_eq!(other.err(), Some(Status::Access));
    let good = wire::header(&service.handle(0, &req, &mut disk));
    for (count, used, capacity) in [
        (1, good.aux + 1, good.aux),
        (1, 0, 0),
        (1, 0, u64::MAX),
        (0, 0, good.aux),
        (2, 0, good.aux),
    ] {
        let bad = Header {
            count,
            revision: used,
            aux: capacity,
            ..good
        };
        let reply = wire::encode(&bad, &[]);
        let result = volume_core::client::validate_reply(&h, &reply, EPOCH);
        assert_eq!(result, Err(Status::Protocol));
        assert_eq!(
            volume_core::client::Space::from_reply(&bad),
            Err(Status::Protocol)
        );
    }
    h.count = 1;
    let request = wire::encode(&h, &[]);
    let result = wire::validate_request(&request, EPOCH, 0);
    assert_eq!(result, Err(Status::Invalid));
    h = Header::new(wire::SPACE, 21, EPOCH, 8);
    assert!(wire::validate_request(&wire::encode(&h, &[]), EPOCH, 1).is_err());
}

#[test]
fn allocation_counts_only_committed_content_and_maps_including_history() {
    use volume_core::page::ENTRIES;
    use volume_core::store::{Edit, Store};

    let mut disk = Sparse::default();
    let mut store = Box::new(Store::EMPTY);
    assert_eq!(store.allocation(), None);
    store.create(&mut disk, SMALL, VOLUME).unwrap();
    let total = store.layout().blocks;

    // One byte beyond a full map needs another content block, a second map and a parent.
    let large = ENTRIES * CHUNK + 1;
    let blocks = ENTRIES as u32 + 1 + 3;
    for (revision, length, used) in [(0, large, 0), (1, 1, blocks)] {
        assert_eq!(store.allocation(), Some((used, total)));
        let mut upload = store
            .begin(&mut disk, &[], 32, revision, b"x", length as u64)
            .unwrap();
        store
            .append(&mut disk, &mut upload, &vec![1; length])
            .unwrap();
        assert_eq!(store.allocation(), Some((used, total)));
        assert_eq!(
            store.commit(&mut disk, &upload, revision + 1),
            Ok(revision + 1)
        );
    }
    assert_eq!(store.allocation(), Some((blocks + 2, total)));
    store.open(&mut disk, SMALL, false).unwrap();
    assert_eq!(store.allocation(), Some((blocks + 2, total)));
    assert_eq!(
        store.change(&mut disk, &[(32, 1, Edit::Purge)], 3),
        Err(Status::Stale)
    );
    assert_eq!(store.allocation(), Some((blocks + 2, total)));
    assert_eq!(store.change(&mut disk, &[(32, 2, Edit::Purge)], 4), Ok(3));
    assert_eq!(store.allocation(), Some((2, total)));
}

#[test]
fn an_app_leaves_room_for_files() {
    let mut disk = Sparse::default();
    let mut service = mount(&mut disk);
    let mut store = Box::new(volume_core::store::Store::EMPTY);
    save(&mut client(&mut service, &mut disk, 0, 1), 0, 0, 10).unwrap();
    // Take all space but one largest document and a bit.
    store.open(&mut disk, SMALL, false).unwrap();
    let begin = |store: &mut volume_core::store::Store, disk: &mut Sparse, document, length| {
        store
            .begin(disk, &[], document, 0, b"x", length)
            .map(|_| ())
    };
    let mut document = 32;
    let mut size = volume_core::store::ONE_COMMIT;
    while size >= CHUNK as u64 {
        if begin(
            &mut store,
            &mut disk,
            document,
            size + (MAX_LENGTH + 4 * CHUNK) as u64,
        )
        .is_err()
        {
            size /= 2;
            continue;
        }
        let mut upload = store
            .begin(&mut disk, &[], document, 0, b"x", size)
            .unwrap();
        store
            .append(&mut disk, &mut upload, &vec![1; size as usize])
            .unwrap();
        store.commit(&mut disk, &upload, 1).unwrap();
        document += 1;
    }
    let mut service = mount(&mut disk);
    service.grant(0, 0, 1, true).unwrap();
    let begin = |service: &mut Service, disk: &mut Sparse, binding, id, length: usize| {
        let mut header = wire::Header::new(wire::BEGIN, id, EPOCH, 0);
        (header.revision, header.aux, header.name_length) = (1, length as u64, 4);
        header.length = 4;
        let body = wire::encode(&header, b"name");
        wire::header(&service.handle_bound(0, binding, &body, disk)).status
    };
    let app = |service: &mut Service, disk: &mut Sparse, id, length| {
        begin(service, disk, Binding::Object(0), id, length)
    };
    assert_eq!(app(&mut service, &mut disk, 70, CHUNK), 0);
    assert_eq!(
        app(&mut service, &mut disk, 71, MAX_LENGTH),
        Status::Quota as i32
    );
    assert_eq!(
        begin(&mut service, &mut disk, Binding::Full, 72, MAX_LENGTH),
        0
    );
}

#[test]
fn something_else_on_the_range_is_refused_and_not_written() {
    let page = volume_core::page::Layout::of(SMALL)
        .unwrap()
        .sector(0, false);
    for sector in [300, page, SMALL - 1] {
        let mut disk = Sparse::default();
        disk.durable.insert(sector, [9; SECTOR]);
        let before = disk.durable.clone();
        let mut service = Box::new(Service::new(EPOCH, Table::EMPTY, false));
        assert_eq!(service.mount_large(&mut disk, SMALL, VOLUME), Ok(true));
        let refused = save(&mut client(&mut service, &mut disk, 0, 1), 0, 0, 10);
        assert_eq!(refused, Err(Status::Foreign));
        assert!(disk.durable == before && disk.pending.is_empty());
    }
    // Without a random number no volume is made.
    let mut disk = Sparse::default();
    let mut service = Box::new(Service::new(EPOCH, Table::EMPTY, false));
    assert_eq!(service.mount_large(&mut disk, SMALL, [0; 16]), Ok(false));
    let refused = save(&mut client(&mut service, &mut disk, 0, 1), 0, 0, 10);
    assert_eq!(refused, Err(Status::Invalid));
    assert!(disk.durable.is_empty() && disk.pending.is_empty());
}

/// Pages of a save that broke off lie above the root. A commit of another domain may not
/// lift the root over them.
#[test]
fn another_domain_does_not_make_a_failed_save_valid() {
    let mut first = Sparse::default();
    let mut service = mount(&mut first);
    save(&mut client(&mut service, &mut first, 0, 1), 0, 0, 900).unwrap();
    for number in 0.. {
        let mut disk = Sparse::of(first.durable.clone());
        let mut service = mount(&mut disk);
        disk.fail_change = Some(disk.changes + number);
        if save(&mut client(&mut service, &mut disk, 0, 10), 0, 1, 1200).is_ok() {
            assert!(number > 10, "{number}");
            break;
        }
        if service.uncertain() {
            continue;
        }
        save(&mut client(&mut service, &mut disk, 1, 20), 8, 0, 50).unwrap();
        let mut service = mount(&mut disk);
        let mut client = client(&mut service, &mut disk, 0, 30);
        assert_eq!(
            read(&mut client, 0, 1, 900).unwrap().len(),
            900,
            "change {number}"
        );
    }
}

/// The newest root cannot be read for a moment: the volume opens with the one before, and
/// nothing that only the newest one names is wiped.
#[test]
fn a_root_that_cannot_be_read_for_a_moment_costs_nothing() {
    let mut first = Sparse::default();
    let mut service = mount(&mut first);
    for (domain, revision) in [(2, 0), (2, 1), (0, 0), (0, 1), (1, 0), (2, 2)] {
        let object = domain as u64 * 8;
        save(
            &mut client(&mut service, &mut first, domain, 1 + revision),
            object,
            revision,
            900,
        )
        .unwrap();
    }
    let slot = Table::slot(service.table().generation);
    let mut refused = 0;
    for index in 0..66 {
        let mut disk = Sparse::of(first.durable.clone());
        disk.unreadable
            .insert(volume_core::table::address_v7(slot, index));
        let mut service = Box::new(Service::new(EPOCH, Table::EMPTY, false));
        service.mount_large(&mut disk, SMALL, VOLUME).unwrap();
        let saved = save(&mut client(&mut service, &mut disk, 2, 30), 16, 2, 10);
        refused += usize::from(saved == Err(Status::Access));
        disk.unreadable.clear();
        let mut service = mount(&mut disk);
        for (domain, revision) in [(0, 2), (1, 1), (2, 3)] {
            let mut client = client(&mut service, &mut disk, domain, 60);
            read(&mut client, domain as u64 * 8, revision, 900).unwrap();
        }
    }
    assert!(refused > 0);
}

/// Reads, or one write, that fail for a moment, at every place of an operation: the service never shows an
/// older state as the present one, and works on without a restart.
#[test]
fn a_moment_without_reads_never_shows_an_older_state() {
    let mut first = Sparse::default();
    let mut service = mount(&mut first);
    save(&mut client(&mut service, &mut first, 0, 1), 0, 0, 900).unwrap();
    let step = |client: &mut Client<One>, step: usize| match step {
        0 => save(client, 0, 1, 1200),
        1 => client.rename(0, 1, b"other"),
        2 => client.delete(0, 1).map_err(|(status, _)| status),
        _ => client.purge(0, 1).map_err(|(status, _)| status),
    };
    for operation in 0..4 {
        for more in [0, 1, 3, 7] {
            for number in 0.. {
                let mut disk = Sparse::of(first.durable.clone());
                let mut service = mount(&mut disk);
                if more == 0 {
                    disk.fail_change = Some(disk.changes + number);
                } else {
                    (disk.fail_read, disk.fail_more) = (Some(number), more);
                }
                let result = step(&mut client(&mut service, &mut disk, 0, 10), operation);
                let done = disk.fail_read.take().is_some() || disk.fail_change.take().is_some();
                disk.fail_more = 0;
                if service.uncertain() {
                    continue;
                }
                let mut again = client(&mut service, &mut disk, 0, 30);
                let seen = |result| match result {
                    Ok(volume_core::client::Stat { revision, .. }) => Some((Status::Ok, revision)),
                    Err((Status::Io, _)) => None,
                    Err((status, revision)) => Some((status, revision)),
                };
                let shown = seen(again.stat(0));
                if let (Some((_, revision)), Ok(new)) = (shown, result) {
                    assert_eq!(revision, new, "{operation} {more} {number}");
                }
                let real = {
                    let mut disk = Sparse::of(disk.durable.clone());
                    let mut service = mount(&mut disk);
                    let real = seen(client(&mut service, &mut disk, 0, 50).stat(0)).unwrap();
                    real
                };
                assert_eq!(shown, Some(real), "{operation} {more} {number}");
                let mut last = save(&mut client(&mut service, &mut disk, 0, 40), 0, real.1, 30);
                if last == Err(Status::Io) {
                    // The reset of the failed read came to light in this save. Once.
                    last = save(&mut client(&mut service, &mut disk, 0, 60), 0, real.1, 30);
                }
                assert!(
                    last.is_ok(),
                    "{operation} {more} {number} {result:?} {last:?}"
                );
                if done {
                    break;
                }
            }
        }
    }
}

/// The save counts, and the reads behind it fail once. The document may not stay out of the list.
#[test]
fn a_document_is_back_in_the_list_when_the_disk_reads_again() {
    let mut first = Sparse::default();
    let mut service = mount(&mut first);
    save(&mut client(&mut service, &mut first, 0, 1), 0, 0, 900).unwrap();
    for number in 0.. {
        let mut disk = Sparse::of(first.durable.clone());
        let mut service = mount(&mut disk);
        (disk.fail_read, disk.fail_more) = (Some(number), 7);
        let saved = save(&mut client(&mut service, &mut disk, 0, 10), 0, 1, 900);
        let done = disk.fail_read.take().is_some_and(|left| left > 0);
        disk.fail_more = 0;
        let mut person = client(&mut service, &mut disk, 0, 30);
        let mut found = [wire::ListEntry::EMPTY; PER_DOMAIN];
        let (count, _) = person.list(0, &mut found).unwrap();
        let revision = if saved.is_ok() { 2 } else { 1 };
        assert_eq!((count, found[0].revision), (1, revision), "read {number}");
        assert_eq!(person.stat(0).map(|stat| stat.revision), Ok(revision));
        if done {
            break;
        }
    }
}

/// Only the person changes the document, so a read that fails is never a conflict.
#[test]
fn a_failed_read_is_no_conflict() {
    let mut first = Sparse::default();
    let mut service = mount(&mut first);
    save(&mut client(&mut service, &mut first, 0, 1), 0, 0, 900).unwrap();
    for more in [1, 3] {
        for number in 0.. {
            let mut disk = Sparse::of(first.durable.clone());
            let mut service = mount(&mut disk);
            (disk.fail_read, disk.fail_more) = (Some(number), more);
            let saved = save(&mut client(&mut service, &mut disk, 0, 10), 0, 1, 900);
            assert!(
                matches!(saved, Ok(2) | Err(Status::Io | Status::Corrupt)),
                "read {number}: {saved:?}"
            );
            if disk.fail_read.is_some_and(|left| left > 0) {
                break;
            }
        }
    }
}

/// The power goes in a save, and the next start has one more failure while it cleans up.
#[test]
fn one_failed_write_of_a_repair_does_not_refuse_the_next_save() {
    let mut first = Sparse::default();
    let mut service = mount(&mut first);
    save(&mut client(&mut service, &mut first, 0, 1), 0, 0, 900).unwrap();
    // Into the second table copy that the save writes.
    let mut probe = Sparse::of(first.durable.clone());
    let mut again = mount(&mut probe);
    let before = probe.changes;
    save(&mut client(&mut again, &mut probe, 0, 10), 0, 1, 900).unwrap();
    let mut cut = Sparse::of(first.durable.clone());
    let mut service = mount(&mut cut);
    cut.cut = Some(cut.changes + probe.changes - before - 5);
    let lost = save(&mut client(&mut service, &mut cut, 0, 10), 0, 1, 900);
    assert_eq!(lost, Err(Status::Unknown));
    let image = cut.after(|_| true, None);
    for number in 0.. {
        let mut disk = Sparse::of(image.clone());
        disk.fail_change = Some(number);
        let mut service = mount(&mut disk);
        let done = disk.fail_change.take().is_some();
        if !service.uncertain() {
            let saved = save(&mut client(&mut service, &mut disk, 0, 30), 1, 0, 900);
            assert_eq!(saved, Ok(1), "change {number}");
        }
        if done {
            break;
        }
    }
}

/// Reads that fail for a moment at the start do not keep the volume read-only until a restart,
/// and the reset that they cause does not close what stayed readable.
#[test]
fn a_root_that_reads_again_makes_the_volume_writable_again() {
    let mut first = Sparse::default();
    let mut service = mount(&mut first);
    save(&mut client(&mut service, &mut first, 0, 1), 0, 0, 900).unwrap();
    save(&mut client(&mut service, &mut first, 0, 10), 0, 1, 900).unwrap();
    for case in 0..8 {
        let [newest, late, refused] = [1, 2, 4].map(|bit| case & bit != 0);
        let generation = service.table().generation - u64::from(!newest);
        let mut disk = Sparse::of(first.durable.clone());
        let sector = if late { 3 } else { 0 };
        disk.unreadable
            .insert(table::address_v7(Table::slot(generation), sector));
        let mut service = mount(&mut disk);
        if refused {
            let saved = save(&mut client(&mut service, &mut disk, 0, 20), 1, 0, 900);
            assert_eq!(saved, Err(Status::Access), "{case}");
        }
        disk.unreadable.clear();
        let mut person = client(&mut service, &mut disk, 0, 30);
        assert_eq!(save(&mut person, 1, 0, 900), Ok(1), "{case}");
        assert_eq!(person.stat(0).map(|stat| stat.revision), Ok(2), "{case}");
    }
}

/// A disk that reads but no longer flushes stays readable.
#[test]
fn a_root_that_reads_again_on_a_disk_that_cannot_flush_closes_nothing() {
    let mut first = Sparse::default();
    let mut service = mount(&mut first);
    save(&mut client(&mut service, &mut first, 0, 1), 0, 0, 900).unwrap();
    save(&mut client(&mut service, &mut first, 0, 10), 0, 1, 900).unwrap();
    let mut disk = Sparse::of(first.durable.clone());
    disk.unreadable.insert(table::address_v7(
        Table::slot(service.table().generation),
        3,
    ));
    let mut service = mount(&mut disk);
    disk.unreadable.clear();
    disk.fail_change = Some(disk.changes);
    let mut person = client(&mut service, &mut disk, 0, 30);
    assert!(save(&mut person, 1, 0, 900).is_err());
    assert!(person.stat(0).is_ok());
}

/// A page that never reads costs a list four sectors, not four for each of its documents.
#[test]
fn a_page_that_stays_bad_is_tried_once_for_each_list() {
    let mut first = Sparse::default();
    let mut service = mount(&mut first);
    for object in 0..5 {
        let mut person = client(&mut service, &mut first, 0, 1 + 10 * object);
        save(&mut person, object, 0, 900).unwrap();
    }
    let layout = volume_core::page::Layout::of(SMALL).unwrap();
    let mut disk = Sparse::of(first.durable.clone());
    disk.broken
        .extend([false, true].map(|copy| layout.sector(0, copy)));
    let mut service = mount(&mut disk);
    disk.failed_reads = 0;
    let mut found = [wire::ListEntry::EMPTY; PER_DOMAIN];
    let list = client(&mut service, &mut disk, 0, 100).list(0, &mut found);
    assert_eq!(list.map(|(count, _)| count), Ok(0));
    assert_eq!(disk.failed_reads, 4);
}

/// The repair behind a purge that failed takes over its page when reads fail there as well.
#[test]
fn a_purge_that_failed_removes_nothing() {
    let mut first = Sparse::default();
    let mut service = mount(&mut first);
    let mut person = client(&mut service, &mut first, 0, 1);
    save(&mut person, 0, 0, 900).unwrap();
    person.delete(0, 1).unwrap();
    for more in 4..7 {
        for number in 0.. {
            let mut disk = Sparse::of(first.durable.clone());
            let mut service = mount(&mut disk);
            (disk.fail_read, disk.fail_more) = (Some(number), more);
            let purged = client(&mut service, &mut disk, 0, 10).purge(0, 2);
            if disk.fail_read.is_some_and(|left| left > 0) {
                assert_eq!(purged, Ok(3));
                break;
            }
            if purged.is_ok() || purged == Err((Status::Unknown, 0)) {
                continue;
            }
            let mut disk = Sparse::of(disk.durable);
            let mut service = mount(&mut disk);
            let restored = client(&mut service, &mut disk, 0, 30).restore(0, 2, 1);
            assert_eq!(restored, Ok(3), "{purged:?}, read {number}, {more} more");
        }
    }
}

#[test]
fn a_collection_covers_extended_record_pages() {
    let mut disk = Sparse::default();
    let mut service = mount(&mut disk);
    let mut person = client(&mut service, &mut disk, 0, 1);
    let collection = person.collection(0, 1, 0, b"Work").unwrap();
    let [first, second] = [32, 35].map(|object| {
        let revision = save(&mut person, object, 0, 1).unwrap();
        person.meta(object, revision, 0, 0, 1).unwrap()
    });
    let busy = Err((Status::Busy, 0));
    assert_eq!(person.collection(0, 1, collection, b""), busy);

    let mut disk = Sparse::of(disk.durable);
    let mut service = mount(&mut disk);
    let mut person = client(&mut service, &mut disk, 0, 40);
    assert_eq!(person.collection(0, 1, collection, b""), busy);
    person.meta(32, first, 0, 0, 0).unwrap();
    assert_eq!(person.collection(0, 1, collection, b""), busy);
    person.meta(35, second, 0, 0, 0).unwrap();

    // Even an empty collection cannot be removed without checking the last page.
    let mut faulty = Sparse::of(disk.durable.clone());
    let mut reader = mount(&mut faulty);
    let layout = volume_core::page::Layout::of(SMALL).unwrap();
    let page = volume_core::page::record_at(35).0;
    for copy in [false, true] {
        faulty.unreadable.insert(layout.sector(page, copy));
    }
    let mut blocked = client(&mut reader, &mut faulty, 0, 60);
    assert!(blocked.collection(0, 1, collection, b"").is_err());
    let mut person = client(&mut service, &mut disk, 0, 60);
    assert_eq!(person.collection(0, 1, collection, b""), Ok(collection + 1));
}

/// A collection stays while a document that cannot be read may be in it.
#[test]
fn a_collection_stays_while_a_record_cannot_be_read() {
    let mut first = Sparse::default();
    let mut service = mount(&mut first);
    let mut setup = client(&mut service, &mut first, 0, 1);
    save(&mut setup, 0, 0, 90).unwrap();
    setup.collection(0, 1, 0, b"Work").unwrap();
    setup.meta(0, 1, 0, 0, 1).unwrap();
    for (number, forever) in (0..60).flat_map(|number| [(number, false), (number, true)]) {
        let mut disk = Sparse::of(first.durable.clone());
        let mut service = mount(&mut disk);
        (disk.fail_read, disk.fail_more) = (Some(number), if forever { usize::MAX } else { 5 });
        let _ = client(&mut service, &mut disk, 0, 10).rename(0, 2, b"other");
        let removed = client(&mut service, &mut disk, 0, 20).collection(0, 1, 1, b"");
        assert!(removed.is_err(), "{number} {forever}");
    }
}

/// One disk serves every domain: what a failed flush of one domain dropped may belong to
/// another. Its save then fails, or everything it saved can be read.
#[test]
fn a_failed_write_or_flush_of_one_domain_never_makes_another_lose_what_it_saved() {
    let commit = |service: &mut Service, disk: &mut Sparse, domain: usize, id| {
        let mut header = Header::new(wire::COMMIT, id, EPOCH, (domain * PER_DOMAIN) as u64);
        header.aux = SECTOR as u64;
        let reply = service.handle(domain, &wire::encode(&header, &[]), disk);
        Status::from_code(i64::from(wire::header(&reply).status))
    };
    let text = |domain: usize| move |_: usize, out: &mut [u8]| out.fill(b'a' + domain as u8);
    let mut ended = 0;
    for (waiting, failing) in (0..DOMAINS).flat_map(|a| (0..DOMAINS).map(move |b| (a, b))) {
        if waiting == failing {
            continue;
        }
        for number in 0.. {
            let mut disk = Sparse::default();
            let mut service = mount(&mut disk);
            save(&mut client(&mut service, &mut disk, 0, 1), 1, 0, 90).unwrap();
            let [first, second] = [waiting, failing].map(|domain| {
                client(&mut service, &mut disk, domain, 100)
                    .write_partial(
                        (domain * PER_DOMAIN) as u64,
                        0,
                        b"n",
                        SECTOR,
                        SECTOR,
                        text(domain),
                    )
                    .unwrap()
            });
            disk.fail_change = Some(disk.changes + number);
            commit(&mut service, &mut disk, failing, second);
            if disk.fail_change.is_some() {
                assert!(number > 1);
                break;
            }
            let saved = commit(&mut service, &mut disk, waiting, first);
            let object = (waiting * PER_DOMAIN) as u64;
            if saved == Status::Ok {
                let mut service = mount(&mut disk);
                let mut client = client(&mut service, &mut disk, waiting, 200);
                let content = read(&mut client, object, 1, SECTOR);
                assert_eq!(content, Ok(vec![b'a' + waiting as u8; SECTOR]));
            } else {
                ended += 1;
            }
        }
    }
    assert!(ended > 0);
}

/// A repair at the start overwrites the damaged root. The answer stays (#1862).
#[test]
fn a_damaged_newest_root_is_reported_and_an_older_one_is_not() {
    let mut disk = Sparse::default();
    let mut service = mount(&mut disk);
    for revision in 0..3 {
        save(
            &mut client(&mut service, &mut disk, 0, 1 + revision),
            0,
            revision,
            90,
        )
        .unwrap();
    }
    let newest = service.table().generation;
    let lost = |sectors: &[u64], unreadable: bool| {
        let mut disk = Sparse::of(disk.durable.clone());
        for sector in sectors {
            if unreadable {
                disk.broken.insert(*sector);
            } else {
                disk.durable.get_mut(sector).unwrap()[100] ^= 0x40;
            }
        }
        let mut service = mount(&mut disk);
        assert!(!service.uncertain(), "{sectors:?}");
        let answers: Vec<_> = (0..DOMAINS)
            .map(|domain| {
                client(&mut service, &mut disk, domain, 90)
                    .change_lost(domain)
                    .unwrap()
            })
            .collect();
        assert!(answers.iter().all(|answer| *answer == answers[0]));
        answers[0]
    };
    let copy = |generation| {
        let count = table::copy_sectors(service.table().format);
        (0..count).map(move |index| table::address_v7(Table::slot(generation), index))
    };
    assert!(!lost(&[], false));
    for unreadable in [false, true] {
        for sector in copy(newest) {
            assert!(lost(&[sector], unreadable), "{sector} {unreadable}");
        }
        for sector in copy(newest - 1) {
            assert!(!lost(&[sector], unreadable), "{sector} {unreadable}");
        }
    }
}

/// The mount caller owns its scratch. This disk records exact read requests and
/// keeps the existing scalar fallback/error ordering observable.
struct BlankScan {
    disk: Sparse,
    hint: usize,
    sectors: u64,
    runs: Vec<(u64, usize)>,
    scalar: Vec<u64>,
    fail_pairs: bool,
}
impl BlankScan {
    fn new(hint: usize, sectors: u64) -> Self {
        Self {
            disk: Sparse {
                refuse_writes: true,
                ..Sparse::default()
            },
            hint,
            sectors,
            runs: Vec::new(),
            scalar: Vec::new(),
            fail_pairs: false,
        }
    }
    fn occupy(&mut self, sector: u64, byte: usize) {
        let mut bytes = [0; SECTOR];
        bytes[byte] = 0x80;
        self.disk.durable.insert(sector, bytes);
    }
    fn open(&mut self) -> Result<(), Status> {
        let mut store = volume_core::store::Store::EMPTY;
        store.open(self, self.sectors, false)
    }
    fn bulk(&self) -> &[(u64, usize)] {
        let at = self
            .runs
            .iter()
            .rposition(|(first, _)| *first == volume_core::TABLE_SECTORS)
            .unwrap();
        &self.runs[at..]
    }
}
impl volume_core::Disk for BlankScan {
    fn read_batch_max(&self) -> usize {
        self.hint
    }
    fn read(&mut self, sector: u64, buffer: &mut [u8; SECTOR]) -> Result<(), Status> {
        assert!(
            sector < self.sectors,
            "scalar read outside the granted range"
        );
        self.scalar.push(sector);
        volume_core::Disk::read(&mut self.disk, sector, buffer)
    }
    fn read_run(&mut self, first: u64, buffer: &mut [u8]) -> Result<(), Status> {
        assert_eq!(buffer.len() % SECTOR, 0);
        assert!(
            first + (buffer.len() / SECTOR) as u64 <= self.sectors,
            "batch outside the granted range"
        );
        self.runs.push((first, buffer.len()));
        if self.fail_pairs && buffer.len() == 2 * CHUNK {
            return Err(Status::Io);
        }
        for (index, sector) in buffer.as_chunks_mut::<SECTOR>().0.iter_mut().enumerate() {
            volume_core::Disk::read(&mut self.disk, first + index as u64, sector)?;
        }
        Ok(())
    }
    fn write(&mut self, sector: u64, buffer: &[u8; SECTOR]) -> Result<(), Status> {
        volume_core::Disk::write(&mut self.disk, sector, buffer)
    }
    fn flush(&mut self) -> Result<(), Status> {
        volume_core::Disk::flush(&mut self.disk)
    }
}

#[test]
fn unmarked_large_scan_uses_only_owned_advertised_batches_and_covers_the_exact_tail() {
    for hint in [
        0,
        1,
        CHUNK - 1,
        CHUNK,
        CHUNK + SECTOR,
        2 * CHUNK,
        usize::MAX,
    ] {
        let mut disk = BlankScan::new(hint, SMALL + 3);
        assert_eq!(disk.open(), Err(Status::NotFound));
        let batch = if hint >= 2 * CHUNK { 2 * CHUNK } else { CHUNK };
        let mut next = volume_core::TABLE_SECTORS;
        for &(first, length) in disk.bulk() {
            assert_eq!(first, next);
            let expected = ((disk.sectors - next).min((batch / SECTOR) as u64) as usize) * SECTOR;
            assert_eq!(length, expected);
            next += (length / SECTOR) as u64;
        }
        assert_eq!(next, disk.sectors);
        assert!(
            disk.bulk().last().unwrap().1 < batch,
            "exercise a partial final batch"
        );
        assert!(disk.runs.iter().all(|(_, bytes)| *bytes <= 2 * CHUNK));
        assert_eq!(disk.disk.changes, 0);
    }
}

#[test]
fn public_four_kib_scratch_keeps_its_shape_on_an_eight_kib_disk() {
    let mut disk = BlankScan::new(2 * CHUNK, SMALL + 3);
    let mut table = Table::EMPTY;
    assert!(matches!(
        table::recover_or_unclaimed(&mut disk, &mut table, SMALL + 3, &mut [0; CHUNK]),
        Ok(table::Recovered::Mounted {
            initialized: false,
            ..
        })
    ));
    assert!(disk.runs.iter().all(|(_, bytes)| *bytes <= CHUNK));
    assert_eq!(disk.disk.changes, 0);
}

#[test]
fn unmarked_large_second_half_and_final_byte_remain_foreign_without_writes() {
    let anchor = volume_core::TABLE_SECTORS + 16 * 1024;
    for (sector, byte) in [
        (anchor + 8, 0),
        (anchor + 15, SECTOR - 1),
        (SMALL + 2, SECTOR - 1),
    ] {
        let mut disk = BlankScan::new(2 * CHUNK, SMALL + 3);
        disk.occupy(sector, byte);
        assert_eq!(disk.open(), Err(Status::Foreign), "{sector}:{byte}");
        assert_eq!(disk.disk.changes, 0);
    }
}

#[test]
fn unmarked_large_pair_error_keeps_scalar_foreign_before_io_precedence() {
    let anchor = volume_core::TABLE_SECTORS + 16 * 1024;
    let mut unreadable = BlankScan::new(2 * CHUNK, SMALL + 3);
    unreadable.disk.broken.insert(anchor + 9);
    assert_eq!(unreadable.open(), Err(Status::Io));
    assert!(unreadable.scalar.contains(&(anchor + 9)));
    assert_eq!(unreadable.disk.changes, 0);

    let mut foreign = BlankScan::new(2 * CHUNK, SMALL + 3);
    foreign.disk.broken.insert(anchor + 9);
    foreign.occupy(anchor + 2, 0);
    assert_eq!(foreign.open(), Err(Status::Foreign));
    assert!(
        !foreign.scalar.contains(&(anchor + 9)),
        "earlier content decides before the unread sector"
    );
    assert_eq!(foreign.disk.changes, 0);

    let mut transient = BlankScan::new(2 * CHUNK, SMALL + 3);
    transient.fail_pairs = true;
    assert_eq!(transient.open(), Err(Status::NotFound));
    assert!(transient.scalar.contains(&(anchor + 15)));
    let (first, bytes) = *transient.bulk().last().unwrap();
    assert_eq!(first + (bytes / SECTOR) as u64, transient.sectors);
    assert_eq!(transient.disk.changes, 0);
}

#[test]
fn unmarked_large_reopen_never_caches_an_earlier_blank_scan() {
    let mut disk = BlankScan::new(2 * CHUNK, SMALL + 3);
    let mut store = volume_core::store::Store::EMPTY;
    assert_eq!(
        store.open(&mut disk, SMALL + 3, false),
        Err(Status::NotFound)
    );
    let before = disk.bulk().to_vec();
    disk.runs.clear();
    assert_eq!(
        store.open(&mut disk, SMALL + 3, false),
        Err(Status::NotFound)
    );
    assert_eq!(disk.bulk(), before);
    disk.occupy(SMALL + 2, SECTOR - 1);
    assert_eq!(
        store.open(&mut disk, SMALL + 3, false),
        Err(Status::Foreign)
    );
    assert_eq!(disk.disk.changes, 0);
}
