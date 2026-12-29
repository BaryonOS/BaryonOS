use boot_protocol::{
    boot_disk::{BootDisk::*, *},
    disk::{Range, DISK_OFFSET, KERNEL_SLOT, MIN_DATA_SECTORS, MIN_STORE_SECTORS},
    install::INSTALL_OFFSET,
};

const NAMESPACE: u32 = 1;
const LAST_BUS: u8 = 7;

fn range(first: u64, count: u64) -> Range {
    Range { first, count }
}
fn nvme(sector_bytes: u32, sectors: u64) -> Drive {
    Drive {
        path: Path::new(&[0x0b, 0x08, 0x00]).unwrap(),
        kind: Kind::Nvme {
            namespace: NAMESPACE,
        },
        identity: Identity {
            sector_bytes,
            sectors,
            guid: Guid::new(*b"synthetic-guid-1").unwrap(),
        },
    }
}
/// The smallest disk: nothing can move or grow without a failed check.
fn tight(sector_bytes: u32) -> (Range, Range, Drive) {
    // 512: 34 and 33 sectors. 4096: 6 and 5 of them, 48 and 40 of 512 bytes.
    let (front, back) = match sector_bytes {
        512 => (34, 33),
        _ => (48, 40),
    };
    let unit = u64::from(sector_bytes) / 512;
    let store = range(front, MIN_STORE_SECTORS.next_multiple_of(unit));
    let data = range(store.first + store.count, MIN_DATA_SECTORS);
    let sectors = data.first + data.count + back;
    assert_eq!(sectors % unit, 0);
    (store, data, nvme(sector_bytes, sectors / unit))
}
/// The constructor and the decoder agree on whether this is offered.
fn accepted(store: Range, data: Range, drive: Drive) -> bool {
    let record = Captured {
        store,
        data,
        drive,
        last_bus: LAST_BUS,
    };
    let disk = BootDisk::new(store, data, drive, LAST_BUS);
    assert_eq!(BootDisk::decode(&record.to_bytes()), disk);
    assert!(disk == record || disk == Rejected);
    disk == record
}

#[test]
fn both_sector_sizes_are_accepted_exactly_between_the_tables() {
    for bytes in [512, 4096] {
        let unit = u64::from(bytes) / 512;
        let (store, data, drive) = tight(bytes);
        assert!(accepted(store, data, drive));
        let smaller = nvme(bytes, drive.identity.sectors - 1);
        assert!(!accepted(store, data, smaller), "{bytes}");
        let earlier = range(store.first - unit, store.count + unit);
        assert!(!accepted(earlier, data, drive), "{bytes}");
        // The other order.
        let data = range(store.first, data.count);
        let after = range(data.first + data.count, store.count);
        assert!(accepted(after, data, drive));
        assert!(!accepted(
            range(after.first - unit, after.count),
            data,
            drive
        ));
        assert!(!accepted(
            range(after.first + unit, after.count),
            data,
            drive
        ));
        // Too small.
        let far = nvme(bytes, 1 << 40);
        let small = |count: u64| (count - 1) / unit * unit;
        assert!(accepted(store, range(1 << 30, MIN_DATA_SECTORS), far));
        assert!(!accepted(
            store,
            range(1 << 30, small(MIN_DATA_SECTORS)),
            far
        ));
        assert!(!accepted(
            range(store.first, small(MIN_STORE_SECTORS)),
            range(1 << 30, MIN_DATA_SECTORS),
            far
        ));
    }
}

#[test]
fn a_range_covers_whole_logical_sectors() {
    let far = nvme(4096, 1 << 40);
    let (store, _, _) = tight(4096);
    let data = range(1 << 30, MIN_DATA_SECTORS);
    assert!(accepted(store, data, far));
    for off in 1..8 {
        for (store, data) in [
            (range(store.first + off, store.count), data),
            (range(store.first, store.count + off), data),
            (store, range(data.first + off, data.count)),
            (store, range(data.first, data.count + off)),
        ] {
            assert!(!accepted(store, data, far), "{off}");
            assert!(accepted(store, data, nvme(512, 1 << 40)), "{off}");
        }
    }
}

