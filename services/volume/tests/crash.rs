//! Exhaustive crash-point simulation: every mutating disk operation of every
//! step in a mixed scenario is interrupted, and several durable images are
//! derived from the unflushed write cache (none, prefixes, all, torn sector,
//! reordered subsets). On identified storage, each image must recover to exactly
//! the state before or after the step, with every retained version readable.
//! First-format crashes are tested separately: an unrecognized torn marker
//! must be rejected, never silently reformatted.
// The L2 steps are only exercised when the service has its L2 operations.
#![cfg_attr(not(feature = "l2-install"), allow(dead_code))]
// Threads contend for the shared coverage counters, which makes these tests seven
// times slower. CI runs them in a separate step without coverage instead.
#![cfg(not(coverage))]
mod common;

use common::{fill, pattern, Local, Op, SimDisk};
use volume_core::{
    client::Client,
    service::Service,
    table::{self, Table},
    wire::{self, SubOp},
    Disk, Status, CHUNK, CHUNK_SECTORS, DATA_START, MAX_LENGTH, PER_DOMAIN, SECTOR, SYSTEM_DOMAIN,
};

const EPOCH: u64 = 3;

#[derive(Clone, Copy, Debug)]
enum Step {
    Write {
        object: u64,
        length: usize,
    },
    /// A new version in the place of the current one (domain 3).
    Replace {
        object: u64,
        length: usize,
    },
    Delete {
        object: u64,
    },
    Rename {
        object: u64,
    },
    Restore {
        object: u64,
        selector: usize,
    },
    Purge {
        object: u64,
    },
    Collection {
        domain: usize,
        index: usize,
    },
    Meta {
        object: u64,
        collection: u8,
    },
    /// Move `a` into collection 1 and delete `b` atomically (same domain).
    Transact {
        a: u64,
        b: u64,
    },
    /// L2 INSTALL of a never-used slot: version `i` holds the content of
    /// revision `n - i`, so the retained-content check applies unchanged.
    Install {
        object: u64,
        lengths: &'static [usize],
    },
    InstallCollection {
        domain: usize,
        index: usize,
    },
}

const SCENARIO: &[Step] = &[
    Step::Write {
        object: 0,
        length: 700,
    },
    Step::Write {
        object: 8,
        length: 2 * CHUNK + 5,
    },
    Step::Write {
        object: 0,
        length: MAX_LENGTH,
    },
    Step::Rename { object: 8 },
    Step::Collection {
        domain: 0,
        index: 1,
    },
    Step::Meta {
        object: 0,
        collection: 1,
    },
    Step::Write {
        object: 1,
        length: 0,
    },
    Step::Write {
        object: 0,
        length: 3 * CHUNK,
    },
    Step::Restore {
        object: 0,
        selector: 2,
    },
    Step::Delete { object: 0 },
    Step::Restore {
        object: 0,
        selector: 1,
    },
    Step::Write {
        object: 9,
        length: 3 * CHUNK,
    },
    Step::Write {
        object: 2,
        length: 1000,
    },
    Step::Transact { a: 2, b: 0 },
    Step::Purge { object: 0 },
    Step::Write {
        object: 0,
        length: 5 * CHUNK + 1,
    },
    Step::Delete { object: 8 },
    Step::Purge { object: 8 },
    Step::Write {
        object: 8,
        length: 513,
    },
];

/// L2: installs mixed with normal use of the installed objects.
const L2_SCENARIO: &[Step] = &[
    Step::Write {
        object: 0,
        length: 700,
    },
    Step::Install {
        object: 3,
        lengths: &[700, 2 * CHUNK + 5, 0],
    },
    Step::InstallCollection {
        domain: 0,
        index: 2,
    },
    Step::Install {
        object: 9,
        lengths: &[CHUNK],
    },
    Step::Write {
        object: 3,
        length: CHUNK + 1,
    },
    Step::Restore {
        object: 3,
        selector: 2,
    },
    Step::Install {
        object: 4,
        lengths: &[3 * CHUNK, 1, MAX_LENGTH - 7 * CHUNK],
    },
    Step::Delete { object: 3 },
    Step::Purge { object: 3 },
    Step::Write {
        object: 3,
        length: 513,
    },
];

