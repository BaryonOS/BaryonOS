use destination_core::{
    catalog::{
        self,
        v2::{decode, Attributes, CopyV2},
        Catalog, Record, COPY, SUM_AT,
    },
    fnv64, FNV_OFFSET, LABEL, MAX_ENTRIES,
};

const SCOPE: u64 = 4000;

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

fn copy() -> CopyV2 {
    let mut catalog = Catalog::formatted([1; 16], SCOPE);
    catalog.count = 2;
    catalog.sequence = 8;
    catalog.next_entry = 5;
    catalog.next_free = 1001;
    // Records follow ID order even when a later entry reuses a lower region.
    catalog.records[0] = record(1, 1000, 2);
    catalog.records[1] = record(4, 200, 7);
    let mut attributes = [Attributes::default(); MAX_ENTRIES];
    attributes[0] = Attributes {
        backup_time: 100,
        verified_sequence: 5,
        time_source: 2,
        deleting: true,
        owner: [0xa5; 16],
    };
    CopyV2 {
        catalog,
        attributes,
    }
}

fn edit(mut bytes: [u8; COPY], offset: usize, replacement: &[u8]) -> [u8; COPY] {
    bytes[offset..offset + replacement.len()].copy_from_slice(replacement);
    let checksum = fnv64(FNV_OFFSET, &bytes[..SUM_AT]);
    bytes[SUM_AT..].copy_from_slice(&checksum.to_le_bytes());
    bytes
}

#[test]
fn encodes_canonical_layout_and_preserves_opaque_and_unowned_ids() {
    let copy = copy();
    let bytes = copy.encode(SCOPE).unwrap();
    assert_eq!(&bytes[..10], b"NOSDST\0\x01\x02\0");
    assert_eq!(bytes[1344..1352], 100_i64.to_le_bytes());
    assert_eq!(bytes[1352..1360], 5_u64.to_le_bytes());
    assert_eq!(bytes[1360..1362], [2, 1]);
    assert_eq!(bytes[1728..1744], [0xa5; 16]);
    assert_eq!(bytes[1744..1760], [0; 16]);
    assert_eq!(decode(&bytes, SCOPE), Some(copy));
    assert!(catalog::decode(&bytes, SCOPE).is_none());

    let v1 = Catalog::formatted([1; 16], SCOPE).encode();
    assert!(decode(&v1, SCOPE).is_none());
    let empty = CopyV2 {
        catalog: Catalog::formatted([1; 16], SCOPE),
        attributes: [Attributes::default(); MAX_ENTRIES],
    };
    assert_eq!(decode(&empty.encode(SCOPE).unwrap(), SCOPE), Some(empty));
}

#[test]
fn rejects_noncanonical_bytes_even_with_valid_checksum() {
    let bytes = copy().encode(SCOPE).unwrap();
    for (offset, value) in [
        (10, u8::MAX),   // count outside the fixed table
        (11, 1),         // header padding
        (64 + 41, 1),    // record padding
        (64 + 48, b'/'), // invalid V1 label
        (224, 1),        // unused record
        (1360, 0),       // known time with unknown source
        (1360, 3),       // unknown source value
        (1361, 2),       // unknown state value
        (1362, 1),       // metadata padding
        (1385, 1),       // second deleting record
        (1392, 1),       // unused metadata
        (1760, 1),       // unused owner
        (1984, 1),       // trailing pad
    ] {
        assert!(
            decode(&edit(bytes, offset, &[value]), SCOPE).is_none(),
            "{offset}"
        );
    }
    for (offset, value) in [
        (152, 1000),      // second extent overlaps the first
        (152, SCOPE),     // range ends beyond the scope
        (152, 15),        // reserved sectors
        (152, u64::MAX),  // extent end overflow
        (48, 1000),       // incorrect high-water mark
        (1352, 1),        // verified before sealing
        (1352, 9),        // verified after copy sequence
        (1344, u64::MAX), // negative time
        (144, 1),         // decreasing entry ID
        (176, 2),         // non-increasing sealing sequence
    ] {
        assert!(
            decode(&edit(bytes, offset, &value.to_le_bytes()), SCOPE).is_none(),
            "{offset}"
        );
    }
    assert!(decode(&bytes, SCOPE + 1).is_none());
    let mut corrupt = bytes;
    corrupt[1728] ^= 1;
    assert!(decode(&corrupt, SCOPE).is_none());
}

