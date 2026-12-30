//! Table v4 (issue 1198 part D, slice 1): domain 2, used only by the desktop
//! settings service, with no collections and a private pool of chunks
//! 64..71. Covers the v2 layout of domain 0/1 commits, the upgrade commit,
//! pool isolation, a disk scope without the extension, domain isolation, the
//! refusal of a v4 copy by a v2/v3 reader and the archive refusal. Crash
//! injection of the upgrade commit is in `crash.rs`. The last section covers
//! the same points for table v5: domain 3, used only by the project service.
mod common;

use common::{fill, pattern, recover, Local, SimDisk};
use volume_core::{
    archive::{self, Sink, Source},
    checksum_update,
    client::Client,
    get16, get64,
    service::Service,
    table::{self, Table, VERSION, VERSION_V4, VERSION_V5},
    wire::{self, Header, SubOp},
    Status, ALL_CHUNKS, CHUNK, CHUNKS, CHUNK_SECTORS, DATA_START, EXTENSION_SECTORS,
    EXTENSION_START, FNV_OFFSET, MAX_LENGTH, OBJECTS, PROJECT_EXTENSION_START, SECTOR,
    SYSTEM_CHUNKS, TABLE_SECTORS, V4_CHUNKS, VOLUME_SECTORS, VOLUME_SECTORS_V4, VOLUME_SECTORS_V5,
};

const EPOCH: u64 = 7;

fn client<'a>(
    service: &'a mut Service,
    disk: &'a mut SimDisk,
    domain: usize,
    first_request: u64,
) -> Client<Local<'a>> {
    Client::new(
        Local {
            service,
            disk,
            domain,
        },
        EPOCH,
        first_request,
    )
}

/// Status of one raw request, so no client-side check filters it.
fn status(
    service: &mut Service,
    disk: &mut SimDisk,
    domain: usize,
    header: &Header,
    data: &[u8],
) -> Status {
    let reply = service.handle(domain, &wire::encode(header, data), disk);
    Status::from_code(i64::from(wire::header(&reply).status))
}

/// The content of `object` at `revision` must be the `fill(object, written)`
/// pattern.
fn assert_content(c: &mut Client<Local<'_>>, object: u64, revision: u64, written: u64) {
    let length = c.stat(object).unwrap().length;
    let mut seen = 0;
    c.read(object, revision, length, |offset, bytes| {
        for (index, byte) in bytes.iter().enumerate() {
            assert_eq!(*byte, pattern(object, written, offset + index));
        }
        seen += bytes.len();
    })
    .unwrap();
    assert_eq!(seen, length);
}

/// Domain 0 and 1 objects at generation 2 on `disk`, then (if `upgrade`) a
/// domain-2 object written as the upgrade commit.
fn volume(mut disk: SimDisk, upgrade: bool) -> (Service, SimDisk) {
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    client(&mut service, &mut disk, 0, 100)
        .write(0, 0, b"Doc", 5000, fill(0, 1))
        .unwrap();
    client(&mut service, &mut disk, 1, 200)
        .write(8, 0, b"Other", 300, fill(8, 1))
        .unwrap();
    if upgrade {
        client(&mut service, &mut disk, 2, 300)
            .write(16, 0, b"Settings", 2 * CHUNK + 7, fill(16, 1))
            .unwrap();
    }
    (service, disk)
}

/// `image` with each table copy (base and, in v4, extension) rewritten in
/// its slot.
fn with_copies(mut image: Vec<[u8; SECTOR]>, tables: &[Table]) -> Vec<[u8; SECTOR]> {
    for t in tables {
        let slot = Table::slot(t.generation);
        for index in 0..table::copy_sectors(t.format) {
            image[table::address(slot, index) as usize] = t.encode_sector(index);
        }
    }
    image
}

// ------------------------------------------------------------ required test 1

/// Domain 0/1 commits on a disk with room for the extension write exactly
/// the bytes they write on a 580-sector disk (whose whole-image digests
/// `table_v3.rs` pins against the 837619ef encoder) and stay v2. Neither the
/// service nor recovery touches a sector at or beyond 580.
#[test]
fn domain_0_1_commits_keep_the_v2_layout_and_never_touch_the_extension() {
    let run = |mut disk: SimDisk| {
        let mut service = Service::new(EPOCH, Table::EMPTY, false);
        let mut c = client(&mut service, &mut disk, 0, 100);
        let r = c.write(0, 0, b"Alpha", 5000, fill(0, 1)).unwrap().0;
        c.collection(0, 1, 0, b"Work").unwrap();
        let r = c.meta(0, r, 5, 7, 1).unwrap();
        c.delete(0, r).unwrap();
        client(&mut service, &mut disk, 1, 1000)
            .write(8, 0, b"Other", 10, fill(8, 1))
            .unwrap();
        (*service.table(), disk)
    };
    let (small_table, small) = run(SimDisk::new());
    let (table, large) = run(SimDisk::v4());
    assert_eq!(table.format, VERSION);
    assert_eq!(table, small_table);
    assert!(table.entries[16..].iter().all(|e| e.revision == 0));
    assert_eq!(table.clocks[2], 0);
    let settled = large.settled();
    assert_eq!(settled[..VOLUME_SECTORS as usize], small.settled()[..]);
    assert!(settled[VOLUME_SECTORS as usize..]
        .iter()
        .all(|sector| *sector == [0; SECTOR]));
    assert!(large.log.iter().all(|(_, sector)| *sector < VOLUME_SECTORS));
    let mut disk = SimDisk::from_image(settled);
    let mut recovered = Table::EMPTY;
    table::recover(&mut disk, &mut recovered).unwrap();
    assert_eq!(recovered, table);
    assert!(disk.log.iter().all(|(_, sector)| *sector < VOLUME_SECTORS));
}

// ------------------------------------------------------------ required test 2

