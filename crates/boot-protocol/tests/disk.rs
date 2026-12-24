use boot_protocol::disk::{Disk::*, *};

/// The smallest disk: nothing can move or grow without a failed check.
const STORE: Range = Range {
    first: FIRST_SECTOR,
    count: MIN_STORE_SECTORS,
};
const DATA: Range = Range {
    first: FIRST_SECTOR + MIN_STORE_SECTORS,
    count: MIN_DATA_SECTORS,
};
const SECTORS: u64 = DATA.first + DATA.count + BACKUP_SECTORS;
/// 00:05.0
const SLOT: u8 = 5 << 3;
const TIGHT: Disk = Captured {
    store: STORE,
    data: DATA,
    sectors: SECTORS,
    slot: SLOT,
};

fn range(first: u64, count: u64) -> Range {
    Range { first, count }
}
/// The constructor and the decoder agree on whether these ranges are offered.
fn accepted(store: Range, data: Range, sectors: u64) -> bool {
    let record = Captured {
        store,
        data,
        sectors,
        slot: SLOT,
    };
    let disk = Disk::new(store, data, sectors, SLOT);
    assert_eq!(Disk::decode(&record.to_bytes()), disk);
    assert!(disk == record || disk == Rejected);
    disk == record
}

#[test]
fn both_orders_and_gaps_are_accepted() {
    assert!(accepted(STORE, DATA, SECTORS));
    assert!(accepted(STORE, DATA, u64::MAX));
    let data_first = range(FIRST_SECTOR, MIN_DATA_SECTORS);
    let store_last = range(FIRST_SECTOR + MIN_DATA_SECTORS, MIN_STORE_SECTORS);
    assert!(accepted(store_last, data_first, SECTORS));
    let (store, data) = (range(2048, 198_656), range(1 << 40, 1 << 30));
    assert!(accepted(store, data, 1 << 41));
}

#[test]
fn each_check_alone_rejects_at_its_limit() {
    let far = range(1 << 30, MIN_DATA_SECTORS);
    let big = 1 << 40;
    // First sector.
    assert!(accepted(range(34, MIN_STORE_SECTORS), far, big));
    assert!(!accepted(range(33, MIN_STORE_SECTORS), far, big));
    let store = range(1 << 30, MIN_STORE_SECTORS);
    assert!(accepted(store, range(34, MIN_DATA_SECTORS), big));
    assert!(!accepted(store, range(33, MIN_DATA_SECTORS), big));
    // Length.
    assert!(accepted(range(34, MIN_STORE_SECTORS + 1), far, big));
    assert!(!accepted(range(34, MIN_STORE_SECTORS - 1), far, big));
    assert!(accepted(STORE, range(1 << 30, 4096), big));
    assert!(!accepted(STORE, range(1 << 30, 4095), big));
    // End of the disk, for each partition as the last one.
    let near = range(34, MIN_DATA_SECTORS);
    // The backup table stays outside both ranges.
    let (far_disk, store_disk) = (
        far.first + far.count + BACKUP_SECTORS,
        store.first + store.count + BACKUP_SECTORS,
    );
    assert!(accepted(STORE, far, far_disk));
    assert!(!accepted(STORE, far, far_disk - 1));
    assert!(accepted(store, near, store_disk));
    assert!(!accepted(store, near, store_disk - 1));
    // Overlap by one sector from both sides, and one inside the other.
    assert!(!accepted(STORE, range(DATA.first - 1, 4096), big));
    let after = near.first + near.count;
    assert!(accepted(range(after, MIN_STORE_SECTORS), near, big));
    assert!(!accepted(range(after - 1, MIN_STORE_SECTORS), near, big));
    assert!(!accepted(STORE, range(STORE.first + 100, 4096), big));
    assert!(!accepted(
        range(5000, MIN_STORE_SECTORS),
        range(34, big / 2),
        big
    ));
    assert!(!accepted(STORE, STORE, big));
}