/// L2: INSTALL_COLLECTION is the v2 to v3 upgrade commit.
#[cfg(feature = "l2-install")]
const L2_COLLECTION_UPGRADE: &[Step] = &[
    Step::Write {
        object: 0,
        length: 700,
    },
    Step::InstallCollection {
        domain: 0,
        index: 2,
    },
    Step::Write {
        object: 0,
        length: CHUNK + 1,
    },
];

/// Table v4: domains 0 and 1 commit in v2, the first domain-2 write is the
/// upgrade commit, then commits of every domain continue in v4. Domain 2
/// stays within its 8-chunk pool (BEGIN counts the replaced version).
const D2_UPGRADE: &[Step] = &[
    Step::Write {
        object: 0,
        length: 700,
    },
    Step::Write {
        object: 8,
        length: 2 * CHUNK + 5,
    },
    Step::Write {
        object: 16,
        length: 3 * CHUNK,
    },
    Step::Write {
        object: 0,
        length: CHUNK + 1,
    },
    Step::Write {
        object: 17,
        length: 513,
    },
    Step::Write {
        object: 16,
        length: 2 * CHUNK + 1,
    },
    Step::Rename { object: 17 },
    Step::Delete { object: 16 },
    Step::Write {
        object: 16,
        length: 10,
    },
    Step::Purge { object: 16 },
    Step::Write {
        object: 9,
        length: 10,
    },
];

fn domain(object: u64) -> usize {
    (object / 8) as usize
}

/// Apply one step through the real client/service path.
fn apply(service: &mut Service, disk: &mut SimDisk, step: Step) -> Result<(), Status> {
    let (object, step_domain) = match step {
        Step::Write { object, .. }
        | Step::Replace { object, .. }
        | Step::Delete { object }
        | Step::Rename { object }
        | Step::Restore { object, .. }
        | Step::Purge { object }
        | Step::Meta { object, .. } => (object, domain(object)),
        Step::Transact { a, .. } => (a, domain(a)),
        Step::Install { object, .. } => (object, domain(object)),
        Step::Collection { domain, .. } | Step::InstallCollection { domain, .. } => {
            ((domain * 8) as u64, domain)
        }
    };
    let table = *service.table();
    let current = table.entries[object as usize].revision;
    let first = 1 + table.generation * 100;
    let mut c = Client::new(
        Local {
            service,
            disk,
            domain: step_domain,
        },
        EPOCH,
        first,
    );
    match step {
        Step::Write { object, length } => c
            .write(object, current, b"Stap", length, fill(object, current + 1))
            .map(|_| ()),
        Step::Replace { object, length } => {
            let content = fill(object, current + 1);
            let id = c.write_partial(object, current, b"Stap", length, length, content)?;
            let mut commit = wire::Header::new(wire::COMMIT, id, EPOCH, object);
            (commit.revision, commit.aux) = (current, length as u64);
            commit.count = wire::REPLACE;
            let reply = service.handle(step_domain, &wire::encode(&commit, &[]), disk);
            match wire::header(&reply).status {
                0 => Ok(()),
                code => Err(Status::from_code(code.into())),
            }
        }
        Step::Delete { object } => c.delete(object, current).map(|_| ()).map_err(|(s, _)| s),
        Step::Rename { object } => c
            .rename(object, current, "Hernoemd ✓".as_bytes())
            .map(|_| ()),
        Step::Restore { object, selector } => c
            .restore(object, current, selector)
            .map(|_| ())
            .map_err(|(s, _)| s),
        Step::Purge { object } => c.purge(object, current).map(|_| ()).map_err(|(s, _)| s),
        Step::Collection { domain, index } => {
            let revision = table.collection(domain, index).revision;
            c.collection(domain, index, revision, b"Werk")
                .map(|_| ())
                .map_err(|(s, _)| s)
        }
        Step::Meta { object, collection } => c
            .meta(object, current, 7, 1, collection)
            .map(|_| ())
            .map_err(|(s, _)| s),
        Step::Transact { a, b } => {
            let sub = |object: u64, op: u8, collection: u8| SubOp {
                index: (object % 8) as u8,
                op,
                collection,
                tags: 0,
                expected: table.entries[object as usize].revision,
                kind: 0,
            };
            c.transact(
                domain(a),
                &[sub(a, wire::SUB_META, 1), sub(b, wire::SUB_DELETE, 0)],
            )
            .map(|_| ())
        }
        Step::Install { object, lengths } => {
            let n = lengths.len();
            let mut manifest = wire::Manifest {
                origin_revision: 90,
                origin_created: 40,
                origin_modified: 80,
                count: n,
                ..wire::Manifest::default()
            };
            for (index, length) in lengths.iter().enumerate() {
                manifest.versions[index] = wire::ManifestVersion {
                    origin: 80 - index as u64,
                    length: *length,
                    name_length: 1,
                    name: [0; volume_core::NAME],
                };
                manifest.versions[index].name[0] = b'v';
            }
            c.install(object, &manifest, (0, 0, 0), |index, offset, buffer| {
                fill(object, (n - index) as u64)(offset, buffer)
            })
            .map(|_| ())
        }
        Step::InstallCollection { domain, index } => c
            .install_collection(domain, index, b"Oud", 17)
            .map(|_| ())
            .map_err(|(s, _)| s),
    }
}

