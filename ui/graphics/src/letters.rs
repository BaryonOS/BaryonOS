//! A letter set: the Inter atlas of one group of languages as one read-only file.
//!
//! The content is data, so `LetterSet::parse` checks all of it once. After that no
//! character, size or glyph can lead outside the file. Little-endian, in this order:
//!
//! | Bytes | Content |
//! |---|---|
//! | 4 + 2 | `BNLS`, format 1 |
//! | 2 | number of sizes, always `SIZES` |
//! | 4 | version of the set |
//! | 4 | number of characters |
//! | 4 | length of the file |
//! | 12 | name in lower-case ASCII, padded with zeros |
//! | 4 | FNV-1a over all bytes, these four counted as zero |
//! | 4 per character | code points in rising order; the last one, U+FFFD, is the fallback |
//! | 4 per size | em and line height in pixels |
//! | 12 per glyph | offset, left, top, width, height, advance; all characters per size |
//! | the rest | rows, in the encoding of the compiled atlas |
//!
//! The checksum detects damage. It is no protection against a forged file: trust comes
//! from the signature on whatever delivers the set.
use crate::Glyph;

/// The records of the Inter atlas, in the order in which `text::Font` selects them.
pub const SIZES: usize = 9;
pub(crate) const HEAD: usize = 36;
pub(crate) const CHECK: usize = 32;
/// The largest em and glyph that the clock and the row decoder can draw.
const MAX_EM: u16 = 64;
/// Below this em an enlarged clock would leave the range of its coverage arithmetic.
const MIN_EM: u16 = 8;
const MAX_GLYPH: u8 = 96;

/// Why a file is not a usable letter set.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fault {
    /// Not a file of this kind, format and shape, or not under its own name.
    Header,
    /// The file is shorter or longer than its header says.
    Length,
    /// The content differs from what the generator wrote.
    Checksum,
    /// Characters out of order, or basic Latin or the fallback is missing.
    Characters,
    /// An em or line height that cannot be drawn.
    Size,
    /// A glyph that is too large, or whose rows do not fit the file.
    Glyph,
    /// Words that belong to another list of messages.
    Messages,
    /// An empty text, or one that is not UTF-8.
    Text,
    /// No part with this name.
    Missing,
}

#[derive(Clone, Copy)]
pub struct LetterSet<'a> {
    name: &'a str,
    version: u32,
    chars: &'a [u8],
    sizes: &'a [u8],
    glyphs: &'a [u8],
    rows: &'a [u8],
}

pub(crate) fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}
pub(crate) fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// FNV-1a over `bytes`, with the four bytes of the sum itself at `at` counted as zero.
pub(crate) fn checksum(bytes: &[u8], at: usize) -> u32 {
    let (before, rest) = bytes.split_at(at);
    let all = before.iter().chain(&[0; 4]).chain(&rest[4..]);
    all.fold(2_166_136_261, |sum, &byte| {
        (sum ^ u32::from(byte)).wrapping_mul(16_777_619)
    })
}
/// The name in a 12-byte field: lower-case ASCII, padded with zeros.
pub(crate) fn name(field: &[u8]) -> Result<&str, Fault> {
    let name = core::str::from_utf8(field).map_err(|_| Fault::Header)?;
    let name = name.trim_end_matches('\0');
    if name.is_empty() || !name.bytes().all(|byte| byte.is_ascii_lowercase()) {
        return Err(Fault::Header);
    }
    Ok(name)
}
/// The head that letter sets and words share, and what follows it.
pub(crate) fn open<'a>(file: &'a [u8], kind: &[u8; 4]) -> Result<(&'a [u8], &'a [u8]), Fault> {
    let (head, body) = file.split_at_checked(HEAD).ok_or(Fault::Length)?;
    if head[..4] != *kind || head[4..6] != [1, 0] {
        return Err(Fault::Header);
    }
    if usize::try_from(u32_at(head, 16)) != Ok(file.len()) {
        return Err(Fault::Length);
    }
    if checksum(file, CHECK) != u32_at(head, CHECK) {
        return Err(Fault::Checksum);
    }
    Ok((head, body))
}

