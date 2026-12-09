//! Host tests for the catalog v2 mount rule (S09-CATALOG-V2 §5.3, N-V2,
//! N-V3 and N-V6). Each pair runs in both slot orders.

use destination_core::{
    catalog::{
        v2::{mount_rule, Attributes, CopyV2, Mount, Selection, Valid},
        Catalog, Record, AREA_SECTORS, COPY, SUM_AT,
    },
    LABEL, MAX_ENTRIES, SECTOR,
};

const SCOPE: u64 = 4000;
type Area = [[u8; SECTOR]; AREA_SECTORS];

fn record(id: u64, first: u64, sealed_sequence: u64) -> Record {
    let mut label = [0; LABEL];
    label[0] = b'a';
    Record {
        id,
        first,
        length: 512,
        trailer: 432,
        sealed_sequence,
        label_length: 1,
        label,
    }
}

/// A v1 catalog with two contiguous one-sector entries at sequence 5.
fn v1() -> Catalog {
    let mut catalog = Catalog::formatted([1; 16], SCOPE);
    catalog.count = 2;
    catalog.sequence = 5;
    catalog.next_entry = 3;
    catalog.records[0] = record(1, 16, 2);
    catalog.records[1] = record(2, 17, 3);
    catalog.next_free = 18;
    catalog
}

/// The same entries as v2 at sequence 6, dated and owned, none `deleting`.
fn v2() -> CopyV2 {
    let mut catalog = v1();
    catalog.sequence = 6;
    let mut attributes = [Attributes::default(); MAX_ENTRIES];
    attributes[0] = Attributes {
        backup_time: 100,
        verified_sequence: 4,
        time_source: 2,
        deleting: false,
        owner: [0xa5; 16],
    };
    attributes[1] = Attributes {
        backup_time: 200,
        time_source: 1,
        owner: [0x5a; 16],
        ..Attributes::default()
    };
    CopyV2 {
        catalog,
        attributes,
    }
}

fn next(copy: &CopyV2) -> CopyV2 {
    let mut copy = *copy;
    copy.catalog.sequence += 1;
    copy
}

fn sync(copy: &CopyV2) -> CopyV2 {
    next(copy)
}

fn seal(copy: &CopyV2) -> CopyV2 {
    let mut copy = next(copy);
    let count = copy.catalog.count;
    let added = record(
        copy.catalog.next_entry,
        copy.catalog.next_free,
        copy.catalog.sequence,
    );
    copy.catalog.records[count] = added;
    copy.attributes[count] = Attributes {
        backup_time: 300,
        time_source: 1,
        owner: [7; 16],
        ..Attributes::default()
    };
    copy.catalog.count += 1;
    copy.catalog.next_entry += 1;
    copy.catalog.next_free = copy.catalog.next_free.max(added.end());
    copy
}

fn mark(copy: &CopyV2, index: usize) -> CopyV2 {
    let mut copy = next(copy);
    copy.attributes[index].deleting = true;
    copy
}

fn remove(copy: &CopyV2, index: usize) -> CopyV2 {
    let mut copy = next(copy);
    let count = copy.catalog.count;
    copy.catalog.records.copy_within(index + 1..count, index);
    copy.attributes.copy_within(index + 1..count, index);
    copy.catalog.records[count - 1] = Record::EMPTY;
    copy.attributes[count - 1] = Attributes::default();
    copy.catalog.count -= 1;
    copy.catalog.next_free = copy.catalog.records[..count - 1]
        .iter()
        .map(Record::end)
        .fold(16, u64::max);
    copy
}

fn record_verify(copy: &CopyV2, index: usize) -> CopyV2 {
    let mut copy = next(copy);
    copy.attributes[index].verified_sequence = copy.catalog.sequence;
    copy
}