fn content_sum(object: u64, revision: u64, length: usize) -> u64 {
    let bytes: Vec<u8> = (0..length).map(|i| pattern(object, revision, i)).collect();
    volume_core::checksum_update(volume_core::FNV_OFFSET, &bytes)
}

/// Every retained version must be fully readable with fixture content.
fn verify_content(table: &Table, image: Vec<[u8; SECTOR]>) {
    let mut disk = SimDisk::from_image(image);
    let mut service = Service::new(EPOCH, *table, true);
    for (object, entry) in table.entries.iter().enumerate() {
        let current = entry.present.then_some((0usize, entry.current));
        let history = entry.history[..entry.history_count]
            .iter()
            .enumerate()
            .map(|(index, version)| (index + 1, *version));
        for (selector, version) in current.into_iter().chain(history) {
            // Renames and restores keep the bytes of an earlier write.
            let written = (1..=entry.revision)
                .rev()
                .find(|r| version.content_sum == content_sum(object as u64, *r, version.length))
                .expect("content does not match any written revision");
            let mut c = Client::new(
                Local {
                    service: &mut service,
                    disk: &mut disk,
                    domain: object / 8,
                },
                EPOCH,
                1,
            );
            let mut seen = 0;
            c.read_version(
                object as u64,
                entry.revision,
                selector,
                version.length,
                |offset, bytes| {
                    for (index, byte) in bytes.iter().enumerate() {
                        assert_eq!(*byte, pattern(object as u64, written, offset + index));
                    }
                    seen += bytes.len();
                },
            )
            .unwrap();
            assert_eq!(seen, version.length);
        }
    }
}

