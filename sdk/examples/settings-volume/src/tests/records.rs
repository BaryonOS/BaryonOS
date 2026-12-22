use super::*;
use crate::{proto::REPLY, records::*};

const AUTH: u64 = 42;
/// The size of a side with four records of the largest encoding.
const REAL: usize = 2395;
const STEPS: usize = REAL.div_ceil(DATA);

type Answer = (u64, u64, usize, Vec<u8>);

struct Host {
    records: Records,
    media: VolumeMedia<Local>,
}

impl Host {
    fn new() -> Self {
        Self {
            records: Records::new(AUTH),
            media: media(2),
        }
    }

    fn raw(&mut self, sender: u64, bytes: &[u8]) -> Option<[u8; SIZE]> {
        self.records.handle(&mut self.media, sender, 0, TAG, bytes)
    }

    fn send(&mut self, request: Message) -> Answer {
        let bytes = self.raw(AUTH, &request.encode()).unwrap();
        let reply = parse_reply(&bytes, &request).expect("an answer to this request");
        let data = reply.data.to_vec();
        (reply.status, reply.revision, reply.total, data)
    }

    /// Status and revision of the last message of a write.
    fn write(&mut self, side: usize, revision: u64, data: &[u8]) -> (u64, u64) {
        for request in parts(7, side, revision, data) {
            let (status, revision, ..) = self.send(request);
            if status != TAKEN {
                return (status, revision);
            }
        }
        unreachable!("the last part is answered with a result")
    }

    fn read(&mut self, side: usize) -> Result<(u64, Vec<u8>), u64> {
        let mut request = message(OP_READ, 8, side, 0, 0, 0, &[]);
        let mut all = Vec::new();
        loop {
            let (status, revision, total, data) = self.send(request);
            if status != DONE {
                return Err(status);
            }
            all.extend_from_slice(&data);
            if all.len() == total {
                return Ok((revision, all));
            }
            request = message(OP_READ, 8, side, revision, total, all.len(), &[]);
        }
    }

    fn delete(&mut self, side: usize, revision: u64) -> (u64, u64) {
        let (status, revision, ..) = self.send(message(OP_DELETE, 9, side, revision, 0, 0, &[]));
        (status, revision)
    }

    /// Power off, then a new volume service and a new settings service.
    fn restart(self) -> Self {
        let mut disk = self.media.client.transport.disk;
        disk.steps_left = usize::MAX;
        let mut host = Host::new();
        host.media.client.transport.service = Service::recover(EPOCH, false, &mut disk).unwrap();
        host.media.client.transport.disk = disk;
        host
    }

    fn lose(&mut self, lost: &[(u16, bool, Status)]) {
        self.media.client.transport.lost = lost.to_vec();
    }
}

fn message(
    op: u16,
    id: u64,
    side: usize,
    revision: u64,
    total: usize,
    offset: usize,
    data: &[u8],
) -> Message<'_> {
    Message {
        op,
        id,
        epoch: 3,
        status: 0,
        side,
        revision,
        total,
        offset,
        data,
    }
}

fn parts(id: u64, side: usize, revision: u64, data: &[u8]) -> Vec<Message<'_>> {
    data.chunks(DATA)
        .enumerate()
        .map(|(index, part)| message(OP_WRITE, id, side, revision, data.len(), index * DATA, part))
        .collect()
}

fn content(seed: u8, length: usize) -> Vec<u8> {
    (0..length)
        .map(|i| (i as u8).wrapping_mul(31) ^ seed)
        .collect()
}

#[test]
fn both_sides_are_written_read_and_deleted_beside_the_settings() {
    let mut host = Host::new();
    let mut store = SettingsStore::new();
    store.initialize(&mut host.media, first(0)).unwrap();
    assert_eq!(host.read(0), Ok((0, vec![])));
    for (step, length) in [1, DATA, DATA + 1, REAL, MAX].into_iter().enumerate() {
        let revision = step as u64;
        let (a, b) = (content(1, length), content(2, length));
        assert_eq!(host.write(0, revision, &a), (DONE, revision + 1));
        assert_eq!(host.write(1, revision, &b), (DONE, revision + 1));
        assert_eq!(host.read(0), Ok((revision + 1, a)));
        assert_eq!(host.read(1), Ok((revision + 1, b)));
    }
    assert_eq!(host.delete(0, 5), (DONE, 6));
    assert_eq!(host.read(0), Ok((6, vec![])));
    assert_eq!(host.delete(0, 6), (STALE, 6));
    // A deleted side is written again over the revision that a read reports.
    assert_eq!(host.write(0, 6, &content(3, REAL)), (DONE, 7));

    store.set(&mut host.media, second(0)).unwrap();
    let mut host = host.restart();
    assert_eq!(host.read(0), Ok((7, content(3, REAL))));
    assert_eq!(host.read(1), Ok((5, content(2, MAX))));
    assert_eq!(store.recover(&mut host.media), Ok(2));
    let table = host.media.client.transport.service.table();
    let used: Vec<usize> = (0..table.entries.len())
        .filter(|object| table.entries[*object].revision != 0)
        .collect();
    assert_eq!(used, [16, 17, 19, 20]);
}

