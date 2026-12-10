//! Codec for one catalog v2 copy (S09-CATALOG-V2 §§5.1–5.2).

use super::{
    decode_header, decode_record, extends, Catalog, Record, AREA_SECTORS, COPY, COPY_SECTORS,
    MAGIC, RECORDS_END, SUM_AT,
};
use crate::{fnv64, get64, put64, DATA_START, FNV_OFFSET, ID, MAX_ENTRIES, SECTOR};

const VERSION: u16 = 2;
const METADATA: usize = 24;
const OWNERS_AT: usize = RECORDS_END + MAX_ENTRIES * METADATA;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Attributes {
    pub backup_time: i64,
    pub verified_sequence: u64,
    pub time_source: u8,
    pub deleting: bool,
    /// Opaque equality key. All-zero identifies an unowned entry.
    pub owner: [u8; ID],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CopyV2 {
    pub catalog: Catalog,
    pub attributes: [Attributes; MAX_ENTRIES],
}

impl CopyV2 {
    /// Encode only canonical copies, using the same validator as the reader.
    pub fn encode(&self, scope_sectors: u64) -> Option<[u8; COPY]> {
        if self.catalog.count > MAX_ENTRIES {
            return None;
        }
        let mut bytes = self.catalog.encode();
        bytes[8..10].copy_from_slice(&VERSION.to_le_bytes());
        for (index, entry) in self.attributes[..self.catalog.count].iter().enumerate() {
            let metadata = RECORDS_END + index * METADATA;
            let owner = OWNERS_AT + index * ID;
            bytes[metadata..metadata + 8].copy_from_slice(&entry.backup_time.to_le_bytes());
            put64(&mut bytes, metadata + 8, entry.verified_sequence);
            bytes[metadata + 16] = entry.time_source;
            bytes[metadata + 17] = u8::from(entry.deleting);
            bytes[owner..owner + ID].copy_from_slice(&entry.owner);
        }
        let sum = fnv64(FNV_OFFSET, &bytes[..SUM_AT]);
        put64(&mut bytes, SUM_AT, sum);
        (decode(&bytes, scope_sectors).as_ref() == Some(self)).then_some(bytes)
    }
}

/// The backup-time encoding rule of S09-CATALOG-V2 4.1, shared by the copy
/// validator and the SEAL field rule: no negative time, source 0..=2, and
/// source 0 if and only if time 0.
pub fn time_valid(time: i64, source: u8) -> bool {
    time >= 0 && source <= 2 && (source == 0) == (time == 0)
}

/// Validate a single v2 copy against the actual device scope.
pub fn decode(bytes: &[u8; COPY], scope_sectors: u64) -> Option<CopyV2> {
    let mut catalog = decode_header(bytes, scope_sectors, VERSION)?;
    let count = catalog.count;
    if bytes[RECORDS_END + count * METADATA..OWNERS_AT]
        .iter()
        .chain(&bytes[OWNERS_AT + count * ID..SUM_AT])
        .any(|byte| *byte != 0)
    {
        return None;
    }
    let mut attributes = [Attributes::default(); MAX_ENTRIES];
    let mut next_free = DATA_START;
    let mut previous = 0;
    let mut previous_sealed = 0;
    let mut has_deleting = false;
    for (index, entry) in attributes[..count].iter_mut().enumerate() {
        let record = decode_record(bytes, index, &catalog, previous, previous_sealed)?;
        let end = record
            .first
            .checked_add(crate::sectors_for(record.length))?;
        if record.first < DATA_START
            || end > catalog.formatted
            || catalog.records[..index]
                .iter()
                .any(|other| record.first < other.end() && other.first < end)
        {
            return None;
        }
        let metadata = RECORDS_END + index * METADATA;
        let owner = OWNERS_AT + index * ID;
        let backup_time = get64(bytes, metadata) as i64;
        let verified_sequence = get64(bytes, metadata + 8);
        let time_source = bytes[metadata + 16];
        let state = bytes[metadata + 17];
        if !time_valid(backup_time, time_source)
            || state > 1
            || (state == 1 && has_deleting)
            || (verified_sequence != 0
                && !(record.sealed_sequence..=catalog.sequence).contains(&verified_sequence))
            || bytes[metadata + 18..metadata + METADATA] != [0; 6]
        {
            return None;
        }
        has_deleting |= state == 1;
        *entry = Attributes {
            backup_time,
            verified_sequence,
            time_source,
            deleting: state == 1,
            owner: bytes[owner..owner + ID].try_into().ok()?,
        };
        next_free = next_free.max(end);
        previous = record.id;
        previous_sealed = record.sealed_sequence;
        catalog.records[index] = record;
    }
    (catalog.next_free == next_free).then_some(CopyV2 {
        catalog,
        attributes,
    })
}

/// One copy that passed its own version's validator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
// No allocator: both variants live on the stack during one mount.
#[allow(clippy::large_enum_variant)]
pub enum Valid {
    V1(Catalog),
    V2(CopyV2),
}

impl Valid {
    fn sequence(&self) -> u64 {
        match self {
            Self::V1(catalog) => catalog.sequence,
            Self::V2(copy) => copy.catalog.sequence,
        }
    }
}

/// The copy a v2 service mounts, with what the commit target choice needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub copy: Valid,
    /// Copy A (index 0) and copy B (index 1) passed a validator.
    pub valid: [bool; 2],
    pub sequence: [u64; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
// No allocator: the selection is returned by value once per mount.
#[allow(clippy::large_enum_variant)]
pub enum Mount {
    Mounted(Selection),
    Blank,
    Corrupt,
    /// A read of sectors 0-15 failed: the failed-mount state (2.6).
    Failed,
}

/// Host-only v2 mount rule of S09-CATALOG-V2 §5.3 over sectors 0-15. `None`
/// stands for a read error. The service does not call this yet: migration
/// and mount integration stay closed until the native stages exist. The
/// function takes a shared borrow, so a mount writes nothing (2.6).
pub fn mount_rule(area: Option<&[[u8; SECTOR]; AREA_SECTORS]>, scope_sectors: u64) -> Mount {
    let Some(area) = area else {
        return Mount::Failed;
    };
    let mut copies = [[0; COPY]; 2];
    for (slot, copy) in copies.iter_mut().enumerate() {
        for sector in 0..COPY_SECTORS as usize {
            copy[sector * SECTOR..(sector + 1) * SECTOR]
                .copy_from_slice(&area[slot * COPY_SECTORS as usize + sector]);
        }
    }
    // I1: a recognised future version fails closed, even with a torn checksum.
    if copies
        .iter()
        .any(|copy| copy[..8] == MAGIC && u16::from_le_bytes([copy[8], copy[9]]) > VERSION)
    {
        return Mount::Corrupt;
    }
    let read = |bytes: &[u8; COPY]| {
        decode(bytes, scope_sectors)
            .map(Valid::V2)
            .or_else(|| super::decode(bytes, scope_sectors).map(Valid::V1))
    };
    let (a, b) = (read(&copies[0]), read(&copies[1]));
    let selection = |copy: Valid| Selection {
        copy,
        valid: [a.is_some(), b.is_some()],
        sequence: [
            a.map_or(0, |copy| copy.sequence()),
            b.map_or(0, |copy| copy.sequence()),
        ],
    };
    match (a, b) {
        (Some(only), None) | (None, Some(only)) => Mount::Mounted(selection(only)),
        (Some(a_copy), Some(b_copy)) => {
            if copies[0] == copies[1] {
                return Mount::Mounted(selection(a_copy));
            }
            let (lower, higher) = match a_copy.sequence().cmp(&b_copy.sequence()) {
                core::cmp::Ordering::Less => (a_copy, b_copy),
                core::cmp::Ordering::Greater => (b_copy, a_copy),
                core::cmp::Ordering::Equal => return Mount::Corrupt,
            };
            let accepted = match (&lower, &higher) {
                // Two v1 copies: the v1 prefix rule of 2.6, unchanged (3.2).
                (Valid::V1(lower), Valid::V1(higher)) => extends(lower, higher),
                (Valid::V1(lower), Valid::V2(higher)) => upgrade_of(lower, higher),
                (Valid::V2(lower), Valid::V2(higher)) => one_transition(lower, higher),
                (Valid::V2(_), Valid::V1(_)) => false,
            };
            if accepted {
                Mount::Mounted(selection(higher))
            } else {
                Mount::Corrupt
            }
        }
        (None, None) => {
            if area
                .iter()
                .all(|sector| sector.iter().all(|byte| *byte == 0))
            {
                Mount::Blank
            } else {
                Mount::Corrupt
            }
        }
    }
}

/// UPGRADE (3.3): `higher` is `lower` at sequence + 1 with normalised
/// metadata (date unknown, unverified, sealed, unowned) and nothing else.
pub fn upgrade_of(lower: &Catalog, higher: &CopyV2) -> bool {
    lower.sequence.checked_add(1).is_some_and(|sequence| {
        *higher
            == CopyV2 {
                catalog: Catalog { sequence, ..*lower },
                attributes: [Attributes::default(); MAX_ENTRIES],
            }
    })
}

/// `higher` is exactly one SYNC, SEAL, MARK, REMOVE or RECORD of `lower`
/// (§5.3 table). UPGRADE between two v2 copies is not accepted. Both inputs
/// must already have passed [`decode`].
pub fn one_transition(lower: &CopyV2, higher: &CopyV2) -> bool {
    let Some(sequence) = lower.catalog.sequence.checked_add(1) else {
        return false;
    };
    let mut base = *lower;
    base.catalog.sequence = sequence;
    let count = lower.catalog.count;
    let deleting = lower.attributes[..count]
        .iter()
        .position(|entry| entry.deleting);
    let candidate = match higher.catalog.count {
        // SYNC, MARK or RECORD: same records, at most one attribute changed.
        same if same == count => {
            let Some(index) =
                (0..count).find(|index| base.attributes[*index] != higher.attributes[*index])
            else {
                return base == *higher;
            };
            let mut next = base;
            let entry = &mut next.attributes[index];
            // decode already refuses a second `deleting` entry in `higher`.
            if !entry.deleting && higher.attributes[index].deleting {
                entry.deleting = true;
            } else if !entry.deleting && higher.attributes[index].verified_sequence == sequence {
                entry.verified_sequence = sequence;
            } else {
                return false;
            }
            next
        }
        // SEAL: one record appended at index count.
        more if Some(more) == count.checked_add(1) => {
            let record = higher.catalog.records[count];
            let entry = higher.attributes[count];
            let Some(next_entry) = lower.catalog.next_entry.checked_add(1) else {
                return false;
            };
            if record.id != lower.catalog.next_entry
                || record.sealed_sequence != sequence
                || entry.verified_sequence != 0
                || entry.deleting
            {
                return false;
            }
            let mut next = base;
            next.catalog.records[count] = record;
            next.attributes[count] = entry;
            next.catalog.count = more;
            next.catalog.next_entry = next_entry;
            next.catalog.next_free = lower.catalog.next_free.max(record.end());
            next
        }
        // REMOVE: the `deleting` record dropped, later entries moved down.
        fewer if fewer + 1 == count => {
            let Some(index) = deleting else {
                return false;
            };
            let mut next = base;
            next.catalog.records.copy_within(index + 1..count, index);
            next.attributes.copy_within(index + 1..count, index);
            next.catalog.records[fewer] = Record::EMPTY;
            next.attributes[fewer] = Attributes::default();
            next.catalog.count = fewer;
            next.catalog.next_free = next.catalog.records[..fewer]
                .iter()
                .map(Record::end)
                .fold(DATA_START, u64::max);
            next
        }
        _ => return false,
    };
    candidate == *higher
}
