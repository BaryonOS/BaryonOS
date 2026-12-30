//! Synthetic firmware metadata tests; no interrupt routing or DMA authority.
use boot_protocol::ivrs::{Ivrs, SpecialDevice, SpecialDeviceKind, SpecialDevices, Unit};
use boot_protocol::BootInfo;
use core::mem::{align_of, size_of};

fn checksum(table: &mut [u8]) {
    table[9] = 0;
    table[9] = table
        .iter()
        .fold(0u8, |sum, byte| sum.wrapping_add(*byte))
        .wrapping_neg();
}

fn table(blocks: &[Vec<u8>]) -> Vec<u8> {
    let mut bytes = vec![0; 48];
    bytes[..4].copy_from_slice(b"IVRS");
    bytes[36..40].copy_from_slice(&(40u32 << 8).to_le_bytes());
    for block in blocks {
        bytes.extend(block);
    }
    let length = bytes.len() as u32;
    bytes[4..8].copy_from_slice(&length.to_le_bytes());
    checksum(&mut bytes);
    bytes
}

fn block(kind: u8, segment: u16, device: u16, entries: &[u8]) -> Vec<u8> {
    let header = if kind == 0x10 { 24 } else { 40 };
    let mut bytes = vec![0; header];
    bytes[0] = kind;
    bytes[2..4].copy_from_slice(&((header + entries.len()) as u16).to_le_bytes());
    bytes[4..6].copy_from_slice(&device.to_le_bytes());
    bytes[6] = 0x40;
    let base = 0x10_0000 + u64::from(device) * 0x4000;
    bytes[8..16].copy_from_slice(&base.to_le_bytes());
    bytes[16..18].copy_from_slice(&segment.to_le_bytes());
    bytes.extend(entries);
    bytes
}

fn special(handle: u8, source: u16, variety: u8) -> [u8; 8] {
    let [low, high] = source.to_le_bytes();
    [0x48, 0, 0, 0, handle, low, high, variety]
}

fn records(table: &[u8]) -> Vec<(u16, u16, u16, u8, u8)> {
    Ivrs::parse_with_special_devices(table)
        .unwrap()
        .1
        .map(|record| {
            (
                record.segment,
                record.iommu_device_id,
                record.source_id,
                record.handle,
                record.kind as u8,
            )
        })
        .collect()
}

#[test]
fn all_identifiers_and_both_varieties_survive_across_units() {
    let mut ioapic = special(0xfe, 0xba98, 1);
    ioapic[3] = 0xa5; // Device Entry Setting is not one of the reserved bytes.
    let bytes = table(&[
        block(0x10, 0xabcd, 0xfedc, &ioapic),
        block(0x11, 0x1234, 0xcdef, &special(0xff, 0xffff, 2)),
    ]);
    let (inventory, _) = Ivrs::parse_with_special_devices(&bytes).unwrap();
    assert_eq!(inventory, Ivrs::parse(&bytes).unwrap());
    assert_eq!(
        records(&bytes),
        [
            (0xabcd, 0xfedc, 0xba98, 0xfe, 1),
            (0x1234, 0xcdef, 0xffff, 0xff, 2)
        ]
    );
    assert_eq!(SpecialDeviceKind::IoApic as u8, 1);
    assert_eq!(SpecialDeviceKind::Hpet as u8, 2);
}

#[test]
fn highest_ivhd_type_wins_in_both_orders_without_lower_duplicate_conflicts() {
    let mut lower = special(7, 0x18, 1).to_vec();
    lower.extend(special(7, 0x20, 1));
    let old = block(0x10, 0, 0x10, &lower);
    let middle = block(0x11, 0, 0x10, &special(7, 0x28, 1));
    let latest = block(0x40, 0, 0x10, &special(7, 0x30, 2));
    for blocks in [
        [old.clone(), middle.clone(), latest.clone()],
        [latest, middle.clone(), old.clone()],
    ] {
        let bytes = table(&blocks);
        assert_eq!(records(&bytes), [(0, 0x10, 0x30, 7, 2)]);
        let (inventory, _) = Ivrs::parse_with_special_devices(&bytes).unwrap();
        assert_eq!(inventory, Ivrs::parse(&bytes).unwrap());
        assert_eq!(inventory.units().len(), 1);
        assert!(inventory.units()[0].sends_interrupts(0x30));
        assert!(!inventory.units()[0].sends_interrupts(0x18));
    }
    for blocks in [[old.clone(), middle.clone()], [middle, old]] {
        assert_eq!(records(&table(&blocks)), [(0, 0x10, 0x28, 7, 1)]);
    }
}