#[test]
fn a_stale_revision_changes_nothing() {
    let mut host = Host::new();
    let old = content(1, REAL);
    assert_eq!(host.write(0, 0, &old), (DONE, 1));
    for stale in [0, 2, u64::MAX] {
        assert_eq!(host.write(0, stale, &content(2, REAL)), (STALE, stale));
        assert_eq!(host.delete(0, stale), (STALE, stale));
        assert_eq!(host.read(0), Ok((1, old.clone())));
    }
}

#[test]
fn a_cut_at_any_disk_step_leaves_the_old_side_and_a_whole_target() {
    let (old, before, new) = (content(1, REAL), content(2, REAL), content(3, REAL));
    for replaced in [false, true] {
        let mut outcomes = [0; 2];
        for steps in 0.. {
            let mut host = Host::new();
            assert_eq!(host.write(0, 0, &old), (DONE, 1));
            let target = if replaced {
                assert_eq!(host.write(1, 0, &before), (DONE, 1));
                (1, before.clone())
            } else {
                (0, vec![])
            };
            host.media.client.transport.disk.steps_left = steps;
            let (status, _) = host.write(1, target.0, &new);
            let whole = host.media.client.transport.disk.steps_left > 0;

            let mut host = host.restart();
            assert_eq!(host.read(0), Ok((1, old.clone())), "{steps}");
            let found = host.read(1).unwrap();
            let stored = found == (target.0 + 1, new.clone());
            assert!(stored || found == target, "{steps}");
            assert!(status == UNCERTAIN || stored == (status == DONE), "{steps}");
            outcomes[usize::from(stored)] += 1;
            if whole {
                assert_eq!(status, DONE);
                break;
            }
        }
        assert!(outcomes[0] > 5 && outcomes[1] > 1, "{outcomes:?}");
    }
}

#[test]
fn an_unconfirmed_write_or_delete_is_uncertain() {
    use wire::{ABORT, APPEND, BEGIN, COMMIT, DELETE, STAT};
    let (old, new) = (content(1, REAL), content(2, REAL));
    type Lost<'a> = &'a [(u16, bool, Status)];
    let cases: [(Lost, u64, bool); 10] = [
        (&[(COMMIT, true, Status::Unknown)], UNCERTAIN, true),
        (&[(COMMIT, false, Status::Unknown)], UNCERTAIN, false),
        // A COMMIT answer that is not valid; the upload to abort is gone.
        (&[(COMMIT, true, Status::Protocol)], UNCERTAIN, true),
        (&[(COMMIT, true, Status::Io)], UNCERTAIN, true),
        // A confirmed ABORT proves that nothing was stored.
        (&[(COMMIT, false, Status::Io)], FAILED, false),
        (
            &[(COMMIT, false, Status::Io), (ABORT, false, Status::Timeout)],
            UNCERTAIN,
            false,
        ),
        (
            &[(APPEND, false, Status::Io), (ABORT, true, Status::Unknown)],
            UNCERTAIN,
            false,
        ),
        (&[(APPEND, false, Status::Timeout)], FAILED, false),
        (&[(BEGIN, false, Status::Timeout)], FAILED, false),
        (&[(BEGIN, true, Status::Unknown)], UNCERTAIN, false),
    ];
    for (index, (lost, status, stored)) in cases.into_iter().enumerate() {
        let mut host = Host::new();
        assert_eq!(host.write(0, 0, &old), (DONE, 1));
        host.lose(lost);
        assert_eq!(host.write(0, 1, &new), (status, 1), "{index}");
        host.lose(&[]);
        let found = if stored { (2, &new) } else { (1, &old) };
        assert_eq!(host.read(0), Ok((found.0, found.1.clone())), "{index}");
        // The revision that was read is enough to go on.
        assert_eq!(host.write(0, found.0, &old), (DONE, found.0 + 1));
    }

    for (handled, revision, length) in [(true, 2, 0), (false, 1, REAL)] {
        let mut host = Host::new();
        assert_eq!(host.write(0, 0, &old), (DONE, 1));
        host.lose(&[(DELETE, handled, Status::Unknown)]);
        assert_eq!(host.delete(0, 1), (UNCERTAIN, 1));
        host.lose(&[(STAT, false, Status::Unknown)]);
        assert_eq!(host.read(0), Err(FAILED));
        host.lose(&[]);
        assert_eq!(host.read(0), Ok((revision, old[..length].to_vec())));
    }

    // The volume itself: a failed data flush is certain, a failed table flush
    // is not, and then it answers nothing until it has recovered the disk.
    for (flush, status) in [(1, FAILED), (2, UNCERTAIN)] {
        let mut host = Host::new();
        assert_eq!(host.write(0, 0, &old), (DONE, 1));
        host.media.client.transport.disk.fail_flush_in = flush;
        assert_eq!(host.write(1, 0, &new), (status, 0));
        let unread = host.read(0);
        assert_eq!(unread.is_err(), status == UNCERTAIN);
        assert_eq!(host.restart().read(0), Ok((1, old.clone())));
    }
}

