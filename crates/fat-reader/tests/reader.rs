//! Valid disks: what was written is what is read.
mod common;
use common::*;
use fat_reader::{Disk, Doubts, Error};

/// Both kinds, both block sizes, and clusters of one and of more blocks.
fn kinds() -> impl Iterator<Item = (usize, bool, u64)> {
    [512, 4096].into_iter().flat_map(|size| {
        [false, true]
            .into_iter()
            .flat_map(move |fat32| [1, 4].map(|each| (size, fat32, each)))
    })
}

#[test]
fn reads_files_of_every_shape_from_every_kind() {
    for (size, fat32, each) in kinds() {
        let mut fat = Fat::new(size, fat32, each, 0);
        let cluster = fat.cluster_bytes();
        let last = fat.clusters + 1;
        // In pieces, backwards, and up to the very last cluster.
        let (loose, exact) = (bytes(3 * cluster + 7, 1), bytes(2 * cluster, 2));
        fat.fill(&[900, 20, 21, last], &loose);
        fat.fill(&[11, 10], &exact);
        fat.fill(&[12], b"x");
        fat.directory(
            &[30, 29],
            &[
                &[
                    short(b".          ", 0x10, 30, 0),
                    short(b"..         ", 0x10, 0, 0),
                ][..],
                // Enough to go on in the second cluster.
                &vec![short(b"\xe5OLD    TXT", 0x20, 12, 1); cluster / 32],
                &[short(b"DEEP       ", 0x20, 12, 1)],
            ]
            .concat(),
        );
        let mut root = vec![short(b"STICK      ", 0x08, 0, 0)];
        root.extend(named(
            "Loose pieces.data",
            b"LOOSEP~1DAT",
            900,
            loose.len() as u32,
        ));
        root.push(short(b"EXACT   BIN", 0x20, 11, exact.len() as u32));
        root.push(short(b"EMPTY   TXT", 0x21, 0, 0));
        root.push(short(b"SUB        ", 0x10, 30, 0));
        fat.root(&root);

        with(&mut fat.image, |volume| {
            let root = volume.root();
            let entries = list(volume, root).unwrap();
            let names: Vec<_> = entries.iter().map(|entry| entry.name()).collect();
            assert_eq!(
                names,
                ["Loose pieces.data", "EXACT.BIN", "EMPTY.TXT", "SUB"]
            );
            assert!(entries
                .iter()
                .all(|entry| entry.doubts == Doubts::default()));
            for part in [1, 511, 512, 5000, 1 << 20] {
                // Single bytes only once: they say the same for every kind.
                if part > 1 || (size, each) == (512, 1) {
                    assert_eq!(contents(volume, &entries[0], part).unwrap(), loose);
                    assert_eq!(contents(volume, &entries[1], part).unwrap(), exact);
                }
            }
            assert_eq!(contents(volume, &entries[2], 9).unwrap(), b"");

            // Any offset, also backwards, and nothing at or after the end.
            let mut file = volume.file(&entries[0]).unwrap();
            let end = loose.len();
            for at in [end - 1, 0, 2 * cluster, cluster - 1, 5, end, end + 1] {
                let mut into = [b'?'; 9];
                let count = volume.read(&mut file, at as u64, &mut into).unwrap();
                let expected = loose.get(at..).unwrap_or_default();
                assert_eq!(count, expected.len().min(9));
                assert_eq!(into[..count], expected[..count]);
                assert!(into[count..].iter().all(|byte| *byte == b'?'));
            }
            assert_eq!(volume.read(&mut file, u64::MAX, &mut [0; 9]), Ok(0));
            assert_eq!(volume.read(&mut file, 0, &mut []), Ok(0));

            let sub = volume.directory(&entries[3]).unwrap();
            let deep = list(volume, sub).unwrap();
            assert_eq!(deep.len(), 1);
            assert_eq!(deep[0].name(), "DEEP");
            assert_eq!(contents(volume, &deep[0], 9).unwrap(), b"x");
            assert_eq!(volume.directory(&entries[1]).unwrap_err(), Error::WrongKind);
            assert_eq!(volume.file(&entries[3]).unwrap_err(), Error::WrongKind);
        });
    }
}