#[test]
fn overflow_and_other_sector_sizes_reject() {
    let (store, data, _) = tight(4096);
    assert!(accepted(store, data, nvme(512, u64::MAX)));
    assert!(accepted(store, data, nvme(4096, u64::MAX / 8)));
    // Eight times this is a small number of sectors in 64 bits.
    assert!(!accepted(
        store,
        data,
        nvme(4096, u64::MAX / 8 + 1 + (1 << 30))
    ));
    assert!(!accepted(store, data, nvme(4096, u64::MAX)));
    for bytes in [0, 1, 256, 511, 520, 1024, 2048, 4097, 8192, u32::MAX] {
        assert!(!accepted(store, data, nvme(bytes, 1 << 40)), "{bytes}");
    }
    for data in [
        range(u64::MAX - 4095, 4096),
        range(u64::MAX - 7, 4096),
        range(data.first, u64::MAX - 7),
    ] {
        assert!(!accepted(store, data, nvme(512, u64::MAX)), "{data:?}");
    }
}

#[test]
fn only_a_disk_that_the_kernel_can_drive_and_recognise_is_accepted() {
    let (store, data, good) = tight(512);
    let with = |steps: &[u8], kind| {
        let path = Path::new(steps).unwrap();
        accepted(store, data, Drive { path, kind, ..good })
    };
    let nvme = Kind::Nvme { namespace: 7 };
    assert!(with(&[KERNEL_SLOT], Kind::Virtio));
    assert!(!with(&[KERNEL_SLOT, 0], Kind::Virtio));
    assert!(with(&[0], nvme) && with(&[0xff; 8], nvme));
    for namespace in [0, u32::MAX] {
        assert!(!with(&[0], Kind::Nvme { namespace }));
    }
    assert!(Path::new(&[]).is_none() && Path::new(&[0; 9]).is_none());
    assert!(Guid::new([0; 16]).is_none());
    let mut unnamed = BootDisk::new(store, data, good, LAST_BUS).to_bytes();
    unnamed[32..48].fill(0);
    assert_eq!(BootDisk::decode(&unnamed), Rejected);
}

#[test]
fn a_path_needs_a_bus_for_each_bridge() {
    let (store, data, good) = tight(512);
    for steps in 1..=8u8 {
        let path = Path::new(&[8; 8][..usize::from(steps)]).unwrap();
        for last_bus in 0..=u8::MAX {
            for make in [BootDisk::new, BootDisk::installer] {
                let disk = make(store, data, Drive { path, ..good }, last_bus);
                assert_eq!(disk != Rejected, steps - 1 <= last_bus);
            }
        }
    }
}

#[test]
fn an_altered_byte_never_changes_a_range_in_silence() {
    for bytes in [512, 4096] {
        let (store, data, drive) = tight(bytes);
        let good = BootDisk::new(store, data, drive, LAST_BUS).to_bytes();
        for at in 0..BOOT_DISK_SIZE {
            for flip in 1..=u8::MAX {
                let mut record = good;
                record[at] ^= flip;
                let disk = BootDisk::decode(&record);
                // The record has no checksum. A change of place, namespace, size or identity
                // names another disk, so the kernel finds a difference.
                let names = matches!(at, 14 | 16..28 | 32..56);
                match disk {
                    Rejected => {}
                    Captured {
                        store: s,
                        data: d,
                        drive: other,
                        last_bus: LAST_BUS,
                    } if names => assert!((s, d) == (store, data) && other != drive),
                    // Another number of buses leaves the disk itself the same.
                    Captured { last_bus, .. } if at == 15 => {
                        assert!(last_bus == record[15] && last_bus >= 2);
                        continue;
                    }
                    // The other start, which has no volume at all.
                    Installer { .. } if (at, record[at]) == (12, 3) => {}
                    _ => panic!("byte {at} ^ {flip}: {disk:?}"),
                }
                assert_eq!(disk.volume_start(Some(drive), 1), None);
                // An unused step is zero.
                assert!(!matches!(at, 19..24) || disk == Rejected);
            }
        }
    }
}

