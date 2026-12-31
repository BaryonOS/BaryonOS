use baryon_os_ahci::command::*;

fn identity(size: u32) -> [u8; 512] {
    let mut b = [0; 512];
    for (n, v) in [(0, 0x40u16), (49, 0x300), (83, 0x4400), (106, 0x4000)] {
        b[n * 2..n * 2 + 2].copy_from_slice(&v.to_le_bytes());
    }
    b[200..208].copy_from_slice(&1024u64.to_le_bytes());
    if size == 4096 {
        b[212..214].copy_from_slice(&0x5000u16.to_le_bytes());
        b[234..238].copy_from_slice(&2048u32.to_le_bytes());
    }
    b
}
fn layout(bytes: u64) -> Layout {
    Layout {
        aperture: Range {
            start: 0x1000,
            bytes: 0x4000,
        },
        table: Range {
            start: 0x1000,
            bytes: 144,
        },
        data: Range {
            start: 0x2000,
            bytes,
        },
        supports_64_bit: false,
    }
}
fn writable_identity(size: u32) -> [u8; 512] {
    let mut b = identity(size);
    b[166..168].copy_from_slice(&0x6400u16.to_le_bytes());
    b
}
#[test]
fn exact_read_only_encodings_and_zero_initialization() {
    let id = identify(layout(512)).unwrap();
    assert_eq!(&id.header[..4], &[5, 0, 1, 0]);
    assert_eq!(&id.table[..4], &[0x27, 0x80, 0xec, 0]);
    assert!(id.header[16..].iter().all(|b| *b == 0));
    assert!(id.table[3..128].iter().all(|b| *b == 0));
    assert_eq!(&id.table[140..], &511u32.to_le_bytes());
    for size in [512, 4096] {
        let g = parse_identify(&identity(size)).unwrap();
        assert_eq!((g.sectors(), g.sector_bytes()), (1024, size));
        let d = read(
            layout(4096),
            g,
            1024 - u64::from(4096 / size),
            (4096 / size) as u16,
        )
        .unwrap();
        assert_eq!(d.table[2], 0x25);
        assert_eq!(d.header[0] & 0xe0, 0);
        assert_eq!(d.table[7], 0x40);
        assert_eq!(&d.table[140..], &4095u32.to_le_bytes());
    }
    let mut id = identity(512);
    id[200..208].copy_from_slice(&((1u64 << 48) - 1).to_le_bytes());
    let max = parse_identify(&id).unwrap();
    assert!(read(layout(512), max, (1 << 48) - 2, 1).is_ok());
    assert_eq!(
        read(layout(512), max, (1 << 48) - 1, 1),
        Err(Error::Request)
    );
    let d = read(layout(512), max, 0x1234_5678_9abc, 1).unwrap();
    assert_eq!(&d.table[4..7], &[0xbc, 0x9a, 0x78]);
    assert_eq!(&d.table[8..11], &[0x56, 0x34, 0x12]);
}
#[test]
fn refuses_bad_ranges() {
    let good = layout(512);
    let mut cases = vec![];
    for r in [
        Range {
            start: u64::MAX - 127,
            bytes: 144,
        },
        Range {
            start: 0x1001,
            bytes: 144,
        },
        Range {
            start: 0x1000,
            bytes: 128,
        },
        Range {
            start: 0,
            bytes: 144,
        },
    ] {
        cases.push(Layout { table: r, ..good });
    }
    for r in [
        Range {
            start: 0x1000,
            bytes: 512,
        },
        Range {
            start: 0x2001,
            bytes: 512,
        },
        Range {
            start: 0x5000,
            bytes: 512,
        },
        Range {
            start: 0x2000,
            bytes: 0,
        },
        Range {
            start: u64::MAX - 1,
            bytes: 512,
        },
    ] {
        cases.push(Layout { data: r, ..good });
    }
    cases.push(Layout {
        aperture: Range {
            start: u64::MAX,
            bytes: 2,
        },
        ..good
    });
    for bad in cases {
        assert_eq!(identify(bad), Err(Error::Range));
    }
    let high = Layout {
        aperture: Range {
            start: 1 << 32,
            bytes: 0x4000,
        },
        table: Range {
            start: 1 << 32,
            bytes: 144,
        },
        data: Range {
            start: (1 << 32) + 0x1000,
            bytes: 512,
        },
        ..good
    };
    assert_eq!(identify(high), Err(Error::Range));
    assert!(identify(Layout {
        supports_64_bit: true,
        ..high
    })
    .is_ok());
}
#[test]
fn refuses_counts_capacity_and_invalid_identify() {
    let g = parse_identify(&identity(512)).unwrap();
    for (lba, count) in [
        (0, 0),
        (0, 9),
        (1024, 1),
        (1023, 2),
        (u64::MAX, 1),
        (1 << 48, 1),
    ] {
        assert_eq!(read(layout(512), g, lba, count), Err(Error::Request));
    }
    for (at, value) in [
        (0, 0x8000u16),
        (0, 4),
        (49, 0),
        (83, 0x0400),
        (106, 0),
        (106, 0x5000),
        (100, 0),
    ] {
        let mut b = identity(512);
        b[at * 2..at * 2 + 2].copy_from_slice(&value.to_le_bytes());
        assert_eq!(parse_identify(&b), Err(Error::Geometry), "word {at}");
    }
    let mut b = identity(4096);
    b[236] = 1;
    assert_eq!(parse_identify(&b), Err(Error::Geometry));
    let mut b = identity(512);
    b[200..208].copy_from_slice(&(1u64 << 48).to_le_bytes());
    assert_eq!(parse_identify(&b), Err(Error::Geometry));
    let mut b = identity(512);
    b[510] = 0xa5;
    assert_eq!(parse_identify(&b), Err(Error::Geometry));
    b[511] = 0u8.wrapping_sub(b.iter().fold(0u8, |a, b| a.wrapping_add(*b)));
    assert!(parse_identify(&b).is_ok());
}