#[test]
fn finds_file_systems_without_a_table_in_an_mbr_and_in_a_gpt() {
    for size in [512, 4096] {
        for fat32 in [false, true] {
            let made = |start| {
                let mut fat = Fat::new(size, fat32, 1, start);
                fat.root(&[short(b"HERE       ", 0x20, 0, 0)]);
                fat
            };
            let found = |mut fat: Fat, place, places| {
                let mut disk = Disk::new(&mut fat.image).unwrap();
                let table = disk.table().unwrap();
                assert_eq!(table.places(), places);
                for other in (0..places + 1).filter(|other| *other != place) {
                    assert_eq!(disk.partition(&table, other), Ok(None));
                }
                let partition = disk.partition(&table, place).unwrap().unwrap();
                assert_eq!(partition.start(), fat.start);
                let mut volume = disk.open(&partition).unwrap();
                let root = volume.root();
                assert_eq!(list(&mut volume, root).unwrap()[0].name(), "HERE");
            };

            found(made(0), 0, 1);
            // A tool that writes zeros instead of program code, and one that describes the
            // whole stick in an entry from block 0.
            let mut plain = made(0);
            plain.image.put(0, 446, &[0; 64]);
            found(plain.clone(), 0, 1);
            mbr(&mut plain.image, &[(0x0c, 0, plain.total as u32)]);
            found(plain, 0, 1);

            let mut fat = made(100);
            let total = fat.total as u32;
            // The type in the table decides nothing.
            mbr(&mut fat.image, &[(0, 0, 0), (0, 5, 5), (0x83, 100, total)]);
            found(fat, 2, 4);

            // A stick that had one file system and was divided later: its old first sector
            // is still there.
            let mut fat = made(100);
            let old = made(0).image.block(0)[..446].to_vec();
            fat.image.put(0, 0, &old);
            mbr(&mut fat.image, &[(0x0c, 100, total)]);
            // The mark of the partition to start from, and rubbish in an unused entry.
            fat.image.put(0, 446, &[0x80]);
            fat.image.put(0, 446 + 16, &[1]);
            found(fat, 0, 4);

            // One damaged entry does not hide the partition beside it.
            let mut fat = made(100);
            mbr(&mut fat.image, &[(0x0c, 10, 5), (0x0c, 100, total)]);
            fat.image.put(0, 446, &[1]);
            let mut disk = Disk::new(&mut fat.image).unwrap();
            let table = disk.table().unwrap();
            assert_eq!(disk.partition(&table, 0), Err(Error::Table));
            let partition = disk.partition(&table, 1).unwrap().unwrap();
            assert!(disk.open(&partition).is_ok());

            // Program code of a file system at block 0 that looks like one good entry.
            let mut plain = made(0);
            plain.image.put(0, 446, &[0]);
            found(plain, 0, 1);

            let mut fat = made(100);
            let end = fat.start + fat.total - 1;
            gpt(&mut fat.image, &[(0, 0), (100, end)]);
            fat.image.put(2, 0, &[0; 48]);
            seal(&mut fat.image);
            found(fat, 1, 128);
        }
    }
}

#[test]
fn the_number_of_clusters_decides_the_kind() {
    for (clusters, fat32, expected) in [
        (4084, false, Some(Error::Fat12)),
        (4085, false, None),
        (65524, false, None),
        (65525, true, None),
        // The fields of the other kind.
        (65524, true, Some(Error::SmallFat32)),
        (4084, true, Some(Error::SmallFat32)),
        (65525, false, Some(Error::Volume)),
        // Higher numbers are marks.
        (0x0fff_fff5, true, None),
        (0x0fff_fff6, true, Some(Error::Volume)),
    ] {
        let mut fat = Fat::with(512, fat32, 1, 0, clusters);
        // The text says the opposite.
        let text = if fat32 { b"FAT16   " } else { b"FAT32   " };
        fat.image.put(0, if fat32 { 82 } else { 54 }, text);
        assert_eq!(
            try_with(&mut fat.image, |_| ()).err(),
            expected,
            "{clusters}"
        );
    }
}

