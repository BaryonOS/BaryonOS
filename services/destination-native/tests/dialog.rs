//! The dest-dialog script against the real destination core on a RAM disk:
//! the host rehearsal of the `dest-format` stage (no kernel, no QEMU).
#![cfg(feature = "test-dest-id")]

use destination_core::{
    device::{Broker, Request},
    service::{Env, Facility, Meta, Service, Source, Summary, Verifier},
    wire::{self, SIZE},
    Status, SECTOR,
};
use destination_native::{
    dialog::{Failure, Report, Script},
    evidence, TestId, TEST_ID,
};

const SCOPE: u64 = 2040;
const PORTAL: u64 = 7;

#[derive(Default)]
struct RamDisk {
    sectors: Vec<[u8; SECTOR]>,
    pending: Option<(bool, u64, [u8; SECTOR])>,
    /// Writes and flushes in order: `Some(sector)` a write, `None` a flush.
    log: Vec<Option<u64>>,
    tick: u64,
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
        self.tick += 1;
        self.tick
    }
}

/// Check 1a: the consent facility stays live for the whole dialog.
struct LiveFacility;
impl Facility for LiveFacility {
    fn probe(&mut self) -> Result<(), i32> {
        Ok(())
    }
}

struct NoVerifier;
impl Verifier for NoVerifier {
    fn verify(&mut self, _: &mut dyn Source) -> Result<Summary, Status> {
        Err(Status::Io)
    }
}

fn blank() -> RamDisk {
    RamDisk {
        sectors: vec![[0; SECTOR]; SCOPE as usize],
        ..RamDisk::default()
    }
}

/// Run the script; `edit` may alter each reply before the dialog sees it.
fn run(
    disk: &mut RamDisk,
    edit: impl Fn(u8, &mut [u8; SIZE]),
) -> (Result<Report, Failure>, Service) {
    let mut service = Service::boot(SCOPE, PORTAL, disk);
    let mut script = Script::new(SCOPE);
    let mut step = 0;
    while let Some(request) = script.request() {
        let meta = Meta {
            lane: wire::CONTROL,
            sender_pid: PORTAL,
            cap_count: 0,
        };
        let mut env = Env {
            broker: &mut *disk,
            verifier: &mut NoVerifier,
            entropy: &mut TestId,
            facility: &mut LiveFacility,
        };
        let mut reply = service
            .handle(meta, &request, &mut env)
            .reply
            .expect("control lane replies");
        edit(step, &mut reply);
        match script.reply(&reply) {
            Ok(Some(report)) => return (Ok(report), service),
            Ok(None) => step += 1,
            Err(failure) => return (Err(failure), service),
        }
    }
    unreachable!("the last step returns a report")
}

#[test]
fn format_script_passes_on_a_blank_scope() {
    let mut disk = blank();
    let (report, service) = run(&mut disk, |_, _| {});
    assert_eq!(
        report,
        Ok(Report {
            entries: 0,
            formatted: SCOPE,
            next_free: 16
        })
    );
    // The boot mount's FLUSH (2.6), then FORMAT's commit order (2.7): copy A,
    // flush, copy B, flush, over sectors 0-7 only.
    let a: Vec<_> = (0..4).map(Some).collect();
    let b: Vec<_> = (4..8).map(Some).collect();
    assert_eq!(
        disk.log,
        [vec![None], a, vec![None], b, vec![None]].concat()
    );
    assert_eq!(disk.sectors[0..4], disk.sectors[4..8]);
    assert!(disk.sectors[8..].iter().all(|s| s == &[0; SECTOR]));
    assert_eq!(service.catalog().id, TEST_ID);
    let mut lines = String::new();
    evidence(service.catalog(), service.denials, &mut lines).unwrap();
    assert_eq!(lines, include_str!("format-evidence.txt"));
}

#[test]
fn script_requests_stop_after_the_last_step_and_refuse_extra_replies() {
    let mut disk = blank();
    let mut service = Service::boot(SCOPE, PORTAL, &mut disk);
    let mut script = Script::new(SCOPE);
    let mut last = [0; SIZE];
    while let Some(request) = script.request() {
        let meta = Meta {
            lane: wire::CONTROL,
            sender_pid: PORTAL,
            cap_count: 0,
        };
        let mut env = Env {
            broker: &mut disk,
            verifier: &mut NoVerifier,
            entropy: &mut TestId,
            facility: &mut LiveFacility,
        };
        last = service.handle(meta, &request, &mut env).reply.unwrap();
        script.reply(&last).unwrap();
    }
    assert_eq!(script.reply(&last), Err(Failure::Done));
}

#[test]
fn a_failed_reply_latches_the_script() {
    let mut disk = blank();
    let mut service = Service::boot(SCOPE, PORTAL, &mut disk);
    let mut script = Script::new(SCOPE);
    let request = script.request().unwrap();
    let meta = Meta {
        lane: wire::CONTROL,
        sender_pid: PORTAL,
        cap_count: 0,
    };
    let mut env = Env {
        broker: &mut disk,
        verifier: &mut NoVerifier,
        entropy: &mut TestId,
        facility: &mut LiveFacility,
    };
    let good = service.handle(meta, &request, &mut env).reply.unwrap();
    let mut bad = good;
    bad[2] ^= 1;
    assert_eq!(script.reply(&bad), Err(Failure::Echo(0)));
    // T2: neither the good reply nor a new request can resume the script.
    assert_eq!(script.request(), None);
    assert_eq!(script.reply(&good), Err(Failure::Done));
    assert_eq!(script.request(), None);
}

#[test]
fn a_formatted_scope_fails_step_zero() {
    let mut disk = blank();
    run(&mut disk, |_, _| {}).0.unwrap();
    disk.log.clear();
    let (report, _) = run(&mut disk, |_, _| {});
    assert_eq!(report, Err(Failure::Status(0, Status::Ok as i32)));
    assert!(
        disk.log.iter().all(Option::is_none),
        "no write on a refused run: {:?}",
        disk.log
    );
}

#[test]
fn every_reply_mutation_is_refused() {
    let id_byte = 64; // first data byte
                      // Each case flips bit 0 of the listed bytes, killing one check of Script::reply.
    let cases: [(u8, &[usize], Failure); 10] = [
        (0, &[0], Failure::Echo(0)),        // wire version 1 -> 0
        (0, &[2], Failure::Echo(0)),        // operation
        (0, &[16], Failure::Echo(0)),       // epoch
        (1, &[8], Failure::Echo(1)),        // request ID
        (1, &[id_byte], Failure::Value(1)), // FORMAT returned another ID
        (2, &[40], Failure::Value(2)),      // INFO data length 49, not 48
        (2, &[id_byte], Failure::Value(2)), // INFO reports another ID
        (2, &[52], Failure::Value(2)),      // count: one entry
        (2, &[56], Failure::Value(2)),      // aux: next_free moved
        // formatted 2041 with aux 2025: next_free stays 16, only the scope check fails.
        (2, &[id_byte + 16, 56], Failure::Value(2)),
    ];
    for (at_step, offsets, want) in cases {
        let mut disk = blank();
        let (report, _) = run(&mut disk, |step, body| {
            if step == at_step {
                for &offset in offsets {
                    body[offset] ^= 1;
                }
            }
        });
        assert_eq!(report, Err(want), "step {at_step} offsets {offsets:?}");
    }
}