#[test]
fn first_format_crashes_reject_unrecognized_marker_prefixes_without_writes() {
    let mut formatted = SimDisk::new();
    table::write_format_marker(&mut formatted).unwrap();
    formatted.flush().unwrap();
    let formatted = formatted.settled();
    let mut checked = 0;
    let mut check = |image: Vec<[u8; SECTOR]>, crash, keep, tear| {
        let recognized = image == formatted || image.iter().flatten().all(|byte| *byte == 0);
        let mut disk = SimDisk::from_image(image);
        let mut recovered = Table::EMPTY;
        assert_eq!(
            table::recover(&mut disk, &mut recovered),
            if recognized {
                Ok(())
            } else {
                Err(Status::Corrupt)
            },
            "first format crash {crash} keep {keep} tear {tear:?}"
        );
        if recognized {
            assert_eq!(recovered, Table::EMPTY);
        }
        assert!(disk.log.iter().all(|(op, _)| *op == Op::Read));
        checked += 1;
    };
    for crash in 0..=2 {
        let mut disk = SimDisk::new();
        let mut service = Service::new(EPOCH, Table::EMPTY, false);
        disk.crash_at = Some(crash);
        assert_eq!(
            apply(&mut service, &mut disk, SCENARIO[0]),
            Err(if crash < 2 {
                Status::Unknown
            } else {
                Status::Io
            })
        );
        assert_eq!(disk.pending.len(), usize::from(crash == 1));
        for keep in 0..disk.pending.len() {
            for tear in 0..=SECTOR {
                check(disk.crash_image(keep, Some(tear)), crash, keep, Some(tear));
            }
        }
        check(
            disk.crash_image(disk.pending.len(), None),
            crash,
            disk.pending.len(),
            None,
        );
    }
    assert_eq!(checked, SECTOR + 4);
    eprintln!("checked {checked} initial-format crash images without recovery writes");
}

#[test]
fn every_crash_point_recovers_to_before_or_after() {
    let checked = crash_every_step(SCENARIO);
    assert!(checked > 2000, "only {checked} crash images checked");
    eprintln!(
        "checked {checked} document crash images with before/after and retained-content assertions"
    );
}

#[test]
#[cfg(feature = "l2-install")]
fn every_install_crash_point_recovers_to_before_or_after() {
    let checked = crash_every_step(L2_SCENARIO);
    assert!(checked > 1000, "only {checked} crash images checked");
    eprintln!("checked {checked} L2 crash images");
}

#[test]
#[cfg(feature = "l2-install")]
fn install_collection_upgrade_crash_points_recover_to_before_or_after() {
    let mut disk = SimDisk::new();
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    let formats: Vec<u16> = L2_COLLECTION_UPGRADE
        .iter()
        .map(|step| {
            apply(&mut service, &mut disk, *step).unwrap();
            service.table().format
        })
        .collect();
    assert_eq!(
        formats,
        [table::VERSION, table::VERSION_V3, table::VERSION_V3]
    );
    let checked = crash_every_step(L2_COLLECTION_UPGRADE);
    assert!(checked > 100, "only {checked} crash images checked");
}

/// Table v4: every crash point of the upgrade commit and of the v4 commits
/// after it (extension, data and base sector writes and flushes) recovers
/// to the state before or after the step.
#[test]
fn v4_upgrade_and_later_commits_recover_to_before_or_after() {
    let mut disk = SimDisk::v4();
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    let formats: Vec<u16> = D2_UPGRADE
        .iter()
        .map(|step| {
            apply(&mut service, &mut disk, *step).unwrap();
            service.table().format
        })
        .collect();
    assert_eq!(formats[..2], [table::VERSION; 2]);
    assert!(formats[2..].iter().all(|f| *f == table::VERSION_V4));
    let checked = crash_every_step_on(SimDisk::v4(), D2_UPGRADE);
    assert!(checked > 1000, "only {checked} crash images checked");
    eprintln!("checked {checked} table v4 crash images");
}

/// Table v5: the same scenario with a domain-3 upgrade in the middle, so
/// commits of every domain cross both extensions.
#[test]
fn v5_upgrade_and_later_commits_recover_to_before_or_after() {
    let project = |length| Step::Write { object: 24, length };
    let steps = [
        &D2_UPGRADE[..3],
        &[project(3 * CHUNK)],
        &D2_UPGRADE[3..5],
        &[
            project(CHUNK + 1),
            Step::Replace {
                object: 24,
                length: 2 * CHUNK,
            },
            Step::Delete { object: 24 },
        ],
    ]
    .concat();
    let checked = crash_every_step_on(SimDisk::v5(), &steps);
    assert!(checked > 1000, "only {checked} crash images checked");
    eprintln!("checked {checked} table v5 crash images");
}

