//! The language resource: the letter sets and the words of all languages in one
//! read-only file, so that an application changes its language without a restart.
//!
//! The table is checked at once, a part only when it is chosen: a damaged part leaves
//! the other languages usable. Little-endian, in this order:
//!
//! | Bytes | Content |
//! |---|---|
//! | 4 + 2 | `BNLR`, format 1 |
//! | 2 | number of parts, at most `MAX_PARTS` |
//! | 4 | length of the resource |
//! | 4 | FNV-1a over the table, these four bytes counted as zero |
//! | 20 per part | name, padded with zeros to 12 bytes; start; length |
//! | the rest | the parts, without a gap or overlap |
//!
//! A part is a letter set (see `letters`), the words of one language, or the names of
//! places in one language, which have the same form. Words share the
//! head of a letter set, with these differences:
//!
//! | Bytes | Content |
//! |---|---|
//! | 4 + 2 | `BNLW`, format 1 |
//! | 2 | zero |
//! | 4 | `message_list` of the names of the messages |
//! | 4 | number of messages |
//! | … | length, name (the language tag) and checksum |
//! | 12 | name of the letter set of this language |
//! | 4 per message | where its text ends in the text |
//! | the rest | the texts in UTF-8, in the order of the messages |
use crate::letters::{checksum, name, open, u16_at, u32_at, Fault, LetterSet, CHECK};

pub const MAX_PARTS: usize = 64;
/// The parts with the names of places start with this, and the tag of the language follows.
const PLACES: &str = "places";
const TABLE: usize = 16;
const ENTRY: usize = 20;

/// Identifies an ordered list of message names, so that words of another list are refused.
#[derive(Clone, Copy)]
pub struct MessageList {
    /// FNV-1a over the names, each followed by a line feed.
    sum: u32,
    len: usize,
}

pub const fn message_list(names: &[&str]) -> MessageList {
    let mut sum = 2_166_136_261u32;
    let mut index = 0;
    while index < names.len() {
        let name = names[index].as_bytes();
        let mut at = 0;
        while at <= name.len() {
            let byte = if at < name.len() { name[at] } else { b'\n' };
            sum = (sum ^ byte as u32).wrapping_mul(16_777_619);
            at += 1;
        }
        index += 1;
    }
    MessageList {
        sum,
        len: names.len(),
    }
}

#[derive(Clone, Copy)]
pub struct Resource<'a> {
    bytes: &'a [u8],
    parts: usize,
}

