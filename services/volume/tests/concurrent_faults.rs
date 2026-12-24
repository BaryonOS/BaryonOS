//! Random but repeatable work of all four domains at once on a disk that fails:
//! uploads through each other, failed writes and flushes, reads that fail, a full
//! pool, and power cuts with a new mount. What was answered as saved must stay
//! readable and equal; nothing else may take its place.
//!
//! `VOLUME_FAULT_SEEDS` is the number of runs and `VOLUME_FAULT_START` the first
//! seed. A failure names its seed: repeat it with that start and one run.
//! Sometimes the newest table copy is damaged as well. The volume then shows
//! the state before the last change, and must say so (#1862).
mod common;
use common::{Local, SimDisk};
use std::collections::BTreeMap;
use volume_core::{
    client::Client,
    service::Service,
    table::{self, Table},
    wire::{self, Header},
    Status, CHUNK, DOMAINS, PER_DOMAIN, SECTOR, SYSTEM_DOMAIN,
};

const DEFAULT_SEEDS: u64 = 60;
const STEPS: usize = 400;
const OBJECTS: u64 = 5;

struct Random(u64);
impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, end: u64) -> u64 {
        self.next() % end
    }
    fn one_in(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }
}

/// The last state that was answered as saved; no content after a delete.
#[derive(Clone, Default, PartialEq, Debug)]
struct Known {
    revision: u64,
    content: Option<Vec<u8>>,
}

struct Upload {
    begin: Header,
    content: Vec<u8>,
    sent: usize,
    failures: u64,
}

/// How often each case really happened, so that the test cannot pass without them.
#[derive(Default, Debug)]
struct Seen {
    saved: u64,
    deleted: u64,
    refused_save: u64,
    unknown: u64,
    full: u64,
    failed_read: u64,
    power_cut: u64,
    change_lost: u64,
    reused: u64,
}

struct World {
    random: Random,
    epoch: u64,
    request: u64,
    service: Service,
    disk: SimDisk,
    known: BTreeMap<u64, Known>,
    /// A change without a certain answer; the next mount decides.
    open: Option<(u64, Known)>,
    /// The object of the last change and its state before it, while the older
    /// table copy is still whole.
    before_last: Option<(u64, Known)>,
    /// The change that a damaged copy lost. A cut in the next save can put back
    /// exactly the damaged bytes, and then the change is there again.
    lost: Option<(u64, Known)>,
    /// The domains with upload writes since the last change.
    written: [bool; DOMAINS],
    uploads: [Option<Upload>; DOMAINS],
    failures: u64,
}

impl World {
    fn new(seed: u64) -> Self {
        Self {
            random: Random(seed),
            epoch: 1,
            request: 1,
            service: Service::new(1, Table::EMPTY, false),
            disk: SimDisk::v5(),
            known: BTreeMap::new(),
            open: None,
            before_last: None,
            lost: None,
            written: [false; DOMAINS],
            uploads: [const { None }; DOMAINS],
            failures: 0,
        }
    }

    fn call(&mut self, domain: usize, header: &Header, data: &[u8]) -> Status {
        let armed = self.disk.fail_once_at;
        let body = wire::encode(header, data);
        let reply = self.service.handle(domain, &body, &mut self.disk);
        if armed.is_some_and(|at| self.disk.mutating_ops > at) {
            self.disk.fail_once_at = None;
            self.failures += 1;
        }
        Status::from_code(i64::from(wire::header(&reply).status))
    }

    fn header(&mut self, operation: u16, object: u64) -> Header {
        self.request += 1;
        Header::new(operation, self.request, self.epoch, object)
    }

    fn known(&self, object: u64) -> Known {
        self.known.get(&object).cloned().unwrap_or_default()
    }

    fn change(&mut self, object: u64, next: Known) {
        self.before_last = Some((object, self.known(object)));
        self.lost = None;
        self.written = [false; DOMAINS];
        self.known.insert(object, next);
    }