/// Test 3 of the v4 brief, for v4 and v5: a crash at every single write or
/// flush of the upgrade commit, with every prefix of the write cache and a torn next
/// sector, plus only the base copy persisted. Each image mounts as the
/// generation before (the new domain empty, the others intact) or as the
/// complete upgraded generation; from every "before" image a fresh instance
/// retries the same commit successfully.
#[test]
fn interrupted_v4_upgrade_mounts_the_previous_generation_and_a_retry_succeeds() {
    interrupted_upgrade(SimDisk::v4(), &D2_UPGRADE[..3], table::VERSION, 16);
}

/// The same for v5, from each version that can precede it.
#[test]
fn interrupted_v5_upgrade_mounts_the_previous_generation_and_a_retry_succeeds() {
    let project = Step::Write {
        object: 24,
        length: 3 * CHUNK,
    };
    let steps = |before: &[Step]| [before, &[project]].concat();
    interrupted_upgrade(SimDisk::v5(), &steps(&D2_UPGRADE[..2]), table::VERSION, 24);
    interrupted_upgrade(
        SimDisk::v5(),
        &steps(&D2_UPGRADE[..3]),
        table::VERSION_V4,
        24,
    );
    #[cfg(feature = "l2-install")]
    interrupted_upgrade(
        SimDisk::v5(),
        &steps(&L2_COLLECTION_UPGRADE[..2]),
        table::VERSION_V3,
        24,
    );
}

/// The last of `steps` upgrades a volume in version `from`; `object` is the
/// first object of the domain it adds.
fn interrupted_upgrade(mut disk: SimDisk, steps: &[Step], from: u16, object: usize) {
    let (upgrade, earlier) = steps.split_last().unwrap();
    let upgrade = *upgrade;
    let version = table::version_for(volume_core::domain_of(object));
    table::write_format_marker(&mut disk).unwrap();
    disk.flush().unwrap();
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    for step in earlier {
        apply(&mut service, &mut disk, *step).unwrap();
    }
    let before = *service.table();
    assert_eq!(before.format, from);
    let image = disk.settled();
    let mut reference = SimDisk::from_image(image.clone());
    let mut upgraded = Service::new(EPOCH, before, false);
    apply(&mut upgraded, &mut reference, upgrade).unwrap();
    let after = *upgraded.table();
    assert_eq!(after.format, version);
    let operations = reference.mutating_ops;
    let (mut retried, mut complete) = (0, 0);
    for crash in 0..operations {
        let mut disk = SimDisk::from_image(image.clone());
        let mut service = Service::new(EPOCH, before, false);
        disk.crash_at = Some(crash);
        assert!(apply(&mut service, &mut disk, upgrade).is_err());
        let pending = disk.pending.len();
        let mut images: Vec<_> = (0..=pending)
            .map(|keep| disk.crash_image(keep, (keep < pending).then_some(SECTOR / 3)))
            .collect();
        let suffix = pending.saturating_sub(table::TABLE_SECTORS_USIZE);
        images.push(disk.crash_subset(|i| i >= suffix));
        for image in images {
            let recovered =
                common::recover(image.clone()).unwrap_or_else(|e| panic!("crash {crash}: {e:?}"));
            if recovered != before {
                assert_eq!(recovered, after, "crash {crash}");
                verify_content(&recovered, image);
                complete += 1;
                continue;
            }
            assert!(recovered.entries[object..].iter().all(|e| e.revision == 0));
            let mut disk = SimDisk::from_image(image);
            let mut service = Service::recover(EPOCH, false, &mut disk).unwrap();
            apply(&mut service, &mut disk, upgrade)
                .unwrap_or_else(|e| panic!("retry after crash {crash}: {e:?}"));
            let settled = disk.settled();
            let mounted = common::recover(settled.clone()).unwrap();
            assert_eq!(&mounted, service.table());
            assert_eq!(mounted.format, version);
            assert_eq!(mounted.entries[..object], before.entries[..object]);
            assert!(mounted.entries[object].present);
            verify_content(&mounted, settled);
            retried += 1;
        }
    }
    assert!(
        retried > 100 && complete > 0,
        "{retried} retried, {complete} complete"
    );
    eprintln!("{operations} crash points: {retried} retried, {complete} complete");
}