#[test]
fn only_absent_and_exact_records_are_unavailable() {
    assert_eq!(BootDisk::decode(&[0; BOOT_DISK_SIZE]), Unavailable);
    for disk in [Unavailable, Rejected] {
        assert_eq!(BootDisk::decode(&disk.to_bytes()), disk);
    }
    for at in 0..BOOT_DISK_SIZE {
        let mut bytes = Unavailable.to_bytes();
        bytes[at] ^= 0x80;
        assert_eq!(BootDisk::decode(&bytes), Rejected, "byte {at}");
        let mut bytes = [0; BOOT_DISK_SIZE];
        bytes[at] = 1;
        assert_eq!(BootDisk::decode(&bytes), Rejected, "byte {at}");
    }
}

#[test]
fn version_1_is_rejected() {
    let (store, data, drive) = tight(512);
    for state in 0..4 {
        // What follows the 56 bytes of that record is zero or belongs to another one.
        for after in [0, 0xa5] {
            let mut bytes = [after; BOOT_DISK_SIZE];
            bytes[..16].copy_from_slice(b"BOSDISK\0\x01\0\x38\0\0\x28\0\0");
            bytes[12] = state;
            let words = [store.first, store.count, data.first, data.count];
            for (at, word) in words
                .into_iter()
                .chain([drive.identity.sectors])
                .enumerate()
            {
                bytes[16 + 8 * at..24 + 8 * at].copy_from_slice(&word.to_le_bytes());
            }
            assert_eq!(BootDisk::decode(&bytes), Rejected);
        }
    }
}

#[test]
fn record_layout_is_fixed() {
    assert_eq!((DISK_OFFSET, BOOT_DISK_SIZE), (480, 88));
    assert_eq!(INSTALL_OFFSET, 568);
    let (store, data, drive) = tight(4096);
    let bytes = BootDisk::new(store, data, drive, LAST_BUS).to_bytes();
    assert_eq!(bytes[..16], *b"BOSDISK\0\x02\0\x58\0\x01\x02\x03\x07");
    assert_eq!(bytes[16..32], *b"\x0b\x08\0\0\0\0\0\0\x01\0\0\0\0\x10\0\0");
    assert_eq!(bytes[32..48], *b"synthetic-guid-1");
    for (at, word) in [
        (48, drive.identity.sectors),
        (56, store.first),
        (64, store.count),
        (72, data.first),
        (80, data.count),
    ] {
        assert_eq!(bytes[at..at + 8], word.to_le_bytes());
    }
}

#[test]
fn the_volume_moves_only_on_the_recorded_disk_and_within_its_partition() {
    let (store, data, drive) = tight(512);
    let disk = BootDisk::new(store, data, drive, LAST_BUS);
    assert_eq!(disk.volume_range(Some(drive), 680), Some(data));
    assert_eq!(disk.volume_range(Some(drive), data.count), Some(data));
    assert_eq!(disk.volume_range(Some(drive), data.count + 1), None);
    assert_eq!(disk.volume_range(None, 680), None);
    assert_eq!(disk.volume_start(Some(drive), 680), Some(data.first));
    assert_eq!(disk.volume_start(Some(drive), data.count), Some(data.first));
    assert_eq!(disk.volume_start(Some(drive), data.count + 1), None);
    assert_eq!(disk.volume_start(None, 680), None);
    let mut others = [drive; 6];
    others[0].path = Path::new(&[0x0b, 0x08]).unwrap();
    others[1].kind = Kind::Nvme { namespace: 2 };
    others[2].kind = Kind::Virtio;
    others[3].identity.sector_bytes = 4096;
    others[4].identity.sectors += 1;
    others[5].identity.guid = Guid::new(*b"synthetic-guid-2").unwrap();
    for other in others {
        assert_eq!(disk.volume_range(Some(other), 680), None, "{other:?}");
        assert_eq!(disk.volume_start(Some(other), 680), None, "{other:?}");
    }
    for found in [None, Some(drive)] {
        assert_eq!(Rejected.volume_range(found, 680), None);
        assert_eq!(Rejected.volume_start(found, 680), None);
    }
    assert_eq!(disk.volume_disk(), Some((drive.path, drive.kind)));
    assert_eq!(Rejected.volume_disk(), None);
}