fn upgrade(catalog: &Catalog) -> CopyV2 {
    CopyV2 {
        catalog: Catalog {
            sequence: catalog.sequence + 1,
            ..*catalog
        },
        attributes: [Attributes::default(); MAX_ENTRIES],
    }
}

fn bytes2(copy: &CopyV2) -> [u8; COPY] {
    copy.encode(SCOPE).expect("canonical v2 test copy")
}

fn area(a: &[u8; COPY], b: &[u8; COPY]) -> Area {
    let mut area = [[0; SECTOR]; AREA_SECTORS];
    for sector in 0..4 {
        area[sector].copy_from_slice(&a[sector * SECTOR..(sector + 1) * SECTOR]);
        area[4 + sector].copy_from_slice(&b[sector * SECTOR..(sector + 1) * SECTOR]);
    }
    area
}

/// Mount the pair in both slot orders; both must agree on the chosen copy,
/// and the area must be unchanged afterwards (a mount writes nothing).
fn mount_both(lower: &[u8; COPY], higher: &[u8; COPY]) -> Option<Valid> {
    let mut chosen = Vec::new();
    for (a, b) in [(lower, higher), (higher, lower)] {
        let area = area(a, b);
        let before = area;
        let result = mount_rule(Some(&area), SCOPE);
        assert_eq!(area, before);
        chosen.push(match result {
            Mount::Mounted(Selection { copy, valid, .. }) => {
                assert_eq!(valid, [true, true]);
                Some(copy)
            }
            Mount::Corrupt => None,
            other => panic!("unexpected mount state {other:?}"),
        });
    }
    assert_eq!(chosen[0], chosen[1], "slot order changed the result");
    chosen[0]
}

fn accepts(lower: &CopyV2, higher: &CopyV2) {
    assert_eq!(
        mount_both(&bytes2(lower), &bytes2(higher)),
        Some(Valid::V2(*higher))
    );
}

fn refuses(lower: &[u8; COPY], higher: &[u8; COPY]) {
    assert_eq!(mount_both(lower, higher), None);
}

#[test]
fn recognised_future_version_is_corrupt_even_when_torn() {
    // I1: a v3 header beside a valid v2 twin must not let the twin mount.
    let valid = bytes2(&v2());
    let mut future = bytes2(&next(&v2()));
    future[8..10].copy_from_slice(&3u16.to_le_bytes());
    refuses(&valid, &future);
    future[SUM_AT] ^= 1;
    refuses(&valid, &future);
}

#[test]
fn read_error_is_failed_and_blank_or_garbage_areas_are_classified() {
    assert_eq!(mount_rule(None, SCOPE), Mount::Failed);
    let blank = [[0; SECTOR]; AREA_SECTORS];
    assert_eq!(mount_rule(Some(&blank), SCOPE), Mount::Blank);
    let mut garbage = blank;
    garbage[12][7] = 1;
    assert_eq!(mount_rule(Some(&garbage), SCOPE), Mount::Corrupt);
}

#[test]
fn v1_pairs_keep_the_unchanged_v1_rule() {
    // N-V2: identical v1 copies mount as v1, and nothing is written.
    let base = v1();
    assert_eq!(
        mount_both(&base.encode(), &base.encode()),
        Some(Valid::V1(base))
    );
    // The v1 prefix rule still accepts a higher copy several commits ahead.
    let mut ahead = base;
    ahead.sequence += 3;
    ahead.count = 3;
    ahead.next_entry = 4;
    ahead.records[2] = record(3, 18, 8);
    ahead.next_free = 19;
    assert_eq!(
        mount_both(&base.encode(), &ahead.encode()),
        Some(Valid::V1(ahead))
    );
    let mut rewritten = ahead;
    rewritten.records[0].trailer += 1;
    refuses(&base.encode(), &rewritten.encode());
}

