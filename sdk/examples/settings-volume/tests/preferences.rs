#[path = "../src/preferences.rs"]
mod preferences;
use nieuw_os_settings_volume_example::VolumeMedia;
use preferences::*;
use volume_core::{
    client::{Client, Transport},
    service::Service,
    table::Table,
    wire, Disk, Status, SECTOR, SYSTEM_DOMAIN, VOLUME_SECTORS_V4,
};

struct Memory {
    sectors: Vec<[u8; SECTOR]>,
    writes: usize,
}
impl Disk for Memory {
    fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> Result<(), Status> {
        *out = *self.sectors.get(sector as usize).ok_or(Status::Range)?;
        Ok(())
    }
    fn write(&mut self, sector: u64, data: &[u8; SECTOR]) -> Result<(), Status> {
        *self.sectors.get_mut(sector as usize).ok_or(Status::Range)? = *data;
        self.writes += 1;
        Ok(())
    }
    fn flush(&mut self) -> Result<(), Status> {
        Ok(())
    }
}
struct Local {
    service: Service,
    disk: Memory,
    unknown_commit: bool,
    fail_read: bool,
    /// The answer about this object is lost.
    lost_stat: Option<(u64, Status)>,
}
impl Transport for Local {
    fn call(&mut self, request: &[u8; wire::SIZE]) -> Result<[u8; wire::SIZE], Status> {
        let op = wire::header(request).operation;
        if self.fail_read && op == wire::STAT {
            return Err(Status::Io);
        }
        if let Some((object, status)) = self.lost_stat {
            if op == wire::STAT && wire::header(request).object == object {
                return Err(status);
            }
        }
        let answer = self.service.handle(SYSTEM_DOMAIN, request, &mut self.disk);
        if op == wire::COMMIT && core::mem::take(&mut self.unknown_commit) {
            Err(Status::Unknown)
        } else {
            Ok(answer)
        }
    }
}
fn media() -> VolumeMedia<Local> {
    VolumeMedia::new(
        Client::new(
            Local {
                service: Service::new(7, Table::EMPTY, false),
                disk: Memory {
                    sectors: vec![[0; SECTOR]; VOLUME_SECTORS_V4 as usize],
                    writes: 0,
                },
                unknown_commit: false,
                fail_read: false,
                lost_stat: None,
            },
            7,
            1,
        ),
        SYSTEM_DOMAIN,
    )
}
fn req(op: Op, id: u64, expected: u64, total: usize, offset: usize, data: &[u8]) -> Request<'_> {
    Request {
        op,
        id,
        epoch: 2,
        expected,
        total,
        offset,
        data,
    }
}
fn bound(user: u64) -> Session {
    let mut s = Session::new();
    s.bind(Some((2, user)));
    s
}
fn save(
    s: &mut Session,
    m: &mut VolumeMedia<Local>,
    id: u64,
    expected: u64,
    data: &[u8],
) -> Result<Answer, Fault> {
    s.handle(
        &mut Volume(m),
        req(Op::Begin, id, expected, data.len(), 0, &[]),
        true,
    )?;
    for (i, part) in data.chunks(DATA).enumerate() {
        s.handle(
            &mut Volume(m),
            req(Op::Part, id, expected, data.len(), i * DATA, part),
            true,
        )?;
    }
    s.handle(
        &mut Volume(m),
        req(Op::Commit, id, expected, data.len(), data.len(), &[]),
        true,
    )
}
fn read(s: &mut Session, m: &mut VolumeMedia<Local>, id: u64) -> (u64, Vec<u8>) {
    let mut reply = s
        .handle(&mut Volume(m), req(Op::Read, id, 0, 0, 0, &[]), true)
        .unwrap();
    let mut value = reply.data[..reply.length].to_vec();
    while value.len() < reply.total {
        reply = s
            .handle(
                &mut Volume(m),
                req(Op::Read, id, reply.revision, reply.total, value.len(), &[]),
                true,
            )
            .unwrap();
        value.extend_from_slice(&reply.data[..reply.length]);
    }
    (reply.revision, value)
}
#[test]
fn full_fragmented_value_roundtrips_and_cold_mount_preserves_other_users_and_objects() {
    let mut m = media();
    m.client
        .write_reply(16, 0, b"canary", 3, |_, part| part.copy_from_slice(b"SET"))
        .unwrap();
    let unrelated = m.client.transport.service.table().entries[16];
    let mut a = bound(11);
    let mut b = bound(22);
    let value: Vec<_> = (0..480).map(|i| (i % 251) as u8).collect();
    assert_eq!(save(&mut a, &mut m, 1, 0, &value).unwrap().revision, 1);
    save(&mut b, &mut m, 1, 0, b"other").unwrap();
    assert_eq!(save(&mut a, &mut m, 2, 0, b"stale"), Err(Fault::Stale));
    let mut service = Service::new(7, Table::EMPTY, false);
    service.mount(&mut m.client.transport.disk).unwrap();
    m.client.transport.service = service;
    assert_eq!(read(&mut a, &mut m, 3), (1, value));
    assert_eq!(read(&mut b, &mut m, 2), (1, b"other".to_vec()));
    assert_eq!(m.client.transport.service.table().entries[16], unrelated);
}
#[test]
fn eight_users_fit_and_ninth_does_not_evict_or_write() {
    let mut m = media();
    for user in 1..=8 {
        save(&mut bound(user), &mut m, 1, 0, &[user as u8; MAX_VALUE]).unwrap();
    }
    let bytes = m.client.transport.disk.sectors.clone();
    assert_eq!(save(&mut bound(9), &mut m, 1, 0, b"no"), Err(Fault::Full));
    assert_eq!(m.client.transport.disk.sectors, bytes);
    for user in 1..=8 {
        assert_eq!(
            read(&mut bound(user), &mut m, 1),
            (1, vec![user as u8; MAX_VALUE])
        );
    }
}
#[test]
fn partial_or_queued_commit_after_lock_is_not_admitted() {
    let mut m = media();
    let mut s = bound(1);
    s.handle(&mut Volume(&mut m), req(Op::Begin, 1, 0, 3, 0, &[]), true)
        .unwrap();
    s.handle(&mut Volume(&mut m), req(Op::Part, 1, 0, 3, 0, b"old"), true)
        .unwrap();
    assert_eq!(m.client.transport.disk.writes, 0);
    s.bind(None);
    assert_eq!(
        s.handle(&mut Volume(&mut m), req(Op::Commit, 1, 0, 3, 3, &[]), true),
        Err(Fault::Unavailable)
    );
    s.bind(Some((4, 2)));
    assert_eq!(
        s.handle(&mut Volume(&mut m), req(Op::Commit, 1, 0, 3, 3, &[]), true),
        Err(Fault::Invalid)
    );
    assert_eq!(m.client.transport.disk.writes, 0);
}
#[test]
fn unknown_commit_is_once_and_readback_resolves_without_retry() {
    let mut m = media();
    let mut s = bound(1);
    m.client.transport.unknown_commit = true;
    assert_eq!(save(&mut s, &mut m, 1, 0, b"once"), Err(Fault::Unknown));
    let writes = m.client.transport.disk.writes;
    assert_eq!(
        s.handle(&mut Volume(&mut m), req(Op::Commit, 1, 0, 4, 4, &[]), true),
        Err(Fault::Invalid)
    );
    assert_eq!(save(&mut s, &mut m, 2, 0, b"retry"), Err(Fault::Unknown));
    assert_eq!(m.client.transport.disk.writes, writes);
    s.bind(None);
    s.bind(Some((2, 1)));
    assert_eq!(save(&mut s, &mut m, 1, 0, b"retry"), Err(Fault::Unknown));
    assert_eq!(read(&mut s, &mut m, 2), (1, b"once".to_vec()));
    assert_eq!(save(&mut s, &mut m, 3, 1, b"next").unwrap().revision, 2);
}
#[test]
fn uncertain_auth_or_settings_refuses_before_transport_and_preserves_no_partial() {
    let mut m = media();
    let mut s = bound(1);
    assert_eq!(
        s.handle(&mut Volume(&mut m), req(Op::Begin, 1, 0, 1, 0, &[]), false),
        Err(Fault::Busy)
    );
    assert_eq!(m.client.transport.disk.writes, 0);
    assert_eq!(
        s.handle(&mut Volume(&mut m), req(Op::Commit, 1, 0, 1, 1, &[]), true),
        Err(Fault::Invalid)
    );
}
#[test]
fn corrupt_or_unreadable_record_never_initializes() {
    let mut m = media();
    let mut s = bound(1);
    m.client
        .write_reply(21, 0, b"bad", RECORD, |_, part| part.fill(0))
        .unwrap();
    let before = m.client.transport.disk.sectors.clone();
    assert_eq!(save(&mut s, &mut m, 1, 0, b"no"), Err(Fault::Invalid));
    m.client.transport.fail_read = true;
    assert_eq!(save(&mut s, &mut m, 2, 0, b"no"), Err(Fault::Unavailable));
    assert_eq!(m.client.transport.disk.sectors, before);
}
#[test]
fn aggregate_validation_rejects_all_reserved_tail_duplicate_and_overflow_shapes() {
    let mut m = media();
    let mut bytes = [0; RECORD];
    Volume(&mut m).load(&mut bytes).unwrap();
    update(&mut bytes, 1, 0, b"x").unwrap();
    update(&mut bytes, 2, 0, b"y").unwrap();
    for at in [0, 4, 6, 8, 31, 32 + 18, 32 + 25, 32 + 2 * 504, 4095] {
        let mut bad = bytes;
        bad[at] ^= 0x80;
        assert!(validate(&bad).is_err(), "byte {at}");
    }
    let mut bad = bytes;
    bad[32 + 504..40 + 504].copy_from_slice(&1u64.to_le_bytes());
    assert_eq!(validate(&bad), Err(Fault::Invalid));
    let old = bytes;
    assert_eq!(update(&mut bytes, 1, 0, b"stale"), Err(Fault::Stale));
    assert_eq!(bytes, old);
    bytes[40..48].copy_from_slice(&u64::MAX.to_le_bytes());
    let old = bytes;
    assert_eq!(
        update(&mut bytes, 1, u64::MAX, b"overflow"),
        Err(Fault::Full)
    );
    assert_eq!(bytes, old);
}
#[test]
fn bad_offsets_wrong_binding_and_incomplete_commit_never_write() {
    let mut m = media();
    let mut s = bound(1);
    s.handle(&mut Volume(&mut m), req(Op::Begin, 1, 0, 3, 0, &[]), true)
        .unwrap();
    assert_eq!(
        s.handle(&mut Volume(&mut m), req(Op::Part, 1, 0, 3, 1, b"x"), true),
        Err(Fault::Invalid)
    );
    assert_eq!(
        s.handle(&mut Volume(&mut m), req(Op::Commit, 1, 0, 3, 3, &[]), true),
        Err(Fault::Invalid)
    );
    let mut wrong = req(Op::Read, 2, 0, 0, 0, &[]);
    wrong.epoch = 4;
    assert_eq!(
        s.handle(&mut Volume(&mut m), wrong, true),
        Err(Fault::Invalid)
    );
    assert_eq!(m.client.transport.disk.writes, 0);
}
#[test]
fn stored_empty_is_distinct_from_absent_and_oversize_is_rejected() {
    let mut m = media();
    let mut s = bound(1);
    assert_eq!(read(&mut s, &mut m, 1), (0, vec![]));
    save(&mut s, &mut m, 2, 0, &[]).unwrap();
    assert_eq!(read(&mut s, &mut m, 3), (1, vec![]));
    assert_eq!(save(&mut s, &mut m, 4, 1, &[0; 481]), Err(Fault::Invalid));
}
#[test]
fn auth_unknown_latch_survives_rebind_and_only_complete_same_side_read_settles() {
    use nieuw_os_settings_volume_example::{proto::REPLY, records as r};
    let write = r::Message {
        op: r::OP_WRITE,
        id: 1,
        epoch: 8,
        status: 0,
        side: 0,
        revision: 0,
        total: 1,
        offset: 0,
        data: b"x",
    };
    let unknown = r::Message {
        op: write.op | REPLY,
        status: r::UNCERTAIN,
        data: &[],
        ..write
    };
    let mut gate = AuthSettlement::default();
    gate.observe(&write.encode(), Some(&unknown.encode()));
    assert!(!gate.settled());
    gate.rebind();
    assert!(!gate.settled());
    let read = r::Message {
        op: r::OP_READ,
        id: 2,
        total: 0,
        data: &[],
        ..write
    };
    let pending = r::Message {
        op: read.op | REPLY,
        status: r::PENDING,
        ..read
    };
    gate.observe(&read.encode(), Some(&pending.encode()));
    assert!(!gate.settled());
    let damaged = r::Message {
        status: r::DAMAGED,
        ..pending
    };
    gate.observe(&read.encode(), Some(&damaged.encode()));
    assert!(!gate.settled());
    let other = r::Message { side: 1, ..read };
    let absent = r::Message {
        op: other.op | REPLY,
        ..other
    };
    gate.observe(&other.encode(), Some(&absent.encode()));
    assert!(!gate.settled());
    let first = r::Message {
        op: read.op | REPLY,
        total: 200,
        revision: 1,
        data: &[5; 192],
        ..read
    };
    gate.observe(&read.encode(), Some(&first.encode()));
    assert!(!gate.settled());
    let next = r::Message {
        offset: 192,
        total: 200,
        revision: 1,
        ..read
    };
    let last = r::Message {
        op: next.op | REPLY,
        data: &[5; 8],
        ..next
    };
    gate.rebind();
    gate.observe(&next.encode(), Some(&last.encode()));
    assert!(!gate.settled());
    gate.observe(&read.encode(), Some(&first.encode()));
    gate.observe(&next.encode(), Some(&last.encode()));
    assert!(gate.settled());
}
#[test]
fn quota_refusal_preserves_system_records_and_stale_peer_has_no_transport() {
    let mut m = media();
    for object in 16..=20 {
        m.client
            .write_reply(object, 0, b"canary", 1, |_, part| part.fill(object as u8))
            .unwrap();
    }
    m.client
        .write_reply(22, 0, b"occupied", 8192, |_, part| part.fill(7))
        .unwrap();
    let mut s = bound(1);
    save(&mut s, &mut m, 1, 0, b"first").unwrap();
    let bytes = m.client.transport.disk.sectors.clone();
    assert_eq!(save(&mut s, &mut m, 2, 1, b"no room"), Err(Fault::Full));
    assert_eq!(m.client.transport.disk.sectors, bytes);
    let mut wrong_domain = VolumeMedia::new(m.client, 0);
    assert_eq!(
        Volume(&mut wrong_domain).load(&mut [0; RECORD]),
        Err(Fault::Unavailable)
    );
}
#[test]
fn fresh_system_without_set1_can_create_preferences_without_initializing_settings() {
    use nieuw_os_settings_volume_example::proto;
    let mut service = proto::Service::new(media(), 99);
    assert!(service.generation().is_err());
    let ready = system_settled(service.media_mut(), false, true);
    assert!(ready);
    let mut s = bound(1);
    let m = service.media_mut();
    s.handle(&mut Volume(m), req(Op::Begin, 1, 0, 0, 0, &[]), ready)
        .unwrap();
    s.handle(&mut Volume(m), req(Op::Commit, 1, 0, 0, 0, &[]), ready)
        .unwrap();
    for object in [16, 17] {
        assert!(matches!(m.client.stat(object), Err((Status::NotFound, _))));
    }
    assert_eq!(read(&mut s, m, 2), (1, vec![]));
}
#[test]
fn the_gate_needs_an_answer_about_both_records_and_nothing_unsettled() {
    let mut m = media();
    assert!(!system_settled(&mut m, false, false));
    assert!(system_settled(&mut m, false, true));
    m.client.transport.fail_read = true;
    assert!(!system_settled(&mut m, false, true));
    assert_eq!(m.client.transport.disk.writes, 0);
    for object in [16, 17] {
        for status in [Status::Io, Status::Timeout, Status::Unknown] {
            let mut m = media();
            m.client.transport.lost_stat = Some((object, status));
            assert!(!system_settled(&mut m, false, true), "{object} {status:?}");
        }
    }
    // A lost answer to a write of SET1 stays unsettled, whatever the volume says later.
    use nieuw_os_settings_core::{SettingsMedia, SLOT_LEN};
    let mut m = media();
    m.client.transport.unknown_commit = true;
    assert!(m.write(0, &[9; SLOT_LEN]).is_err());
    assert!(m.client.stat(16).is_ok());
    assert!(!system_settled(&mut m, false, true));
    assert!(!system_settled(&mut m, true, true));
}

