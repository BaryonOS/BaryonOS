//! Host rehearsal of `dest-export` and `dest-restore` (S09-DESTINATION-SERVICE.md 4.3,
//! 7): the dialog formats and binds lane 1, the portal uploads a real v1
//! archive with CREATE, APPEND and SEAL, and SEAL runs the production
//! verifier. Real destination core on a RAM disk; no kernel, no QEMU.
#![cfg(feature = "test-dest-id")]

use destination_core::{
    archive_verifier::ScratchVerifier,
    device::{Broker, Request},
    service::{Env, Facility, Meta, Service},
    wire::{self, SIZE},
    Status, SECTOR,
};
use destination_native::{
    dialog::Script,
    export::{bind, bound, Lane, Upload, GENERATION, LANE},
    restore::{self, Error, VerifyError},
    TestId,
};
use volume_core::{
    archive::{self, Sink},
    client::{Client, Transport},
    service::{Binding, Service as Volume},
    table::Table,
    wire as vwire, Disk, MAX_LENGTH, SECTOR as VSECTOR, VOLUME_SECTORS,
};

const SCOPE: u64 = 2040;
const PORTAL: u64 = 7;
const DIALOG: u64 = 6;
const EPOCH: u64 = 4;

#[derive(Default)]
struct RamDisk {
    sectors: Vec<[u8; SECTOR]>,
    pending: Option<(bool, u64, [u8; SECTOR])>,
    /// Writes and flushes in order: `Some(sector)` a write, `None` a flush.
    log: Vec<Option<u64>>,
}

impl Broker for RamDisk {
    fn submit(&mut self, request: Request<'_>) -> i64 {
        self.pending = Some(match request {
            Request::Read(sector) => (false, sector, [0; SECTOR]),
            Request::Write(sector, bytes) => (true, sector, *bytes),
            Request::Flush => (true, u64::MAX, [0; SECTOR]),
        });
        0
    }
    fn poll(&mut self, buffer: &mut [u8; SECTOR]) -> i64 {
        match self.pending.take() {
            Some((false, sector, _)) => *buffer = self.sectors[sector as usize],
            Some((true, u64::MAX, _)) => self.log.push(None),
            Some((true, sector, bytes)) => {
                self.sectors[sector as usize] = bytes;
                self.log.push(Some(sector));
            }
            None => return -1,
        }
        0
    }
    fn now(&mut self) -> u64 {
        0
    }
}

struct LiveFacility;
impl Facility for LiveFacility {
    fn probe(&mut self) -> Result<(), i32> {
        Ok(())
    }
}

/// One destination service with its disk and verifier scratch.
struct Harness {
    service: Service,
    disk: RamDisk,
    scratch: Box<[u8; MAX_LENGTH]>,
    calls: Vec<(u16, u64, u64)>,
    timeout_on: Option<u16>,
}

impl Harness {
    fn new() -> Self {
        let mut disk = RamDisk {
            sectors: vec![[0; SECTOR]; SCOPE as usize],
            ..RamDisk::default()
        };
        Self {
            service: Service::boot(SCOPE, PORTAL, &mut disk),
            disk,
            scratch: Box::new([0; MAX_LENGTH]),
            calls: Vec::new(),
            timeout_on: None,
        }
    }

    fn handle(&mut self, lane: usize, sender: u64, body: &[u8; SIZE]) -> Option<[u8; SIZE]> {
        let meta = Meta {
            lane,
            sender_pid: sender,
            cap_count: 0,
        };
        let mut env = Env {
            broker: &mut self.disk,
            verifier: &mut ScratchVerifier(&mut self.scratch),
            entropy: &mut TestId,
            facility: &mut LiveFacility,
        };
        self.service.handle(meta, body, &mut env).reply
    }

    /// The dialog's part: INFO, FORMAT, INFO, then BIND of lane 1.
    fn dialog(&mut self) {
        let mut script = Script::new(SCOPE);
        while let Some(request) = script.request() {
            let reply = self.handle(wire::CONTROL, DIALOG, &request).unwrap();
            script.reply(&reply).unwrap();
        }
        let request = bind(4, LANE, GENERATION);
        let reply = self.handle(wire::CONTROL, DIALOG, &request).unwrap();
        bound(&reply, 4).unwrap();
    }
}