#[test]
fn exact_write_and_non_data_flush_encodings() {
    for size in [512, 4096] {
        let mut b = writable_identity(size);
        b[200..208].copy_from_slice(&((1u64 << 48) - 1).to_le_bytes());
        let g = parse_identify(&b).unwrap();
        let count = (4096 / size) as u16;
        let d = write(layout(4096), g, 0x1234_5678_9abc, count).unwrap();
        let mut expected = Descriptor {
            header: [0; 32],
            table: [0; 144],
        };
        expected.header[..4].copy_from_slice(&[0x45, 0, 1, 0]);
        expected.header[8..16].copy_from_slice(&0x1000u64.to_le_bytes());
        expected.table[..16].copy_from_slice(&[
            0x27,
            0x80,
            0x35,
            0,
            0xbc,
            0x9a,
            0x78,
            0x40,
            0x56,
            0x34,
            0x12,
            0,
            count as u8,
            0,
            0,
            0,
        ]);
        expected.table[128..136].copy_from_slice(&0x2000u64.to_le_bytes());
        expected.table[140..].copy_from_slice(&4095u32.to_le_bytes());
        assert_eq!(d, expected);
        expected.header[0] = 5;
        expected.table[2] = 0x25;
        assert_eq!(
            read(layout(4096), g, 0x1234_5678_9abc, count).unwrap(),
            expected
        );
        assert!(write(layout(u64::from(size)), g, (1 << 48) - 2, 1).is_ok());
        assert_eq!(
            write(layout(u64::from(size)), g, (1 << 48) - 1, 1),
            Err(Error::Request)
        );

        let mut expected = Descriptor {
            header: [0; 32],
            table: [0; 144],
        };
        expected.header[0] = 5;
        expected.header[8..16].copy_from_slice(&0x1000u64.to_le_bytes());
        expected.table[..3].copy_from_slice(&[0x27, 0x80, 0xea]);
        assert_eq!(flush(layout(0), g).unwrap(), expected);
    }
}

