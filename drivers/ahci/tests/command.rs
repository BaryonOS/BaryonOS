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
fn refuses_bad_ranges_without_mutating_inputs() {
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
        let original = bad;
        assert_eq!(identify(bad), Err(Error::Range));
        assert_eq!(bad, original);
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