/// Crash every mutating disk operation of every step; returns the number of
/// durable images checked.
fn crash_every_step(scenario: &[Step]) -> usize {
    crash_every_step_on(SimDisk::new(), scenario)
}

/// `crash_every_step` on a given empty disk (e.g. one with the v4 extension).
fn crash_every_step_on(mut disk: SimDisk, scenario: &[Step]) -> usize {
    // Document recovery starts after durable format identification; see the
    // separate exhaustive first-format test above.
    table::write_format_marker(&mut disk).unwrap();
    disk.flush().unwrap();
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    let mut images = vec![disk.settled()];
    let mut tables = vec![Table::EMPTY];
    let mut mutating = vec![];
    for step in scenario {
        let start = disk.mutating_ops;
        apply(&mut service, &mut disk, *step).unwrap_or_else(|e| panic!("{step:?}: {e:?}"));
        mutating.push(disk.mutating_ops - start);
        assert!(disk.pending.is_empty(), "every step ends with a flush");
        images.push(disk.settled());
        tables.push(*service.table());
    }
    let mut checked = 0usize;
    for (index, step) in scenario.iter().enumerate() {
        for crash in 0..=mutating[index] {
            let mut disk = SimDisk::from_image(images[index].clone());
            let mut service = Service::new(EPOCH, tables[index], false);
            disk.crash_at = Some(crash);
            let result = apply(&mut service, &mut disk, *step);
            // Success before the last operation: a cut in the wipe that
            // follows a durable change. Only the new state may recover then.
            assert!(result.is_ok() || crash < mutating[index]);
            let pending = disk.pending.len();
            let mut variants = vec![(0, None), (pending, None)];
            for keep in [1, pending / 2, pending.saturating_sub(1)] {
                if keep < pending {
                    variants.push((keep, None));
                    variants.push((keep, Some(SECTOR / 3)));
                }
            }
            let mut images: Vec<(usize, Option<usize>, Vec<[u8; SECTOR]>)> = variants
                .into_iter()
                .map(|(keep, tear)| (keep, tear, disk.crash_image(keep, tear)))
                .collect();
            // Unordered persistence of the write cache: odd and even subsets.
            for parity in 0..2 {
                images.push((
                    usize::MAX - parity,
                    None,
                    disk.crash_subset(|i| i % 2 == parity),
                ));
            }
            // Reordered persistence where later writes (e.g. a complete table
            // copy) land while earlier ones (content sectors) are lost.
            for dropped in [0, pending / 2] {
                if dropped < pending {
                    images.push((
                        usize::MAX - 2 - dropped,
                        None,
                        disk.crash_subset(|i| i != dropped),
                    ));
                }
            }
            let suffix = pending.saturating_sub(table::TABLE_SECTORS_USIZE);
            images.push((usize::MAX - 9999, None, disk.crash_subset(|i| i >= suffix)));
            for (keep, tear, image) in images {
                let recovered = common::recover(image.clone()).unwrap_or_else(|e| {
                    panic!("step {index} crash {crash} keep {keep} tear {tear:?}: {e:?}")
                });
                assert!(
                    recovered == tables[index + 1] || result.is_err() && recovered == tables[index],
                    "step {index} {step:?} crash {crash} keep {keep} tear {tear:?}: generation {}",
                    recovered.generation
                );
                verify_content(&recovered, image.clone());
                verify_system_domain(image);
                checked += 1;
            }
        }
    }
    checked
}

