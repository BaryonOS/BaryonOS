//! The partition table of a disk that somebody else wrote (issue #2460).
use install_plan::parts::{Kind, Parts, Table, MAX_PARTS};
use install_plan::{DiskIdentity, ReadOnlyTarget, SECTOR};
use std::cell::Cell;
use std::iter::once;

const MIB: u64 = 2048;
const SIZE: u64 = 1000 * MIB;
const LAST: usize = SIZE as usize - 1;
/// Where the second copy has its entries.
const BACK: usize = LAST - 32;

const START: &str = "c12a7328-f81f-11d2-ba4b-00a0c93ec93b";
const RESERVED: &str = "e3c9e316-0b5c-4db8-817d-f92df00215ae";
const FILES: &str = "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7";
const RECOVERY: &str = "de94bba4-06d1-4d40-a16a-bfd50179d6ac";
const LINUX: &str = "0fc63daf-8483-4772-8e79-3d69d8477de4";
const STORE: &str = "631a289b-50fb-4104-9a79-1d4ccc867fd9";
const DATA: &str = "15348463-c8c8-4571-8db1-66969b99edfd";
const STRANGE: &str = "00112233-4455-6677-8899-aabbccddeeff";

/// Only the sectors of the table exist. A read of any other sector ends the test.
struct Disk {
    front: Vec<u8>,
    back: Vec<u8>,
    size: u64,
    identity: Cell<u8>,
    /// The identity changes after this many looks at it.
    replaced: Option<u8>,
    broken: Option<u64>,
}
impl ReadOnlyTarget for Disk {
    fn binding(&self) -> Option<(DiskIdentity, u64)> {
        let looks = self.identity.get();
        self.identity.set(looks + 1);
        let name = [1 + u8::from(self.replaced.is_some_and(|at| looks >= at))];
        Some((DiskIdentity::new(&name)?, self.size))
    }
    fn read(&mut self, first: u64, out: &mut [u8]) -> Option<usize> {
        assert!(out.len() <= 4096 && out.len().is_multiple_of(SECTOR));
        let end = first + (out.len() / SECTOR) as u64;
        if self.broken.is_some_and(|at| (first..end).contains(&at)) {
            return None;
        }
        let from = self.size - 33;
        let (bytes, at) = if end <= 34 {
            (&self.front, first)
        } else {
            assert!(
                first >= from && end <= self.size,
                "{first} is not the table"
            );
            (&self.back, first - from)
        };
        let at = at as usize * SECTOR;
        out.copy_from_slice(&bytes[at..at + out.len()]);
        Some(out.len())
    }
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut sum = !0u32;
    for byte in bytes {
        sum ^= u32::from(*byte);
        for _ in 0..8 {
            sum = if sum & 1 == 1 {
                sum >> 1 ^ 0xedb8_8320
            } else {
                sum >> 1
            };
        }
    }
    !sum
}
fn guid(text: &str) -> [u8; 16] {
    let digits: String = text.split('-').collect();
    let mut out = [0; 16];
    for (at, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&digits[2 * at..2 * at + 2], 16).unwrap();
    }
    out[..4].reverse();
    out[4..6].reverse();
    out[6..8].reverse();
    out
}
fn put(bytes: &mut [u8], at: usize, value: &[u8]) {
    bytes[at..at + value.len()].copy_from_slice(value);
}
fn entry(kind: &str, id: u8, first: u64, last: u64, name: &str) -> [u8; 128] {
    let mut out = [0; 128];
    put(&mut out, 0, &guid(kind));
    put(&mut out, 16, &[id; 16]);
    put(&mut out, 32, &first.to_le_bytes());
    put(&mut out, 40, &last.to_le_bytes());
    for (at, letter) in name.encode_utf16().enumerate() {
        put(&mut out, 56 + 2 * at, &letter.to_le_bytes());
    }
    out
}
fn header(own: u64, other: u64, at: u64, size: u64, count: u32, entries: &[u8]) -> [u8; SECTOR] {
    let mut out = [0; SECTOR];
    put(&mut out, 0, b"EFI PART");
    put(&mut out, 8, &0x1_0000u32.to_le_bytes());
    put(&mut out, 12, &92u32.to_le_bytes());
    put(&mut out, 24, &own.to_le_bytes());
    put(&mut out, 32, &other.to_le_bytes());
    put(&mut out, 40, &34u64.to_le_bytes());
    put(&mut out, 48, &(size - 34).to_le_bytes());
    put(&mut out, 56, &[9; 16]);
    put(&mut out, 72, &at.to_le_bytes());
    put(&mut out, 80, &count.to_le_bytes());
    put(&mut out, 84, &128u32.to_le_bytes());
    put(
        &mut out,
        88,
        &crc32(&entries[..count as usize * 128]).to_le_bytes(),
    );
    sign(&mut out);
    out
}
fn sign(header: &mut [u8]) {
    header[16..20].fill(0);
    let sum = crc32(&header[..92]);
    put(header, 16, &sum.to_le_bytes());
}
fn disk(list: &[(usize, [u8; 128])]) -> Disk {
    let mut entries = vec![0; 128 * 128];
    for (place, entry) in list {
        put(&mut entries, place * 128, entry);
    }
    let mut boot = [0; SECTOR];
    put(
        &mut boot,
        446,
        &[0, 0, 2, 0, 0xee, 0xff, 0xff, 0xff, 1, 0, 0, 0],
    );
    put(&mut boot, 510, &[0x55, 0xaa]);
    let (last, back) = (SIZE - 1, SIZE - 33);
    Disk {
        front: [
            &boot[..],
            &header(1, last, 2, SIZE, 128, &entries),
            &entries,
        ]
        .concat(),
        back: [&entries[..], &header(last, 1, back, SIZE, 128, &entries)].concat(),
        size: SIZE,
        identity: Cell::new(0),
        replaced: None,
        broken: None,
    }
}
fn read(disk: &mut Disk) -> (Option<Table>, Parts) {
    let mut parts = Parts::new();
    // What an earlier disk left must not stay.
    assert_eq!(parts.read(&mut usual()), Some(Table::Read));
    let table = parts.read(disk);
    if table != Some(Table::Read) {
        assert!(parts.entries().is_empty());
        assert_eq!(parts.free().count(), 0);
    }
    (table, parts)
}
/// A computer with another system, not in the order of the places.
fn usual() -> Disk {
    let mut recovery = entry(RECOVERY, 4, 900 * MIB, 990 * MIB - 1, "");
    recovery[48] = 1;
    disk(&[
        (0, recovery),
        (
            1,
            entry(START, 1, MIB, 101 * MIB - 1, "EFI system partition"),
        ),
        (2, entry(RESERVED, 2, 101 * MIB, 117 * MIB - 1, "")),
        (
            7,
            entry(FILES, 3, 117 * MIB, 500 * MIB - 1, "Basic data partition"),
        ),
    ])
}