#[test]
fn overflow_rejects() {
    let max = u64::MAX;
    // The largest accepted end; the sums below are 2^64 - 1 or more.
    assert!(accepted(STORE, range(max - 4129, 4096), max));
    for data in [
        range(max - 4096, 4096),
        range(max - 4095, 4096),
        range(max, 4096),
        range(max, max),
        range(DATA.first, max),
        range(DATA.first, max - DATA.first + 1),
    ] {
        assert!(!accepted(STORE, data, max), "{data:?}");
    }
    let near = range(34, MIN_DATA_SECTORS);
    for store in [
        range(max - MIN_STORE_SECTORS + 1, MIN_STORE_SECTORS),
        range(max, max),
        range(8192, max),
    ] {
        assert!(!accepted(store, near, max), "{store:?}");
    }
}

#[test]
fn only_absent_and_exact_records_are_unavailable() {
    assert_eq!(Disk::decode(&[0; DISK_SIZE]), Unavailable);
    for disk in [Unavailable, TIGHT, Rejected] {
        assert_eq!(Disk::decode(&disk.to_bytes()), disk);
    }
    // Without its magic or with stray values it is a damaged record.
    for at in 0..DISK_SIZE {
        let mut bytes = Unavailable.to_bytes();
        bytes[at] ^= 0x80;
        assert_eq!(Disk::decode(&bytes), Rejected, "byte {at}");
        let mut bytes = [0; DISK_SIZE];
        bytes[at] = 1;
        assert_eq!(Disk::decode(&bytes), Rejected, "byte {at}");
    }
}

#[test]
fn every_altered_byte_rejects_or_only_enlarges_the_disk() {
    let good = TIGHT.to_bytes();
    for at in 0..DISK_SIZE {
        for flip in 1..=u8::MAX {
            let mut bytes = good;
            bytes[at] ^= flip;
            let disk = Disk::decode(&bytes);
            if at == 13 {
                // Another device: the kernel compares it with the one it drives.
                assert!(matches!(disk, Captured { slot, .. } if slot == bytes[at]));
                continue;
            }
            if at < 48 || bytes[at] < good[at] {
                assert_eq!(disk, Rejected, "byte {at} ^ {flip}");
                continue;
            }
            // The record has no checksum; a larger disk moves no range.
            let Captured {
                store,
                data,
                sectors,
                slot: SLOT,
            } = disk
            else {
                panic!("byte {at} ^ {flip}");
            };
            assert_eq!((store, data), (STORE, DATA));
            assert!(sectors > SECTORS);
        }
    }
}

#[test]
fn record_layout_is_fixed() {
    assert_eq!((DISK_OFFSET, DISK_SIZE), (480, 56));
    let bytes = TIGHT.to_bytes();
    assert_eq!(bytes[..16], *b"BOSDISK\0\x01\0\x38\0\x01\x28\0\0");
    for (at, word) in [
        (16, STORE.first),
        (24, STORE.count),
        (32, DATA.first),
        (40, DATA.count),
        (48, SECTORS),
    ] {
        assert_eq!(bytes[at..at + 8], word.to_le_bytes());
    }
}

#[test]
fn the_volume_moves_only_on_the_recorded_disk_and_within_its_partition() {
    let recorded = Some((SLOT, SECTORS));
    assert_eq!(TIGHT.volume_start(recorded, 680), Some(DATA.first));
    assert_eq!(TIGHT.volume_start(recorded, DATA.count), Some(DATA.first));
    assert_eq!(TIGHT.volume_start(recorded, DATA.count + 1), None);
    // No device, another size, and another disk of the same size.
    for device in [
        None,
        Some((SLOT, SECTORS - 1)),
        Some((SLOT, SECTORS + 1)),
        Some((SLOT + 1, SECTORS)),
        Some((6 << 3, SECTORS)),
        Some((0, SECTORS)),
    ] {
        assert_eq!(TIGHT.volume_start(device, 680), None, "{device:?}");
    }
    for device in [None, recorded] {
        assert_eq!(Rejected.volume_start(device, 680), None);
        // A separate drive, or none: today's sectors, and the device decides.
        assert_eq!(Unavailable.volume_start(device, u64::MAX), Some(0));
    }
}