impl<'a> Resource<'a> {
    /// `bytes` must be the resource and nothing more, not rounded up to whole pages.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Fault> {
        let head = bytes.get(..TABLE).ok_or(Fault::Length)?;
        let parts = usize::from(u16_at(head, 6));
        if head[..6] != *b"BNLR\x01\x00" || parts > MAX_PARTS {
            return Err(Fault::Header);
        }
        let end = TABLE + parts * ENTRY;
        let table = bytes.get(..end).ok_or(Fault::Length)?;
        if usize::try_from(u32_at(head, 8)) != Ok(bytes.len()) {
            return Err(Fault::Length);
        }
        if checksum(table, 12) != u32_at(head, 12) {
            return Err(Fault::Checksum);
        }
        let resource = Self { bytes, parts };
        let mut next = end;
        for index in 0..parts {
            let (label, start, length) = resource.entry(index);
            let label = name(label)?;
            if (0..index).any(|other| name(resource.entry(other).0) == Ok(label)) {
                return Err(Fault::Header);
            }
            if start != next {
                return Err(Fault::Length);
            }
            next = start.checked_add(length).ok_or(Fault::Length)?;
        }
        (next == bytes.len())
            .then_some(resource)
            .ok_or(Fault::Length)
    }
    fn entry(&self, index: usize) -> (&'a [u8], usize, usize) {
        let entry = &self.bytes[TABLE + index * ENTRY..][..ENTRY];
        (
            &entry[..12],
            u32_at(entry, 12) as usize,
            u32_at(entry, 16) as usize,
        )
    }
    fn part(&self, wanted: &str) -> Result<&'a [u8], Fault> {
        let mut entries = (0..self.parts).map(|index| self.entry(index));
        let found = entries.find(|entry| name(entry.0) == Ok(wanted));
        let (_, start, length) = found.ok_or(Fault::Missing)?;
        Ok(&self.bytes[start..start + length])
    }
    /// The tags of the languages with words, also of a part that is damaged.
    pub fn languages(&self) -> impl Iterator<Item = &'a str> + use<'a> {
        let file = *self;
        (0..self.parts).filter_map(move |index| {
            let (label, start, length) = file.entry(index);
            let words = file.bytes[start..start + length].starts_with(b"BNLW")
                && !label.starts_with(PLACES.as_bytes());
            words.then(|| name(label).ok()).flatten()
        })
    }
    pub fn letters(&self, name: &str) -> Result<LetterSet<'a>, Fault> {
        let set = LetterSet::parse(self.part(name)?)?;
        (set.name() == name).then_some(set).ok_or(Fault::Header)
    }
    /// The words of the language `tag` for the messages that `list` identifies.
    pub fn words(&self, tag: &str, list: MessageList) -> Result<Words<'a>, Fault> {
        Words::parse(self.part(tag)?, tag, list)
    }
    /// The names of places in the language `tag`, or the local ones for `local`.
    pub fn places(&self, tag: &str, list: MessageList) -> Result<Words<'a>, Fault> {
        let mut entries = (0..self.parts).filter_map(|index| name(self.entry(index).0).ok());
        let found = entries.find(|part| part.strip_prefix(PLACES) == Some(tag));
        self.words(found.ok_or(Fault::Missing)?, list)
    }
}

/// The texts of one language. After `parse`, every text is non-empty UTF-8 in the file.
#[derive(Clone, Copy)]
pub struct Words<'a> {
    letters: &'a str,
    ends: &'a [u8],
    text: &'a str,
}