#[test]
fn an_ordinary_table_gives_its_parts_in_order_and_the_space_between() {
    let (table, parts) = read(&mut usual());
    assert_eq!(table, Some(Table::Read));
    let found: Vec<_> = (parts.entries().iter())
        .map(|e| {
            (
                e.kind,
                e.required,
                e.first / MIB,
                e.end / MIB,
                e.name().collect::<String>(),
            )
        })
        .collect();
    let row = |kind, required, first, end, name: &str| (kind, required, first, end, name.into());
    assert_eq!(
        found,
        [
            row(Kind::Start, false, 1, 101, "EFI system partition"),
            row(Kind::Reserved, false, 101, 117, ""),
            row(Kind::Content, false, 117, 500, "Basic data partition"),
            row(Kind::Recovery, true, 900, 990, ""),
        ]
    );
    // The sectors before the first MiB, and the last part of one, are no space.
    let free: Vec<_> = parts.free().map(|r| (r.start / MIB, r.end / MIB)).collect();
    assert_eq!(free, [(500, 900), (990, 999)]);
    let rows: Vec<_> = parts.rows().map(|r| (r.kind, r.sectors / MIB)).collect();
    assert_eq!(
        rows,
        [
            (Some(Kind::Start), 100),
            (Some(Kind::Reserved), 16),
            (Some(Kind::Content), 383),
            (None, 400),
            (Some(Kind::Recovery), 90),
            (None, 9),
        ]
    );
}

