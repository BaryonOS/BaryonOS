//! Plain text without silent changes: encodings, line endings and edits. See the README.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
extern crate alloc;

use alloc::{string::String, vec::Vec};
use core::ops::Range;
use core::sync::atomic::{AtomicU64, Ordering};

const REPLACEMENT: char = char::REPLACEMENT_CHARACTER;

/// `mark`: the file starts with a byte order mark.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Encoding {
    Utf8 {
        mark: bool,
    },
    Utf16Le {
        mark: bool,
    },
    Utf16Be {
        mark: bool,
    },
    /// Code page 1252.
    Western,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Ending {
    Lf,
    CrLf,
    Cr,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// There is not enough memory. Nothing changed.
    Memory,
    /// The range is outside the text, or cuts a character or a line ending in two.
    Range,
    /// This is not the last change of this document.
    Order,
    /// Saving would replace all of this. Nothing was written.
    Lossy {
        /// Places whose bytes were unreadable.
        unreadable: usize,
        /// Characters that the encoding does not have, and the first of them.
        missing: usize,
        first: Option<char>,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Losses {
    /// Stop before anything is lost.
    Refuse,
    /// Write replacements. Only after the person agreed to what [`Error::Lossy`] says.
    Accept,
}

/// The characters of bytes 0x80 to 0x9f. The other bytes have the number of their character.
/// Five bytes have no character; they keep their number, so they are saved unchanged.
const WESTERN: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}',
    '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

fn western(byte: u8) -> char {
    match byte {
        0x80..=0x9f => WESTERN[usize::from(byte - 0x80)],
        _ => char::from(byte),
    }
}

fn western_byte(character: char) -> Option<u8> {
    match u32::from(character) {
        code @ (0..=0x7f | 0xa0..=0xff) => Some(code as u8),
        _ => WESTERN
            .iter()
            .position(|&c| c == character)
            .map(|at| 0x80 + at as u8),
    }
}

/// Two bytes for each unit, half characters as `None`.
fn wide(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> impl Iterator<Item = Option<char>> + '_ {
    let (pairs, half) = bytes.as_chunks();
    char::decode_utf16(pairs.iter().map(move |&pair| unit(pair)))
        .map(Result::ok)
        .chain((!half.is_empty()).then_some(None))
}

/// The encoding, and whether that is certain. A guess must be shown as one.
pub fn detect(bytes: &[u8]) -> (Encoding, bool) {
    // Text has no NUL; UTF-32 and other data do.
    let clean = |unit| wide(bytes, unit).all(|c| c.is_some_and(|c| c != '\0'));
    let utf8 = core::str::from_utf8(bytes).is_ok();
    let sure = utf8 && !bytes.contains(&0);
    match bytes {
        [0xef, 0xbb, 0xbf, ..] => return (Encoding::Utf8 { mark: true }, sure),
        [0xff, 0xfe, ..] => return (Encoding::Utf16Le { mark: true }, clean(u16::from_le_bytes)),
        [0xfe, 0xff, ..] => return (Encoding::Utf16Be { mark: true }, clean(u16::from_be_bytes)),
        _ if sure => return (Encoding::Utf8 { mark: false }, true),
        _ => {}
    }
    // Text in UTF-16 has many characters whose high byte is zero.
    let zeros = |first| {
        bytes
            .iter()
            .skip(first)
            .step_by(2)
            .filter(|&&b| b == 0)
            .count()
    };
    let (even, odd) = (zeros(0), zeros(1));
    if bytes.len() > 3 && bytes.len().is_multiple_of(2) && even.max(odd) > bytes.len() / 8 {
        return match odd > even {
            true => (Encoding::Utf16Le { mark: false }, false),
            false => (Encoding::Utf16Be { mark: false }, false),
        };
    }
    match utf8 {
        true => (Encoding::Utf8 { mark: false }, false),
        false => (Encoding::Western, false),
    }
}

fn push(text: &mut String, part: &str) -> Result<(), Error> {
    text.try_reserve(part.len()).map_err(|_| Error::Memory)?;
    text.push_str(part);
    Ok(())
}

fn push_char(text: &mut String, character: char) -> Result<(), Error> {
    push(text, character.encode_utf8(&mut [0; 4]))
}

fn copy(bytes: &[u8]) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    out.try_reserve_exact(bytes.len())
        .map_err(|_| Error::Memory)?;
    out.extend_from_slice(bytes);
    Ok(out)
}