/// The portal's lane: a missing reply (2.2 reply suppression) is `Protocol`.
struct Portal<'a> {
    harness: &'a mut Harness,
    sender: u64,
}
impl Lane for Portal<'_> {
    fn call(&mut self, request: &[u8; SIZE]) -> Result<[u8; SIZE], Status> {
        let h = wire::header(request);
        self.harness
            .calls
            .push((h.operation, h.request_id, h.entry));
        if self.harness.timeout_on == Some(h.operation) {
            return Err(Status::Timeout);
        }
        self.harness
            .handle(LANE as usize, self.sender, request)
            .ok_or(Status::Protocol)
    }
}

struct Mem(Vec<[u8; VSECTOR]>);
impl Disk for Mem {
    fn read(&mut self, sector: u64, buffer: &mut [u8; VSECTOR]) -> Result<(), volume_core::Status> {
        *buffer = self.0[sector as usize];
        Ok(())
    }
    fn write(&mut self, sector: u64, buffer: &[u8; VSECTOR]) -> Result<(), volume_core::Status> {
        self.0[sector as usize] = *buffer;
        Ok(())
    }
    fn flush(&mut self) -> Result<(), volume_core::Status> {
        Ok(())
    }
}

struct Local<'a> {
    service: &'a mut Volume,
    disk: &'a mut Mem,
}
impl Transport for Local<'_> {
    fn call(
        &mut self,
        request: &[u8; vwire::SIZE],
    ) -> Result<[u8; vwire::SIZE], volume_core::Status> {
        Ok(self.service.handle(0, request, self.disk))
    }
}