impl<'a> Words<'a> {
    fn parse(file: &'a [u8], tag: &str, list: MessageList) -> Result<Self, Fault> {
        let (head, body) = open(file, b"BNLW")?;
        if head[6..8] != [0; 2] || name(&head[20..CHECK])? != tag {
            return Err(Fault::Header);
        }
        if u32_at(head, 8) != list.sum || usize::try_from(u32_at(head, 12)) != Ok(list.len) {
            return Err(Fault::Messages);
        }
        let (letters, body) = body.split_at_checked(12).ok_or(Fault::Length)?;
        let size = usize::try_from(u32_at(head, 12)).ok();
        let size = size.and_then(|count| count.checked_mul(4));
        let split = size.and_then(|size| body.split_at_checked(size));
        let (ends, text) = split.ok_or(Fault::Length)?;
        let words = Self {
            letters: name(letters)?,
            ends,
            text: core::str::from_utf8(text).map_err(|_| Fault::Text)?,
        };
        let mut start = 0;
        for index in 0..words.len() {
            let end = words.end(index);
            if end <= start || !words.text.is_char_boundary(end) {
                return Err(Fault::Text);
            }
            start = end;
        }
        (start == text.len()).then_some(words).ok_or(Fault::Text)
    }
    /// The name of the letter set that draws this language.
    pub fn letters(&self) -> &'a str {
        self.letters
    }
    pub fn len(&self) -> usize {
        self.ends.len() / 4
    }
    pub fn is_empty(&self) -> bool {
        self.ends.is_empty()
    }
    fn end(&self, index: usize) -> usize {
        u32_at(self.ends, index * 4) as usize
    }
    /// The text of message `index` in the order of the list.
    pub fn get(&self, index: usize) -> Option<&'a str> {
        let start = match index {
            0 => 0,
            _ if index < self.len() => self.end(index - 1),
            _ => return None,
        };
        (index < self.len()).then(|| &self.text[start..self.end(index)])
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    /// Written by `tools/language_resource.py`: a cut-off letter set, `nl` and `bg`.
    const EXAMPLE: &[u8] = include_bytes!("../tests/data/language.bnlr");
    const LIST: MessageList = message_list(&["save", "quit"]);
    const PARTS: usize = TABLE + 3 * ENTRY;

    fn put(file: &mut [u8], at: usize, value: u32) {
        file[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    /// The example with other bytes at one place in its table, and a checksum to match.
    fn table(at: usize, bytes: &[u8]) -> Vec<u8> {
        let mut file = EXAMPLE.to_vec();
        file[at..at + bytes.len()].copy_from_slice(bytes);
        let sum = checksum(&file[..PARTS], 12);
        put(&mut file, 12, sum);
        file
    }
    fn dutch() -> Vec<u8> {
        Resource::parse(EXAMPLE)
            .unwrap()
            .part("nl")
            .unwrap()
            .to_vec()
    }
    fn seal(file: &mut [u8]) {
        let sum = checksum(file, CHECK);
        put(file, CHECK, sum);
    }
    fn fault(file: &[u8]) -> Option<Fault> {
        Words::parse(file, "nl", LIST).err()
    }

    #[test]
    fn a_language_is_found_with_its_texts_and_letter_set() {
        let resource = Resource::parse(EXAMPLE).unwrap();
        for (tag, letters, texts) in [
            ("nl", "latin", ["Opslaan", "Één café"]),
            ("bg", "cyrillic", ["Запис", "Изход"]),
        ] {
            let words = resource.words(tag, LIST).unwrap();
            assert_eq!((words.letters(), words.len()), (letters, 2));
            assert_eq!([0, 1].map(|index| words.get(index).unwrap()), texts);
            assert_eq!((words.get(2), words.get(usize::MAX)), (None, None));
        }
        assert_eq!(resource.words("de", LIST).err(), Some(Fault::Missing));
        assert_eq!(resource.letters("greek").err(), Some(Fault::Missing));
        let other = message_list(&["quit", "save"]);
        assert_eq!(resource.words("nl", other).err(), Some(Fault::Messages));
        let shorter = MessageList { len: 1, ..LIST };
        assert_eq!(resource.words("nl", shorter).err(), Some(Fault::Messages));
        assert_ne!(
            message_list(&["ab", "c"]).sum,
            message_list(&["a", "bc"]).sum
        );
    }

    #[test]
    fn a_damaged_part_leaves_the_others_usable() {
        // The letter set in the example is cut off.
        let resource = Resource::parse(EXAMPLE).unwrap();
        assert_eq!(resource.letters("latin").err(), Some(Fault::Length));
        let mut damaged = EXAMPLE.to_vec();
        *damaged.last_mut().unwrap() ^= 1;
        let resource = Resource::parse(&damaged).unwrap();
        assert_eq!(resource.words("bg", LIST).err(), Some(Fault::Checksum));
        assert!(resource.words("nl", LIST).is_ok());
    }

    #[test]
    fn the_names_of_places_have_their_own_checksum() {
        let mut file = b"BNLR\x01\x00\x02\x00".to_vec();
        file.resize(TABLE + 2 * ENTRY, 0);
        for (index, tag) in ["placesen", "placeslocal"].into_iter().enumerate() {
            let mut part = dutch();
            part[20..CHECK].fill(0);
            part[20..20 + tag.len()].copy_from_slice(tag.as_bytes());
            seal(&mut part);
            let entry = TABLE + index * ENTRY;
            file[entry..entry + tag.len()].copy_from_slice(tag.as_bytes());
            let start = file.len() as u32;
            put(&mut file, entry + 12, start);
            put(&mut file, entry + 16, part.len() as u32);
            file.extend(part);
        }
        let length = file.len() as u32;
        put(&mut file, 8, length);
        let sum = checksum(&file[..TABLE + 2 * ENTRY], 12);
        put(&mut file, 12, sum);
        let resource = Resource::parse(&file).unwrap();
        assert_eq!(resource.languages().count(), 0);
        assert_eq!(
            resource.places("local", LIST).unwrap().get(0),
            Some("Opslaan")
        );
        assert_eq!(resource.places("nl", LIST).err(), Some(Fault::Missing));
        *file.last_mut().unwrap() ^= 1;
        let resource = Resource::parse(&file).unwrap();
        assert_eq!(resource.places("local", LIST).err(), Some(Fault::Checksum));
        assert!(resource.places("en", LIST).is_ok());
    }

    #[test]
    fn a_part_under_another_name_is_refused() {
        let swapped = table(TABLE + ENTRY, b"de");
        let resource = Resource::parse(&swapped).unwrap();
        assert_eq!(resource.words("de", LIST).err(), Some(Fault::Header));
        let words_as_letters = table(TABLE + ENTRY, b"greek");
        let resource = Resource::parse(&words_as_letters).unwrap();
        assert_eq!(resource.letters("greek").err(), Some(Fault::Header));
    }

    #[test]
    fn any_other_byte_in_the_table_and_any_other_length_is_refused() {
        for at in 0..PARTS {
            for bit in 0..8 {
                let mut file = EXAMPLE.to_vec();
                file[at] ^= 1 << bit;
                assert!(Resource::parse(&file).is_err(), "byte {at} bit {bit}");
            }
        }
        for length in 0..EXAMPLE.len() {
            assert_eq!(
                Resource::parse(&EXAMPLE[..length]).err(),
                Some(Fault::Length)
            );
        }
        let padded = [EXAMPLE, &[0; 4096]].concat();
        assert_eq!(Resource::parse(&padded).err(), Some(Fault::Length));
    }

    #[test]
    fn a_forged_table_with_a_correct_checksum_cannot_lead_outside_the_resource() {
        assert!(Resource::parse(&table(0, b"BNLR")).is_ok());
        let nl = TABLE + ENTRY;
        for (at, bytes, expected) in [
            (4, &[2][..], Fault::Header),
            (6, &[65, 0], Fault::Header),
            (6, &[0xff, 0xff], Fault::Header),
            (TABLE, b"Latin", Fault::Header),
            (TABLE, &[0; 12], Fault::Header),
            (TABLE, b"bg\0\0\0", Fault::Header),
            (nl + 12, &[0; 4], Fault::Length),
            (nl + 12, &[0xff; 4], Fault::Length),
            (nl + 16, &[0; 4], Fault::Length),
            (nl + 16, &[0xff; 4], Fault::Length),
            (nl + ENTRY + 16, &[0xff; 4], Fault::Length),
        ] {
            let file = table(at, bytes);
            assert_eq!(
                Resource::parse(&file).err(),
                Some(expected),
                "{at} {bytes:?}"
            );
        }
    }

    #[test]
    fn damaged_or_forged_words_are_refused() {
        let good = dutch();
        assert_eq!(fault(&good), None);
        for at in 0..good.len() {
            let mut file = good.clone();
            file[at] ^= 1;
            assert!(fault(&file).is_some(), "byte {at}");
            assert!(fault(&good[..at]).is_some(), "length {at}");
        }
        let ends = 36 + 12;
        for (at, value, expected) in [
            (6, 1, Fault::Header),
            (8, 0, Fault::Messages),
            (12, 0, Fault::Messages),
            (12, 3, Fault::Messages),
            (12, u32::MAX, Fault::Messages),
            (ends, 0, Fault::Text),
            (ends, 8, Fault::Text), // in the middle of É
            (ends, u32::MAX, Fault::Text),
            (ends + 4, 7, Fault::Text),
            (ends + 4, u32::MAX, Fault::Text),
            (ends + 8, u32::MAX, Fault::Text),
        ] {
            let mut file = good.clone();
            put(&mut file, at, value);
            seal(&mut file);
            assert_eq!(fault(&file), Some(expected), "{at} {value}");
        }
        let mut unnamed = good.clone();
        unnamed[36] = 0;
        seal(&mut unnamed);
        assert_eq!(fault(&unnamed), Some(Fault::Header));
    }
}