/// The text without the mark, and the number of places that are not text in this encoding.
fn decode(bytes: &[u8], encoding: Encoding) -> Result<(String, usize), Error> {
    let (mut text, mut unreadable) = (String::new(), 0);
    match encoding {
        Encoding::Utf8 { mark } => {
            for chunk in bytes[if mark { 3 } else { 0 }..].utf8_chunks() {
                push(&mut text, chunk.valid())?;
                if !chunk.invalid().is_empty() {
                    push_char(&mut text, REPLACEMENT)?;
                    unreadable += 1;
                }
            }
        }
        Encoding::Utf16Le { mark } | Encoding::Utf16Be { mark } => {
            let unit = match encoding {
                Encoding::Utf16Le { .. } => u16::from_le_bytes,
                _ => u16::from_be_bytes,
            };
            for character in wide(&bytes[if mark { 2 } else { 0 }..], unit) {
                unreadable += usize::from(character.is_none());
                push_char(&mut text, character.unwrap_or(REPLACEMENT))?;
            }
        }
        Encoding::Western => {
            for &byte in bytes {
                push_char(&mut text, western(byte))?;
            }
        }
    }
    Ok((text, unreadable))
}

/// A character that the encoding does not have becomes `?`.
fn encode(text: &str, encoding: Encoding) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    let size = match encoding {
        Encoding::Utf8 { mark } => text.len() + 3 * usize::from(mark),
        Encoding::Utf16Le { mark } | Encoding::Utf16Be { mark } => {
            2 * (text.chars().map(char::len_utf16).sum::<usize>() + usize::from(mark))
        }
        Encoding::Western => text.chars().count(),
    };
    out.try_reserve_exact(size).map_err(|_| Error::Memory)?;
    match encoding {
        Encoding::Utf8 { mark } => {
            out.extend_from_slice(if mark { "\u{feff}".as_bytes() } else { &[] });
            out.extend_from_slice(text.as_bytes());
        }
        Encoding::Utf16Le { mark } | Encoding::Utf16Be { mark } => {
            let bytes = match encoding {
                Encoding::Utf16Le { .. } => u16::to_le_bytes,
                _ => u16::to_be_bytes,
            };
            let mark = if mark { "\u{feff}" } else { "" };
            for unit in mark.encode_utf16().chain(text.encode_utf16()) {
                out.extend_from_slice(&bytes(unit));
            }
        }
        Encoding::Western => {
            out.extend(
                text.chars()
                    .map(|character| western_byte(character).unwrap_or(b'?')),
            );
        }
    }
    Ok(out)
}

impl Ending {
    pub fn text(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::CrLf => "\r\n",
            Self::Cr => "\r",
        }
    }
}

fn new_state() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed)
}

/// The parts between line endings, each with the ending after it. The last part has none.
pub fn lines(text: &str) -> impl Iterator<Item = (&str, Option<Ending>)> {
    let mut rest = Some(text);
    core::iter::from_fn(move || {
        let text = rest?;
        let Some(at) = text.find(['\r', '\n']) else {
            rest = None;
            return Some((text, None));
        };
        let ending = match text.as_bytes()[at..] {
            [b'\r', b'\n', ..] => Ending::CrLf,
            [b'\r', ..] => Ending::Cr,
            _ => Ending::Lf,
        };
        rest = Some(&text[at + ending.text().len()..]);
        Some((&text[..at], Some(ending)))
    })
}

fn with_ending(text: &str, ending: Ending) -> Result<String, Error> {
    let mut out = String::new();
    for (line, end) in lines(text) {
        push(&mut out, line)?;
        if end.is_some() {
            push(&mut out, ending.text())?;
        }
    }
    Ok(out)
}

/// One change, to give back to [`Document::undo`].
#[derive(Debug)]
pub struct Change {
    at: Range<usize>,
    text: String,
    ending: Ending,
    /// The states that this change goes back to and starts from.
    before: u64,
    after: u64,
}

#[derive(Debug)]
pub struct Document {
    text: String,
    encoding: Encoding,
    ending: Ending,
    unreadable: usize,
    /// The bytes of a file with unreadable places; other files follow from the text.
    bytes: Vec<u8>,
    /// The number of this state of the text. No other state of any document has it.
    state: u64,
}

