//! Directories and the names in them. A name is text from a stranger: it is shown, never
//! followed.

use crate::{
    le16, le32,
    volume::{Root, Tag},
    Blocks, Error, Volume,
};

/// FAT limits a directory to 2 MiB. Here this also ends a chain that runs in a circle.
const MAX_SLOTS: u32 = 65536;
/// A long name has at most 255 UTF-16 units, in parts of 13.
const MAX_UNITS: usize = 255;
const PART_UNITS: usize = 13;
const MAX_PARTS: usize = 20;
/// One unit needs at most three bytes in UTF-8, and two units together four.
const MAX_NAME: usize = MAX_UNITS * 3;

/// A place in a directory. Another volume refuses it.
#[derive(Clone, Copy, Debug)]
pub struct Directory {
    tag: Tag,
    /// 0: the fixed root of FAT16.
    cluster: u32,
    slot: u32,
    root: bool,
    ended: bool,
}

/// A file or a directory. It holds its own place on the disk, so opening it needs no name.
/// Another volume refuses it.
#[derive(Clone, Debug)]
pub struct Entry {
    pub(crate) tag: Tag,
    name: [u8; MAX_NAME],
    length: usize,
    pub doubts: Doubts,
    pub directory: bool,
    /// Bytes in the file. A directory has no size here.
    pub size: u32,
    /// The number of this entry in its directory. Two entries can share a name, never this.
    pub place: u32,
    pub(crate) start: u32,
}

impl Entry {
    /// The long name, or the short name if there is no good long one. See [`Entry::doubts`]
    /// before showing it.
    pub fn name(&self) -> &str {
        core::str::from_utf8(&self.name[..self.length]).unwrap_or_default()
    }

    fn push(&mut self, letter: char) {
        self.doubts.path |= matches!(letter, '/' | '\\');
        self.doubts.forbidden |= matches!(letter, ':' | '*' | '?' | '"' | '<' | '>' | '|');
        // Besides control characters, a list of known ones that show nothing or turn the
        // direction of the text around: with them "txt.exe" can look like "exe.txt". The list
        // does not hold letters that only look like others.
        self.doubts.control |= letter.is_control()
            || matches!(letter, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}'
                | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e007f}');
        let end = self.length + letter.len_utf8();
        if let Some(room) = self.name.get_mut(self.length..end) {
            letter.encode_utf8(room);
            self.length = end;
        }
    }
}

/// What is wrong with a name. The entry stays visible, so that the person sees all there is.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Doubts {
    /// Not one step of a path: it is empty, `.` or `..`, or has a separator.
    pub path: bool,
    /// It has a control character, or a known one that shows nothing or turns the text around.
    pub control: bool,
    /// It has one of `: * ? " < > |`, which FAT does not allow in a name.
    pub forbidden: bool,
    /// A short name with a byte outside ASCII. FAT does not say which letter that is, so
    /// U+FFFD stands there.
    pub not_ascii: bool,
    /// The long name was damaged. This is the short one.
    pub broken_long_name: bool,
    /// It says that it is the name of the volume, but it is a directory or has contents.
    pub label: bool,
}

impl Directory {
    fn at(tag: Tag, cluster: u32, root: bool) -> Self {
        Self {
            tag,
            cluster,
            slot: 0,
            root,
            ended: false,
        }
    }
}

impl<B: Blocks> Volume<'_, B> {
    pub fn root(&self) -> Directory {
        let cluster = match self.root {
            Root::Fixed { .. } => 0,
            Root::Chain(cluster) => cluster,
        };
        Directory::at(self.tag, cluster, true)
    }

    /// Opens the directory of an entry. A hostile disk can put a directory inside itself, so
    /// the caller limits how deep it goes.
    pub fn directory(&self, entry: &Entry) -> Result<Directory, Error> {
        self.own(entry.tag)?;
        if !entry.directory {
            return Err(Error::WrongKind);
        }
        Ok(Directory::at(self.tag, self.check(entry.start)?, false))
    }

    /// The next file or directory. Deleted entries, the name of the volume and the links of a
    /// directory to itself and its parent are left out. After an error the place is as it was,
    /// so the same call gives the same error: stop there.
    pub fn next(&mut self, directory: &mut Directory) -> Result<Option<Entry>, Error> {
        self.own(directory.tag)?;
        let mut at = *directory;
        let mut long = LongName::new();
        let mut found = None;
        while let Some(raw) = self.slot(&mut at)? {
            let place = at.slot - 1;
            if raw[0] != 0xe5 && raw[11] & 0x3f == 0x0f {
                long.add(&raw);
                continue;
            }
            let entry = self.entry(&raw, place, &long);
            let link = !directory.root
                && entry.directory
                && ((place == 0 && raw[..11] == *b".          ")
                    || (place == 1 && raw[..11] == *b"..         "));
            let empty = !entry.directory && entry.start == 0 && entry.size == 0;
            if raw[0] != 0xe5 && !link && !(entry.doubts.label && empty) {
                found = Some(entry);
                break;
            }
            long = LongName::new();
        }
        *directory = at;
        Ok(found)
    }

    /// The next 32 bytes of the directory. `None`: it ends here.
    fn slot(&mut self, at: &mut Directory) -> Result<Option<[u8; 32]>, Error> {
        if at.ended {
            return Ok(None);
        }
        let offset = at.slot * 32;
        let block = match self.root {
            Root::Fixed { block, entries } if at.cluster == 0 => {
                at.ended = at.slot >= entries;
                block + u64::from(offset) / self.disk.size as u64
            }
            _ => {
                let within = offset % self.cluster_bytes();
                if at.slot > 0 && within == 0 {
                    match self.following(at.cluster)? {
                        Some(next) => at.cluster = next,
                        None => at.ended = true,
                    }
                }
                self.block(at.cluster, within)?
            }
        };
        if at.ended {
            return Ok(None);
        }
        if at.slot >= MAX_SLOTS {
            return Err(Error::DirectoryTooLong);
        }
        let from = offset as usize % self.disk.size;
        let bytes = self.disk.load(block)?;
        let raw: [u8; 32] = core::array::from_fn(|at| bytes[from + at]);
        // A zero means that this entry and all after it were never used.
        at.ended = raw[0] == 0;
        at.slot += 1;
        Ok((!at.ended).then_some(raw))
    }

    fn entry(&self, raw: &[u8; 32], place: u32, long: &LongName) -> Entry {
        let directory = raw[11] & 0x10 != 0;
        // FAT16 has 16 bits; the other field had another use there.
        let high = if self.width == 4 { le16(raw, 20) } else { 0 };
        let mut entry = Entry {
            tag: self.tag,
            name: [0; MAX_NAME],
            length: 0,
            doubts: Doubts {
                label: raw[11] & 0x08 != 0,
                ..Doubts::default()
            },
            directory,
            size: if directory { 0 } else { le32(raw, 28) },
            place,
            start: u32::from(high) << 16 | u32::from(le16(raw, 26)),
        };
        match long.letters(&raw[..11]) {
            Some(units) => char::decode_utf16(units.iter().copied())
                .flatten()
                .for_each(|letter| entry.push(letter)),
            None => {
                entry.doubts.broken_long_name = long.seen;
                short_name(&mut entry, raw);
            }
        }
        entry.doubts.path |= matches!(entry.name(), "" | "." | "..");
        entry
    }
}