#[test]
fn first_domain_2_write_upgrades_to_v4_and_survives_remount() {
    let (before, _) = volume(SimDisk::v4(), false);
    let before = *before.table();
    assert_eq!(before.format, VERSION);
    let (service, disk) = volume(SimDisk::v4(), true);
    let upgraded = *service.table();
    eprintln!(
        "Table={} bytes ({} entries of {} bytes)",
        core::mem::size_of::<Table>(),
        OBJECTS,
        core::mem::size_of::<table::Entry>()
    );
    assert_eq!(upgraded.format, VERSION_V4);
    assert_eq!(upgraded.clocks, [1, 1, 1, 0]);
    assert_eq!(upgraded.entries[..16], before.entries[..16]);
    assert_eq!(upgraded.collections, before.collections);
    let chunks = upgraded.entries[16].current.chunks();
    assert_eq!(chunks, [64, 65, 66]);
    let settled = disk.settled();
    let slot = Table::slot(upgraded.generation);
    assert_eq!(
        get16(&settled[(slot * TABLE_SECTORS) as usize], 8),
        VERSION_V4
    );
    // The older copy is the untouched v2 generation.
    assert_eq!(
        get16(&settled[((1 - slot) * TABLE_SECTORS) as usize], 8),
        VERSION
    );

    let mut disk = SimDisk::from_image(settled);
    let mut service = Service::recover(EPOCH, false, &mut disk).unwrap();
    assert_eq!(service.table(), &upgraded);
    assert_content(&mut client(&mut service, &mut disk, 2, 400), 16, 1, 1);
    assert_content(&mut client(&mut service, &mut disk, 0, 500), 0, 1, 1);
    assert_content(&mut client(&mut service, &mut disk, 1, 600), 8, 1, 1);
    // Later commits of every domain stay v4.
    client(&mut service, &mut disk, 0, 700)
        .write(0, 1, b"Doc", 10, fill(0, 2))
        .unwrap();
    client(&mut service, &mut disk, 2, 800)
        .write(17, 0, b"Theme", 1, fill(17, 1))
        .unwrap();
    assert_eq!(service.table().format, VERSION_V4);
    assert_eq!(service.table().clocks, [2, 1, 2, 0]);
    assert_eq!(recover(disk.settled()), Ok(*service.table()));
}

/// The upgrade from a v3 volume keeps installed provenance of domain 0.
#[test]
#[cfg(feature = "l2-install")]
fn upgrade_from_v3_keeps_installed_provenance() {
    let mut disk = SimDisk::v4();
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    let mut manifest = wire::Manifest {
        origin_revision: 90,
        origin_created: 40,
        origin_modified: 80,
        count: 2,
        ..wire::Manifest::default()
    };
    for (index, version) in manifest.versions.iter_mut().take(2).enumerate() {
        *version = wire::ManifestVersion {
            origin: 80 - index as u64,
            length: 700 + index,
            name_length: 1,
            name: [0; volume_core::NAME],
        };
        version.name[0] = b'v';
    }
    client(&mut service, &mut disk, 0, 100)
        .install(3, &manifest, (0, 0, 0), |index, offset, buffer| {
            fill(3, (2 - index) as u64)(offset, buffer)
        })
        .unwrap();
    let installed = *service.table();
    assert_eq!(installed.format, table::VERSION_V3);
    client(&mut service, &mut disk, 2, 200)
        .write(20, 0, b"Settings", 10, fill(20, 1))
        .unwrap();
    let upgraded = *service.table();
    assert_eq!(upgraded.format, VERSION_V4);
    assert_eq!(upgraded.entries[..16], installed.entries[..16]);
    assert_eq!(
        (
            upgraded.entries[3].installed,
            upgraded.entries[3].origin_revision
        ),
        (2, 90)
    );
    assert_eq!(recover(disk.settled()), Ok(upgraded));
    // An install keeps several versions, which the system domain never has.
    assert_eq!(
        client(&mut service, &mut disk, 2, 300)
            .install(21, &manifest, (0, 0, 0), |_, _, _| {})
            .unwrap_err(),
        Status::Access
    );
    assert_eq!(recover(disk.settled()), Ok(upgraded));
}

// ------------------------------------------------------------ required test 4

/// Domains 0 and 1 exhaust the shared pool while domain 2 is empty: no
/// shared allocation ever uses chunks 64..71, and the next one is Full.
/// Domain 2 then gets exactly its 8 private chunks; more is Quota.
#[test]
fn chunk_pools_are_isolated() {
    let mut disk = SimDisk::v4();
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    let mut c = client(&mut service, &mut disk, 0, 100);
    for (object, length) in [(0, MAX_LENGTH), (1, MAX_LENGTH), (2, 8 * CHUNK)] {
        c.write(object, 0, b"Shared", length, fill(object, 1))
            .unwrap();
    }
    let mut c = client(&mut service, &mut disk, 1, 200);
    for (object, length) in [(8, MAX_LENGTH), (9, 8 * CHUNK)] {
        c.write(object, 0, b"Shared", length, fill(object, 1))
            .unwrap();
    }
    // 64 shared chunks used, domain 1 holds 24 of its 40: the pool is full.
    assert_eq!(c.write(10, 0, b"More", 1, fill(10, 1)), Err(Status::Full));
    let t = *service.table();
    assert_eq!(t.format, VERSION);
    assert_eq!(t.domain_chunks(0) + t.domain_chunks(1), CHUNKS);
    assert!(t.entries.iter().all(|entry| entry
        .versions()
        .all(|version| version.chunks().iter().all(|c| usize::from(*c) < CHUNKS))));
    assert!(disk.log.iter().all(|(_, sector)| *sector < VOLUME_SECTORS));

    let mut c = client(&mut service, &mut disk, 2, 300);
    let pool = SYSTEM_CHUNKS * CHUNK;
    assert_eq!(
        c.write(16, 0, b"Big", pool + 1, fill(16, 1)),
        Err(Status::Quota)
    );
    assert_eq!(
        c.write(16, 0, b"Big", MAX_LENGTH, fill(16, 1)),
        Err(Status::Quota)
    );
    c.write(16, 0, b"Pool", pool, fill(16, 1)).unwrap();
    assert_eq!(c.write(17, 0, b"More", 1, fill(17, 1)), Err(Status::Quota));
    // A replacement counts the retained version: still bounded by the pool.
    assert_eq!(c.write(16, 1, b"Pool", 1, fill(16, 2)), Err(Status::Quota));
    assert_content(&mut c, 16, 1, 1);
    let t = *service.table();
    let chunks: Vec<u16> = t.entries[16].current.chunks().to_vec();
    assert_eq!(
        chunks,
        (CHUNKS as u16..V4_CHUNKS as u16).collect::<Vec<_>>()
    );
    assert_eq!(recover(disk.settled()), Ok(t));
}

