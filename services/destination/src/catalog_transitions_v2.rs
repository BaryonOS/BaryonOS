//! Test-only model of the five v2-to-v2 transitions in S09-CATALOG-V2 §5.3,
//! used as an independent oracle for the shared pre-write and mount check
//! [`one_transition`] (N-V7, host half). Inputs model already validated v2
//! copies. Device and service checks (ownership, VERIFY and erase
//! prerequisites) run outside this model.

use crate::{
    catalog::{
        v2::{decode, one_transition, Attributes, CopyV2},
        Catalog, Record,
    },
    sectors_for, DATA_START, ID, MAX_ENTRIES,
};

const SCOPE: u64 = 1500;

enum Transition {
    Sync,
    Seal {
        record: Record,
        time: i64,
        source: u8,
    },
    Mark(usize),
    Remove(usize),
    RecordVerify(usize),
}

fn apply(committed: &CopyV2, transition: Transition) -> Option<CopyV2> {
    let count = committed.catalog.count;
    if count > MAX_ENTRIES {
        return None;
    }
    let mut candidate = *committed;
    candidate.catalog.sequence = committed.catalog.sequence.checked_add(1)?;

    match transition {
        Transition::Sync => {}
        Transition::Seal {
            record,
            time,
            source,
        } => {
            if count == MAX_ENTRIES
                || record.id != committed.catalog.next_entry
                || record.sealed_sequence != candidate.catalog.sequence
                || time < 0
                || source > 2
                || (source == 0) != (time == 0)
            {
                return None;
            }
            let end = record.first.checked_add(sectors_for(record.length))?;
            candidate.catalog.records[count] = record;
            candidate.attributes[count] = Attributes {
                backup_time: time,
                time_source: source,
                ..Attributes::default()
            };
            candidate.catalog.count += 1;
            candidate.catalog.next_entry = committed.catalog.next_entry.checked_add(1)?;
            candidate.catalog.next_free = committed.catalog.next_free.max(end);
        }
        Transition::Mark(index) if index < count => {
            if committed.attributes[..count]
                .iter()
                .any(|entry| entry.deleting)
            {
                return None;
            }
            candidate.attributes[index].deleting = true;
        }
        Transition::Remove(index) if index < count && committed.attributes[index].deleting => {
            let last = count - 1;
            candidate
                .catalog
                .records
                .copy_within(index + 1..count, index);
            candidate.attributes.copy_within(index + 1..count, index);
            candidate.catalog.records[last] = Record::EMPTY;
            candidate.attributes[last] = Attributes::default();
            candidate.catalog.count = last;
            let mut next_free = DATA_START;
            for record in candidate.catalog.entries() {
                let end = record.first.checked_add(sectors_for(record.length))?;
                next_free = next_free.max(end);
            }
            candidate.catalog.next_free = next_free;
        }
        Transition::RecordVerify(index)
            if index < count && !committed.attributes[index].deleting =>
        {
            candidate.attributes[index].verified_sequence = candidate.catalog.sequence;
        }
        Transition::Mark(_) | Transition::Remove(_) | Transition::RecordVerify(_) => return None,
    }
    Some(candidate)
}

/// The pre-write check every v2 commit runs: the candidate encodes as a
/// canonical copy and is exactly one §5.3 transition of the committed copy.
fn prewrite(committed: &CopyV2, candidate: &CopyV2) -> bool {
    candidate.encode(SCOPE).is_some() && one_transition(committed, candidate)
}

fn catalog() -> CopyV2 {
    let mut catalog = Catalog::formatted([1; ID], SCOPE);
    catalog.count = 2;
    catalog.next_entry = 4; // Entry 3 was removed in an earlier commit.
    catalog.sequence = 8;
    catalog.records[0] = record(1, 900, 2);
    catalog.records[1] = record(2, 300, 3);
    catalog.next_free = 901;
    let mut attributes = [Attributes::default(); MAX_ENTRIES];
    attributes[0] = Attributes {
        backup_time: 100,
        time_source: 1,
        verified_sequence: 4,
        owner: [7; ID],
        ..Attributes::default()
    };
    attributes[1] = Attributes {
        backup_time: 80,
        time_source: 2,
        verified_sequence: 5,
        ..Attributes::default()
    };
    let copy = CopyV2 {
        catalog,
        attributes,
    };
    assert_eq!(decode(&copy.encode(SCOPE).unwrap(), SCOPE), Some(copy));
    copy
}