fn short_name(entry: &mut Entry, raw: &[u8; 32]) {
    // Windows notes here that the eight letters or the three after the dot are lower case.
    for (part, lower) in [(0..8, 0x08), (8..11, 0x10)] {
        // Only spaces fill the rest. Other white space belongs to the name and gets a mark.
        let end = raw[part.clone()].iter().rposition(|byte| *byte != b' ');
        let Some(end) = end else { continue };
        if part.start == 8 {
            entry.push('.');
        }
        for at in part.start..=part.start + end {
            let byte = raw[at];
            // A first letter 0xe5 is written as 5, because 0xe5 means deleted. Neither is ASCII.
            if !byte.is_ascii() || (at, byte) == (0, 5) {
                entry.doubts.not_ascii = true;
                entry.push(char::REPLACEMENT_CHARACTER);
            } else if raw[12] & lower != 0 {
                entry.push(char::from(byte.to_ascii_lowercase()));
            } else {
                entry.push(char::from(byte));
            }
        }
    }
}

/// The parts of a long name. They stand before the short entry, the last part first.
struct LongName {
    units: [u16; PART_UNITS * MAX_PARTS],
    parts: u8,
    /// Parts that must still come.
    missing: u8,
    checksum: u8,
    seen: bool,
    good: bool,
}

impl LongName {
    fn new() -> Self {
        Self {
            units: [0; PART_UNITS * MAX_PARTS],
            parts: 0,
            missing: 0,
            checksum: 0,
            seen: false,
            good: false,
        }
    }

    fn add(&mut self, raw: &[u8; 32]) {
        let number = raw[0] & 0x3f;
        if raw[0] & 0x40 != 0 {
            *self = Self::new();
            self.good = (1..=MAX_PARTS).contains(&usize::from(number));
            (self.parts, self.missing) = (number, number);
            self.checksum = raw[13];
        }
        self.seen = true;
        self.good &= number != 0
            && number == self.missing
            && raw[0] & 0x80 == 0
            && raw[12] == 0
            && raw[13] == self.checksum
            && le16(raw, 26) == 0;
        if self.good {
            self.missing -= 1;
            let places = (1..11).chain(14..26).chain(28..32).step_by(2);
            let part = &mut self.units[PART_UNITS * usize::from(self.missing)..];
            for (unit, at) in part.iter_mut().zip(places) {
                *unit = le16(raw, at);
            }
        }
    }

    /// The units of the name, if all parts came, belong to this short name and are text.
    fn letters(&self, short: &[u8]) -> Option<&[u16]> {
        let sum = |sum: u8, byte: &u8| sum.rotate_right(1).wrapping_add(*byte);
        if !self.good || self.missing != 0 || short.iter().fold(0, sum) != self.checksum {
            return None;
        }
        // A zero ends the name and 0xffff fills the rest. A name that fills its last part has
        // neither.
        let units = &self.units[..PART_UNITS * usize::from(self.parts)];
        let mut halves = units.splitn(2, |unit| *unit == 0);
        let (name, rest) = (halves.next()?, halves.next().unwrap_or_default());
        let text = char::decode_utf16(name.iter().copied()).all(|letter| letter.is_ok());
        let padded = !name.contains(&0xffff) && rest.iter().all(|unit| *unit == 0xffff);
        (text && padded && (1..=MAX_UNITS).contains(&name.len())).then_some(name)
    }
}