    fn change_lost(&mut self) -> bool {
        let transport = Local {
            service: &mut self.service,
            disk: &mut self.disk,
            domain: 0,
        };
        let mut client = Client::new(transport, self.epoch, 1 << 40);
        client.change_lost(0).expect("domain stat")
    }

    /// The state on the volume, or why its content cannot be read.
    fn stored(&mut self, object: u64) -> Result<Known, Status> {
        let transport = Local {
            service: &mut self.service,
            disk: &mut self.disk,
            domain: object as usize / PER_DOMAIN,
        };
        let mut client = Client::new(transport, self.epoch, 1 << 40);
        let stat = match client.stat(object) {
            Ok(stat) => stat,
            Err((Status::NotFound, revision)) => {
                return Ok(Known {
                    revision,
                    content: None,
                })
            }
            Err(error) => panic!("object {object}: {error:?}"),
        };
        let mut content = vec![0; stat.length];
        let read = client.read_version(object, stat.revision, 0, stat.length, |offset, bytes| {
            content[offset..offset + bytes.len()].copy_from_slice(bytes);
        });
        read.map(|_| Known {
            revision: stat.revision,
            content: Some(content),
        })
    }

    fn check(&mut self) {
        self.check_except(None);
    }

    fn check_except(&mut self, unreadable: Option<u64>) {
        for object in 0..(DOMAINS * PER_DOMAIN) as u64 {
            if object % PER_DOMAIN as u64 >= OBJECTS || Some(object) == unreadable {
                continue;
            }
            let stored = self
                .stored(object)
                .unwrap_or_else(|error| panic!("object {object} was saved and reads {error:?}"));
            if self
                .lost
                .as_ref()
                .is_some_and(|(at, next)| *at == object && stored == *next)
            {
                self.change(object, stored.clone());
            }
            if let Some((_, next)) = self.open.take_if(|(at, _)| *at == object) {
                if stored == next {
                    self.change(object, next);
                } else {
                    // The save that failed may have torn the older copy.
                    self.before_last = None;
                }
            }
            assert!(
                stored == self.known(object),
                "object {object} is not what was saved"
            );
        }
    }

    /// A new service on the same disk, or on what a power cut left of it.
    fn mount(&mut self, seen: &mut Seen) {
        if self.disk.crashed || self.random.one_in(3) {
            seen.power_cut += 1;
            let pending = self.disk.pending.len() as u64;
            let image = if self.random.one_in(2) {
                let keep = self.random.below(pending + 1) as usize;
                let tear = self.random.below(SECTOR as u64) as usize;
                self.disk.crash_image(keep, Some(tear))
            } else {
                let mask = self.random.next();
                self.disk
                    .crash_subset(|index| mask >> (index % 64) & 1 == 1)
            };
            self.disk = SimDisk::from_image(image);
        }
        self.disk.fail_once_at = None;
        self.disk.crash_at = None;
        self.epoch += 1;
        self.uploads = [const { None }; DOMAINS];
        self.service = match Service::recover(self.epoch, false, &mut self.disk) {
            // A cut in the very first write leaves half a format marker. That is
            // refused (tests/crash.rs), and only a volume without content can have it.
            Err(Status::Corrupt) if self.known.is_empty() => {
                (self.disk, self.open) = (SimDisk::v5(), None);
                Service::new(self.epoch, Table::EMPTY, false)
            }
            service => service.expect("mount"),
        };
        self.check();
        if self.random.one_in(4) {
            self.damage(seen);
        }
    }