#[test]
fn the_type_alone_tells_what_a_part_is_for() {
    // Copied by a script from `pt-gpt-partnames.h` of util-linux, not from the code.
    for (kind, expected) in [
        ("c12a7328-f81f-11d2-ba4b-00a0c93ec93b", Kind::Start), // EFI System
        ("21686148-6449-6e6f-744e-656564454649", Kind::Start), // BIOS boot
        ("bc13c2ff-59e6-4262-a352-b275fd6f7172", Kind::Start), // Linux extended boot
        ("426f6f74-0000-11aa-aa11-00306543ecac", Kind::Start), // Apple boot
        ("e3c9e316-0b5c-4db8-817d-f92df00215ae", Kind::Reserved), // Microsoft reserved
        ("8da63339-0007-60c0-c436-083ac8230908", Kind::Reserved), // Linux reserved
        ("de94bba4-06d1-4d40-a16a-bfd50179d6ac", Kind::Recovery), // Windows recovery environment
        ("ebd0a0a2-b9e5-4433-87c0-68b6b72699c7", Kind::Content), // Microsoft basic data
        ("0fc63daf-8483-4772-8e79-3d69d8477de4", Kind::Content), // Linux filesystem
        ("4f68bce3-e8cd-4db1-96e7-fbcaf984b709", Kind::Content), // Linux root (x86-64)
        ("933ac7e1-2eb4-4f13-b844-0e14e2aef915", Kind::Content), // Linux home
        ("3b8f8425-20e0-4f3b-907f-1a25a76f98e8", Kind::Content), // Linux server data
        ("4d21b016-b534-45c2-a9fb-5c16e091fd2d", Kind::Content), // Linux variable data
        ("0657fd6d-a4ab-43c4-84e5-0933c84b4f4f", Kind::Content), // Linux swap
        ("7c3457ef-0000-11aa-aa11-00306543ecac", Kind::Content), // Apple APFS
        ("48465300-0000-11aa-aa11-00306543ecac", Kind::Content), // Apple HFS/HFS+
        ("ca7d7ccb-63ed-4c53-861c-1742536059cc", Kind::Member), // Linux LUKS
        ("7ffec5c9-2d00-49b7-8941-3ea10a5586b7", Kind::Member), // Linux plain dm-crypt
        ("e6d6d379-f507-44c2-a23c-238f2a3df928", Kind::Member), // Linux LVM
        ("a19d880f-05fc-4d3b-a006-743f0f84911e", Kind::Member), // Linux RAID
        ("5808c8aa-7e8f-42e0-85d2-e1e90434cfb3", Kind::Member), // Microsoft LDM metadata
        ("af9b60a0-1431-4f62-bc68-3311714a69ad", Kind::Member), // Microsoft LDM data
        ("e75caf8f-f680-4cee-afa3-b001e56efc2d", Kind::Member), // Microsoft Storage Spaces
        ("53746f72-6167-11aa-aa11-00306543ecac", Kind::Member), // Apple Core storage
        ("52414944-0000-11aa-aa11-00306543ecac", Kind::Member), // Apple RAID
        ("52414944-5f4f-11aa-aa11-00306543ecac", Kind::Member), // Apple RAID offline
        // The decision record of our layout, and the loader (`disk.rs`).
        (STORE, Kind::Baryon),
        (DATA, Kind::Baryon),
        ("508d6e8c-a345-42a9-b9eb-a61f90317d6f", Kind::Baryon),
        (STRANGE, Kind::Unknown),
    ] {
        let name = "Baryon OS, empty";
        let (table, parts) = read(&mut disk(&[(0, entry(kind, 1, MIB, 2 * MIB, name))]));
        assert_eq!(table, Some(Table::Read));
        assert_eq!(parts.entries()[0].kind, expected, "{kind}");
    }
}

#[test]
fn a_name_brings_no_control_character_and_no_direction() {
    let long = "x".repeat(36);
    for (name, shown) in [
        ("Café 1", "Café 1"),
        ("a\u{202e}b\nc\u{200b}\u{7}\u{feff}d\u{2066}", "a?b?c???d?"),
        ("\u{1f600}", "?"),
        // Letters that show nothing, or join the letter before them.
        ("a\u{3164}\u{115f}\u{1160}\u{ffa0}\u{345}", "a?????"),
        ("a\0b", "a"),
        (&long, &long),
    ] {
        let (_, parts) = read(&mut disk(&[(0, entry(LINUX, 1, MIB, 2 * MIB, name))]));
        assert_eq!(parts.entries()[0].name().collect::<String>(), shown);
    }
    let mut half = entry(LINUX, 1, MIB, 2 * MIB, "");
    put(&mut half, 56, &0xd800u16.to_le_bytes());
    let (_, parts) = read(&mut disk(&[(0, half)]));
    assert_eq!(parts.entries()[0].name().collect::<String>(), "?");
}