/// Decode enforces the pools and the collection rule of domain 2: the
/// newest copy (generation 3, v4) is edited, the older v2 copy stays valid,
/// and a uniform newest copy that fails validation is Corrupt.
#[test]
fn v4_decode_refuses_foreign_pool_chunks_and_domain_2_collections() {
    let (service, disk) = volume(SimDisk::v4(), true);
    let control = *service.table();
    let image = disk.settled();
    assert_eq!(recover(with_copies(image.clone(), &[control])), Ok(control));
    let free = (0..CHUNKS as u16)
        .find(|chunk| !control.references(*chunk))
        .unwrap();
    type Edit = fn(&mut Table, u16);
    let cases: [(&str, Edit); 5] = [
        ("domain 0 chunk in the private pool (unused)", |t, _| {
            t.entries[0].current.chunks[0] = V4_CHUNKS as u16 - 1
        }),
        ("domain 2 chunk in the shared pool", |t, free| {
            t.entries[16].current.chunks[0] = free
        }),
        ("domain 2 chunk beyond every pool", |t, _| {
            t.entries[16].current.chunks[0] = V4_CHUNKS as u16
        }),
        ("domain 2 object in a collection", |t, _| {
            t.entries[16].collection = 1
        }),
        // A v3 header with domain-2 state: the clock lies in bytes a v3
        // copy reserves as zero.
        ("v3 copy with a domain 2 clock", |t, _| {
            t.format = table::VERSION_V3
        }),
    ];
    for (label, edit) in cases {
        let mut t = control;
        edit(&mut t, free);
        assert_eq!(
            recover(with_copies(image.clone(), &[t])),
            Err(Status::Corrupt),
            "{label}"
        );
    }
}

// ------------------------------------------------------------ required test 5

/// A disk scope of 580 sectors: domain-2 content and its table extension lie
/// beyond it. Each domain-2 commit is a certain abort (`Io`), the instance
/// keeps serving domains 0 and 1, and the volume mounts at the generation
/// before.
#[test]
fn disk_scope_without_the_extension_refuses_domain_2_commits_cleanly() {
    let mut disk = SimDisk::v4();
    disk.scope = Some(VOLUME_SECTORS);
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    client(&mut service, &mut disk, 0, 100)
        .write(0, 0, b"Doc", 700, fill(0, 1))
        .unwrap();
    let before = *service.table();
    let mut c = client(&mut service, &mut disk, 2, 200);
    // Content lands in the private pool.
    assert_eq!(c.write(16, 0, b"Set", 10, fill(16, 1)), Err(Status::Io));
    assert_eq!(
        c.write(16, 0, b"Set", 2 * SECTOR, fill(16, 1)),
        Err(Status::Io)
    );
    // A zero-length object writes no content, only the table copy.
    assert_eq!(c.write(16, 0, b"Set", 0, fill(16, 1)), Err(Status::Io));
    assert!(!service.uncertain());
    assert_eq!(*service.table(), before);
    let mount = |image: Vec<[u8; SECTOR]>| {
        let mut disk = SimDisk::from_image(image);
        disk.scope = Some(VOLUME_SECTORS);
        let mut recovered = Table::EMPTY;
        table::recover(&mut disk, &mut recovered).map(|()| recovered)
    };
    assert_eq!(mount(disk.settled()), Ok(before));
    // Domain 0 commits on the same instance and stays v2.
    client(&mut service, &mut disk, 0, 300)
        .write(0, 1, b"Doc", 5, fill(0, 2))
        .unwrap();
    let after = *service.table();
    assert_eq!(
        (after.format, after.generation),
        (VERSION, before.generation + 1)
    );
    assert_eq!(mount(disk.settled()), Ok(after));
}

/// A never-initialized volume is zero-scanned through the scope its caller
/// names: with the v4 scope, a stray byte in the private pool (600) or the
/// extension (660) is Corrupt; the v2 scope mounts the same image as empty
/// without reading or writing anything at or beyond sector 580.
#[test]
fn unmarked_volume_zero_scan_follows_the_named_scope() {
    for stray in [600, 660] {
        let mut image = vec![[0; SECTOR]; VOLUME_SECTORS_V4 as usize];
        image[stray][17] = 1;
        let mut disk = SimDisk::from_image(image.clone());
        let mut out = Table::EMPTY;
        assert_eq!(
            table::recover_with_state_scoped(&mut disk, &mut out, VOLUME_SECTORS_V4),
            Err(Status::Corrupt),
            "{stray}"
        );
        let mut service = Service::new(EPOCH, Table::EMPTY, false);
        assert_eq!(
            service.mount_scoped(&mut disk, VOLUME_SECTORS_V4),
            Err(Status::Corrupt)
        );
        // #1209: after a head check the same scope is unclaimed, not Corrupt:
        // it is refused, with nothing written or flushed.
        let mut disk = SimDisk::from_image(image.clone());
        let mut service = Service::new(EPOCH, Table::EMPTY, false);
        assert_eq!(
            service.mount_or_refuse(&mut disk, VOLUME_SECTORS_V4),
            Ok(true)
        );
        assert!(service.refused(), "{stray}");
        assert_eq!(disk.mutating_ops, 0, "{stray}");
        assert_eq!(disk.settled(), image, "{stray}");

        let mut disk = SimDisk::from_image(image.clone());
        disk.scope = Some(VOLUME_SECTORS);
        assert_eq!(
            table::recover_with_state_scoped(&mut disk, &mut out, VOLUME_SECTORS),
            Ok(false)
        );
        let mut service = Service::new(EPOCH, Table::EMPTY, false);
        assert_eq!(service.mount_scoped(&mut disk, VOLUME_SECTORS), Ok(()));
        assert_eq!(
            service.mount(&mut SimDisk::from_image(image.clone())),
            Ok(())
        );
        assert_eq!(disk.settled(), image, "{stray}");
    }
    // A clean unmarked v4 volume still mounts empty under the full scope.
    let mut clean = SimDisk::from_image(vec![[0; SECTOR]; VOLUME_SECTORS_V4 as usize]);
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    assert_eq!(service.mount_scoped(&mut clean, VOLUME_SECTORS_V4), Ok(()));
    let mut clean = SimDisk::from_image(vec![[0; SECTOR]; VOLUME_SECTORS_V4 as usize]);
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    assert_eq!(
        service.mount_or_refuse(&mut clean, VOLUME_SECTORS_V4),
        Ok(false)
    );
    assert!(!service.refused());
}