struct Bytes(Vec<u8>);
impl Sink for Bytes {
    fn put(&mut self, bytes: &[u8]) -> Result<(), volume_core::Status> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

/// A real multi-sector v1 archive of domain 0 from the host volume service.
fn real_archive() -> Vec<u8> {
    let mut disk = Mem(vec![[0; VSECTOR]; VOLUME_SECTORS as usize]);
    let mut volume = Volume::new(EPOCH, Table::EMPTY, false);
    let mut c = Client::new(
        Local {
            service: &mut volume,
            disk: &mut disk,
        },
        EPOCH,
        100,
    );
    c.collection(0, 1, 0, b"Werk").unwrap();
    c.write(0, 0, b"Notes", 300, |at, b| b.fill(at as u8))
        .unwrap();
    c.write(1, 0, b"Plan", 3000, |at, b| b.fill((at / 7) as u8))
        .unwrap();
    let mut out = Bytes(Vec::new());
    archive::export(&mut c, 0, &mut out).unwrap();
    out.0
}

/// Upload `bytes` in uneven pieces, as `archive::export` hands them over.
fn upload(harness: &mut Harness, sender: u64, bytes: &[u8]) -> Result<u64, Status> {
    let mut upload = Upload::create(Portal { harness, sender }, GENERATION, b"dest-export")?;
    for piece in bytes.chunks(77) {
        upload.put(piece)?;
    }
    let sealed = upload.seal()?;
    assert_eq!(sealed.length, bytes.len() as u64);
    assert_eq!(
        sealed.trailer,
        u64::from_le_bytes(bytes[bytes.len() - 8..].try_into().unwrap())
    );
    Ok(sealed.entry)
}

#[test]
fn export_seals_a_real_archive_in_the_commit_order() {
    let archive = real_archive();
    let mut h = Harness::new();
    h.dialog();
    h.disk.log.clear();
    let entry = upload(&mut h, PORTAL, &archive).unwrap();
    assert_eq!(entry, h.service.catalog().records[0].id);
    let catalog = *h.service.catalog();
    let sectors = archive.len().div_ceil(SECTOR) as u64;
    assert_eq!((catalog.count, catalog.sequence), (1, 2));
    assert_eq!(catalog.next_free, 16 + sectors);
    // Extent bytes, then zero padding of the last sector.
    let stored: Vec<u8> = h.disk.sectors[16..(16 + sectors) as usize].concat();
    assert_eq!(&stored[..archive.len()], &archive[..]);
    assert!(stored[archive.len()..].iter().all(|b| *b == 0));
    // 2.7: data sectors in order, barrier 1, target copy, barrier 2, other
    // copy, barrier 3. After FORMAT both copies hold sequence 1; the target
    // is the copy the selection names.
    let data: Vec<_> = (16..16 + sectors).map(Some).collect();
    let (first, second) = (
        h.disk.log[sectors as usize + 1],
        h.disk.log[sectors as usize + 6],
    );
    let target = if first == Some(0) { 0 } else { 4 };
    let copy = |at: u64| (at..at + 4).map(Some).collect::<Vec<_>>();
    assert_eq!(
        h.disk.log,
        [
            data,
            vec![None],
            copy(target),
            vec![None],
            copy(4 - target),
            vec![None]
        ]
        .concat(),
        "{first:?} {second:?}"
    );
}

#[test]
fn seal_refuses_bytes_that_are_not_a_valid_archive() {
    // Kills an accept-all verifier: the content digest of every appended byte
    // matches, but the trailer FNV no longer covers the archive.
    let mut archive = real_archive();
    archive[100] ^= 1;
    let mut h = Harness::new();
    h.dialog();
    assert_eq!(upload(&mut h, PORTAL, &archive), Err(Status::Corrupt));
    let catalog = h.service.catalog();
    assert_eq!((catalog.count, catalog.sequence), (0, 1));
}

#[test]
fn another_sender_on_the_bound_lane_gets_no_reply() {
    let archive = real_archive();
    let mut h = Harness::new();
    h.dialog();
    assert_eq!(upload(&mut h, PORTAL + 1, &archive), Err(Status::Protocol));
    assert_eq!(h.service.catalog().count, 0);
    // The portal itself still uploads afterwards.
    upload(&mut h, PORTAL, &archive).unwrap();
}

#[test]
fn an_unbound_lane_refuses_create() {
    let mut h = Harness::new();
    let mut script = Script::new(SCOPE);
    while let Some(request) = script.request() {
        let reply = h.handle(wire::CONTROL, DIALOG, &request).unwrap();
        script.reply(&reply).unwrap();
    }
    let result = Upload::create(
        Portal {
            harness: &mut h,
            sender: PORTAL,
        },
        GENERATION,
        b"dest-export",
    );
    assert_eq!(result.err(), Some(Status::Access));
}

#[test]
fn a_reply_echo_mismatch_latches_the_upload() {
    struct Bad<'a>(Portal<'a>);
    impl Lane for Bad<'_> {
        fn call(&mut self, request: &[u8; SIZE]) -> Result<[u8; SIZE], Status> {
            let mut reply = self.0.call(request)?;
            if wire::header(&reply).operation == wire::APPEND {
                reply[8] ^= 1; // request ID
            }
            Ok(reply)
        }
    }
    let mut h = Harness::new();
    h.dialog();
    let portal = Portal {
        harness: &mut h,
        sender: PORTAL,
    };
    let mut upload = Upload::create(Bad(portal), GENERATION, b"dest-export").unwrap();
    assert_eq!(upload.put(&[1; 200]), Err(Status::Protocol));
    assert_eq!(upload.put(&[1; 200]), Err(Status::Protocol));
}

#[test]
fn a_label_longer_than_one_request_is_refused_before_encoding() {
    struct Unreached;
    impl Lane for Unreached {
        fn call(&mut self, _: &[u8; SIZE]) -> Result<[u8; SIZE], Status> {
            panic!("an over-long label reached the lane");
        }
    }
    let label = [b'a'; wire::DATA + 1];
    let result = Upload::create(Unreached, GENERATION, &label);
    assert_eq!(result.err(), Some(Status::Invalid));
}

#[test]
fn a_label_of_exactly_one_request_is_encoded() {
    // The boundary of the test above: `wire::DATA` bytes are sent whole.
    struct Echo;
    impl Lane for Echo {
        fn call(&mut self, request: &[u8; SIZE]) -> Result<[u8; SIZE], Status> {
            let mut header = wire::header(request);
            assert_eq!(
                (header.length, header.name_length),
                (wire::DATA as u32, wire::DATA as u32)
            );
            assert_eq!(request[SIZE - wire::DATA..], [b'a'; wire::DATA]);
            header.entry = 1;
            header.length = 0;
            header.name_length = 0;
            Ok(wire::encode(&header, &[]))
        }
    }
    let label = [b'a'; wire::DATA];
    let upload = Upload::create(Echo, GENERATION, &label).unwrap();
    assert_eq!(upload.entry(), 1);
}