#[test]
fn absolute_sectors_are_only_for_the_virtio_disk_without_a_table() {
    let place = Path::new(&[KERNEL_SLOT]).unwrap();
    assert_eq!(Unavailable.volume_disk(), Some((place, Kind::Virtio)));
    for needed in [0, 680, u64::MAX] {
        assert_eq!(
            Unavailable.volume_range(None, needed),
            Some(range(0, needed))
        );
    }
    assert_eq!(Unavailable.volume_start(None, u64::MAX), Some(0));
    let (_, _, nvme) = tight(512);
    let virtio = Drive {
        path: place,
        kind: Kind::Virtio,
        ..nvme
    };
    for partitioned in [nvme, virtio] {
        assert_eq!(Unavailable.volume_range(Some(partitioned), 1), None);
        assert_eq!(Unavailable.volume_start(Some(partitioned), 1), None);
    }
}

#[test]
fn a_partition_is_counted_in_logical_sectors_and_a_range_is_not() {
    let large = nvme(4096, 1 << 28).identity;
    assert_eq!(
        large.range(131_328, 196_656),
        Some(range(1_050_624, 1_573_248))
    );
    assert_eq!(nvme(512, 1 << 28).identity.range(34, 7), Some(range(34, 7)));
    assert_eq!(large.range(u64::MAX / 8, 1), Some(range(u64::MAX - 7, 8)));
    assert_eq!(large.range(u64::MAX / 8 + 1, 1), None);
    assert_eq!(large.range(1, u64::MAX / 8 + 1), None);
}

#[test]
fn an_installer_record_names_its_own_medium_and_never_a_volume() {
    let (store, firmware, drive) = tight(4096);
    // A firmware partition may be smaller than a volume.
    let firmware = range(firmware.first, 8);
    let disk = BootDisk::installer(store, firmware, drive, LAST_BUS);
    let expected = Installer {
        store,
        firmware,
        identity: drive.identity,
        route: Some((drive.path, drive.kind)),
        last_bus: LAST_BUS,
    };
    assert_eq!(disk, expected);
    let good = disk.to_bytes();
    assert_eq!((BootDisk::decode(&good), good[12]), (disk, 3));
    let usb = BootDisk::firmware_medium(store, firmware, drive.identity, LAST_BUS);
    assert_eq!(BootDisk::decode(&usb.to_bytes()), usb);
    assert_eq!(usb.medium_guid(), disk.medium_guid());
    assert_eq!(usb.volume_disk(), None);
    assert_eq!(
        disk.medium_guid().and_then(Guid::new),
        Some(drive.identity.guid)
    );
    assert_eq!(
        BootDisk::new(store, firmware, drive, LAST_BUS).medium_guid(),
        None
    );
    for offset in [13, 14, 16, 24] {
        let mut routed = usb.to_bytes();
        routed[offset] = 1;
        assert_eq!(BootDisk::decode(&routed), Rejected);
    }
    assert_eq!(disk.volume_range(Some(drive), 1), None);
    assert_eq!(disk.volume_start(Some(drive), 1), None);
    assert_eq!(disk.volume_disk(), None);
    // The place of the disk that is installed to, for the driver that looks there.
    let at = |steps: &[u8], kind| {
        let path = Path::new(steps).unwrap();
        BootDisk::installer(
            store,
            firmware,
            Drive {
                path,
                kind,
                ..drive
            },
            LAST_BUS,
        )
    };
    assert_eq!(at(&[KERNEL_SLOT], Kind::Virtio), Rejected);
    assert!(matches!(at(&[9 << 3], Kind::Virtio), Installer { .. }));
    assert!(matches!(at(&[KERNEL_SLOT], drive.kind), Installer { .. }));
    assert_eq!(at(&[9 << 3, 0], Kind::Virtio), Rejected);
    let none = range(firmware.first, 0);
    assert_eq!(BootDisk::installer(store, none, drive, LAST_BUS), Rejected);
    assert_eq!(BootDisk::installer(store, store, drive, LAST_BUS), Rejected);
    for state in (0..=u8::MAX).filter(|state| *state != 3) {
        let mut bytes = good;
        bytes[12] = state;
        let other = BootDisk::decode(&bytes);
        assert_eq!(other, Rejected, "state {state}");
    }
}