    /// One sector of the newest table copy goes bad. The next mount shows the
    /// state before the last change, says so, and has lost nothing else.
    fn damage(&mut self, seen: &mut Seen) {
        let Some((object, previous)) = self.before_last.take() else {
            return;
        };
        let slot = Table::slot(self.service.table().generation);
        let mut image = self.disk.settled();
        // The header names the version, which decides how long the copy is.
        let header = &image[table::address(slot, 0) as usize];
        let version = u16::from_le_bytes([header[8], header[9]]);
        let index = self.random.below(table::copy_sectors(version));
        let sector = table::address(slot, index) as usize;
        image[sector][100] ^= 0x40;
        self.disk = SimDisk::from_image(image);
        self.epoch += 1;
        self.service = Service::recover(self.epoch, false, &mut self.disk).expect("older copy");
        assert!(self.change_lost(), "an older state without a warning");
        seen.change_lost += 1;
        let last = self.known.insert(object, previous).unwrap_or_default();
        // A later upload may have reused the space that the lost change freed, and
        // the system domain wipes that space at once. The checksum then refuses the
        // old content; nothing else may suffer.
        let domain = object as usize / PER_DOMAIN;
        let unreadable = (self.written[domain] || domain == SYSTEM_DOMAIN)
            && self.stored(object) == Err(Status::Corrupt);
        self.check_except(unreadable.then_some(object));
        if unreadable {
            seen.reused += 1;
            self.disk = SimDisk::v5();
            self.service = Service::new(self.epoch, Table::EMPTY, false);
            self.known.clear();
            self.lost = None;
        } else {
            self.lost = Some((object, last));
        }
    }

    fn arm(&mut self) {
        let at = Some(self.disk.mutating_ops + self.random.below(14) as usize);
        self.disk.keeps_unflushed = self.random.one_in(4);
        if self.random.one_in(5) {
            self.disk.crash_at = at;
        } else {
            self.disk.fail_once_at = at;
        }
    }

    /// The answer to a change: saved, certainly not saved, or unknown.
    fn settle(&mut self, object: u64, next: Known, status: Status, failed: bool, seen: &mut Seen) {
        match status {
            Status::Ok => self.change(object, next),
            Status::Unknown => {
                seen.unknown += 1;
                self.open = Some((object, next));
            }
            Status::Io => {
                seen.refused_save += 1;
                self.before_last = None;
            }
            other => panic!("object {object}: {other:?}"),
        }
        assert!(
            status == Status::Ok || failed,
            "{status:?} without a failure"
        );
    }