#[test]
fn encoder_refuses_invalid_or_noncanonical_in_memory_state() {
    let mut input = copy();
    input.attributes[2].owner = [7; 16];
    assert!(input.encode(SCOPE).is_none());
    input = copy();
    input.catalog.records[2] = record(9, 100, 8);
    assert!(input.encode(SCOPE).is_none());
    input = copy();
    input.catalog.count = MAX_ENTRIES + 1;
    assert!(input.encode(SCOPE).is_none());
    input = copy();
    input.attributes[1].deleting = true;
    assert!(input.encode(SCOPE).is_none());
}

/// META record layout of 5.4 (offsets written here from the table, not taken
/// from the encoder) and the META row of N-V20: the verified sequence is 0 on
/// an operation lane, the owner never appears, padding is zero.
/// Kills: a verified field reported on every lane; an owner or state leak;
/// a swapped field.
#[test]
fn meta_record_layout_and_lane_rule() {
    use destination_core::wire::{meta_record, META_RECORD};
    let entry = Attributes {
        backup_time: 0x0102_0304_0506_0708,
        verified_sequence: 0x1112_1314_1516_1718,
        time_source: 2,
        deleting: true,
        owner: [0xee; 16],
    };
    let control = meta_record(0x2122_2324_2526_2728, &entry, true);
    let mut expected = [0u8; META_RECORD];
    expected[0..8].copy_from_slice(&0x2122_2324_2526_2728u64.to_le_bytes());
    expected[8..16].copy_from_slice(&0x0102_0304_0506_0708i64.to_le_bytes());
    expected[16..24].copy_from_slice(&0x1112_1314_1516_1718u64.to_le_bytes());
    expected[24] = 2;
    expected[25] = 1;
    assert_eq!(control, expected);
    let operation = meta_record(0x2122_2324_2526_2728, &entry, false);
    expected[16..24].fill(0);
    assert_eq!(operation, expected);
    assert!(!control.contains(&0xee) && !operation.contains(&0xee));
    let unknown = meta_record(3, &Attributes::default(), true);
    assert_eq!(unknown[8..], [0; META_RECORD - 8]);
}

/// N-V14 and the SEAL rows of N-V20 (field half): the feature-level-2 SEAL
/// accepts time and source only under 4.1, and the v1 form (both 0) stores
/// "unknown". Kills: a SEAL that stores an unchecked source; each dropped
/// clause of the shared 4.1 rule (negative time, source > 2, source 0 with
/// time != 0, source != 0 with time 0).
#[test]
fn seal_time_fields_follow_the_shared_4_1_rule() {
    use destination_core::wire::{seal_time, Header, SEAL};
    let seal = |aux: u64, count: u32| {
        let mut h = Header::new(SEAL, 1, 1, 7);
        (h.aux, h.count) = (aux, count);
        seal_time(&h)
    };
    assert_eq!(seal(0, 0), Some((0, 0)));
    assert_eq!(seal(1_765_000_000, 1), Some((1_765_000_000, 1)));
    assert_eq!(seal(i64::MAX as u64, 2), Some((i64::MAX, 2)));
    for (aux, count) in [
        (1_765_000_000, 0),
        (1_765_000_000, 3),
        (1_765_000_000, 256 + 1),
        (0, 1),
        ((-1i64) as u64, 1),
        (i64::MIN as u64, 2),
    ] {
        assert_eq!(seal(aux, count), None, "aux {aux:#x} count {count}");
    }
}