#[test]
fn the_firmware_path_gives_place_and_namespace() {
    const ROOT: [u8; 12] = [2, 1, 12, 0, 0xd0, 0x41, 0x03, 0x0a, 0, 0, 0, 0];
    const BRIDGE: [u8; 6] = [1, 1, 6, 0, 3, 1];
    const DISK: [u8; 6] = [1, 1, 6, 0, 0, 2];
    // The last eight bytes are the identifier of the namespace.
    const UNIT: [u8; 16] = [3, 23, 16, 0, 1, 0, 0, 0, 9, 9, 9, 9, 9, 9, 9, 9];
    let found = |steps: &[u8], kind| Some((Path::new(steps).unwrap(), kind));
    let first = Kind::Nvme { namespace: 1 };
    let bridged = [&ROOT[..], &BRIDGE, &DISK, &UNIT].concat();
    assert_eq!(locate(&bridged), found(&[0x0b, 0x10], first));
    let direct = [&ROOT[..], &DISK, &UNIT].concat();
    assert_eq!(locate(&direct), found(&[0x10], first));
    let virtio = [&ROOT[..], &DISK].concat();
    assert_eq!(locate(&virtio), found(&[0x10], Kind::Virtio));
    // Behind a bridge without a unit, only a root bus, and a unit without a function.
    assert_eq!(locate(&[&ROOT[..], &BRIDGE, &DISK].concat()), None);
    assert_eq!(locate(&ROOT), None);
    assert_eq!(locate(&[&ROOT[..], &UNIT].concat()), None);
    // Eight steps and nine.
    let deep = |bridges: usize| [&ROOT[..], &BRIDGE.repeat(bridges), &DISK, &UNIT].concat();
    assert_eq!(locate(&deep(7)).unwrap().0.steps().len(), 8);
    assert_eq!(locate(&deep(8)), None);
    // A cut path, or one with something behind it. The one cut that leaves a function on
    // the root bus is a complete path of another device.
    for length in 0..bridged.len() {
        let whole = length == ROOT.len() + BRIDGE.len();
        assert_eq!(locate(&bridged[..length]).is_some(), whole, "{length}");
    }
    assert_eq!(locate(&[&bridged[..], &UNIT].concat()), None);
    assert_eq!(locate(&[&bridged[..], &DISK].concat()), None);
    assert_eq!(locate(&[&bridged[..], &[0]].concat()), None);
    // Every changed byte gives nothing or another disk, except in the unread identifier and
    // the two names for a root bus.
    for at in 0..bridged.len() {
        for flip in 1..=u8::MAX {
            let mut path = bridged.clone();
            path[at] ^= flip;
            let same = locate(&path) == locate(&bridged);
            let unread = at >= bridged.len() - 8 || (at, path[at]) == (6, 8);
            assert_eq!(same, unread, "byte {at} ^ {flip}");
        }
    }
    let mut all = bridged;
    all[28..32].fill(0xff);
    assert_eq!(locate(&all), None);
}