/// After a writable mount the system domain has no earlier version, and no
/// chunk that a cut or a change left behind still holds content.
fn verify_system_domain(image: Vec<[u8; SECTOR]>) {
    let sectors = image.len() as u64;
    let mut disk = SimDisk::from_image(image);
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    service.mount_scoped(&mut disk, sectors).unwrap();
    let table = service.table();
    if table.format < table::VERSION_V4 {
        return;
    }
    let image = disk.settled();
    for entry in &table.entries[SYSTEM_DOMAIN * PER_DOMAIN..][..PER_DOMAIN] {
        assert_eq!(entry.history_count, 0);
        // Nothing behind a record in its last chunk.
        let version = &entry.current;
        let used = version.length.div_ceil(SECTOR);
        if entry.present && used % CHUNK_SECTORS as usize != 0 {
            let last = u64::from(version.chunks[version.chunk_count - 1]);
            let end = (DATA_START + (last + 1) * CHUNK_SECTORS) as usize;
            let rest = CHUNK_SECTORS as usize - used % CHUNK_SECTORS as usize;
            assert!(image[end - rest..end]
                .iter()
                .all(|sector| *sector == [0; SECTOR]));
        }
    }
    for chunk in volume_core::pool(SYSTEM_DOMAIN).filter(|chunk| !table.references(*chunk)) {
        let first = (DATA_START + u64::from(chunk) * CHUNK_SECTORS) as usize;
        assert!(image[first..first + CHUNK_SECTORS as usize]
            .iter()
            .all(|sector| *sector == [0; SECTOR]));
    }
}

#[test]
fn recovered_instance_continues_after_interrupted_commit() {
    let mut disk = SimDisk::new();
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    apply(
        &mut service,
        &mut disk,
        Step::Write {
            object: 0,
            length: 9000,
        },
    )
    .unwrap();
    // Interrupt the next commit in the middle of its table write.
    let before = *service.table();
    disk.crash_at = Some(disk.mutating_ops + 3 + 4);
    assert!(apply(
        &mut service,
        &mut disk,
        Step::Write {
            object: 0,
            length: 9000
        }
    )
    .is_err());
    let image = disk.crash_image(disk.pending.len(), Some(100));
    let recovered = common::recover(image.clone()).unwrap();
    assert_eq!(recovered, before);
    // A fresh instance overwrites the torn copy and keeps working.
    let mut disk = SimDisk::from_image(image);
    let mut service = Service::new(EPOCH, recovered, false);
    for _ in 0..5 {
        apply(
            &mut service,
            &mut disk,
            Step::Write {
                object: 0,
                length: 9000,
            },
        )
        .unwrap();
    }
    let mut check = SimDisk::from_image(disk.settled());
    let mut recovered = Table::EMPTY;
    table::recover(&mut check, &mut recovered).unwrap();
    assert_eq!(&recovered, service.table());
}