const GRANT: u64 = 9;
const ENTRY: u64 = 2;

/// Two exports on successive boots, then a fresh mount for entry 2.
fn two_exports() -> (Harness, Vec<u8>) {
    let bytes = real_archive();
    let mut h = Harness::new();
    h.dialog();
    assert_eq!(upload(&mut h, PORTAL, &bytes), Ok(1));
    h.service = Service::boot(SCOPE, PORTAL, &mut h.disk);
    let reply = h
        .handle(wire::CONTROL, DIALOG, &bind(1, LANE, GENERATION))
        .unwrap();
    bound(&reply, 1).unwrap();
    assert_eq!(upload(&mut h, PORTAL, &bytes), Ok(ENTRY));
    h.service = Service::boot(SCOPE, PORTAL, &mut h.disk);
    (h, bytes)
}

fn restore_fixture() -> (Harness, Vec<u8>) {
    let (mut h, bytes) = two_exports();
    let request = restore::bind(1, LANE, GRANT, ENTRY);
    let reply = h.handle(wire::CONTROL, DIALOG, &request).unwrap();
    restore::bound(&reply, 1, ENTRY).unwrap();
    assert_eq!(restore::bound(&reply, 1, 1), Err(Status::Protocol));
    (h, bytes)
}

struct Target<'a> {
    local: Local<'a>,
    binding: u32,
    revoke_second: bool,
}

impl Transport for Target<'_> {
    fn call(
        &mut self,
        request: &[u8; vwire::SIZE],
    ) -> Result<[u8; vwire::SIZE], volume_core::Status> {
        let header = vwire::header(request);
        if self.revoke_second && header.operation == vwire::BEGIN && header.object == 1 {
            self.local.service.end_binding(self.binding);
        }
        Ok(self.local.service.handle_bound(
            0,
            Binding::CreateOnly(self.binding),
            request,
            self.local.disk,
        ))
    }
}

#[test]
fn restore_uses_the_selected_entry_and_preserves_partial_reports_on_revocation() {
    for revoke_second in [false, true] {
        let (mut h, archive) = restore_fixture();
        h.disk.sectors[16][0] ^= 1; // The first entry is unusable.
        let mut disk = Mem(vec![[0; VSECTOR]; VOLUME_SECTORS as usize]);
        let mut service = Volume::new(EPOCH, Table::EMPTY, false);
        let binding = service.open_create_only(0).unwrap();
        let mut client = Client::new(
            Target {
                local: Local {
                    service: &mut service,
                    disk: &mut disk,
                },
                binding,
                revoke_second,
            },
            EPOCH,
            1,
        );
        let mut bytes = vec![0; archive.len()];
        let result = restore::restore(
            &mut Portal {
                harness: &mut h,
                sender: PORTAL,
            },
            GRANT,
            ENTRY,
            &mut bytes,
            &mut [0; MAX_LENGTH],
            &mut client,
            0,
        );
        assert_eq!(bytes, archive);
        if revoke_second {
            assert_eq!(
                result,
                Err(Error::Restore(
                    volume_core::Status::Access,
                    archive::Report {
                        restored: 1,
                        ..Default::default()
                    }
                ))
            );
        } else {
            assert_eq!(
                result.unwrap(),
                archive::Report {
                    restored: 3,
                    ..Default::default()
                }
            );
            let stat = client.stat(1).unwrap();
            let mut restored = vec![0; stat.length];
            client
                .read(1, stat.revision, stat.length, |offset, data| {
                    restored[offset..offset + data.len()].copy_from_slice(data);
                })
                .unwrap();
            let end = archive.len() - archive::TRAILER;
            assert_eq!(restored, archive[end - 3000..end]);
        }
    }
}

fn refused(lane: &mut impl Lane, epoch: u64, entry: u64, length: usize) -> Error {
    struct Untouched;
    impl Transport for Untouched {
        fn call(
            &mut self,
            _: &[u8; vwire::SIZE],
        ) -> Result<[u8; vwire::SIZE], volume_core::Status> {
            panic!("volume request before a successful verification");
        }
    }
    restore::restore(
        lane,
        epoch,
        entry,
        &mut vec![0; length],
        &mut [0; MAX_LENGTH],
        &mut Client::new(Untouched, EPOCH, 1),
        0,
    )
    .unwrap_err()
}