#[test]
fn upgrade_is_the_only_transition_from_v1_to_v2() {
    // N-V3: crash after upgrade barrier U2 leaves v2 n+1 beside v1 n.
    let base = v1();
    let upgraded = upgrade(&base);
    assert_eq!(
        mount_both(&base.encode(), &bytes2(&upgraded)),
        Some(Valid::V2(upgraded))
    );
    // A combined upgrade-and-SEAL commit is refused.
    let mut combined = seal(&upgraded);
    combined.catalog.sequence -= 1;
    combined.catalog.records[2].sealed_sequence -= 1;
    refuses(&base.encode(), &bytes2(&combined));
    // Upgrade with metadata that is not normalised.
    let mut dated = upgraded;
    dated.attributes[0].backup_time = 9;
    dated.attributes[0].time_source = 1;
    refuses(&base.encode(), &bytes2(&dated));
    let mut owned = upgraded;
    owned.attributes[1].owner = [3; 16];
    refuses(&base.encode(), &bytes2(&owned));
    // Upgrade two commits ahead.
    let mut far = upgraded;
    far.catalog.sequence += 1;
    refuses(&base.encode(), &bytes2(&far));
    // H v1 with L v2: a downgrade is never accepted.
    let mut older = base;
    older.sequence = upgraded.catalog.sequence + 1;
    refuses(&bytes2(&upgraded), &older.encode());
}

#[test]
fn each_v2_transition_mounts_the_higher_copy() {
    let base = v2();
    accepts(&base, &sync(&base));
    accepts(&base, &seal(&base));
    accepts(&base, &mark(&base, 1));
    accepts(&base, &record_verify(&base, 1));
    let marked = mark(&base, 0);
    accepts(&marked, &remove(&marked, 0));
    // REMOVE of the last extent lowers `next_free`.
    let marked = mark(&base, 1);
    let removed = remove(&marked, 1);
    assert_eq!(removed.catalog.next_free, 17);
    accepts(&marked, &removed);
    // RECORD on a record that already holds an older verified sequence.
    accepts(&base, &record_verify(&base, 0));
}

#[test]
fn v2_pairs_outside_one_transition_are_corrupt() {
    // N-V6.
    let base = v2();
    let lower = bytes2(&base);
    // Two commits ahead (the v1 prefix rule would accept this).
    refuses(&lower, &bytes2(&sync(&sync(&base))));
    refuses(&lower, &bytes2(&seal(&seal(&base))));
    // REMOVE that also drops a second record.
    let mut wide = base;
    wide.attributes[0].deleting = true;
    let mut gone = next(&wide);
    gone.catalog.count = 0;
    gone.catalog.records = [Record::EMPTY; MAX_ENTRIES];
    gone.attributes = [Attributes::default(); MAX_ENTRIES];
    gone.catalog.next_free = 16;
    refuses(&bytes2(&wide), &bytes2(&gone));
    // REMOVE of a record that is not `deleting`.
    refuses(&lower, &bytes2(&remove(&base, 1)));
    // MARK while another record is `deleting` (moves the mark; two marks
    // in one copy fail the validator).
    let marked = mark(&base, 0);
    let mut twice = mark(&marked, 1);
    twice.attributes[0].deleting = false;
    refuses(&bytes2(&marked), &bytes2(&twice));
    // MARK combined with RECORD.
    let mut both = mark(&base, 1);
    both.attributes[1].verified_sequence = both.catalog.sequence;
    refuses(&lower, &bytes2(&both));
    // RECORD on the `deleting` record, and RECORD with a stale sequence.
    refuses(&bytes2(&marked), &bytes2(&record_verify(&marked, 0)));
    let mut stale = record_verify(&base, 1);
    stale.attributes[1].verified_sequence = 5;
    refuses(&lower, &bytes2(&stale));
    // SEAL with next entry ID + 2, and SEAL that skips an entry ID.
    let mut skip = seal(&base);
    skip.catalog.next_entry += 1;
    refuses(&lower, &bytes2(&skip));
    let mut gap = seal(&base);
    gap.catalog.records[2].id += 1;
    gap.catalog.next_entry += 1;
    refuses(&lower, &bytes2(&gap));
    // SEAL whose new record is already verified.
    let mut born = seal(&base);
    born.attributes[2].verified_sequence = born.catalog.sequence;
    refuses(&lower, &bytes2(&born));
    // SEAL that also changes an existing owner.
    let mut taken = seal(&base);
    taken.attributes[0].owner = [9; 16];
    refuses(&lower, &bytes2(&taken));
    // UPGRADE between v2 copies: metadata zeroed at sequence + 1.
    refuses(&lower, &bytes2(&upgrade(&base.catalog)));
    // SYNC that rewrites an unrelated field.
    let mut drift = sync(&base);
    drift.attributes[1].backup_time = 201;
    refuses(&lower, &bytes2(&drift));
}