/// A service that replaces one that had a volume never starts an empty volume.
#[test]
fn a_replacement_refuses_a_disk_that_became_blank() {
    let mut disk = SimDisk::from_image(vec![[0; SECTOR]; VOLUME_SECTORS_V4 as usize]);
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    service.expect_volume();
    assert_eq!(
        service.mount_or_refuse(&mut disk, VOLUME_SECTORS_V4),
        Err(Status::Corrupt)
    );
    // With the volume still there it mounts.
    volume_core::table::write_format_marker(&mut disk).unwrap();
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    service.expect_volume();
    assert_eq!(
        service.mount_or_refuse(&mut disk, VOLUME_SECTORS_V4),
        Ok(false)
    );
    assert!(service.holds_volume());
}

/// #1209: md v1.2 (device sector 8) and LUKS2 secondary headers (16 and 32
/// KiB) fall inside the table slots. Unsealed foreign bytes there are an
/// unclaimed scope too: refused, never read as a damaged table of ours.
#[test]
fn unclaimed_bytes_in_the_table_slots_are_refused_unchanged() {
    for (index, magic) in [
        (4usize, &[0xfc, 0x4e, 0x2b, 0xa9][..]),
        (28, b"SKUL\xba\xbe"),
        (60, b"SKUL\xba\xbe"),
    ] {
        let mut image = vec![[0; SECTOR]; VOLUME_SECTORS_V4 as usize];
        image[index][..magic.len()].copy_from_slice(magic);
        let mut disk = SimDisk::from_image(image.clone());
        let mut service = Service::new(EPOCH, Table::EMPTY, false);
        assert_eq!(
            service.mount_or_refuse(&mut disk, VOLUME_SECTORS_V4),
            Ok(true),
            "{index}"
        );
        assert!(service.refused(), "{index}");
        assert_eq!(disk.mutating_ops, 0, "{index}");
        assert_eq!(disk.settled(), image, "{index}");
        // Without a head check the same bytes still stop the service.
        let mut disk = SimDisk::from_image(image.clone());
        let mut service = Service::new(EPOCH, Table::EMPTY, false);
        assert_eq!(
            service.mount_scoped(&mut disk, VOLUME_SECTORS_V4),
            Err(Status::Corrupt),
            "{index}"
        );
    }
    // Anything we sealed or marked stays Corrupt even with a head check.
    let mut disk = SimDisk::from_image(vec![[0; SECTOR]; VOLUME_SECTORS_V4 as usize]);
    table::write_format_marker(&mut disk).unwrap();
    let mut marked = disk.settled();
    marked[4][..4].copy_from_slice(&[0xfc, 0x4e, 0x2b, 0xa9]);
    let mut disk = SimDisk::from_image(marked);
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    assert_eq!(
        service.mount_or_refuse(&mut disk, VOLUME_SECTORS_V4),
        Err(Status::Corrupt)
    );
}

// ------------------------------------------------------------ required test 6

/// A client bound to domain d addresses only objects 8d..8d+7, for d in
/// 0..3; object 24 and beyond is Range for everyone.
#[test]
fn domain_2_is_isolated_like_domains_0_and_1() {
    let (mut service, mut disk) = volume(SimDisk::v4(), true);
    let durable = *service.table();
    let id = std::cell::Cell::new(1000);
    let header = |operation: u16, object: u64| {
        id.set(id.get() + 1);
        let mut h = Header::new(operation, id.get(), EPOCH, object);
        match operation {
            wire::READ => {
                h.revision = 1;
                h.count = 1;
            }
            wire::DELETE | wire::VERSION_STAT => h.revision = 1,
            wire::BEGIN => {
                h.aux = 1;
                h.length = 1;
                h.name_length = 1;
            }
            _ => {}
        }
        h
    };
    let foreign = [
        (2, 0),
        (2, 7),
        (2, 8),
        (2, 15),
        (0, 16),
        (0, 23),
        (1, 16),
        (1, 23),
        (0, 8),
        (1, 0),
    ];
    for (domain, object) in foreign {
        for operation in [
            wire::STAT,
            wire::READ,
            wire::DELETE,
            wire::VERSION_STAT,
            wire::BEGIN,
        ] {
            let h = header(operation, object);
            let data: &[u8] = if operation == wire::BEGIN { b"x" } else { &[] };
            assert_eq!(
                status(&mut service, &mut disk, domain, &h, data),
                Status::Access,
                "domain {domain} object {object} operation {operation}"
            );
        }
    }
    for domain in 0..3 {
        let h = header(wire::STAT, OBJECTS as u64);
        assert_eq!(
            status(&mut service, &mut disk, domain, &h, &[]),
            Status::Range
        );
    }
    assert_eq!(*service.table(), durable);
    assert!(service.session(0).is_none() && service.session(2).is_none());
    // Each domain still reaches its own objects.
    for (domain, object) in [(0, 0), (1, 8), (2, 16)] {
        let h = header(wire::STAT, object);
        assert_eq!(status(&mut service, &mut disk, domain, &h, &[]), Status::Ok);
    }
}

/// Domain 2 has no collections: every collection operation or non-zero
/// collection field is Invalid; the same requests without a collection
/// succeed.
#[test]
fn domain_2_collection_selectors_are_invalid() {
    let (mut service, mut disk) = volume(SimDisk::v4(), true);
    let durable = *service.table();
    let mut c = client(&mut service, &mut disk, 2, 1000);
    assert_eq!(c.collection(2, 1, 0, b"Work"), Err((Status::Invalid, 0)));
    assert_eq!(c.collection_stat(2, 1).map(|_| ()), Err(Status::Invalid));
    assert_eq!(c.meta(16, 1, 5, 7, 1), Err((Status::Invalid, 0)));
    let mut entries = [wire::ListEntry::EMPTY; volume_core::PER_DOMAIN];
    assert_eq!(c.list_filtered(2, 1, &mut entries), Err(Status::Invalid));
    let sub = |collection| SubOp {
        index: 0,
        op: wire::SUB_META,
        collection,
        tags: 3,
        expected: 1,
        kind: 0,
    };
    assert_eq!(c.transact(2, &[sub(1)]), Err(Status::Invalid));
    #[cfg(feature = "l2-install")]
    {
        assert_eq!(
            c.install_collection(2, 1, b"Old", 17),
            Err((Status::Invalid, 0))
        );
        assert_eq!(
            c.collection_provenance(2, 1, 1).map(|_| ()),
            Err((Status::Invalid, 0))
        );
    }
    #[cfg(feature = "content-search")]
    assert_eq!(
        c.search(2, 1, b"Set", &mut entries).map(|_| ()),
        Err(Status::Invalid)
    );
    assert_eq!(*c.transport.service.table(), durable);
    // Controls: the same operations without a collection.
    assert_eq!(c.list(2, &mut entries).map(|(count, _)| count), Ok(1));
    let revision = c.meta(16, 1, 5, 7, 0).unwrap();
    c.transact(
        2,
        &[SubOp {
            expected: revision,
            ..sub(0)
        }],
    )
    .unwrap();
    assert_eq!(c.domain_stat(2).map(|(_, clock)| clock), Ok(3));
}