#[test]
fn only_the_table_that_counts_is_used() {
    let mut fat = Fat::new(512, true, 1, 0);
    fat.fill(&[10, 11], &bytes(600, 3));
    fat.root(&[short(b"FILE       ", 0x20, 10, 600)]);
    let first = fat.fat;
    fat.image.put(0, 40, &[0x81]);
    fat.image.put(first, 0, &[0; 512]);
    with(&mut fat.image, |volume| {
        let root = volume.root();
        let entries = list(volume, root).unwrap();
        assert_eq!(contents(volume, &entries[0], 99).unwrap(), bytes(600, 3));
    });
    fat.image.put(0, 40, &[0x82]);
    assert_eq!(try_with(&mut fat.image, |_| ()), Err(Error::Volume));
}

#[test]
fn bits_without_a_meaning_are_ignored() {
    for fat32 in [false, true] {
        let mut fat = Fat::new(512, fat32, 1, 0);
        fat.fill(&[10, 11], &bytes(600, 3));
        let mut entry = short(b"FILE       ", 0x20, 10, 600);
        if fat32 {
            fat.link(10, 0xf000_000b);
            fat.link(11, 0xffff_ffff);
        } else {
            entry[20..22].fill(0xff);
        }
        fat.root(&[entry]);
        with(&mut fat.image, |volume| {
            let root = volume.root();
            let entries = list(volume, root).unwrap();
            assert_eq!(contents(volume, &entries[0], 99).unwrap(), bytes(600, 3));
        });
    }
}

fn names(entries: &[[u8; 32]]) -> Vec<(String, Doubts)> {
    let mut fat = Fat::new(512, true, 1, 0);
    fat.root(entries);
    with(&mut fat.image, |volume| {
        let root = volume.root();
        let entries = list(volume, root).unwrap();
        let name = |entry: &fat_reader::Entry| (entry.name().to_string(), entry.doubts);
        entries.iter().map(name).collect()
    })
}

const NAME: &[u8; 11] = b"NAME~1  TXT";

#[test]
fn long_names_come_out_as_they_were_written() {
    for text in [
        "a",
        "exactly13char",
        "fourteen chars",
        "Ünïcode \u{4f60}\u{597d}.txt",
        // Two units each, one of them across two parts.
        "twelve units\u{1f600}\u{1f980}.txt",
        "ends with a dot.",
        &"\u{4f60}".repeat(255),
    ] {
        let entries = named(text, NAME, 0, 0);
        assert_eq!(names(&entries), [(text.to_string(), Doubts::default())]);
    }
}

#[test]
fn suspicious_names_stay_visible_with_a_mark() {
    let path = Doubts {
        path: true,
        ..Doubts::default()
    };
    let control = Doubts {
        control: true,
        ..Doubts::default()
    };
    let not_ascii = Doubts {
        not_ascii: true,
        ..Doubts::default()
    };
    for (text, doubts) in [
        ("../secret", path),
        ("a\\b", path),
        ("..", path),
        (".", path),
        ("two\nlines", control),
        ("photo\u{202e}gpj.exe", control),
    ] {
        assert_eq!(
            names(&named(text, NAME, 0, 0)),
            [(text.to_string(), doubts)]
        );
    }
    for letter in "\u{ad}\u{61c}\u{180e}\u{200b}\u{200f}\u{2028}\u{202e}\u{2060}\u{2066}\u{2069}\
                   \u{206a}\u{206f}\u{3164}\u{fe00}\u{fe0f}\u{feff}\u{fff9}\u{fffb}\u{e0000}\
                   \u{e0041}\u{e007f}\u{7f}\u{85}"
        .chars()
    {
        let text = format!("a{letter}b");
        assert_eq!(names(&named(&text, NAME, 0, 0)), [(text, control)]);
    }
    let forbidden = Doubts {
        forbidden: true,
        ..Doubts::default()
    };
    for letter in ":*?\"<>|".chars() {
        let text = format!("a{letter}b");
        assert_eq!(names(&named(&text, NAME, 0, 0)), [(text, forbidden)]);
    }
    for (name, text, doubts) in [
        (b"A\n\r\t\x0c   TXT", "A\n\r\t\u{c}.TXT", control),
        (b"A       T\n ", "A.T\n", control),
        (b"\n          ", "\n", control),
        (b"A:B        ", "A:B", forbidden),
        (b"A/B     TXT", "A/B.TXT", path),
        (b"..         ", "..", path),
        (b"           ", "", path),
        (b"A\x07B        ", "A\u{7}B", control),
        (b"A\x00B        ", "A\0B", control),
        (b"CAF\x90       ", "CAF\u{fffd}", not_ascii),
        (b"\x05AB     TXT", "\u{fffd}AB.TXT", not_ascii),
    ] {
        let found = names(&[short(name, 0x20, 0, 0)]);
        assert_eq!(found, [(text.to_string(), doubts)]);
    }
}