#[test]
fn restore_refuses_wrong_grants_short_buffers_and_damaged_archives_before_volume_access() {
    for (epoch, entry, shorten, damage, expected) in [
        (GRANT - 1, ENTRY, 0, 0, Error::Destination(Status::Stale)),
        (GRANT, 1, 0, 0, Error::Destination(Status::Protocol)),
        (GRANT, ENTRY, 1, 0, Error::Destination(Status::Range)),
        (GRANT, ENTRY, 0, 1, Error::Destination(Status::Corrupt)),
        (
            GRANT,
            ENTRY,
            0,
            17,
            Error::Verify(volume_core::Status::Corrupt),
        ),
    ] {
        let (mut h, bytes) = restore_fixture();
        if damage != 0 {
            let at = h.service.catalog().records[1].first as usize * SECTOR + bytes.len() - damage;
            h.disk.sectors[at / SECTOR][at % SECTOR] ^= 1;
        }
        let mut lane = Portal {
            harness: &mut h,
            sender: PORTAL,
        };
        assert_eq!(
            refused(&mut lane, epoch, entry, bytes.len() - shorten),
            expected
        );
    }
}

struct Alter<'a> {
    lane: Portal<'a>,
    operation: u16,
    at: usize,
}
impl Lane for Alter<'_> {
    fn call(&mut self, request: &[u8; SIZE]) -> Result<[u8; SIZE], Status> {
        let mut reply = self.lane.call(request)?;
        if wire::header(request).operation == self.operation {
            reply[self.at] ^= 1;
        }
        Ok(reply)
    }
}

#[test]
fn restore_stops_on_a_malformed_list_or_read_reply() {
    // LIST cursor, record length high byte, then READ echo, next offset and size.
    for (operation, at) in [
        (wire::LIST, 52),
        (wire::LIST, 64 + 16 + 7),
        (wire::READ, 8),
        (wire::READ, 16),
        (wire::READ, 24),
        (wire::READ, 32),
        (wire::READ, 40),
    ] {
        let (mut h, bytes) = restore_fixture();
        let mut lane = Alter {
            lane: Portal {
                harness: &mut h,
                sender: PORTAL,
            },
            operation,
            at,
        };
        assert_eq!(
            refused(&mut lane, GRANT, ENTRY, bytes.len()),
            Error::Destination(Status::Protocol)
        );
    }
}

#[test]
fn verify_dialog_checks_the_mounted_id_scope_and_lane_generations() {
    let (mut h, _) = two_exports();
    let request = wire::encode(&wire::Header::new(wire::INFO, 1, 0, 0), &[]);
    let mut info = h.handle(wire::CONTROL, DIALOG, &request).unwrap();
    assert!(restore::verify_info(&info, 1, SCOPE, 0));
    for at in [
        0, 4, 8, 24, 32, 40, 44, 48, 52, 63, 64, 80, 88, 96, 104, 112,
    ] {
        info[at] ^= 1;
        assert!(!restore::verify_info(&info, 1, SCOPE, 0));
        info[at] ^= 1;
    }
    for (expected, wrong) in [(2, [1, 3, 11]), (11, [10, 12, 2])] {
        let mut header = wire::header(&info);
        header.count = expected;
        header.aux = 44;
        let valid = wire::encode(&header, wire::data(&info));
        assert!(restore::verify_info_with_entries(
            &valid, 1, SCOPE, 0, expected
        ));
        assert_eq!(restore::verify_info(&valid, 1, SCOPE, 0), expected == 2);
        for count in wrong {
            header.count = count;
            let other = wire::encode(&header, wire::data(&info));
            assert!(!restore::verify_info_with_entries(
                &other, 1, SCOPE, 0, expected
            ));
        }
        let mut other_id = valid;
        other_id[64] ^= 1;
        assert!(!restore::verify_info_with_entries(
            &other_id, 1, SCOPE, 0, expected
        ));
    }
}