fn record(id: u64, first: u64, sealed_sequence: u64) -> Record {
    let mut label = [0; crate::LABEL];
    label[0] = b'v';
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

#[test]
fn accepts_each_exact_transition() {
    let committed = catalog();
    let mut sync = committed;
    sync.catalog.sequence = 9;
    assert_eq!(apply(&committed, Transition::Sync), Some(sync));
    assert!(prewrite(&committed, &sync));

    let mut sealed = sync;
    let entry = record(4, 950, 9);
    sealed.catalog.records[2] = entry;
    sealed.catalog.count = 3;
    sealed.catalog.next_entry = 5;
    sealed.catalog.next_free = 951;
    sealed.attributes[2] = Attributes {
        backup_time: 90,
        time_source: 2,
        ..Attributes::default()
    };
    assert_eq!(
        apply(
            &committed,
            Transition::Seal {
                record: entry,
                time: 90,
                source: 2
            }
        ),
        Some(sealed)
    );
    assert!(prewrite(&committed, &sealed));

    let mut recorded = sync;
    recorded.attributes[1].verified_sequence = 9;
    assert_eq!(
        apply(&committed, Transition::RecordVerify(1)),
        Some(recorded)
    );
    assert!(prewrite(&committed, &recorded));

    let mut marked = sync;
    marked.attributes[0].deleting = true;
    assert_eq!(apply(&committed, Transition::Mark(0)), Some(marked));
    assert!(prewrite(&committed, &marked));
    let mut removed = marked;
    removed.catalog.sequence = 10;
    removed.catalog.count = 1;
    removed.catalog.next_free = 301;
    removed.catalog.records[0] = committed.catalog.records[1];
    removed.catalog.records[1] = Record::EMPTY;
    removed.attributes[0] = committed.attributes[1];
    removed.attributes[1] = Attributes::default();
    assert_eq!(apply(&marked, Transition::Remove(0)), Some(removed));
    assert!(prewrite(&marked, &removed));
}

#[test]
fn rejects_retired_entry_id_and_counters_that_skip_or_wrap() {
    let committed = catalog();
    let seal = |id| Transition::Seal {
        record: record(id, 200, 9),
        time: 0,
        source: 0,
    };
    let sealed = apply(&committed, seal(4)).unwrap();
    assert_eq!(sealed.catalog.next_free, committed.catalog.next_free);
    assert!(prewrite(&committed, &sealed));
    assert_eq!(apply(&committed, seal(3)), None);
    let mut retired_id = sealed;
    retired_id.catalog.records[2].id = 3;
    assert!(!prewrite(&committed, &retired_id));
    let mut skipped_id = sealed;
    skipped_id.catalog.next_entry += 1;
    assert!(!prewrite(&committed, &skipped_id));
    let mut skipped_sequence = committed;
    skipped_sequence.catalog.sequence += 2;
    assert!(!prewrite(&committed, &skipped_sequence));
    let mut exhausted = committed;
    exhausted.catalog.next_entry = u64::MAX;
    assert_eq!(apply(&exhausted, seal(u64::MAX)), None);
    exhausted.catalog.sequence = u64::MAX;
    assert_eq!(apply(&exhausted, Transition::Sync), None);
}

#[test]
fn rejects_combined_transitions_and_changes_to_unrelated_fields() {
    let committed = catalog();
    let marked = apply(&committed, Transition::Mark(0)).unwrap();
    assert_eq!(apply(&marked, Transition::Mark(1)), None);
    assert_eq!(apply(&marked, Transition::RecordVerify(0)), None);
    assert_eq!(apply(&committed, Transition::Remove(0)), None);
    let mut both = marked;
    both.attributes[1].deleting = true;
    assert!(!prewrite(&committed, &both));
    both.attributes[1] = Attributes::default();
    assert!(!prewrite(&committed, &both));
    let removed = apply(&marked, Transition::Remove(0)).unwrap();
    let mut dropped_twice = removed;
    dropped_twice.catalog.count = 0;
    dropped_twice.catalog.records[0] = Record::EMPTY;
    dropped_twice.catalog.next_free = DATA_START;
    dropped_twice.attributes[0] = Attributes::default();
    assert!(!prewrite(&marked, &dropped_twice));
    let mut owner_changed = removed;
    owner_changed.attributes[0].owner[0] = 1;
    assert!(!prewrite(&marked, &owner_changed));
}

/// N-V7 (host half): for each transition, a hook that alters *N* after the
/// transition was built makes the pre-write check refuse it, while the
/// unaltered *N* passes. The service-level reply (`Corrupt` -18, no write)
/// waits for the v2 commit path.
#[test]
fn prewrite_refuses_each_transition_altered_after_construction() {
    let committed = catalog();
    let marked = apply(&committed, Transition::Mark(0)).unwrap();
    let cases = [
        (committed, Transition::Sync),
        (
            committed,
            Transition::Seal {
                record: record(4, 950, 9),
                time: 90,
                source: 2,
            },
        ),
        (committed, Transition::Mark(1)),
        (committed, Transition::RecordVerify(0)),
        (marked, Transition::Remove(0)),
    ];
    let hooks: [fn(&mut CopyV2); 5] = [
        |next| next.catalog.next_free += 1,
        |next| next.catalog.records[0].label[1] = b'x',
        |next| next.attributes[0].backup_time += 1,
        |next| next.attributes[0].owner[0] ^= 1,
        |next| next.catalog.sequence += 1,
    ];
    for (base, transition) in cases {
        let next = apply(&base, transition).unwrap();
        assert!(prewrite(&base, &next));
        for hook in hooks {
            let mut altered = next;
            hook(&mut altered);
            assert!(!prewrite(&base, &altered), "{altered:?}");
        }
    }
}