#[test]
fn the_lower_case_marks_of_windows_are_used() {
    for (mark, text) in [
        (0x08, "readme\u{fffd}.TXT"),
        (0x10, "README\u{fffd}.txt"),
        (0x18, "readme\u{fffd}.txt"),
        (0xe7, "README\u{fffd}.TXT"),
    ] {
        let mut entry = short(b"README\x90 TXT", 0x20, 0, 0);
        entry[12] = mark;
        assert_eq!(names(&[entry])[0].0, text);
    }
}

#[test]
fn only_a_real_name_of_the_volume_is_hidden() {
    let label = Doubts {
        label: true,
        ..Doubts::default()
    };
    let shown = |attributes, start, size| {
        // The parts before the label belong to the label, not to the file after it.
        let mut entries = long(&utf16("long name"), NAME);
        entries.push(short(b"LABEL      ", attributes, start, size));
        entries.push(short(NAME, 0x20, 0, 0));
        let mut found = names(&entries);
        let plain = ("NAME~1.TXT".to_string(), Doubts::default());
        assert_eq!(found.pop(), Some(plain));
        found.pop().map(|(name, mut doubts)| {
            assert!(doubts.broken_long_name);
            doubts.broken_long_name = false;
            (name, doubts)
        })
    };
    let marked = Some(("LABEL".to_string(), label));
    assert_eq!(shown(0x08, 0, 0), None);
    assert_eq!(shown(0x28, 0, 0), None);
    assert_eq!(shown(0x08, 10, 0), marked);
    assert_eq!(shown(0x08, 0x10000, 0), marked);
    assert_eq!(shown(0x08, 0, 1), marked);
    assert_eq!(shown(0x18, 0, 0), marked);
}

#[test]
fn links_are_hidden_only_where_they_belong() {
    let dot = |start| short(b".          ", 0x10, start, 0);
    let dots = |start| short(b"..         ", 0x10, start, 0);
    let seen = |entries: &[[u8; 32]]| -> Vec<(String, u32)> {
        let mut fat = Fat::new(512, false, 1, 0);
        fat.directory(&[20], entries);
        fat.root(&[dot(20), dots(20), short(b"SUB        ", 0x10, 20, 77)]);
        with(&mut fat.image, |volume| {
            let root = volume.root();
            let top = list(volume, root).unwrap();
            let names: Vec<_> = top.iter().map(|entry| entry.name()).collect();
            assert_eq!(names, [".", "..", "SUB"]);
            assert!(top[0].doubts.path && top[1].doubts.path);
            // What stands at the size of a directory means nothing.
            assert_eq!(top[2].size, 0);
            let sub = volume.directory(&top[2]).unwrap();
            let inside = list(volume, sub).unwrap();
            let name = |entry: &fat_reader::Entry| (entry.name().to_string(), entry.place);
            inside.iter().map(name).collect()
        })
    };
    let at = |name: &str, place| (name.to_string(), place);
    assert_eq!(seen(&[dot(20), dots(0)]), []);
    assert_eq!(seen(&[dots(0), dot(20)]), [at("..", 0), at(".", 1)]);
    // A file with such a name is no link.
    let file = short(b".          ", 0x20, 10, 5);
    assert_eq!(seen(&[file, dots(0), dot(20)]), [at(".", 0), at(".", 2)]);
}