#[test]
fn only_auth_is_served_and_others_do_not_disturb_its_write() {
    let mut host = Host::new();
    let (old, new) = (content(1, 9), content(2, REAL));
    assert_eq!(host.write(0, 0, &old), (DONE, 1));
    let before = host.media.client.transport.disk.sectors.clone();
    let requests = [
        message(OP_READ, 1, 0, 0, 0, 0, &[]),
        message(OP_WRITE, 1, 0, 1, 3, 0, &[1, 2, 3]),
        message(OP_DELETE, 1, 0, 1, 0, 0, &[]),
    ];
    let running = parts(7, 1, 0, &new);
    assert_eq!(host.send(running[0]).0, TAKEN);
    let mut dropped = 0;
    let mut refused = |host: &mut Host, sender, caps, tag, bytes: &[u8]| {
        let records = &mut host.records;
        assert!(records
            .handle(&mut host.media, sender, caps, tag, bytes)
            .is_none());
        dropped += 1;
        assert_eq!(records.dropped(), dropped);
    };
    for request in requests {
        let bytes = request.encode();
        refused(&mut host, AUTH + 1, 0, TAG, &bytes);
        refused(&mut host, 0, 0, TAG, &bytes);
        refused(&mut host, AUTH, 1, TAG, &bytes);
        refused(&mut host, AUTH, 0, crate::proto::TAG, &bytes);
        refused(&mut host, AUTH, 0, TAG, &bytes[..SIZE - 1]);
        // magic, version, op, status, side, data length, reserved, last byte
        for at in [0, 4, 7, 24, 31, 56, 57, 58, 63, SIZE - 1] {
            let mut bytes = bytes;
            bytes[at] ^= 0xC2;
            refused(&mut host, AUTH, 0, TAG, &bytes);
        }
    }
    let part = &new[..5];
    for request in [
        message(OP_READ, 1, 0, 1, 0, 0, &[]),
        message(OP_READ, 1, 0, 0, 9, 0, &[]),
        message(OP_READ, 1, 0, 1, 9, 9, &[]),
        message(OP_READ, 1, 0, 1, 9, 1, part),
        message(OP_WRITE, 1, 0, 1, 0, 0, &[]),
        message(OP_WRITE, 1, 0, 1, 9, 9, &[]),
        message(OP_WRITE, 1, 0, 1, 4, 0, part),
        message(OP_WRITE, 1, 0, 1, 9, 5, part),
        message(OP_WRITE, 1, 0, 1, 9, usize::MAX, part),
        message(OP_WRITE, 1, 0, 1, MAX + 1, 0, part),
        message(OP_DELETE, 1, 0, 1, 9, 0, &[]),
        message(OP_READ | REPLY, 1, 0, 0, 0, 0, &[]),
    ] {
        refused(&mut host, AUTH, 0, TAG, &request.encode());
    }
    assert!(host.media.client.transport.disk.sectors == before);

    // The write of AUTH that was already running goes on.
    for request in &running[1..STEPS - 1] {
        assert_eq!(host.send(*request).0, TAKEN);
    }
    assert_eq!(host.send(running[STEPS - 1]).0, DONE);
    assert_eq!(host.read(0), Ok((1, old)));
    assert_eq!(host.read(1), Ok((1, new)));

    // Without an AUTH process nobody is served, not even PID 0.
    host.records.set_auth(0);
    for sender in [0, AUTH] {
        assert!(host.raw(sender, &requests[0].encode()).is_none());
    }
}