#[test]
fn duplicate_keys_even_identical_across_units_fail_only_the_new_metadata_path() {
    for second_source in [0x18, 0x20] {
        let first = special(9, 0x18, 1);
        let second = special(9, second_source, 1);
        let mut together = first.to_vec();
        together.extend(second);
        for blocks in [
            vec![block(0x10, 0, 0x10, &together)],
            vec![block(0x10, 0, 0x10, &first), block(0x11, 1, 0x20, &second)],
        ] {
            let bytes = table(&blocks);
            assert!(Ivrs::parse(&bytes).is_ok());
            assert!(Ivrs::parse_with_special_devices(&bytes).is_err());
        }
    }
}

#[test]
fn lower_unknown_entries_are_ignored_but_lower_structural_damage_is_rejected() {
    let lower = block(0x10, 0, 0x10, &[5, 0, 0, 0]);
    let higher = block(0x11, 0, 0x10, &special(7, 0xfffe, 1));
    for blocks in [[lower.clone(), higher.clone()], [higher.clone(), lower]] {
        assert_eq!(records(&table(&blocks)), [(0, 0x10, 0xfffe, 7, 1)]);
    }
    let damaged_lower = block(0x10, 0, 0x10, &[0x48, 0]);
    for blocks in [
        [damaged_lower.clone(), higher.clone()],
        [higher, damaged_lower],
    ] {
        let bytes = table(&blocks);
        assert!(Ivrs::parse(&bytes).is_err());
        assert!(Ivrs::parse_with_special_devices(&bytes).is_err());
    }
}

#[test]
fn shared_source_ids_are_allowed_for_distinct_kind_or_handle_keys() {
    let mut entries = special(9, 0x18, 1).to_vec();
    entries.extend(special(9, 0x18, 2));
    entries.extend(special(10, 0x18, 1));
    let bytes = table(&[block(0x10, 0, 0x10, &entries)]);
    assert_eq!(records(&bytes).len(), 3);
}

#[test]
fn ordinary_inventory_queries_keep_their_existing_conservative_semantics() {
    let mut entries = vec![1, 0, 0, 0];
    entries.extend(special(1, 0x18, 1));
    let bytes = table(&[block(0x10, 0, 0x10, &entries)]);
    let old = Ivrs::parse(&bytes).unwrap();
    let (new, mut metadata) = Ivrs::parse_with_special_devices(&bytes).unwrap();
    assert_eq!(old, new);
    assert!(old.unit_for(3, 0).is_none() && new.unit_for(3, 0).is_none());
    assert!(old.unit_for(4, 0).is_some() && new.unit_for(4, 0).is_some());
    assert!(new.units()[0].sends_interrupts(0x18));
    assert!(!new.units()[0].sends_interrupts(0x118));
    assert_eq!(metadata.next().unwrap().source_id, 0x18);
    assert!(metadata.next().is_none());
    assert!(metadata.next().is_none());
}