#[test]
fn a_long_name_with_other_bits_in_the_attributes_is_still_one() {
    let mut entries = named("long name", NAME, 0, 0);
    entries[0][11] = 0xcf;
    assert_eq!(names(&entries), [("long name".into(), Doubts::default())]);
}

#[test]
fn a_damaged_long_name_gives_the_short_one_with_a_mark() {
    let good = named("a name in three parts, all good", NAME, 0, 0);
    assert_eq!(good.len(), 4);
    let changed = |work: &dyn Fn(&mut Vec<[u8; 32]>)| {
        let mut entries = good.clone();
        work(&mut entries);
        entries
    };
    let text = |units: &[u16]| {
        let mut entries = long(units, NAME);
        entries.push(short(NAME, 0x20, 0, 0));
        entries
    };
    let broken = [
        changed(&|all| all.swap(1, 2)),
        changed(&|all| _ = all.remove(0)),
        changed(&|all| _ = all.remove(1)),
        changed(&|all| _ = all.remove(2)),
        changed(&|all| all[1] = all[2]),
        changed(&|all| all[0][0] = 0x40),
        changed(&|all| all[0][0] = 0x40 | 21),
        changed(&|all| all[0][0] = 0x7f),
        changed(&|all| all[1][0] |= 0x80),
        changed(&|all| all[1][12] = 1),
        changed(&|all| all[1][13] ^= 1),
        changed(&|all| all[1][26] = 1),
        // The long name of another file.
        changed(&|all| all[3][0] = b'X'),
        // Something after the zero that ends the name.
        changed(&|all| all[0][30] = b'x'),
        text(&[0]),
        text(&[0xffff; 13]),
        // Half a pair, alone and in the wrong order.
        text(&[0x61, 0xd83d]),
        text(&[0xde00, 0xd83d]),
        text(&[0x61; 256]),
        text(&[0x61; 260]),
    ];
    for (case, entries) in broken.iter().enumerate() {
        let found = names(entries);
        assert_eq!(found.len(), 1, "case {case}");
        assert!(found[0].0.ends_with("AME~1.TXT"), "case {case}");
        assert!(found[0].1.broken_long_name, "case {case}");
    }
    // Parts whose file was deleted belong to nobody.
    let mut entries = good.clone();
    entries[3][0] = 0xe5;
    entries.push(short(NAME, 0x20, 0, 0));
    assert_eq!(names(&entries), [("NAME~1.TXT".into(), Doubts::default())]);
}

#[test]
fn files_with_the_same_name_are_opened_by_their_place() {
    for fat32 in [false, true] {
        let mut fat = Fat::new(512, fat32, 1, 0);
        fat.fill(&[10], b"one");
        fat.fill(&[11], b"two");
        let mut root = named("same.txt", NAME, 10, 3);
        root.extend(named("same.txt", NAME, 11, 3));
        fat.root(&root);
        with(&mut fat.image, |volume| {
            let root = volume.root();
            let entries = list(volume, root).unwrap();
            assert_eq!(entries[0].name(), entries[1].name());
            assert_eq!([entries[0].place, entries[1].place], [1, 3]);
            assert_eq!(contents(volume, &entries[0], 9).unwrap(), b"one");
            assert_eq!(contents(volume, &entries[1], 9).unwrap(), b"two");
        });
    }
}

#[test]
fn a_full_directory_without_an_end_mark_ends_with_its_room() {
    for fat32 in [false, true] {
        let mut fat = Fat::new(512, fat32, 1, 0);
        // Behind the root of FAT16 stands a file that looks like more entries.
        fat.fill(&[if fat32 { 9 } else { 2 }], &short(NAME, 0x20, 0, 0));
        fat.root(&vec![short(NAME, 0x20, 0, 0); 512]);
        let count = with(&mut fat.image, |volume| {
            let root = volume.root();
            list(volume, root).unwrap().len()
        });
        assert_eq!(count, 512);
    }
}