#[test]
fn a_disk_without_this_table_is_never_free() {
    let mut nothing = disk(&[]);
    nothing.front.fill(0);
    nothing.back.fill(0);
    assert_eq!(read(&mut nothing).0, Some(Table::None));
    // The older table, or the start of a file system.
    put(&mut nothing.front, 510, &[0x55, 0xaa]);
    assert_eq!(read(&mut nothing).0, Some(Table::Other));
    // Both at the same time.
    let mut both = usual();
    both.front[446 + 16 + 4] = 7;
    assert_eq!(read(&mut both).0, Some(Table::Other));
    let mut alone = usual();
    alone.front[446 + 4] = 7;
    assert_eq!(read(&mut alone).0, Some(Table::Other));
    // A disk that is smaller than any table.
    for size in [0, 1, 34] {
        let mut small = usual();
        small.size = size;
        assert_eq!(read(&mut small).0, Some(Table::None));
    }
    // An empty table is a table: all of it is free, and that is all it says.
    let (table, parts) = read(&mut disk(&[]));
    assert_eq!(table, Some(Table::Read));
    assert!(parts.free().eq(once(MIB..999 * MIB)));
}

/// Change both copies in the same way and give them right checksums again.
fn both(change: impl Fn(&mut [u8], &mut [u8])) -> Disk {
    let mut disk = usual();
    let (boot, entries) = disk.front[SECTOR..].split_at_mut(SECTOR);
    change(boot, entries);
    let (back_entries, back) = disk.back.split_at_mut(32 * SECTOR);
    change(back, back_entries);
    for (header, entries) in [(boot, entries), (back, back_entries)] {
        let count = u32::from_le_bytes(header[80..84].try_into().unwrap()) as usize;
        if let Some(entries) = entries.get(..count * 128) {
            put(header, 88, &crc32(entries).to_le_bytes());
        }
        sign(header);
    }
    disk
}

#[test]
fn a_changed_bit_anywhere_in_the_table_is_damage() {
    let mut parts = Parts::new();
    let used = |at: usize| at < 92 || (SECTOR..2 * SECTOR + 128).contains(&at);
    for at in (0..33 * SECTOR).filter(|at| used(*at) || at % 997 == 0) {
        // The bytes behind a header belong to nothing.
        if (92..SECTOR).contains(&at) {
            continue;
        }
        let mut one = usual();
        one.front[SECTOR + at] ^= 1;
        assert_eq!(parts.read(&mut one), Some(Table::Damaged), "front {at}");
    }
    for at in (0..33 * SECTOR).filter(|at| at / SECTOR == 32 || at % 997 == 0) {
        if at >= 32 * SECTOR + 92 {
            continue;
        }
        let mut one = usual();
        one.back[at] ^= 1;
        assert_eq!(parts.read(&mut one), Some(Table::Damaged), "back {at}");
    }
}

