//! Disks that the usual tools made: mkfs.fat and mtools, and sgdisk for a GPT. These tests
//! start programs of the host, so they run only when asked for: `-- --ignored`.
mod common;
use common::*;
use fat_reader::{Blocks, Disk, ReadFailed};
use std::fs::{self, File};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Stick(File, usize);

impl Blocks for Stick {
    fn size(&self) -> usize {
        self.1
    }
    fn count(&self) -> u64 {
        self.0.metadata().unwrap().len() / self.1 as u64
    }
    fn read(&mut self, block: u64, into: &mut [u8]) -> Result<(), ReadFailed> {
        let at = block * self.1 as u64;
        self.0.read_exact_at(into, at).map_err(|_| ReadFailed)
    }
}

fn run(program: &str, arguments: &[&str]) -> String {
    let done = Command::new(program)
        .args(arguments)
        // The letters in the arguments are UTF-8.
        .env("LC_ALL", "C.UTF-8")
        .output()
        .unwrap_or_else(|error| panic!("{program}: {error}"));
    assert!(done.status.success(), "{program} {arguments:?}: {done:?}");
    String::from_utf8(done.stdout).unwrap()
}

fn place(name: &str) -> PathBuf {
    let place = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&place);
    fs::create_dir_all(&place).unwrap();
    place
}

#[test]
#[ignore = "needs mkfs.fat, mtools and sgdisk"]
fn reads_what_the_usual_tools_wrote() {
    let home = place("written-by-tools");
    let path = |name: &str| home.join(name).to_str().unwrap().to_string();
    let long = "A long name with \u{fc} and \u{4f60}\u{597d}.data";
    fs::write(path("hole"), bytes(40_000, 1)).unwrap();
    fs::write(path("keep"), bytes(9_000, 2)).unwrap();
    fs::write(path("big"), bytes(300_000, 3)).unwrap();
    fs::write(path("empty"), b"").unwrap();
    let mut split = 0;
    for (size, kind, megabytes, whole) in [
        (512, "16", 32, true),
        (512, "32", 64, true),
        (512, "32", 64, false),
        (4096, "16", 64, true),
        (4096, "32", 400, true),
    ] {
        let disk = path("disk");
        let _ = fs::remove_file(&disk);
        File::create(&disk)
            .unwrap()
            .set_len(megabytes << 20)
            .unwrap();
        let (mut offset, mut image) = (vec![], disk.clone());
        if !whole {
            run("sgdisk", &["-n", "1:2048:131000", "-t", "1:0700", &disk]);
            offset = vec!["--offset=2048".to_string()];
            image += "@@1M";
        }
        let bytes_each = size.to_string();
        let mut make: Vec<&str> = vec!["-F", kind, "-S", &bytes_each, "-s", "1", "-n", "STICK"];
        make.extend(offset.iter().map(String::as_str));
        make.push(&disk);
        let blocks = "64476";
        if !whole {
            make.push(blocks);
        }
        run("mkfs.fat", &make);
        let copy = |from: &str, to: &str| {
            run("mcopy", &["-i", &image, &path(from), &format!("::{to}")]);
        };
        // The large file takes the room of the deleted one first, so it is in pieces.
        copy("hole", "HOLE");
        copy("keep", "KEEP.BIN");
        run("mdel", &["-i", &image, "::HOLE"]);
        run("mmd", &["-i", &image, "::Folder in lower case"]);
        copy("big", &format!("Folder in lower case/{long}"));
        copy("empty", "EMPTY");
        let big = format!("::Folder in lower case/{long}");
        let pieces = run("mshowfat", &["-i", &image, &big]);
        split += usize::from(pieces.matches('<').count() > 1);

        let mut disk = Disk::new(Stick(File::open(&disk).unwrap(), size)).unwrap();
        let table = disk.table().unwrap();
        assert_eq!(table.places(), if whole { 1 } else { 128 });
        let partition = disk.partition(&table, 0).unwrap().unwrap();
        let mut volume = disk.open(&partition).unwrap();
        let root = volume.root();
        let entries = list(&mut volume, root).unwrap();
        let find = |name: &str| entries.iter().find(|entry| entry.name() == name).unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(
            contents(&mut volume, find("KEEP.BIN"), 4096).unwrap(),
            bytes(9_000, 2)
        );
        assert_eq!(contents(&mut volume, find("EMPTY"), 4096).unwrap(), b"");
        let folder = volume.directory(find("Folder in lower case")).unwrap();
        let inside = list(&mut volume, folder).unwrap();
        assert_eq!(inside.len(), 1);
        assert_eq!(inside[0].name(), long);
        let read = contents(&mut volume, &inside[0], 65536).unwrap();
        assert!(read == bytes(300_000, 3));
    }
    assert!(split > 0, "no file was in pieces");
}

/// The other tests trust the small writer in `common`, so a tool looks at its work.
#[test]
#[ignore = "needs fsck.fat"]
fn the_writer_of_the_tests_makes_disks_that_a_tool_accepts() {
    let home = place("checked-by-tools");
    for (size, fat32) in [(512, false), (512, true), (4096, false), (4096, true)] {
        let mut fat = Fat::new(size, fat32, 1, 0);
        fat.fill(&[10, 30, 11], &bytes(2 * size + 9, 1));
        fat.root(&named(
            "A long name.data",
            b"ALONGN~1DAT",
            10,
            2 * size as u32 + 9,
        ));
        if fat32 {
            // The reader needs neither the count of free clusters nor the second copy of the
            // first sector, but the tool asks for them.
            fat.image.put(0, 48, &[1, 0, 6]);
            for (at, mark) in [(0, b"RRaA"), (484, b"rrAa"), (488, &[0xff; 4])] {
                fat.image.put(1, at, mark);
            }
            fat.image.put(1, 510, &[0x55, 0xaa]);
            let first = fat.image.block(0).clone();
            fat.image.put(6, 0, &first);
        }
        let path = home.join("disk");
        let disk = File::create(&path).unwrap();
        disk.set_len(fat.image.count * size as u64).unwrap();
        for (block, bytes) in &fat.image.blocks {
            disk.write_all_at(bytes, block * size as u64).unwrap();
        }
        run("fsck.fat", &["-n", path.to_str().unwrap()]);
    }
}