#[test]
fn reserved_special_bytes_and_unknown_varieties_or_entries_are_not_metadata() {
    for offset in [1, 2, 7] {
        let mut entry = special(1, 0x18, 1);
        entry[offset] = 0xff;
        let bytes = table(&[block(0x10, 0, 0x10, &entry)]);
        assert!(Ivrs::parse(&bytes).is_ok());
        assert!(Ivrs::parse_with_special_devices(&bytes).is_err());
    }
    for unknown in [vec![5, 0, 0, 0], special(1, 0x18, 0).to_vec()] {
        let bytes = table(&[block(0x10, 0, 0x10, &unknown)]);
        assert!(Ivrs::parse(&bytes).is_ok());
        assert!(Ivrs::parse_with_special_devices(&bytes).is_err());
    }
    let bytes = table(&[
        block(0x10, 0, 0x10, &special(1, 0x18, 1)),
        vec![0x99, 0, 4, 0],
    ]);
    assert!(Ivrs::parse(&bytes).unwrap().has_other_blocks);
    assert!(Ivrs::parse_with_special_devices(&bytes).is_err());
}

#[test]
fn complete_legacy_validation_precedes_any_returned_iterator() {
    for tail in [
        vec![0x48, 0],
        vec![3, 0x20, 0, 0],
        vec![3, 0x20, 0, 0, 4, 0x18, 0, 0],
    ] {
        let bytes = table(&[
            block(0x10, 0, 0x10, &special(1, 0x18, 1)),
            block(0x11, 0, 0x20, &tail),
        ]);
        assert!(Ivrs::parse(&bytes).is_err());
        assert!(Ivrs::parse_with_special_devices(&bytes).is_err());
    }
    let mut bytes = table(&[block(0x10, 0, 0x10, &special(1, 0x18, 1))]);
    bytes[9] ^= 1;
    assert!(Ivrs::parse(&bytes).is_err());
    assert!(Ivrs::parse_with_special_devices(&bytes).is_err());
}

#[test]
fn exact_page_budget_accepts_every_legal_key_without_an_extra_record_cap() {
    let mut entries = Vec::new();
    for i in 0..503u16 {
        entries.extend(special(i as u8, i, if i < 256 { 1 } else { 2 }));
    }
    let bytes = table(&[block(0x10, 0, 0x10, &entries)]);
    assert_eq!(bytes.len(), 4096);
    assert_eq!(records(&bytes).len(), 503);
    entries.extend([0; 8]);
    let oversized = table(&[block(0x10, 0, 0x10, &entries)]);
    assert!(Ivrs::parse(&oversized).is_ok());
    assert!(Ivrs::parse_with_special_devices(&oversized).is_err());
}

#[test]
fn borrowed_cursor_and_existing_handoff_layout_remain_bounded() {
    fn borrow(table: &[u8]) -> SpecialDevices<'_> {
        Ivrs::parse_with_special_devices(table).unwrap().1
    }
    let bytes = table(&[block(0x10, 0, 0x10, &[])]);
    assert!(borrow(&bytes).next().is_none());
    assert_eq!(size_of::<Unit>(), 120);
    assert_eq!(size_of::<Ivrs>(), 976);
    #[cfg(not(feature = "smp-legacy-wire"))]
    assert_eq!(size_of::<BootInfo>(), 128);
    #[cfg(feature = "smp-legacy-wire")]
    assert_eq!(size_of::<BootInfo>(), 152);
    assert_eq!(size_of::<SpecialDevice>(), 8);
    assert_eq!(align_of::<SpecialDevice>(), 2);
    assert_eq!(size_of::<SpecialDeviceKind>(), 1);
    assert_eq!(size_of::<SpecialDevices<'_>>(), 40);
    assert_eq!(align_of::<SpecialDevices<'_>>(), 8);
}

#[test]
fn damaged_tables_cannot_publish_an_invalid_or_unbounded_iterator() {
    let original = table(&[
        block(0x10, 0, 0x10, &special(1, 0x18, 1)),
        block(0x40, 1, 0x20, &special(2, 0xfffe, 2)),
    ]);
    for offset in 0..original.len() {
        for value in [0, 1, 0x7f, 0xff] {
            let mut damaged = original.clone();
            damaged[offset] = value;
            checksum(&mut damaged);
            if let Ok((inventory, devices)) = Ivrs::parse_with_special_devices(&damaged) {
                assert_eq!(inventory, Ivrs::parse(&damaged).unwrap());
                let records: Vec<_> = devices.take(504).collect();
                assert!(records.len() <= 503);
            }
        }
    }
}