// ------------------------------------------------- v2/v3 readers refuse v4

/// The 5b2ffb77a decoder accepts header versions 2 and 3 only and refuses
/// every other value with Corrupt (pinned there by
/// `unknown_table_versions_are_refused_on_a_plain_copy`, which listed 4).
/// A v4 copy carries 4 in that field; and its attempt digest covers the
/// extension, so a reader that reads only the 34 base sectors also fails
/// the digest check. Computed here independently of `table.rs`.
#[test]
fn v2_v3_readers_refuse_every_v4_copy() {
    let (service, disk) = volume(SimDisk::v4(), true);
    let image = disk.settled();
    let slot = Table::slot(service.table().generation);
    let base = &image[(slot * TABLE_SECTORS) as usize..((slot + 1) * TABLE_SECTORS) as usize];
    let first = (EXTENSION_START + slot * EXTENSION_SECTORS) as usize;
    let extension = &image[first..first + EXTENSION_SECTORS as usize];
    let header = &base[0];
    assert_eq!(get16(header, 8), VERSION_V4);
    assert!(![VERSION, table::VERSION_V3].contains(&get16(header, 8)));
    let attempt = get64(header, 496);
    let digest = |sectors: &mut dyn Iterator<Item = &[u8; SECTOR]>| {
        sectors.fold(FNV_OFFSET, |digest, sector| {
            checksum_update(digest, &sector[..488])
        })
    };
    assert_ne!(digest(&mut base.iter()), attempt);
    assert_eq!(digest(&mut base.iter().chain(extension)), attempt);
    // Extension sectors are bound to their slot and to indices 34..49.
    for (offset, sector) in extension.iter().enumerate() {
        let index = TABLE_SECTORS as usize + offset;
        let sum = checksum_update(
            checksum_update(FNV_OFFSET, &[slot as u8, index as u8]),
            &sector[..504],
        );
        assert_eq!(get64(sector, 504), sum, "extension sector {offset}");
        assert_eq!(get64(sector, 488), service.table().generation);
        assert_eq!(get64(sector, 496), attempt);
    }
}

// ------------------------------------------------------------------- archive

struct Discard;
impl Sink for Discard {
    fn put(&mut self, _: &[u8]) -> Result<(), Status> {
        Ok(())
    }
}

struct Empty;
impl Source for Empty {
    fn get(&mut self, _: &mut [u8]) -> Result<usize, Status> {
        Ok(0)
    }
}

/// Archives cover domains 0 and 1; domain 2 is refused before any request.
#[test]
fn archives_refuse_domain_2() {
    let (mut service, mut disk) = volume(SimDisk::v4(), true);
    let mut c = client(&mut service, &mut disk, 2, 1000);
    let first = c.next_request_id();
    assert!(matches!(
        archive::export(&mut c, 2, &mut Discard),
        Err(Status::Invalid)
    ));
    assert!(matches!(
        archive::export_v2(&mut c, 2, &mut Discard),
        Err(Status::Invalid)
    ));
    let mut scratch = vec![0u8; MAX_LENGTH].into_boxed_slice();
    let scratch: &mut [u8; MAX_LENGTH] = (&mut *scratch).try_into().unwrap();
    assert!(matches!(
        archive::restore(&mut Empty, scratch, &mut c, 2),
        Err((Status::Invalid, _))
    ));
    assert_eq!(c.next_request_id(), first);
}

// ------------------------------------------------------- additional checks

/// v4 is sticky at recovery too: a newer copy with an older format next to
/// a v4 copy is Corrupt, never a mount without domain 2. The same content
/// as a v4 copy mounts (an empty domain 2 is a valid v4 state).
#[test]
fn a_newer_v2_or_v3_copy_after_a_v4_copy_is_corrupt() {
    let (mut service, mut disk) = volume(SimDisk::v4(), true);
    client(&mut service, &mut disk, 0, 400)
        .write(0, 1, b"Doc", 10, fill(0, 2))
        .unwrap();
    let mut t = *service.table();
    assert_eq!((t.generation, t.format), (4, VERSION_V4));
    // Same generation without domain-2 state; the clocks still add up.
    t.entries[16] = Table::EMPTY.entries[16];
    t.clocks = [t.clocks[0] + t.clocks[2], t.clocks[1], 0, 0];
    let image = disk.settled();
    assert_eq!(recover(with_copies(image.clone(), &[t])), Ok(t));
    // Control: the same newer copy in v4 mounts, so only the format fails below.
    let mut newer_v4 = t;
    newer_v4.generation += 1;
    newer_v4.clocks[0] += 1;
    assert_eq!(
        recover(with_copies(image.clone(), &[newer_v4])),
        Ok(newer_v4)
    );
    // Same generation (replaces the v4 copy in its slot) and one newer
    // generation (lands in the other slot, next to the v4 copy).
    for (format, newer) in [VERSION, table::VERSION_V3]
        .into_iter()
        .flat_map(|format| [(format, 0), (format, 1)])
    {
        let mut older = t;
        older.format = format;
        older.generation += newer;
        older.clocks[0] += newer;
        assert_eq!(
            recover(with_copies(image.clone(), &[older])),
            Err(Status::Corrupt),
            "format {format}, generation +{newer}"
        );
    }
}

/// A failed extension write of a domain-2 commit with content is a certain
/// abort on a live instance: `Io`, no Unknown state, the table and the
/// private pool unchanged, and the same write then succeeds.
#[test]
fn failed_extension_write_aborts_one_commit_and_a_retry_succeeds() {
    let (mut service, mut disk) = volume(SimDisk::v4(), false);
    let before = *service.table();
    let write = |service: &mut Service, disk: &mut SimDisk, first_request| {
        client(service, disk, 2, first_request).write(
            16,
            0,
            b"Settings",
            2 * CHUNK + 7,
            fill(16, 1),
        )
    };
    let mut reference = disk.clone();
    write(&mut Service::new(EPOCH, before, false), &mut reference, 300).unwrap();
    let first = reference
        .log
        .iter()
        .filter(|(op, _)| !matches!(op, common::Op::Read))
        .position(|(op, sector)| matches!(op, common::Op::Write) && *sector >= EXTENSION_START)
        .unwrap();
    disk.fail_once_at = Some(first);
    assert_eq!(write(&mut service, &mut disk, 300), Err(Status::Io));
    assert!(!service.uncertain());
    assert_eq!(*service.table(), before);
    assert_eq!(service.table().domain_chunks(2), 0);
    assert_eq!(recover(disk.settled()), Ok(before));
    write(&mut service, &mut disk, 400).unwrap();
    let after = *service.table();
    assert_eq!((after.format, after.domain_chunks(2)), (VERSION_V4, 3));
    assert_eq!(recover(disk.settled()), Ok(after));
    assert_content(&mut client(&mut service, &mut disk, 2, 500), 16, 1, 1);
}

