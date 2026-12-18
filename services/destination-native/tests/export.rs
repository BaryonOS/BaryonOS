//! Host rehearsal of the `dest-export` stage (S09-DESTINATION-SERVICE.md 4.3,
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
    TestId,
};
use volume_core::{
    archive::{self, Sink},
    client::{Client, Transport},
    service::Service as Volume,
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
