//! W1 of the catalog v2 service wiring (S09-CATALOG-V2-WIRING.md): the
//! service mounts through the v2 mount rule (5.3), still writes v1, and
//! reports catalog level 2 in INFO `offset` in every mount state (3.4).
//! Covers the service side of N-V2, N-V3 and N-V6, the INFO row of N-V20
//! and B-3. A v2-mounted catalog is read-only until W2.
mod common;

use common::*;
use destination_core::{
    catalog::{
        self,
        v2::{Attributes, CopyV2},
        Catalog,
    },
    service::{State, CATALOG_LEVEL},
    wire, Status, MAX_ENTRIES, SECTOR,
};

fn two_entries() -> (Vec<[u8; SECTOR]>, Catalog, u64) {
    let mut h = H::formatted();
    let e1 = h.export(1, &archive(1, 2, 700, 3));
    h.export(1, &archive(2, 1, 300, 5));
    let image = h.disk.durable.clone();
    let catalog = catalog::decode(&copy_of(&image, 0), SECTORS).unwrap();
    (image, catalog, e1)
}

/// The normalised copy of `lower` at `sequence` (3.3).
fn upgraded(lower: &Catalog, sequence: u64) -> [u8; catalog::COPY] {
    let mut catalog = *lower;
    catalog.sequence = sequence;
    CopyV2 {
        catalog,
        attributes: [Attributes::default(); MAX_ENTRIES],
    }
    .encode(SECTORS)
    .unwrap()
}

fn assert_level(h: &mut H, expected: Status, case: &str) {
    let (status, header, _) = h.info();
    assert_eq!(status, expected, "{case}");
    assert_eq!(header.offset, CATALOG_LEVEL, "{case}");
}

/// N-V20 INFO row: `offset` 2 in mounted, safe path, blank, failed and
/// `Corrupt`. Kills: a level reported only while mounted, or left 0.
#[test]
fn info_reports_level_2_in_every_mount_state() {
    assert_eq!(CATALOG_LEVEL, 2);
    let mut h = H::formatted();
    assert_level(&mut h, Status::Ok, "mounted");

    let mut h = H::blank();
    assert_eq!(h.svc.state(), State::Blank);
    assert_level(&mut h, Status::NotFound, "blank");

    let mut disk = SimDisk::new(SECTORS);
    disk.fault(|op, _| (op == Op::Flush).then(|| Fault::code(-12)));
    let mut h = H::boot(disk);
    assert_eq!(h.svc.state(), State::Failed { no_device: false });
    h.disk.fault = None;
    assert_level(&mut h, Status::Io, "failed");

    let (mut image, _, _) = two_entries();
    image[1][100] ^= 0xff;
    image[6][3] ^= 0xff;
    let mut h = H::cold(image);
    assert_eq!(h.svc.state(), State::Corrupt);
    assert_level(&mut h, Status::Corrupt, "corrupt");

    let mut h = H::formatted();
    assert_eq!(h.bind(1, wire::BIND_EXPORT, 0), Status::Ok);
    let entry = wire::header(&h.create(1, b"x").reply.unwrap()).entry;
    h.disk
        .fault(|op, _| matches!(op, Op::Write(_)).then(|| Fault::code(-12)));
    let mut offset = 0;
    loop {
        let outcome = h.append(1, entry, offset, &[7; 160]);
        if outcome.status != Status::Ok {
            assert_eq!(outcome.status, Status::Io);
            break;
        }
        offset += 160;
    }
    h.disk.fault = None;
    assert!(h.svc.safe_path());
    assert_level(&mut h, Status::Ok, "safe path");
}