#[test]
fn only_a_function_on_the_first_root_bus_has_a_slot() {
    // PciRoot(0x0)/Pci(0x5,0x0) of a virtio disk.
    let path = [
        2, 1, 12, 0, 0xd0, 0x41, 0x03, 0x0a, 0, 0, 0, 0, 1, 1, 6, 0, 0, 5,
    ];
    assert_eq!(pci_slot(&path), Some(SLOT));
    let with = |at: usize, value: u8| {
        let mut path = path;
        path[at] = value;
        pci_slot(&path)
    };
    assert_eq!(with(6, 0x08), Some(SLOT));
    assert_eq!((with(16, 7), with(17, 31)), (Some(SLOT | 7), Some(0xf8)));
    // Another root bus, no such function, no such device.
    assert_eq!((with(8, 1), with(16, 8), with(17, 32)), (None, None, None));
    for (at, byte) in path[..16].iter().enumerate() {
        assert_eq!(with(at, byte ^ 0x40), None, "byte {at}");
    }
    for length in 0..path.len() {
        assert_eq!(pci_slot(&path[..length]), None);
    }
    // Behind a bridge, or a unit behind the function.
    assert_eq!(pci_slot(&[&path[..], &path[12..]].concat()), None);
    assert_eq!(
        pci_slot(&[&path[..], &[3, 2, 8, 0, 0, 0, 0, 0]].concat()),
        None
    );
}

#[test]
fn an_installer_record_names_the_medium_and_never_a_volume() {
    const GUID: [u8; 16] = *b"0123456789abcdef";
    let firmware = range(34, 2048);
    let store = range(4096, MIN_STORE_SECTORS);
    let sectors = 4096 + MIN_STORE_SECTORS + BACKUP_SECTORS;
    let disk = Disk::installer(store, firmware, sectors, GUID);
    assert_eq!(
        disk,
        Disk::Installer {
            guid: GUID,
            sectors
        }
    );
    let good = disk.to_bytes();
    assert_eq!((Disk::decode(&good), good[12]), (disk, 3));
    // No device gives this start a volume, also not the medium itself.
    for device in [None, Some((9 << 3, sectors)), Some((SLOT, sectors))] {
        assert_eq!(disk.volume_start(device, 1), None);
    }
    // No name, each range past its limit, and a shared sector.
    for bad in [
        Disk::installer(store, firmware, sectors, [0; 16]),
        Disk::installer(store, firmware, sectors - 1, GUID),
        Disk::installer(store, range(33, 2048), sectors, GUID),
        Disk::installer(store, range(34, 0), sectors, GUID),
        Disk::installer(store, range(34, 4063), sectors, GUID),
        Disk::installer(range(4096, MIN_STORE_SECTORS - 1), firmware, sectors, GUID),
        Disk::decode(
            &Disk::Installer {
                guid: [0; 16],
                sectors,
            }
            .to_bytes(),
        ),
    ] {
        assert_eq!(bad, Rejected);
    }
    // No other state byte turns the record into a volume of the kernel's disk.
    for state in (0..=u8::MAX).filter(|state| *state != 3) {
        let mut bytes = good;
        bytes[12] = state;
        let other = Disk::decode(&bytes);
        assert_eq!(other.volume_start(Some((SLOT, sectors)), 1), None);
    }
}

#[test]
fn a_byte_beside_the_medium_rejects() {
    let sectors = 1 << 20;
    let good = Disk::Installer {
        guid: [7; 16],
        sectors,
    }
    .to_bytes();
    for at in (0..DISK_SIZE).filter(|at| !(16..40).contains(at)) {
        let mut bytes = good;
        bytes[at] ^= 0x80;
        assert_eq!(Disk::decode(&bytes), Rejected, "byte {at}");
    }
}