/// Two interrupted attempts at the same generation whose surviving sectors
/// together form a complete copy (the upper half from attempt 1, the lower
/// half from attempt 2). Recovery must treat that as torn and keep the durable state;
/// it must never resurrect attempt 1's rolled-back change.
#[test]
fn mixed_attempts_for_one_generation_are_never_combined() {
    let mut disk = SimDisk::new();
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    for step in [
        Step::Write {
            object: 1,
            length: 10,
        },
        Step::Write {
            object: 9,
            length: 10,
        },
    ] {
        apply(&mut service, &mut disk, step).unwrap();
    }
    let durable = *service.table();
    let half = table::TABLE_SECTORS_USIZE / 2;
    // Attempt 1: rename object 9 (upper half of the copy); only that half persists.
    disk.crash_at = Some(disk.mutating_ops + table::TABLE_SECTORS_USIZE);
    assert!(apply(&mut service, &mut disk, Step::Rename { object: 9 }).is_err());
    assert_eq!(disk.pending.len(), table::TABLE_SECTORS_USIZE);
    let image = disk.crash_subset(|index| index >= half);
    assert_eq!(common::recover(image.clone()).unwrap(), durable);
    // Attempt 2 by a fresh instance: rename object 1 (lower half); only that half persists.
    let mut disk = SimDisk::from_image(image);
    let mut service = Service::new(EPOCH, durable, false);
    disk.crash_at = Some(table::TABLE_SECTORS_USIZE);
    assert!(apply(&mut service, &mut disk, Step::Rename { object: 1 }).is_err());
    let image = disk.crash_subset(|index| index < half);
    let slot = Table::slot(durable.generation + 1);
    let states: Vec<_> = (0..table::TABLE_SECTORS_USIZE)
        .map(|index| {
            let sector = image[slot as usize * table::TABLE_SECTORS_USIZE + index];
            table::classify(slot, index as u64, &sector)
        })
        .collect();
    // Every sector is individually valid for the next generation ...
    assert!(states.iter().all(
        |state| matches!(state, table::SectorState::Valid(g, _) if *g == durable.generation + 1)
    ));
    // ... yet the copy is a mix of two attempts and recovery keeps `durable`.
    let recovered = common::recover(image).unwrap();
    assert_eq!(recovered, durable);
    assert_eq!(recovered.entries[9].revision, 1);
}

/// A table copy that a fresh instance recovers from the device cache must be
/// durable before that instance writes anything. Otherwise a later upload can
/// reuse a chunk the fallback copy still references, and a power loss before
/// its flush leaves a state that is neither before nor after the interrupted
/// commit (here: a purged history version that recovery still lists but
/// cannot read).
#[test]
fn recovery_makes_the_chosen_copy_durable_before_writing() {
    let mut disk = SimDisk::new();
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    let mut c = Client::new(
        Local {
            service: &mut service,
            disk: &mut disk,
            domain: 0,
        },
        EPOCH,
        100,
    );
    for revision in 0..3u64 {
        c.write(0, revision, b"Doc", CHUNK, fill(0, revision + 1))
            .unwrap();
    }
    // v1 is the oldest history version and lives in chunk 0.
    assert_eq!(
        c.transport.service.table().entries[0].history[1].chunks[0],
        0
    );
    let before = *c.transport.service.table();
    // PURGE writes all table sectors, then its final flush fails: Unknown.
    c.transport.disk.keeps_unflushed = true;
    c.transport.disk.fail_once_at =
        Some(c.transport.disk.mutating_ops + table::TABLE_SECTORS_USIZE);
    assert_eq!(c.purge(0, 3), Err((Status::Unknown, 0)));
    assert_eq!(disk.pending.len(), table::TABLE_SECTORS_USIZE);
    // A read-only instance never writes or flushes, even to settle the cache.
    let readonly = Service::recover(EPOCH, true, &mut disk).unwrap();
    assert_eq!(readonly.table().generation, before.generation + 1);
    assert_eq!(disk.pending.len(), table::TABLE_SECTORS_USIZE);
    // A writable fresh instance recovers the cached copy and makes it durable
    // before it serves a request.
    let mut fresh = Service::recover(EPOCH, false, &mut disk).unwrap();
    assert!(disk.pending.is_empty());
    let after = *fresh.table();
    assert_eq!(after.generation, before.generation + 1);
    // Its first upload reuses chunk 0; power is lost before the content
    // flush with only the content sectors persisted.
    disk.crash_at = Some(disk.mutating_ops + CHUNK / SECTOR);
    let mut c = Client::new(
        Local {
            service: &mut fresh,
            disk: &mut disk,
            domain: 0,
        },
        EPOCH,
        300,
    );
    assert!(c.write(1, 0, b"Nieuw", CHUNK, fill(1, 1)).is_err());
    let image = disk.crash_subset(|_| true);
    let recovered = common::recover(image.clone()).unwrap();
    assert_eq!(recovered, after);
    verify_content(&recovered, image);
}