/// Sectors of the system domain that hold content.
fn system_content(disk: &SimDisk) -> usize {
    let first = (volume_core::DATA_START + CHUNKS as u64 * CHUNK_SECTORS) as usize;
    disk.settled()[first..first + SYSTEM_CHUNKS * CHUNK_SECTORS as usize]
        .iter()
        .filter(|sector| **sector != [0; SECTOR])
        .count()
}

#[test]
fn domain_2_keeps_no_earlier_version_and_never_runs_full() {
    let (mut service, mut disk) = volume(SimDisk::v4(), false);
    let mut c = client(&mut service, &mut disk, 2, 1000);
    // Seven records of one chunk leave one chunk for the next save.
    for round in 0..3 {
        for object in 16..23 {
            let revision = c.stat(object).map_or_else(|e| e.1, |s| s.revision);
            assert_eq!(revision, round);
            c.write(object, revision, b"record", CHUNK, fill(object, round + 1))
                .unwrap();
        }
    }
    c.delete(16, 3).unwrap();
    assert_eq!(c.restore(16, 4, 1).unwrap_err().0, Status::NotFound);
    assert_eq!(service.table().domain_chunks(2), 6);
    assert_eq!(system_content(&disk), 6 * CHUNK_SECTORS as usize);
}

/// A chunk keeps old content when its wipe fails or when the upload that wrote
/// it never completes. A shorter record that takes the chunk clears the rest.
#[test]
fn a_short_record_leaves_nothing_behind_it_in_a_chunk_that_held_more() {
    for upload_fails in [false, true] {
        let (mut service, mut disk) = volume(SimDisk::v4(), true);
        disk.keeps_unflushed = true;
        let kept = system_content(&disk);
        let long = |service: &mut Service, disk: &mut SimDisk| {
            client(service, disk, 2, 400).write(17, 0, b"secret", CHUNK, fill(17, 1))
        };
        if upload_fails {
            // Eight data sectors, then the flush of the commit.
            disk.fail_once_at = Some(disk.mutating_ops + CHUNK_SECTORS as usize);
            assert_eq!(long(&mut service, &mut disk).unwrap_err(), Status::Io);
        } else {
            long(&mut service, &mut disk).unwrap();
            // The delete is one table copy and one flush; its wipe then fails.
            disk.fail_once_at =
                Some(disk.mutating_ops + table::copy_sectors(VERSION_V4) as usize + 1);
            client(&mut service, &mut disk, 2, 500)
                .delete(17, 1)
                .unwrap();
        }
        assert_eq!(system_content(&disk), kept + CHUNK_SECTORS as usize);
        let mut c = client(&mut service, &mut disk, 2, 600);
        let revision = c.stat(17).map_or_else(|e| e.1, |s| s.revision);
        c.write(17, revision, b"short", 100, fill(17, 2)).unwrap();
        assert_eq!(system_content(&disk), kept + 1, "upload: {upload_fails}");
    }
}

#[test]
fn a_failed_wipe_keeps_the_change_and_the_next_mount_repeats_it() {
    let (mut service, mut disk) = volume(SimDisk::v4(), true);
    let kept = system_content(&disk);
    client(&mut service, &mut disk, 2, 400)
        .write(17, 0, b"secret", 600, fill(17, 1))
        .unwrap();
    assert_eq!(system_content(&disk), kept + 2);
    // The delete itself: one table copy with its extension and one flush.
    disk.fail_once_at = Some(disk.mutating_ops + table::copy_sectors(VERSION_V4) as usize + 1);
    let mut c = client(&mut service, &mut disk, 2, 500);
    // `Io` would mean that nothing changed, but the delete is durable.
    c.delete(17, 1).unwrap();
    assert_eq!(c.stat(17).unwrap_err().0, Status::NotFound);
    client(&mut service, &mut disk, 0, 600)
        .write(1, 0, b"document", 10, fill(1, 1))
        .unwrap();
    assert_eq!(system_content(&disk), kept + 2);
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    service.mount_scoped(&mut disk, VOLUME_SECTORS_V4).unwrap();
    assert_eq!(system_content(&disk), kept);
}

/// LIST of domain 2 pages like domains 0 and 1 (more objects than
/// `LIST_MAX` per reply) without tripping the collection refusal.
#[test]
fn domain_2_listing_is_paged() {
    let (mut service, mut disk) = volume(SimDisk::v4(), false);
    let mut c = client(&mut service, &mut disk, 2, 300);
    for object in 16..21 {
        c.write(object, 0, b"Key", 1, fill(object, 1)).unwrap();
    }
    let mut entries = [wire::ListEntry::EMPTY; volume_core::PER_DOMAIN];
    let (count, _) = c.list(2, &mut entries).unwrap();
    assert_eq!(count, 5);
    let objects: Vec<u64> = entries[..count].iter().map(|e| e.object).collect();
    assert_eq!(objects, [16, 17, 18, 19, 20]);
}

// ---------------------------------------------------------- table v5, domain 3

/// `volume` on a disk with room for v5, then a domain-3 object as the
/// upgrade commit from v2 or (if `system`) from v4.
fn projects(system: bool) -> (Service, SimDisk) {
    let (mut service, mut disk) = volume(SimDisk::v5(), system);
    client(&mut service, &mut disk, 3, 900)
        .write(24, 0, b"Project", 2 * CHUNK + 7, fill(24, 1))
        .unwrap();
    (service, disk)
}

/// The sum `RUST_VOLUME` in tests/test_volume_disk_v5.py, which rebuilds this
/// volume with the independent encoder.
#[test]
fn v5_volume_matches_the_independent_reader() {
    let sum = projects(true)
        .1
        .settled()
        .iter()
        .fold(FNV_OFFSET, |sum, sector| checksum_update(sum, sector));
    assert_eq!(sum, 0x192f_e0ea_bbc0_efd5);
}