#[test]
fn the_identifier_of_a_disk_has_no_readable_form() {
    let (store, data, drive) = tight(512);
    let text = format!("{:?}", BootDisk::new(store, data, drive, LAST_BUS));
    assert!(text.contains("guid: Guid }"), "{text}");
}

#[test]
fn a_partition_has_no_range_on_an_unknown_sector_size() {
    for sector_bytes in [0, 511, 520, 1024, 2048, 8192] {
        let identity = Identity {
            sector_bytes,
            sectors: 1 << 30,
            guid: Guid::new([1; 16]).unwrap(),
        };
        assert_eq!(identity.range(34, 7), None);
    }
}

#[test]
fn a_virtio_disk_needs_its_own_place_and_size() {
    for bytes in [512, 4096] {
        let (store, data, mut drive) = tight(bytes);
        let size = drive.identity.size().unwrap();
        assert_eq!(size, drive.identity.sectors * u64::from(bytes) / 512);
        let nvme = BootDisk::new(store, data, drive, LAST_BUS);
        assert_eq!(nvme.virtio_start(Some((0x0b, size)), 1), None);
        assert_eq!(nvme.virtio_start(None, 1), None);
        drive.kind = Kind::Virtio;
        drive.path = Path::new(&[0x28]).unwrap();
        let disk = BootDisk::new(store, data, drive, 0);
        let good = Some((0x28, size));
        assert_eq!(disk.virtio_start(good, data.count), Some(data.first));
        assert_eq!(disk.virtio_start(good, data.count + 1), None);
        for other in [None, Some((0x29, size)), Some((0x28, size - 1))] {
            assert_eq!(disk.virtio_start(other, 1), None);
        }
        assert_eq!(Rejected.virtio_start(good, 1), None);
        assert_eq!(Unavailable.virtio_start(None, 1), Some(0));
        drive.path = Path::new(&[0x30]).unwrap();
        let medium = BootDisk::installer(store, data, drive, 0);
        assert!(matches!(medium, Installer { .. }));
        assert_eq!(medium.virtio_start(Some((0x30, size)), 1), None);
    }
}

/// One descriptor of the firmware: 0 memory, 1 ports, 2 buses.
fn resource(kind: u8, first: u64, last: u64, length: u64) -> Vec<u8> {
    let mut b = vec![0x8a, 0x2b, 0, kind, 0, 0];
    for word in [0, first, last, 0, length] {
        b.extend(word.to_le_bytes());
    }
    b
}

#[test]
fn only_one_clear_bus_range_from_zero_names_a_last_bus() {
    let memory = resource(0, 1 << 31, (1 << 31) + 0xfff, 0x1000);
    let list = |buses: &[Vec<u8>]| {
        let mut b = memory.clone();
        b.extend(buses.concat());
        b.extend(resource(1, 0x1000, 0x1fff, 0x1000));
        b.extend([0x79, 0]);
        b
    };
    for last in [0, 1, 31, 254, 255] {
        assert_eq!(
            last_bus(&list(&[resource(2, 0, last, last + 1)])),
            last as u8
        );
    }
    for buses in [
        vec![],
        vec![resource(2, 1, 31, 31)],
        vec![resource(2, 0, 31, 31)],
        vec![resource(2, 0, 256, 257)],
        vec![resource(2, 0, u64::MAX, 0)],
        vec![resource(2, 0, 31, 32), resource(2, 0, 31, 32)],
        vec![resource(2, 0, 31, 32), resource(2, 32, 63, 32)],
        vec![vec![0x8a, 0x2c, 0, 2]],
    ] {
        assert_eq!(last_bus(&list(&buses)), 0, "{buses:?}");
    }
    // Without an end, cut off anywhere, or with something behind the end.
    let good = list(&[resource(2, 0, 31, 32)]);
    for length in 0..good.len() {
        assert_eq!(last_bus(&good[..length]), 0);
    }
    assert_eq!(last_bus(&[&good[..], &[0]].concat()), 0);
}