#[test]
fn a_table_that_contradicts_itself_is_damage_also_with_right_checksums() {
    assert_eq!(read(&mut both(|_, _| {})).0, Some(Table::Read));
    let word = |at: usize, value: u64| {
        move |_: &mut [u8], entries: &mut [u8]| put(entries, at, &value.to_le_bytes())
    };
    let damaged = |disk: &mut Disk, what: &str| {
        assert_eq!(read(disk).0, Some(Table::Damaged), "{what}");
    };
    // The entry in place 1 is that of the start files: 1 to 101 MiB.
    damaged(
        &mut both(word(128 + 40, 101 * MIB)),
        "overlap by one sector",
    );
    damaged(&mut both(word(128 + 40, MIB - 1)), "ends before it begins");
    damaged(&mut both(word(128 + 32, 33)), "begins in the table");
    damaged(&mut both(word(40, SIZE - 33)), "ends in the second copy");
    damaged(&mut both(word(40, u64::MAX)), "ends behind the disk");
    damaged(&mut both(|_, e| e[128 + 16..128 + 32].fill(0)), "no number");
    damaged(
        &mut both(|_, e| e[128 + 16..128 + 32].fill(3)),
        "a number twice",
    );
    damaged(
        &mut both(|h, _| h[56..72].fill(0)),
        "a disk without a number",
    );
    damaged(&mut both(|h, _| h[20] = 1), "a byte that has to be zero");
    damaged(
        &mut both(|h, _| put(h, 40, &33u64.to_le_bytes())),
        "space in the table",
    );
    damaged(
        &mut both(|h, _| put(h, 48, &(SIZE - 33).to_le_bytes())),
        "space in the copy",
    );
    damaged(
        &mut both(|h, _| put(h, 48, &33u64.to_le_bytes())),
        "no space at all",
    );
    damaged(
        &mut both(|h, _| put(h, 48, &u64::MAX.to_le_bytes())),
        "space without an end",
    );
    damaged(
        &mut both(|h, _| put(h, 72, &u64::MAX.to_le_bytes())),
        "entries behind the disk",
    );
    damaged(
        &mut both(|h, _| put(h, 72, &1u64.to_le_bytes())),
        "entries in the header",
    );
    for length in [0, 91, 513, u32::MAX] {
        damaged(
            &mut both(|h, _| put(h, 12, &u32::to_le_bytes(length))),
            "length",
        );
    }
    // The disk became larger: the second copy is no longer at the end.
    let mut grown = usual();
    grown.size += MIB;
    let space = vec![0; 33 * SECTOR];
    grown.back = space;
    damaged(&mut grown, "grown");
    // One copy is right by itself, and says something else.
    let mut two = usual();
    let other = both(word(128 + 40, 100 * MIB - 1));
    two.back = other.back;
    damaged(&mut two, "two different copies");
    let mut one = usual();
    one.back.fill(0);
    damaged(&mut one, "one copy");
    let mut bare = usual();
    bare.front[510] = 0;
    damaged(&mut bare, "without the record in the first sector");
}

#[test]
fn a_table_of_another_size_is_not_understood() {
    let count = |count: u32| both(move |h, _| put(h, 80, &count.to_le_bytes()));
    for other in [0, MAX_PARTS as u32 + 1, u32::MAX] {
        assert_eq!(read(&mut count(other)).0, Some(Table::Other), "{other}");
    }
    // Fewer places are fine, also when they do not fill a sector.
    assert_eq!(read(&mut count(9)).1.entries().len(), 4);
    assert_eq!(read(&mut count(7)).1.entries().len(), 3);
    for size in [0, 64, 256, u32::MAX] {
        let mut disk = both(|h, _| put(h, 84, &u32::to_le_bytes(size)));
        assert_eq!(read(&mut disk).0, Some(Table::Other), "{size}");
    }
    let mut version = both(|h, _| put(h, 8, &0x2_0000u32.to_le_bytes()));
    assert_eq!(read(&mut version).0, Some(Table::Other));
}

#[test]
fn a_full_table_is_read() {
    let all: Vec<_> = (0..MAX_PARTS)
        .map(|at| {
            let first = (1 + at as u64) * MIB;
            (at, entry(LINUX, 1 + at as u8, first, first + MIB - 1, ""))
        })
        .collect();
    let (table, parts) = read(&mut disk(&all));
    assert_eq!(
        (table, parts.entries().len()),
        (Some(Table::Read), MAX_PARTS)
    );
    assert!(parts.free().eq(once(129 * MIB..999 * MIB)));
}

#[test]
fn a_disk_that_does_not_read_or_is_replaced_gives_nothing() {
    for at in [0, 1, 2, 33, BACK as u64, LAST as u64] {
        let mut broken = usual();
        broken.broken = Some(at);
        assert_eq!(read(&mut broken).0, None, "{at}");
    }
    let mut replaced = usual();
    replaced.replaced = Some(1);
    assert_eq!(read(&mut replaced).0, None);
}

/// A disk that does not say which one it is.
struct Gone;
impl ReadOnlyTarget for Gone {
    fn binding(&self) -> Option<(DiskIdentity, u64)> {
        None
    }
    fn read(&mut self, _: u64, _: &mut [u8]) -> Option<usize> {
        None
    }
}
#[test]
fn a_disk_that_is_gone_takes_the_answer_before_it_along() {
    let (table, mut parts) = read(&mut usual());
    assert_eq!(table, Some(Table::Read));
    assert_eq!(parts.read(&mut Gone), None);
    assert!(parts.entries().is_empty() && parts.free().next().is_none());
}