    fn step(&mut self, seen: &mut Seen) {
        self.disk.log.clear();
        if self.disk.fail_once_at.is_none() && self.random.one_in(16) {
            self.arm();
        }
        let domain = self.random.below(DOMAINS as u64) as usize;
        let object = (domain * PER_DOMAIN) as u64 + self.random.below(OBJECTS);
        let before = self.failures;
        if let Some(mut upload) = self.uploads[domain].take() {
            let mut next = upload.begin;
            next.name_length = 0;
            next.count = 0;
            let object = next.object;
            let left = upload.content.len() - upload.sent;
            if self.random.one_in(40) {
                (next.operation, next.length, next.aux) = (wire::ABORT, 0, 0);
                assert_eq!(self.call(domain, &next, &[]), Status::Ok);
            } else if left > 0 {
                // Many parts at once, so that uploads of a few chunks do end.
                for _ in 0..1 + self.random.below(24) {
                    let part = (upload.content.len() - upload.sent).min(wire::DATA);
                    if part == 0 {
                        break;
                    }
                    let data = upload.content[upload.sent..upload.sent + part].to_vec();
                    (next.operation, next.length) = (wire::APPEND, part as u32);
                    next.aux = upload.sent as u64;
                    self.written[domain] = true;
                    match self.call(domain, &next, &data) {
                        Status::Ok => upload.sent += part,
                        Status::Io => {
                            assert!(self.failed_since(upload.failures));
                            seen.refused_save += 1;
                            return;
                        }
                        other => panic!("append: {other:?}"),
                    }
                }
                self.uploads[domain] = Some(upload);
            } else {
                (next.operation, next.length) = (wire::COMMIT, 0);
                next.aux = upload.content.len() as u64;
                next.count = if domain == 3 && self.random.one_in(2) {
                    wire::REPLACE
                } else {
                    0
                };
                let status = self.call(domain, &next, &[]);
                let known = self.known(object);
                if known.revision != next.revision {
                    assert_eq!(status, Status::Stale);
                    return;
                }
                let content = Some(upload.content);
                let new = Known {
                    revision: known.revision + 1,
                    content,
                };
                let failed = self.failed_since(upload.failures);
                self.settle(object, new, status, failed, seen);
                seen.saved += u64::from(status == Status::Ok);
                if !self.service.uncertain() && !self.disk.crashed {
                    self.check();
                }
            }
        } else if self.random.one_in(12) {
            self.disk.fail_reads_from = Some(0);
            let known = self.known(object);
            let mut read = self.header(wire::READ, object);
            read.revision = known.revision;
            if known.content.is_some_and(|content| !content.is_empty()) {
                read.count = 1;
                let status = self.call(domain, &read, &[]);
                seen.failed_read += u64::from(status != Status::Ok);
            }
            self.disk.fail_reads_from = None;
        } else if self.random.one_in(12) && self.known(object).content.is_some() {
            let known = self.known(object);
            let mut delete = self.header(wire::DELETE, object);
            delete.revision = known.revision;
            let status = self.call(domain, &delete, &[]);
            let gone = Known {
                revision: known.revision + 1,
                content: None,
            };
            let failed = self.failed_since(before);
            self.settle(object, gone, status, failed, seen);
            seen.deleted += u64::from(status == Status::Ok);
        } else {
            let mut begin = self.header(wire::BEGIN, object);
            begin.revision = self.known(object).revision;
            (begin.length, begin.name_length) = (4, 4);
            let length = self.random.below(3 * CHUNK as u64 + 1) as usize;
            begin.aux = length as u64;
            let content = (0..length).map(|_| self.random.next() as u8).collect();
            let failures = self.failures;
            match self.call(domain, &begin, b"Name") {
                Status::Ok => {
                    self.uploads[domain] = Some(Upload {
                        begin,
                        content,
                        sent: 0,
                        failures,
                    });
                }
                Status::Full | Status::Quota => seen.full += 1,
                Status::Unknown => assert!(self.failed_since(before)),
                other => panic!("begin: {other:?}"),
            }
        }
    }

    fn failed_since(&self, before: u64) -> bool {
        self.failures != before || self.disk.crashed
    }
}

fn variable(name: &str) -> Option<u64> {
    let text = std::env::var(name).ok()?;
    Some(
        text.parse()
            .unwrap_or_else(|_| panic!("{name}={text} is not a number")),
    )
}

#[test]
fn what_was_saved_survives_faults_during_concurrent_work() {
    let runs = variable("VOLUME_FAULT_SEEDS");
    let start = variable("VOLUME_FAULT_START").unwrap_or(0);
    let mut seen = Seen::default();
    for seed in start..start + runs.unwrap_or(DEFAULT_SEEDS) {
        let run = std::panic::AssertUnwindSafe(|| {
            let mut world = World::new(seed);
            for _ in 0..STEPS {
                world.step(&mut seen);
                if world.service.uncertain() || world.disk.crashed || world.random.one_in(200) {
                    world.mount(&mut seen);
                }
            }
            world.mount(&mut seen);
        });
        if let Err(panic) = std::panic::catch_unwind(run) {
            eprintln!("repeat with VOLUME_FAULT_START={seed} VOLUME_FAULT_SEEDS=1");
            std::panic::resume_unwind(panic);
        }
    }
    println!("{seen:?}");
    if runs.is_none() {
        let Seen {
            saved,
            deleted,
            refused_save,
            unknown,
            full,
            failed_read,
            power_cut,
            change_lost,
            reused,
        } = seen;
        let all = [
            saved,
            deleted,
            refused_save,
            unknown,
            full,
            failed_read,
            power_cut,
            change_lost,
            reused,
        ];
        assert!(all.iter().all(|count| *count > 0), "{seen:?}");
    }
}