/// N-V3, v2 side: the U2 window (v2 n+1 in one slot, v1 n in the other)
/// mounts the v2 copy with the v1 entries and `next_free`, writes nothing,
/// and refuses every write while the v2 commits are absent (W1).
/// Kills: a v1 commit over a v2 copy; a write at mount; a v1-only mount.
#[test]
fn upgrade_window_mounts_v2_read_only() {
    let (base, lower, e1) = two_entries();
    let higher = upgraded(&lower, lower.sequence + 1);
    for slot in 0..2 {
        let mut image = base.clone();
        put_copy(&mut image, slot, &higher);
        let mut h = H::cold(image);
        assert_eq!(h.svc.state(), State::Mounted, "slot {slot}");
        let mut expected = lower;
        expected.sequence += 1;
        assert_eq!(*h.svc.catalog(), expected, "slot {slot}");
        assert_eq!(h.disk.writes, 0, "slot {slot}");
        assert_eq!(h.list_ids(0).1.len(), 2, "slot {slot}");
        assert_eq!(h.bind(2, wire::BIND_VERIFY, e1), Status::Ok, "slot {slot}");
        assert_eq!(h.verify_entry(2, e1), Status::Ok, "slot {slot}");
        assert_eq!(h.control(req(wire::FORMAT), &[]).status, Status::Access);
        assert_eq!(h.bind(1, wire::BIND_EXPORT, 0), Status::Ok);
        assert_eq!(h.create(1, b"y").status, Status::Access, "slot {slot}");
        assert_eq!(h.disk.writes, 0, "slot {slot}");
    }
}

/// Two identical v2 copies mount read-only; the v1 copies of the same
/// device mount writable (N-V2 without META, which is W3).
#[test]
fn v2_pair_is_read_only_and_v1_pair_writable() {
    let (base, lower, _) = two_entries();
    let copy = upgraded(&lower, lower.sequence + 1);
    let mut image = base.clone();
    put_copy(&mut image, 0, &copy);
    put_copy(&mut image, 1, &copy);
    let mut h = H::cold(image);
    assert_eq!(h.svc.state(), State::Mounted);
    assert_eq!(h.bind(1, wire::BIND_EXPORT, 0), Status::Ok);
    assert_eq!(h.create(1, b"y").status, Status::Access);
    assert_eq!(h.disk.writes, 0);

    let mut h = H::cold(base);
    assert_eq!(h.svc.state(), State::Mounted);
    assert_eq!(h.disk.writes, 0);
    assert!(h.export(1, &archive(3, 1, 200, 9)) > 0);
}

/// N-V6 at the service: pairs that are no single transition give `Corrupt`
/// and no write. Kills: the v1 prefix rule for a mixed pair; a v1 copy
/// accepted above a v2 one; UPGRADE two sequences ahead.
#[test]
fn mixed_pairs_without_one_transition_are_corrupt() {
    let (base, lower, _) = two_entries();
    let v1_bytes = copy_of(&base, 0);
    let mut v1_ahead = lower;
    v1_ahead.sequence += 2;
    let cases: [(&str, [u8; catalog::COPY], [u8; catalog::COPY]); 3] = [
        (
            "upgrade two ahead",
            upgraded(&lower, lower.sequence + 2),
            v1_bytes,
        ),
        (
            "v1 above v2",
            upgraded(&lower, lower.sequence + 1),
            v1_ahead.encode(),
        ),
        (
            "v2 at the v1 sequence",
            upgraded(&lower, lower.sequence),
            v1_bytes,
        ),
    ];
    for (name, a, b) in cases {
        for swap in [false, true] {
            let mut image = base.clone();
            let (first, second) = if swap { (b, a) } else { (a, b) };
            put_copy(&mut image, 0, &first);
            put_copy(&mut image, 1, &second);
            let mut h = H::cold(image);
            assert_eq!(h.svc.state(), State::Corrupt, "{name}, swap {swap}");
            assert_eq!(h.control(req(wire::FORMAT), &[]).status, Status::Corrupt);
            assert_eq!(h.disk.writes, 0, "{name}, swap {swap}");
        }
    }
}