/// The first domain-3 write upgrades a v2 and a v4 volume to v5 without
/// touching what the other domains hold; later commits of all stay v5.
#[test]
fn first_domain_3_write_upgrades_to_v5_and_survives_remount() {
    for system in [false, true] {
        let (before, _) = volume(SimDisk::v5(), system);
        let before = *before.table();
        assert_eq!(before.format, [VERSION, VERSION_V4][usize::from(system)]);
        let (service, disk) = projects(system);
        let upgraded = *service.table();
        assert_eq!(upgraded.format, VERSION_V5);
        assert_eq!(upgraded.clocks, [1, 1, u64::from(system), 1]);
        assert_eq!(upgraded.entries[..24], before.entries[..24]);
        assert_eq!(upgraded.collections, before.collections);
        assert_eq!(upgraded.entries[24].current.chunks(), [76, 77, 78]);

        let mut disk = SimDisk::from_image(disk.settled());
        let mut service = Service::recover(EPOCH, false, &mut disk).unwrap();
        assert_eq!(service.table(), &upgraded);
        for (domain, object) in [(3, 24), (0, 0), (1, 8)] {
            let mut c = client(&mut service, &mut disk, domain, 1000 + object);
            assert_content(&mut c, object, 1, 1);
        }
        for (domain, object) in [(0, 1), (1, 9), (2, 17), (3, 25)] {
            client(&mut service, &mut disk, domain, 2000 + 10 * object)
                .write(object, 0, b"Later", 1, fill(object, 1))
                .unwrap();
        }
        assert_eq!(service.table().format, VERSION_V5);
        assert_eq!(recover(disk.settled()), Ok(*service.table()));
    }
}

/// Every project at full length with its whole history still leaves room for
/// one more save, whatever the other domains use; and domain 3 takes nothing
/// from them. Trash counts as well: a deleted object keeps its versions.
#[test]
fn a_project_save_never_fails_for_lack_of_space() {
    let mut disk = SimDisk::v5();
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    for (domain, object, length) in [
        (0, 0, MAX_LENGTH),
        (0, 1, MAX_LENGTH),
        (0, 2, 8 * CHUNK),
        (1, 8, MAX_LENGTH),
        (1, 9, 8 * CHUNK),
        (2, 16, SYSTEM_CHUNKS * CHUNK),
    ] {
        client(&mut service, &mut disk, domain, 10 + object)
            .write(object, 0, b"Full", length, fill(object, 1))
            .unwrap();
    }
    let others = service.table().entries[..24].to_vec();
    let mut c = client(&mut service, &mut disk, 3, 1000);
    // Four rounds: the fourth finds two retained versions of every object.
    for round in 0..4 {
        for object in 24..32 {
            c.write(
                object,
                round,
                b"Project",
                MAX_LENGTH,
                fill(object, round + 1),
            )
            .unwrap_or_else(|e| panic!("object {object} round {round}: {e:?}"));
        }
    }
    assert_eq!(c.transport.service.table().domain_chunks(3), 8 * 48);
    c.delete(24, 4).unwrap();
    c.write(25, 4, b"Project", MAX_LENGTH, fill(25, 5)).unwrap();
    for object in 26..32 {
        assert_content(&mut c, object, 4, 4);
    }
    let t = *service.table();
    assert_eq!(t.entries[..24], others[..]);
    assert_eq!(recover(disk.settled()), Ok(t));
}

/// Decode refuses a domain-3 chunk outside its own pool, in particular the
/// numbers that cover the v4 extension, and any domain-3 state in a v4 copy.
#[test]
fn v5_decode_refuses_foreign_chunks_and_older_headers() {
    let (service, disk) = projects(true);
    let control = *service.table();
    let image = disk.settled();
    assert_eq!(recover(with_copies(image.clone(), &[control])), Ok(control));
    type Edit = fn(&mut Table);
    let cases: [(&str, Edit); 7] = [
        ("shared pool", |t| t.entries[24].current.chunks[0] = 63),
        ("settings pool", |t| t.entries[24].current.chunks[0] = 71),
        ("v4 extension", |t| t.entries[24].current.chunks[0] = 75),
        ("beyond every pool", |t| {
            t.entries[24].current.chunks[0] = ALL_CHUNKS as u16
        }),
        ("domain 0 in the project pool", |t| {
            t.entries[0].current.chunks[0] = 100
        }),
        ("collection", |t| t.entries[24].collection = 1),
        ("v4 copy with a domain 3 clock", |t| t.format = VERSION_V4),
    ];
    for (label, edit) in cases {
        let mut t = control;
        edit(&mut t);
        assert_eq!(
            recover(with_copies(image.clone(), &[t])),
            Err(Status::Corrupt),
            "{label}"
        );
    }
    // Sticky: a newer v4 copy without domain-3 state beside a v5 copy.
    let mut older = control;
    older.entries[24] = Table::EMPTY.entries[24];
    older.clocks = [older.clocks[0] + 2, older.clocks[1], older.clocks[2], 0];
    older.generation += 1;
    older.request_id = older.entries[0].request_id;
    assert_eq!(older.clocks.iter().sum::<u64>(), older.generation);
    let mut newer = older;
    newer.format = VERSION_V5;
    assert_eq!(recover(with_copies(image.clone(), &[newer])), Ok(newer));
    older.format = VERSION_V4;
    assert_eq!(recover(with_copies(image, &[older])), Err(Status::Corrupt));
}

/// On a disk scope that ends where v4 does, a domain-3 commit is a certain
/// abort and the volume stays v4 for the others. A v5 volume does not mount
/// there at all: the service never guesses without domain 3.
#[test]
fn disk_scope_without_domain_3_refuses_it_cleanly() {
    let (mut service, mut disk) = volume(SimDisk::v5(), true);
    disk.scope = Some(VOLUME_SECTORS_V4);
    let before = *service.table();
    let mut c = client(&mut service, &mut disk, 3, 900);
    for length in [0, 10, 2 * SECTOR] {
        assert_eq!(
            c.write(24, 0, b"Project", length, fill(24, 1)),
            Err(Status::Io)
        );
    }
    assert!(!service.uncertain());
    assert_eq!(*service.table(), before);
    client(&mut service, &mut disk, 2, 1000)
        .write(16, 1, b"Settings", 5, fill(16, 2))
        .unwrap();
    assert_eq!(service.table().format, VERSION_V4);

    let (_, mut disk) = projects(true);
    disk.scope = Some(VOLUME_SECTORS_V4);
    assert!(matches!(
        Service::recover(EPOCH, false, &mut disk),
        Err(Status::Io)
    ));
}