/// The pins of user 1 are saved, then both copies of SET1 are damaged. Issue #2262.
fn with_damaged_settings(
    damage: impl Fn(&mut VolumeMedia<Local>),
) -> nieuw_os_settings_volume_example::proto::Service<VolumeMedia<Local>> {
    use nieuw_os_settings_volume_example::proto;
    let mut service = proto::Service::new(media(), 99);
    for id in 1..=2 {
        let request = proto::Request {
            op: proto::OP_SET,
            id,
            epoch: 0,
            value: proto::defaults().to_word(),
        };
        service
            .handle(99, 0, proto::TAG, &request.encode())
            .unwrap();
    }
    assert_eq!(service.generation(), Ok(2));
    save(&mut bound(1), service.media_mut(), 1, 0, b"pins").unwrap();
    damage(service.media_mut());
    // The next start: the same disk, a new mount and a new service.
    let mut m = media();
    m.client.transport.disk.sectors = service.media_mut().client.transport.disk.sectors.clone();
    let transport = &mut m.client.transport;
    transport.service.mount(&mut transport.disk).unwrap();
    proto::Service::new(m, 99)
}
/// An intact object with a record that means nothing.
fn meaningless(m: &mut VolumeMedia<Local>) {
    for object in [16, 17] {
        let revision = m.client.stat(object).unwrap().revision;
        m.client
            .write_reply(object, revision, b"damaged", 96, |_, part| part.fill(9))
            .unwrap();
    }
}
/// The medium changed under the record, so the volume cannot read it back.
fn unreadable(m: &mut VolumeMedia<Local>) {
    let sectors = &mut m.client.transport.disk.sectors;
    let mut hits = 0;
    for sector in sectors.iter_mut() {
        if sector.starts_with(b"BOSSET01") {
            sector[40] ^= 1;
            hits += 1;
        }
    }
    assert_eq!(hits, 2);
}
#[test]
fn damaged_settings_do_not_keep_the_pins_busy() {
    for damage in [meaningless, unreadable] {
        let mut service = with_damaged_settings(damage);
        let ok = service.generation().is_ok();
        assert!(!ok);
        let m = service.media_mut();
        let settings: Vec<_> = [16, 17].map(|o| m.client.stat(o).unwrap().revision).into();
        let mut s = bound(1);
        for id in 1..=2 {
            let ready = system_settled(m, ok, true);
            let answer = s
                .handle(&mut Volume(m), req(Op::Read, id, 0, 0, 0, &[]), ready)
                .unwrap();
            assert_eq!(&answer.data[..answer.length], b"pins");
        }
        save(&mut s, m, 3, 1, b"other pins").unwrap();
        assert_eq!(read(&mut s, m, 4), (2, b"other pins".to_vec()));
        // The damaged settings are not touched, and what is unsettled still waits.
        assert_eq!(
            settings,
            [16, 17].map(|o| m.client.stat(o).unwrap().revision)
        );
        assert!(!system_settled(m, ok, false));
        m.client.transport.fail_read = true;
        assert!(!system_settled(m, ok, true));
    }
}