impl Document {
    /// Read with the encoding of [`detect`], or with the one the person chose.
    /// Whether there is a mark follows from the bytes. `ending` is for a file without line endings.
    pub fn open(bytes: &[u8], encoding: Encoding, ending: Ending) -> Result<Self, Error> {
        let encoding = match encoding {
            Encoding::Utf8 { .. } => Encoding::Utf8 {
                mark: bytes.starts_with(&[0xef, 0xbb, 0xbf]),
            },
            Encoding::Utf16Le { .. } => Encoding::Utf16Le {
                mark: bytes.starts_with(&[0xff, 0xfe]),
            },
            Encoding::Utf16Be { .. } => Encoding::Utf16Be {
                mark: bytes.starts_with(&[0xfe, 0xff]),
            },
            Encoding::Western => Encoding::Western,
        };
        let (text, unreadable) = decode(bytes, encoding)?;
        let bytes = copy(if unreadable > 0 { bytes } else { &[] })?;
        let mut document = Self {
            text,
            encoding,
            ending,
            unreadable,
            bytes,
            state: new_state(),
        };
        document.ending = document.ending().0;
        Ok(document)
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn encoding(&self) -> Encoding {
        self.encoding
    }

    /// The number of places that could not be read; each is shown as U+FFFD.
    /// A real U+FFFD in the same file can keep the number too high, never too low.
    pub fn unreadable(&self) -> usize {
        match self.unreadable {
            0 => 0,
            count => count.min(self.text.matches(REPLACEMENT).count()),
        }
    }

    /// The most used ending, for new lines, and whether the file also has others.
    pub fn ending(&self) -> (Ending, bool) {
        let mut counts = [(0, Ending::Lf), (0, Ending::CrLf), (0, Ending::Cr)];
        for ending in lines(&self.text).filter_map(|(_, ending)| ending) {
            counts[ending as usize].0 += 1;
        }
        let mixed = counts.iter().filter(|(count, _)| *count > 0).count() > 1;
        let most = counts.into_iter().rev().max_by_key(|(count, _)| *count);
        (
            most.filter(|(count, _)| *count > 0)
                .map_or(self.ending, |(_, ending)| ending),
            mixed,
        )
    }

    /// Replace a part of the text. Line breaks in `with` become the most used ending.
    pub fn edit(&mut self, at: Range<usize>, with: &str) -> Result<Change, Error> {
        let bytes = self.text.as_bytes();
        let inside_ending = |at: usize| at > 0 && bytes.get(at - 1..=at) == Some(b"\r\n");
        if self.text.get(at.clone()).is_none() || inside_ending(at.start) || inside_ending(at.end) {
            return Err(Error::Range);
        }
        let breaks = with.contains(['\r', '\n']); // counting reads the whole text
        let mut new = with_ending(with, if breaks { self.ending().0 } else { self.ending })?;
        // CR and LF that come together would become one line break. Then one of them becomes
        // CR LF: a new one, or the one after the deleted part.
        let next = self.text[at.end..].starts_with('\n');
        if new.ends_with('\r') && next {
            push(&mut new, "\n")?;
        }
        if self.text[..at.start].ends_with('\r')
            && (new.starts_with('\n') || new.is_empty() && next)
        {
            new.try_reserve(1).map_err(|_| Error::Memory)?;
            new.insert(0, '\r');
        }
        self.replace(at, &new)
    }

    /// Take back the last change that was not yet taken back; another one is refused,
    /// also one of another document.
    /// The result takes back the undo.
    /// A change that could not be taken back is returned.
    pub fn undo(&mut self, change: Change) -> Result<Change, (Change, Error)> {
        if change.after != self.state {
            return Err((change, Error::Order));
        }
        match self.replace(change.at.clone(), &change.text) {
            Ok(mut undone) => {
                self.ending = change.ending;
                self.state = change.before;
                undone.after = change.before;
                Ok(undone)
            }
            Err(error) => Err((change, error)),
        }
    }

    /// Give every line the same ending; also the ending for new lines.
    pub fn set_ending(&mut self, ending: Ending) -> Result<Change, Error> {
        let new = with_ending(&self.text, ending)?;
        let change = self.replace(0..self.text.len(), &new)?;
        self.ending = ending;
        Ok(change)
    }

    fn replace(&mut self, at: Range<usize>, with: &str) -> Result<Change, Error> {
        let mut text = String::new();
        push(&mut text, &self.text[at.clone()])?;
        self.text
            .try_reserve(with.len())
            .map_err(|_| Error::Memory)?;
        self.text.replace_range(at.clone(), with);
        let at = at.start..at.start + with.len();
        let before = self.state;
        self.state = new_state();
        Ok(Change {
            at,
            text,
            ending: self.ending,
            before,
            after: self.state,
        })
    }

    /// The bytes to write. Nothing about the document changes.
    pub fn save(&self, encoding: Encoding, losses: Losses) -> Result<Vec<u8>, Error> {
        let unreadable = self.unreadable();
        if unreadable > 0
            && encoding == self.encoding
            && decode(&self.bytes, encoding)?.0 == self.text
        {
            return copy(&self.bytes);
        }
        if losses == Losses::Refuse {
            let (mut missing, mut first) = (0, None);
            for character in self.text.chars() {
                if encoding == Encoding::Western && western_byte(character).is_none() {
                    missing += 1;
                    first = first.or((character != REPLACEMENT).then_some(character));
                }
            }
            // The unreadable places are U+FFFD in the text, which Western does not have either.
            missing = missing.max(unreadable) - unreadable;
            first = first.or((missing > 0).then_some(REPLACEMENT));
            if unreadable + missing > 0 {
                return Err(Error::Lossy {
                    unreadable,
                    missing,
                    first,
                });
            }
        }
        encode(&self.text, encoding)
    }
}