/// The zero scan of an unmarked volume covers the project pool and the v5
/// extension when the caller names the v5 scope, and nothing beyond v4 else.
#[test]
fn unmarked_zero_scan_covers_the_project_pool() {
    for stray in [
        VOLUME_SECTORS_V4,
        PROJECT_EXTENSION_START,
        VOLUME_SECTORS_V5 - 1,
    ] {
        let mut disk = SimDisk::v5();
        disk.durable[stray as usize][17] = 1;
        let mut out = Table::EMPTY;
        let mut scan = |sectors| table::recover_with_state_scoped(&mut disk, &mut out, sectors);
        assert_eq!(scan(VOLUME_SECTORS_V5), Err(Status::Corrupt), "{stray}");
        assert_eq!(scan(VOLUME_SECTORS_V4), Ok(false), "{stray}");
    }
}

/// Domain 3 reaches objects 24..31 only and nobody else reaches those; it
/// has no collections and no archive.
#[test]
fn domain_3_is_isolated_and_has_no_collections_or_archive() {
    let (mut service, mut disk) = projects(true);
    let durable = *service.table();
    for (domain, object) in [
        (3, 0),
        (3, 8),
        (3, 16),
        (3, 23),
        (0, 24),
        (1, 24),
        (2, 24),
        (2, 31),
    ] {
        for operation in [wire::STAT, wire::DELETE, wire::PURGE] {
            let mut h = Header::new(operation, 5000, EPOCH, object);
            h.revision = u64::from(operation != wire::STAT);
            assert_eq!(
                status(&mut service, &mut disk, domain, &h, &[]),
                Status::Access,
                "domain {domain} object {object} operation {operation}"
            );
        }
    }
    let mut c = client(&mut service, &mut disk, 3, 6000);
    assert_eq!(c.collection(3, 1, 0, b"Work"), Err((Status::Invalid, 0)));
    assert_eq!(c.meta(24, 1, 5, 7, 1), Err((Status::Invalid, 0)));
    assert!(matches!(
        archive::export(&mut c, 3, &mut Discard),
        Err(Status::Invalid)
    ));
    let mut entries = [wire::ListEntry::EMPTY; volume_core::PER_DOMAIN];
    assert_eq!(c.list(3, &mut entries).map(|(count, _)| count), Ok(1));
    assert_eq!(*service.table(), durable);
}

/// Only the project domain may replace the current version. The older ones stay.
#[test]
fn a_replacing_commit_keeps_the_history_and_only_domain_3_may_use_it() {
    for domain in [0usize, 1, 2, 3] {
        let (mut service, mut disk) = projects(true);
        let object = (domain * volume_core::PER_DOMAIN) as u64 + 5;
        let mut c = client(&mut service, &mut disk, domain, 6000);
        for revision in 0..3 {
            let content = fill(object, revision + 1);
            c.write(object, revision, b"name", 100, content).unwrap();
        }
        let id = c
            .write_partial(object, 3, b"name", 700, 700, fill(object, 4))
            .unwrap();
        let before = *service.table();
        let mut h = Header::new(wire::COMMIT, id, EPOCH, object);
        (h.revision, h.aux, h.count) = (3, 700, wire::REPLACE + 1);
        let refused = status(&mut service, &mut disk, domain, &h, &[]);
        assert_eq!(refused, Status::Invalid);
        h.count = wire::REPLACE;
        let result = status(&mut service, &mut disk, domain, &h, &[]);
        let table = common::recover(disk.settled()).unwrap();
        assert_eq!(&table, service.table());
        if domain != 3 {
            assert_eq!(result, Status::Access);
            assert_eq!(table, before);
            continue;
        }
        assert_eq!(result, Status::Ok);
        let old = before.entries[object as usize];
        let new = table.entries[object as usize];
        assert_eq!((new.revision, new.current.revision), (4, 4));
        assert_eq!((new.current.length, new.history), (700, old.history));
        // The room of the replaced version is free again.
        assert!(!old.current.chunks().iter().any(|c| table.references(*c)));
        // It cannot be used twice, and the next ordinary save keeps history.
        let again = status(&mut service, &mut disk, domain, &h, &[]);
        assert_eq!(again, Status::Invalid);
        let mut c = client(&mut service, &mut disk, domain, 7000);
        c.write(object, 4, b"name", 10, fill(object, 5)).unwrap();
        let entry = service.table().entries[object as usize];
        let kept: Vec<_> = entry.history[..entry.history_count]
            .iter()
            .map(|v| v.revision)
            .collect();
        assert_eq!(kept, [4, 2]);
    }
}

/// Reading ahead must not make a sector count that the scan does not need: one that
/// cannot be read keeps the volume closed only when the scan reaches it.
#[test]
fn an_unreadable_sector_after_the_deciding_one_changes_nothing() {
    let recovered = |image: &[[u8; SECTOR]], bad| {
        let mut disk = SimDisk::from_image(image.to_vec());
        disk.bad_sector = bad;
        let mut table = Table::EMPTY;
        table::recover(&mut disk, &mut table).map(|_| table)
    };
    let (before, _) = volume(SimDisk::v4(), false);
    let (service, disk) = volume(SimDisk::v4(), true);
    let mut image = disk.settled();
    let extension = table::address(Table::slot(service.table().generation), TABLE_SECTORS);
    // Control: a whole copy needs every sector of its extension.
    assert_eq!(recovered(&image, Some(extension + 1)), Err(Status::Io));
    // A torn copy is refused at its first extension sector; the older copy counts.
    image[extension as usize] = [0; SECTOR];
    let older = recovered(&image, None).unwrap();
    assert_eq!(older.format, before.table().format);
    assert_eq!(recovered(&image, Some(extension + 1)), Ok(older));
    assert_eq!(recovered(&image, Some(extension)), Err(Status::Io));

    // Without tables, the first sector with content tells that the disk is not blank.
    let mut image = SimDisk::v4().settled();
    image[DATA_START as usize] = [7; SECTOR];
    let foreign = recovered(&image, None);
    assert!(foreign.is_err() && foreign != Err(Status::Io));
    assert_eq!(recovered(&image, Some(DATA_START + 1)), foreign);
    assert_eq!(recovered(&image, Some(DATA_START)), Err(Status::Io));
}