impl<'a> LetterSet<'a> {
    pub fn parse(file: &'a [u8]) -> Result<Self, Fault> {
        let (head, body) = open(file, b"BNLS")?;
        if usize::from(u16_at(head, 6)) != SIZES {
            return Err(Fault::Header);
        }
        let name = name(&head[20..CHECK])?;
        // The counts come from the file: every product and split is checked.
        let count = usize::try_from(u32_at(head, 12)).map_err(|_| Fault::Length)?;
        let split = |bytes: &'a [u8], records: usize, size: usize| {
            bytes.split_at_checked(records.checked_mul(size)?)
        };
        let (chars, rest) = split(body, count, 4).ok_or(Fault::Length)?;
        let (sizes, rest) = split(rest, SIZES, 4).ok_or(Fault::Length)?;
        let (glyphs, rows) = split(rest, count, SIZES * 12).ok_or(Fault::Length)?;
        let set = Self {
            name,
            version: u32_at(head, 8),
            chars,
            sizes,
            glyphs,
            rows,
        };
        set.check_characters()?;
        set.check_sizes()?;
        set.check_glyphs()?;
        Ok(set)
    }

    fn check_characters(&self) -> Result<(), Fault> {
        let mut codes = self
            .chars
            .as_chunks::<4>()
            .0
            .iter()
            .map(|code| u32::from_le_bytes(*code));
        let mut previous = 0x1f;
        for code in codes.by_ref().take(95) {
            if code != previous + 1 {
                return Err(Fault::Characters);
            }
            previous = code;
        }
        for code in codes {
            if code <= previous || char::from_u32(code).is_none() {
                return Err(Fault::Characters);
            }
            previous = code;
        }
        if previous != 0xfffd {
            return Err(Fault::Characters);
        }
        Ok(())
    }

    fn check_sizes(&self) -> Result<(), Fault> {
        for index in 0..SIZES {
            let (em, line) = self.size(index);
            if !(MIN_EM..=MAX_EM).contains(&em) || line < em || line > 2 * em {
                return Err(Fault::Size);
            }
        }
        Ok(())
    }

    /// The glyphs share the rows without a gap or overlap, so this reads each byte once.
    fn check_glyphs(&self) -> Result<(), Fault> {
        let mut end = 0;
        for record in self.glyphs.as_chunks::<12>().0 {
            let glyph = glyph(record);
            if glyph.offset as usize != end || glyph.width > MAX_GLYPH || glyph.height > MAX_GLYPH {
                return Err(Fault::Glyph);
            }
            for _ in 0..glyph.height {
                let mut column = 0;
                while column < usize::from(glyph.width) {
                    let run = self.rows.get(end).ok_or(Fault::Glyph)?;
                    column += usize::from(run >> 4) + 1;
                    end += 1;
                }
                if column != usize::from(glyph.width) {
                    return Err(Fault::Glyph);
                }
            }
        }
        if end != self.rows.len() {
            return Err(Fault::Glyph);
        }
        Ok(())
    }

    pub fn name(&self) -> &'a str {
        self.name
    }
    pub fn version(&self) -> u32 {
        self.version
    }
    /// Whether the set draws this character itself instead of the fallback.
    pub fn has(&self, character: char) -> bool {
        self.position(character).is_some()
    }
    fn position(&self, character: char) -> Option<usize> {
        read(character as usize);
        // `check_characters` made sure that a set starts with these, in order.
        if (' '..='~').contains(&character) {
            return Some(character as usize - ' ' as usize);
        }
        let (mut low, mut high) = (0, self.chars.len() / 4);
        while low < high {
            let middle = low + (high - low) / 2;
            match u32_at(self.chars, middle * 4).cmp(&(character as u32)) {
                core::cmp::Ordering::Less => low = middle + 1,
                core::cmp::Ordering::Greater => high = middle,
                core::cmp::Ordering::Equal => return Some(middle),
            }
        }
        None
    }
    /// Em and line height in pixels.
    pub(crate) fn size(&self, index: usize) -> (u16, u16) {
        (
            u16_at(self.sizes, index * 4),
            u16_at(self.sizes, index * 4 + 2),
        )
    }
    /// The glyph of a character in one of the `SIZES`; the last one is the fallback.
    pub(crate) fn draws(&self, size: usize, character: char) -> Glyph {
        let last = self.chars.len() / 4 - 1;
        self.glyph(size, self.position(character).unwrap_or(last))
    }
    pub(crate) fn rows(&self) -> &'a [u8] {
        read(usize::MAX);
        self.rows
    }
    /// The glyph of the character at `position` in one of the `SIZES`.
    fn glyph(&self, size: usize, position: usize) -> Glyph {
        glyph(&self.glyphs.as_chunks().0[size * (self.chars.len() / 4) + position])
    }
}

