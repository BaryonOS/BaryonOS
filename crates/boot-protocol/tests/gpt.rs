//! The name of a disk comes only from an intact partition table header.
use boot_protocol::boot_disk::{Guid, Identity};
use boot_protocol::gpt::{disk_guid, Damaged};

const SECTORS: u64 = 2048;
const GUID: [u8; 16] = *b"synthetic-disk-1";

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |crc, _| match crc & 1 {
            0 => crc >> 1,
            _ => crc >> 1 ^ 0xedb8_8320,
        })
    })
}
fn seal(header: &mut [u8], size: usize) {
    header[16..20].fill(0);
    let crc = crc32(&header[..size]);
    header[16..20].copy_from_slice(&crc.to_le_bytes());
}
fn header(length: usize, change: impl Fn(&mut [u8])) -> Vec<u8> {
    let mut header = vec![0; length];
    header[..8].copy_from_slice(b"EFI PART");
    header[8..12].copy_from_slice(&0x10000u32.to_le_bytes());
    header[12..16].copy_from_slice(&92u32.to_le_bytes());
    for (at, value) in [
        (24, 1),
        (32, SECTORS - 1),
        (40, 34),
        (48, SECTORS - 34),
        (72, 2),
    ] {
        header[at..at + 8].copy_from_slice(&u64::to_le_bytes(value));
    }
    header[56..72].copy_from_slice(&GUID);
    header[80..84].copy_from_slice(&128u32.to_le_bytes());
    header[84..88].copy_from_slice(&128u32.to_le_bytes());
    change(&mut header);
    let size = u32::from_le_bytes(header[12..16].try_into().unwrap()) as usize;
    let covered = size.min(length);
    seal(&mut header, covered);
    header
}

#[test]
fn the_check_value_of_the_checksum_is_right() {
    assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
}

#[test]
fn an_intact_header_names_the_disk() {
    for length in [512, 4096] {
        let intact = header(length, |_| {});
        assert_eq!(disk_guid(&intact, SECTORS), Ok(Guid::new(GUID)));
        // A longer header, and an old place of the second table after the disk grew.
        let longer = header(length, |h| h[12] = 128);
        assert_eq!(disk_guid(&longer, SECTORS), Ok(Guid::new(GUID)));
        assert_eq!(disk_guid(&intact, SECTORS * 2), Ok(Guid::new(GUID)));
    }
}

#[test]
fn only_a_sector_without_signature_is_no_table() {
    assert_eq!(disk_guid(&[0; 512], SECTORS), Ok(None));
    assert_eq!(disk_guid(b"EFI PARS", SECTORS), Ok(None));
    assert_eq!(disk_guid(b"EFI PART", SECTORS), Err(Damaged));
    let intact = header(512, |_| {});
    for length in 8..91 {
        assert_eq!(disk_guid(&intact[..length], SECTORS), Err(Damaged));
    }
}

#[test]
fn every_changed_bit_of_the_header_is_seen() {
    let intact = header(512, |_| {});
    for bit in 0..92 * 8 {
        let mut changed = intact.clone();
        changed[bit / 8] ^= 1 << (bit % 8);
        let expected = if bit < 64 { Ok(None) } else { Err(Damaged) };
        assert_eq!(disk_guid(&changed, SECTORS), expected, "bit {bit}");
    }
}

#[test]
fn a_right_checksum_does_not_excuse_wrong_values() {
    let set = |at: usize, value: u64| {
        header(512, move |h| {
            h[at..at + 8].copy_from_slice(&value.to_le_bytes())
        })
    };
    // The 128 entries end before sector 34, and in sectors of 4,096 bytes before sector 6.
    let entries = |length: usize, first: u64, count: u32, bytes: u32| {
        let changed = header(length, |h| {
            h[40..48].copy_from_slice(&first.to_le_bytes());
            h[80..84].copy_from_slice(&count.to_le_bytes());
            h[84..88].copy_from_slice(&bytes.to_le_bytes());
        });
        disk_guid(&changed, SECTORS).is_ok()
    };
    assert!(entries(512, 34, 128, 128) && !entries(512, 33, 128, 128));
    assert!(entries(4096, 6, 128, 128) && !entries(4096, 5, 128, 128));
    assert!(entries(512, 34, 64, 256) && !entries(512, 34, 128, 256));
    assert!(entries(512, 3, 1, 128) && !entries(512, 34, 129, 128));
    for (count, bytes) in [(0, 128), (1, 0), (1, 64), (1, 192), (u32::MAX, 1 << 31)] {
        assert!(!entries(512, 34, count, bytes), "{count} {bytes}");
    }
    for wrong in [
        header(512, |h| h[8] = 1),
        header(512, |h| h[12] = 91),
        header(512, |h| h[12..16].copy_from_slice(&513u32.to_le_bytes())),
        header(512, |h| h[12..16].fill(0xff)),
        header(512, |h| h[20] = 1),
        header(512, |h| h[56..72].fill(0)),
        set(24, 2),
        set(32, 1),
        set(32, SECTORS),
        set(40, 2),
        set(40, SECTORS - 33),
        set(48, SECTORS),
        set(48, u64::MAX),
        set(72, 1),
        set(72, u64::MAX),
    ] {
        assert_eq!(disk_guid(&wrong, SECTORS), Err(Damaged));
    }
}

#[test]
fn disk_identity_needs_the_live_geometry_and_the_complete_header() {
    for sector_bytes in [512, 4096] {
        let expected = Identity {
            sector_bytes,
            sectors: SECTORS,
            guid: Guid::new(GUID).unwrap(),
        };
        let capacity = expected.size().unwrap();
        let same = header(sector_bytes as usize, |_| {});
        let other = header(sector_bytes as usize, |h| h[56] ^= 1);
        assert!(expected.matches_disk(sector_bytes, capacity, &same));
        assert!(!expected.matches_disk(sector_bytes, capacity, &other));
        assert!(!expected.matches_disk(sector_bytes, capacity + 1, &same));
        assert!(!expected.matches_disk(0, capacity, &same));
        assert!(!expected.matches_disk(sector_bytes, capacity, &same[..92]));
        assert!(!expected.matches_disk(sector_bytes, capacity, &[0; 512]));
        let mut damaged = same;
        damaged[16] ^= 1;
        assert!(!expected.matches_disk(sector_bytes, capacity, &damaged));
    }
}