#[test]
fn equal_sequences_with_different_bytes_are_corrupt() {
    let base = v2();
    let mut twin = base;
    twin.attributes[1].backup_time = 201;
    refuses(&bytes2(&base), &bytes2(&twin));
    // A v1 copy and a v2 copy at the same sequence.
    let upgraded = upgrade(&v1());
    let mut same = v1();
    same.sequence = upgraded.catalog.sequence;
    refuses(&same.encode(), &bytes2(&upgraded));
    // Two v1 copies at one sequence, one with an extra record sealed at it:
    // the v1 prefix rule alone would accept this pair.
    let mut longer = v1();
    longer.records[2] = record(3, 18, 5);
    longer.count = 3;
    longer.next_entry = 4;
    longer.next_free = 19;
    refuses(&v1().encode(), &longer.encode());
}

#[test]
fn seal_must_take_the_next_entry_id_not_a_retired_one() {
    // N-V6: IDs 3 and 4 are retired (next entry 5); a SEAL reusing ID 3 is
    // otherwise one valid transition.
    let mut lower = v2();
    lower.catalog.next_entry = 5;
    let mut reused = seal(&lower);
    reused.catalog.records[2].id = 3;
    refuses(&bytes2(&lower), &bytes2(&reused));
    accepts(&lower, &seal(&lower));
}

#[test]
fn a_torn_copy_leaves_the_single_valid_copy_in_either_slot() {
    let base = v1();
    let upgraded = bytes2(&upgrade(&base));
    let mut torn = upgraded;
    torn[SUM_AT] ^= 1;
    // Torn upgrade write beside the valid v1 copy: the v1 copy mounts.
    let next_v2 = bytes2(&sync(&upgrade(&base)));
    let mut torn_v2 = next_v2;
    torn_v2[100] ^= 1;
    for (pair, expected) in [
        ((torn, base.encode()), Valid::V1(base)),
        ((torn_v2, upgraded), Valid::V2(upgrade(&base))),
    ] {
        for (slot, (a, b)) in [(1, (pair.0, pair.1)), (0, (pair.1, pair.0))] {
            let area = area(&a, &b);
            let before = area;
            let Mount::Mounted(selection) = mount_rule(Some(&area), SCOPE) else {
                panic!("single valid copy did not mount");
            };
            assert_eq!(area, before);
            assert_eq!(selection.copy, expected);
            let mut valid = [false; 2];
            valid[slot] = true;
            assert_eq!(selection.valid, valid);
        }
    }
    // Two torn copies are not blank.
    let area = area(&torn, &torn_v2);
    assert_eq!(mount_rule(Some(&area), SCOPE), Mount::Corrupt);
}

#[test]
fn reported_sequences_cover_both_versions() {
    let base = v1();
    let upgraded = upgrade(&base);
    let area = area(&bytes2(&upgraded), &base.encode());
    let Mount::Mounted(selection) = mount_rule(Some(&area), SCOPE) else {
        panic!("upgrade pair did not mount");
    };
    assert_eq!(selection.sequence, [6, 5]);
}