fn verify_fixture() -> (Harness, Vec<u8>) {
    let (mut h, bytes) = two_exports();
    let request = wire::encode(&wire::Header::new(wire::INFO, 1, 0, 0), &[]);
    let info = h.handle(wire::CONTROL, DIALOG, &request).unwrap();
    assert!(restore::verify_info(&info, 1, SCOPE, 0));
    let bind = restore::bind_verify(2, LANE, GRANT, ENTRY);
    assert_eq!(
        wire::validate(&bind).unwrap().name_length,
        wire::BIND_VERIFY
    );
    let reply = h.handle(wire::CONTROL, DIALOG, &bind).unwrap();
    restore::bound(&reply, 2, ENTRY).unwrap();
    h.calls.clear();
    h.disk.log.clear();
    (h, bytes)
}

#[test]
fn verify_refuses_append_and_read_before_checking_only_the_selected_entry() {
    for damage in [false, true] {
        let (mut h, bytes) = verify_fixture();
        let sector = h.service.catalog().records[usize::from(damage)].first as usize;
        h.disk.sectors[sector][0] ^= 1;
        let mut lane = Portal {
            harness: &mut h,
            sender: PORTAL,
        };
        let result = restore::verify(&mut lane, GRANT, ENTRY);
        assert_eq!(
            h.calls,
            [
                (wire::APPEND, 1, ENTRY),
                (wire::READ, 1, ENTRY),
                (wire::VERIFY, 1, ENTRY)
            ]
        );
        if damage {
            assert_eq!(result, Err(VerifyError::Destination(Status::Corrupt)));
        } else {
            let reply = result.unwrap();
            assert_eq!(reply.count, 2);
            assert_eq!(reply.aux, destination_core::get64(&bytes, 16));
        }
        let request = wire::encode(&wire::Header::new(wire::INFO, 3, 0, 0), &[]);
        let info = h.handle(wire::CONTROL, DIALOG, &request).unwrap();
        assert!(restore::verify_info(&info, 3, SCOPE, GRANT));
        assert!(h.disk.log.is_empty());
    }
}

#[test]
fn verify_stops_on_probe_transport_failure() {
    let probes = [(wire::APPEND, 1, ENTRY), (wire::READ, 1, ENTRY)];
    for (index, &(operation, _, _)) in probes.iter().enumerate() {
        let (mut h, _) = verify_fixture();
        h.timeout_on = Some(operation);
        let mut lane = Portal {
            harness: &mut h,
            sender: PORTAL,
        };
        assert_eq!(
            restore::verify(&mut lane, GRANT, ENTRY),
            Err(VerifyError::Destination(Status::Protocol))
        );
        assert_eq!(h.calls, probes[..=index]);
    }
}

#[test]
fn verify_rejects_malformed_refusals_and_success_or_corrupt_replies() {
    let protocol = VerifyError::Destination(Status::Protocol);
    for (operation, at, damage, expected) in [
        (wire::APPEND, 44, false, VerifyError::Append),
        (wire::APPEND, 64, false, VerifyError::Append),
        (wire::READ, 56, false, VerifyError::Read),
        (wire::READ, 64, false, VerifyError::Read),
        (wire::VERIFY, 0, false, protocol),
        (wire::VERIFY, 4, false, protocol),
        (wire::VERIFY, 8, false, protocol),
        (wire::VERIFY, 16, false, protocol),
        (wire::VERIFY, 24, false, protocol),
        (wire::VERIFY, 32, false, protocol),
        (wire::VERIFY, 40, false, protocol),
        (wire::VERIFY, 48, false, protocol),
        (wire::VERIFY, 53, false, protocol),
        (wire::VERIFY, 64, false, protocol),
        (wire::VERIFY, 52, true, protocol),
        (wire::VERIFY, 56, true, protocol),
        (wire::VERIFY, 64, true, protocol),
    ] {
        let (mut h, _) = verify_fixture();
        if damage {
            let sector = h.service.catalog().records[1].first as usize;
            h.disk.sectors[sector][0] ^= 1;
        }
        let mut lane = Alter {
            lane: Portal {
                harness: &mut h,
                sender: PORTAL,
            },
            operation,
            at,
        };
        assert_eq!(restore::verify(&mut lane, GRANT, ENTRY), Err(expected));
        assert!(h.disk.log.is_empty());
    }
}