#[test]
fn a_part_that_does_not_continue_the_write_ends_it() {
    let data = content(1, REAL);
    let all = parts(7, 0, 0, &data);
    let other = parts(8, 0, 0, &data);
    let overlap = message(OP_WRITE, 7, 0, 0, REAL, DATA - 1, &data[..DATA]);
    let gap = message(OP_WRITE, 7, 0, 0, REAL, DATA + 1, &data[..DATA]);
    let side = message(OP_WRITE, 7, 1, 0, REAL, DATA, &data[..DATA]);
    let revision = message(OP_WRITE, 7, 0, 1, REAL, DATA, &data[..DATA]);
    let total = message(OP_WRITE, 7, 0, 0, REAL + 1, DATA, &data[..DATA]);
    let read = message(OP_READ, 7, 0, 0, REAL, DATA, &[]);
    for wrong in [all[2], overlap, gap, other[1], side, revision, total, read] {
        let mut host = Host::new();
        assert_eq!(host.send(all[0]).0, TAKEN);
        assert_eq!(host.send(wrong).0, REJECTED);
        // The rest of the write no longer has a beginning.
        for part in &all[1..] {
            assert_eq!(host.send(*part).0, REJECTED);
        }
        assert_eq!(host.read(0), Ok((0, vec![])));
        assert_eq!(host.write(0, 0, &data), (DONE, 1));
        // One part too many.
        assert_eq!(host.send(all[STEPS - 1]).0, REJECTED);
        assert_eq!(host.read(0), Ok((1, data.clone())));
    }
}

#[test]
fn an_unfinished_write_is_dropped() {
    let data = content(1, REAL);
    let all = parts(7, 0, 0, &data);
    type Drop = (&'static str, fn(&mut Host));
    let drops: [Drop; 6] = [
        ("read", |host| assert_eq!(host.read(1), Ok((0, vec![])))),
        ("delete", |host| assert_eq!(host.delete(1, 0), (STALE, 0))),
        ("write", |host| {
            assert_eq!(host.write(1, 0, &[1]), (DONE, 1));
        }),
        ("start over", |host| {
            let bytes = [9; DATA];
            let part = message(OP_WRITE, 7, 0, 0, REAL - 1, 0, &bytes);
            assert_eq!(host.send(part).0, TAKEN);
        }),
        ("sender ended", |host| host.records.set_auth(AUTH)),
        ("turns", |host| {
            for _ in 0..TURNS {
                host.records.turn();
            }
        }),
    ];
    for (label, drop) in drops {
        for taken in [1, STEPS - 1] {
            let mut host = Host::new();
            for part in &all[..taken] {
                assert_eq!(host.send(*part).0, TAKEN);
            }
            drop(&mut host);
            assert_eq!(host.send(all[taken]).0, REJECTED, "{label}");
            assert_eq!(host.read(0), Ok((0, vec![])), "{label}");
        }
    }
    // One turn less is still in time.
    let mut host = Host::new();
    for part in &all[..STEPS - 1] {
        assert_eq!(host.send(*part).0, TAKEN);
    }
    for _ in 1..TURNS {
        host.records.turn();
    }
    assert_eq!(host.send(all[STEPS - 1]).0, DONE);
}

#[test]
fn a_side_that_cannot_be_read_is_not_an_empty_side() {
    let mut host = Host::new();
    let long = content(1, MAX + 1);
    host.media
        .client
        .write(19, 0, b"sign-in-a", long.len(), |offset, part| {
            part.copy_from_slice(&long[offset..offset + part.len()]);
        })
        .unwrap();
    assert_eq!(host.read(0), Err(FAILED));

    // Object 3 of another domain can be a document of the user.
    host.media = media(0);
    assert_eq!(host.read(0), Err(FAILED));
    assert_eq!(host.write(0, 0, &[1]), (FAILED, 0));
    assert_eq!(host.delete(0, 0), (FAILED, 0));
    let table = host.media.client.transport.service.table();
    assert!(table.entries.iter().all(|entry| entry.revision == 0));
}