/// B-3: a blank catalog area over data sectors that hold bytes is a blank
/// candidate; mount writes nothing and nothing is formatted without an
/// explicit control-lane FORMAT. Kills: an auto-format at mount.
#[test]
fn blank_area_over_data_is_never_auto_formatted() {
    let (mut image, _, _) = two_entries();
    for sector in image.iter_mut().take(16) {
        *sector = [0; SECTOR];
    }
    assert!(image[16..].iter().any(|s| s.iter().any(|b| *b != 0)));
    let before = image.clone();
    let mut h = H::cold(image);
    assert_eq!(h.svc.state(), State::Blank);
    assert_level(&mut h, Status::NotFound, "blank over data");
    assert_eq!(h.bind(1, wire::BIND_EXPORT, 0), Status::NotFound);
    assert_eq!(h.disk.writes, 0);
    assert_eq!(h.disk.durable, before);
}

/// B-W1-1 (a): with a v2-sourced mount, every opcode on the control lane
/// and on export, verify and restore lanes, plus a full CREATE, APPEND and
/// SEAL attempt, leaves the device unwritten. Kills: the gate refusal or
/// the commit-path refusal alone missing an admitted write.
#[test]
fn v2_mount_admits_no_device_write_for_any_opcode() {
    let (base, lower, e1) = two_entries();
    let copy = upgraded(&lower, lower.sequence + 1);
    let mut image = base;
    put_copy(&mut image, 0, &copy);
    let mut h = H::cold(image.clone());
    assert_eq!(h.bind(1, wire::BIND_EXPORT, 0), Status::Ok);
    assert_eq!(h.bind(2, wire::BIND_VERIFY, e1), Status::Ok);
    assert_eq!(h.bind(3, wire::BIND_RESTORE, e1), Status::Ok);
    for operation in 0..=15u16 {
        let mut header = req(operation);
        header.entry = e1;
        h.control(header, &[]);
        for lane in 1..4 {
            h.portal(lane, header, &[1; 64]);
        }
    }
    let mut create = req(wire::CREATE);
    create.name_length = 1;
    assert_ne!(h.portal(1, create, b"z").status, Status::Ok);
    assert_ne!(h.append(1, 1, 0, &[7; 64]).status, Status::Ok);
    assert_ne!(h.seal(1, 1, 64).status, Status::Ok);
    assert_eq!(h.disk.writes, 0);
    assert_eq!(h.disk.durable, image);
}

/// B-W1-1 (b): a torn v2 copy beside a valid v1 copy mounts the v1 copy,
/// and the next commit targets the torn slot first; with the mirror write
/// cut off, the v1 copy stays byte-identical. Kills: a commit that writes
/// the valid slot first after this mount.
#[test]
fn torn_v2_mount_commits_into_the_torn_slot_first() {
    let (base, lower, _) = two_entries();
    let mut torn = upgraded(&lower, lower.sequence + 1);
    torn[2047] ^= 1;
    for slot in 0..2usize {
        let mut image = base.clone();
        put_copy(&mut image, slot, &torn);
        let kept = copy_of(&image, 1 - slot);
        let mut h = H::cold(image);
        assert_eq!(h.svc.state(), State::Mounted, "slot {slot}");
        let other = (1 - slot) as u64 * catalog::COPY_SECTORS;
        h.disk.fault(move |op, _| match op {
            Op::Write(sector) if (other..other + catalog::COPY_SECTORS).contains(&sector) => {
                Some(Fault::code(-12))
            }
            _ => None,
        });
        assert_eq!(h.bind(1, wire::BIND_EXPORT, 0), Status::Ok);
        let bytes = archive(3, 1, 200, 9);
        let entry = h.write_all(1, &bytes);
        assert_ne!(h.seal(1, entry, bytes.len() as u64).status, Status::Ok);
        h.disk.fault = None;
        assert_eq!(copy_of(&h.disk.durable, 1 - slot), kept, "slot {slot}");
        let written = catalog::decode(&copy_of(&h.disk.durable, slot), SECTORS).unwrap();
        assert_eq!(written.sequence, lower.sequence + 1, "slot {slot}");
    }
}