#[test]
fn write_flush_requires_advertised_ext_support_without_changing_reads() {
    assert_eq!(core::mem::size_of::<Geometry>(), 16);
    for size in [512, 4096] {
        let old = parse_identify(&identity(size)).unwrap();
        let writable = parse_identify(&writable_identity(size)).unwrap();
        assert!(!old.write_flush_supported());
        assert!(writable.write_flush_supported());
        assert_eq!(
            read(layout(u64::from(size)), old, 7, 1),
            read(layout(u64::from(size)), writable, 7, 1)
        );
        assert_eq!(
            write(layout(u64::from(size)), old, 7, 1),
            Err(Error::Geometry)
        );
        assert_eq!(flush(layout(0), old), Err(Error::Geometry));
    }
    let mut b = identity(512);
    // FLUSH CACHE without EXT, and word 86 alone, do not advertise word 83 bit 13.
    b[166..168].copy_from_slice(&0x5400u16.to_le_bytes());
    b[172..174].copy_from_slice(&0x2000u16.to_le_bytes());
    let g = parse_identify(&b).unwrap();
    assert!(!g.write_flush_supported());
    assert_eq!(write(layout(512), g, 0, 1), Err(Error::Geometry));
    assert_eq!(flush(layout(0), g), Err(Error::Geometry));
    b[166..168].copy_from_slice(&0x2400u16.to_le_bytes());
    assert_eq!(parse_identify(&b), Err(Error::Geometry));
}

#[test]
fn write_preserves_count_range_and_transfer_limits() {
    let g = parse_identify(&writable_identity(512)).unwrap();
    for (lba, count) in [
        (0, 0),
        (0, 9),
        (0, u16::MAX),
        (1024, 1),
        (1023, 2),
        (u64::MAX, 1),
        (1 << 48, 1),
    ] {
        assert_eq!(write(layout(512), g, lba, count), Err(Error::Request));
    }
    assert_eq!(write(layout(0), g, 0, 1), Err(Error::Range));
    assert_eq!(write(layout(4096), g, 0, 1), Err(Error::Range));
    assert!(write(layout(4096), g, 1016, 8).is_ok());
    let g = parse_identify(&writable_identity(4096)).unwrap();
    assert_eq!(write(layout(8192), g, 0, 2), Err(Error::Request));
    assert!(write(layout(4096), g, 1023, 1).is_ok());
}

#[test]
fn flush_preserves_table_aperture_and_address_validation_without_a_prdt() {
    let g = parse_identify(&writable_identity(512)).unwrap();
    let good = layout(0);
    for table in [
        Range {
            start: 0x1001,
            bytes: 144,
        },
        Range {
            start: 0x1000,
            bytes: 128,
        },
        Range {
            start: 0,
            bytes: 144,
        },
        Range {
            start: 0x5000,
            bytes: 144,
        },
        Range {
            start: u64::MAX - 127,
            bytes: 144,
        },
    ] {
        assert_eq!(flush(Layout { table, ..good }, g), Err(Error::Range));
    }
    for data in [
        Range {
            start: 0x2000,
            bytes: 1,
        },
        Range {
            start: 0x2001,
            bytes: 0,
        },
        Range { start: 0, bytes: 0 },
        Range {
            start: 0x5002,
            bytes: 0,
        },
        Range {
            start: u64::MAX - 1,
            bytes: 4,
        },
    ] {
        assert_eq!(flush(Layout { data, ..good }, g), Err(Error::Range));
    }
    for aperture in [
        Range {
            start: 0x1000,
            bytes: 0,
        },
        Range {
            start: u64::MAX,
            bytes: 2,
        },
    ] {
        assert_eq!(flush(Layout { aperture, ..good }, g), Err(Error::Range));
    }
    let high = Layout {
        aperture: Range {
            start: 1 << 32,
            bytes: 0x4000,
        },
        table: Range {
            start: 1 << 32,
            bytes: 144,
        },
        data: Range {
            start: (1 << 32) + 0x1000,
            bytes: 0,
        },
        ..good
    };
    assert_eq!(flush(high, g), Err(Error::Range));
    let d = flush(
        Layout {
            supports_64_bit: true,
            ..high
        },
        g,
    )
    .unwrap();
    assert_eq!(&d.header[8..16], &(1u64 << 32).to_le_bytes());
    assert!(d.header[4..8].iter().all(|b| *b == 0));
    assert!(d.table[128..].iter().all(|b| *b == 0));
}