/// Tests count every look in a shared set; an image has no trace of this.
fn read(_what: usize) {
    #[cfg(any(test, feature = "text-probe"))]
    crate::probe::letter_read(_what);
}

/// A page reads thousands of these for a frame, so this has no bounds check for each field.
#[inline]
fn glyph(record: &[u8; 12]) -> Glyph {
    let [o0, o1, o2, o3, l0, l1, t0, t1, width, height, a0, a1] = *record;
    Glyph {
        offset: u32::from_le_bytes([o0, o1, o2, o3]),
        left: i16::from_le_bytes([l0, l1]),
        top: i16::from_le_bytes([t0, t1]),
        width,
        height,
        advance: u16::from_le_bytes([a0, a1]),
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    const SETS: [(&str, &[u8]); 3] = [
        ("latin", include_bytes!("../assets/letters-latin.bnls")),
        ("greek", include_bytes!("../assets/letters-greek.bnls")),
        (
            "cyrillic",
            include_bytes!("../assets/letters-cyrillic.bnls"),
        ),
    ];
    const COUNT: usize = 322;
    const FIRST_SIZE: usize = HEAD + COUNT * 4;
    const FIRST_GLYPH: usize = FIRST_SIZE + SIZES * 4;

    fn fault(file: &[u8]) -> Option<Fault> {
        LetterSet::parse(file).err()
    }
    /// The Latin set with other bytes at one place and a checksum that agrees with them.
    fn forged(at: usize, bytes: &[u8]) -> Vec<u8> {
        let mut file = SETS[0].1.to_vec();
        file[at..at + bytes.len()].copy_from_slice(bytes);
        sealed(file)
    }
    fn sealed(mut file: Vec<u8>) -> Vec<u8> {
        let length = (file.len() as u32).to_le_bytes();
        file[16..20].copy_from_slice(&length);
        let sum = checksum(&file, CHECK);
        file[CHECK..HEAD].copy_from_slice(&sum.to_le_bytes());
        file
    }

    #[test]
    fn every_set_draws_its_own_letters_and_the_names_of_all_languages() {
        let names =
            "Български Čeština Dansk Deutsch Ελληνικά English Español Eesti Suomi Français \
                     Gaeilge Hrvatski Magyar Italiano Lietuvių Latviešu Malti Nederlands Polski \
                     Português Română Slovenčina Slovenščina Svenska";
        let own = [
            "Zażółć gęślą jaźń, příliš žluťoučký, ħġċż, șț, őű, œ",
            "Ξεσκεπάζω την ψυχοφθόρα βδελυγμία, ΐΰ",
            "Жълтата дюля беше щастлива, ѝ №",
        ];
        for ((name, file), own) in SETS.into_iter().zip(own) {
            let set = LetterSet::parse(file).unwrap();
            assert_eq!((set.name(), set.version()), (name, 2));
            let signs = "‑†‰‹™←→√∞≈≠≤≥✓✗π";
            for character in names.chars().chain(own.chars()).chain(signs.chars()) {
                assert!(set.has(character), "{name}: {character}");
            }
            assert!(!set.has('漢') && !set.has('\n'));
        }
    }

    #[test]
    fn an_altered_byte_is_refused() {
        let file = SETS[0].1;
        let mut copy = file.to_vec();
        for at in (0..FIRST_GLYPH + 24).chain((FIRST_GLYPH..file.len()).step_by(997)) {
            for bit in [1, 0x80] {
                copy[at] ^= bit;
                assert!(fault(&copy).is_some(), "byte {at}");
                copy[at] ^= bit;
            }
        }
        assert_eq!(fault(&copy), None);
    }

    #[test]
    fn a_shorter_or_longer_file_is_refused() {
        let file = SETS[0].1;
        for length in (0..=FIRST_GLYPH).chain([file.len() - 1]) {
            assert_eq!(fault(&file[..length]), Some(Fault::Length), "{length}");
            if length >= HEAD {
                assert!(
                    fault(&sealed(file[..length].to_vec())).is_some(),
                    "sealed {length}"
                );
            }
        }
        let mut longer = file.to_vec();
        longer.push(0);
        assert_eq!(fault(&longer), Some(Fault::Length));
        assert_eq!(fault(&sealed(longer)), Some(Fault::Glyph));
    }

    #[test]
    fn a_forged_file_with_a_correct_checksum_cannot_lead_outside_itself() {
        assert_eq!(fault(&forged(0, b"BNLS")), None);
        for (at, bytes, expected) in [
            (0, &b"X"[..], Fault::Header),
            (4, &[2, 0], Fault::Header),
            (6, &[8, 0], Fault::Header),
            (12, &[0xff; 4], Fault::Length),
            (12, &[0; 4], Fault::Characters),
            (20, b"La", Fault::Header),
            (20, &[0; 12], Fault::Header),
            (20, &[0xff], Fault::Header),
            (HEAD, &[0x21], Fault::Characters),
            (HEAD + 100 * 4, &[0; 4], Fault::Characters),
            (FIRST_SIZE - 4, &[0xfe, 0xff], Fault::Characters),
            (FIRST_SIZE - 8, &[0, 0xd8, 0, 0], Fault::Characters),
            (FIRST_SIZE, &[0, 0], Fault::Size),
            (FIRST_SIZE, &[7, 0, 7, 0], Fault::Size),
            (FIRST_SIZE, &[65, 0, 70, 0], Fault::Size),
            (FIRST_SIZE + 2, &[0, 0], Fault::Size),
            (FIRST_SIZE + 2, &[0xff, 0xff], Fault::Size),
            (FIRST_GLYPH + 12, &[1, 0, 0, 0], Fault::Glyph),
            (FIRST_GLYPH + 12, &[0xff; 4], Fault::Glyph),
            (FIRST_GLYPH + 12 + 8, &[97], Fault::Glyph),
            (FIRST_GLYPH + 12 + 9, &[97], Fault::Glyph),
            (FIRST_GLYPH + 12 + 8, &[96, 96], Fault::Glyph),
        ] {
            assert_eq!(fault(&forged(at, bytes)), Some(expected), "{at} {bytes:?}");
        }
        // The last glyph ends in the middle of a row, and one row runs past the glyph.
        let rows = FIRST_GLYPH + COUNT * SIZES * 12;
        assert_eq!(
            fault(&sealed(SETS[0].1[..SETS[0].1.len() - 1].to_vec())),
            Some(Fault::Glyph)
        );
        assert_eq!(fault(&forged(rows, &[0xff])), Some(Fault::Glyph));
    }

    #[cfg(feature = "inter-atlas")]
    #[test]
    fn a_set_holds_the_same_glyphs_as_the_compiled_atlas() {
        for (name, file) in SETS {
            let set = LetterSet::parse(file).unwrap();
            for (size, font) in crate::atlas::FONTS.iter().enumerate() {
                assert_eq!(set.size(size), (font.size.into(), font.height.into()));
                for (index, &code) in crate::atlas::CHARS.iter().enumerate() {
                    let compiled = crate::atlas::GLYPHS[usize::from(font.first) + index];
                    let at = set.position(char::from_u32(code).unwrap()).unwrap();
                    let glyph = set.glyph(size, at);
                    let fields = |g: Glyph| (g.left, g.top, g.width, g.height, g.advance);
                    assert_eq!(fields(glyph), fields(compiled), "{name} {code:x}");
                    let next = |all: &[Glyph], i: usize, end: usize| {
                        all.get(i + 1).map_or(end, |g| g.offset as usize)
                    };
                    let compiled_rows = &crate::atlas::DATA[compiled.offset as usize
                        ..next(
                            &crate::atlas::GLYPHS,
                            usize::from(font.first) + index,
                            crate::atlas::DATA.len(),
                        )];
                    assert_eq!(
                        &set.rows[glyph.offset as usize..][..compiled_rows.len()],
                        compiled_rows
                    );
                }
            }
        }
    }
}
