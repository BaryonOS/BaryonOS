//! The CTAP2 canonical CBOR form (CTAP 2.3, section 8), without allocation.
//!
//! [`split`] checks one complete item before anything reads it. A [`Reader`] exists only over checked bytes.

use core::cmp::Ordering;

/// "Clients [...] MUST NOT use more than 4 levels of CBOR nesting."
const MAX_DEPTH: u8 = 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// The bytes end inside an item.
    Truncated,
    /// Bytes follow after the item.
    Trailing,
    /// A number or length in a longer form than needed, or a length without an end.
    NotCanonical,
    /// A tag, floating point or simple value that the protocol does not use here.
    Unsupported,
    /// Map keys that are repeated, out of order, or neither a number nor text.
    Keys,
    Utf8,
    Depth,
    /// A well-formed item of another type than the protocol says.
    Type,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Item<'a> {
    Unsigned(u64),
    /// The value is -1 minus this number.
    Negative(u64),
    Bytes(&'a [u8]),
    Text(&'a str),
    /// The number of items that follow.
    Array(u64),
    /// The number of pairs that follow.
    Map(u64),
    Bool(bool),
}

fn take<'a>(input: &mut &'a [u8], length: usize) -> Result<&'a [u8], Error> {
    let (head, rest) = input.split_at_checked(length).ok_or(Error::Truncated)?;
    *input = rest;
    Ok(head)
}

fn item<'a>(input: &mut &'a [u8]) -> Result<Item<'a>, Error> {
    let first = take(input, 1)?[0];
    let (major, low) = (first >> 5, first & 31);
    if major == 7 {
        return match low {
            20 => Ok(Item::Bool(false)),
            21 => Ok(Item::Bool(true)),
            _ => Err(Error::Unsupported),
        };
    }
    let value = match low {
        0..=23 => u64::from(low),
        24..=27 => {
            let width = 1usize << (low - 24);
            let value = take(input, width)?
                .iter()
                .fold(0u64, |value, byte| value << 8 | u64::from(*byte));
            let least = if width == 1 { 24 } else { 1u64 << (4 * width) };
            if value < least {
                return Err(Error::NotCanonical);
            }
            value
        }
        _ => return Err(Error::NotCanonical),
    };
    let length = || usize::try_from(value).map_err(|_| Error::Truncated);
    Ok(match major {
        0 => Item::Unsigned(value),
        1 => Item::Negative(value),
        2 => Item::Bytes(take(input, length()?)?),
        3 => Item::Text(core::str::from_utf8(take(input, length()?)?).map_err(|_| Error::Utf8)?),
        4 => Item::Array(value),
        5 => Item::Map(value),
        _ => return Err(Error::Unsupported),
    })
}

/// Every pass of a loop reads at least one byte, so a false count ends as [`Error::Truncated`].
fn check(input: &mut &[u8], depth: u8) -> Result<(), Error> {
    let found = item(input)?;
    if matches!(found, Item::Array(_) | Item::Map(_)) && depth == 0 {
        return Err(Error::Depth);
    }
    match found {
        Item::Array(count) => {
            for _ in 0..count {
                check(input, depth - 1)?;
            }
        }
        Item::Map(count) => {
            let mut previous: &[u8] = &[];
            for _ in 0..count {
                let start = *input;
                if !matches!(
                    item(input)?,
                    Item::Unsigned(_) | Item::Negative(_) | Item::Text(_)
                ) {
                    return Err(Error::Keys);
                }
                let key = &start[..start.len() - input.len()];
                // For these types the byte order of the encoded keys is the order of the standard.
                if previous.cmp(key) != Ordering::Less {
                    return Err(Error::Keys);
                }
                previous = key;
                check(input, depth - 1)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// Checks the first item of `input`. Returns a reader over that item and the bytes after it.
pub fn split(input: &[u8]) -> Result<(Reader<'_>, &[u8]), Error> {
    let mut rest = input;
    check(&mut rest, MAX_DEPTH)?;
    Ok((Reader(&input[..input.len() - rest.len()]), rest))
}

/// Checks that `input` is exactly one item.
pub fn single(input: &[u8]) -> Result<Reader<'_>, Error> {
    match split(input)? {
        (reader, []) => Ok(reader),
        _ => Err(Error::Trailing),
    }
}

/// Reads checked bytes from front to back.
#[derive(Clone, Copy, Debug)]
pub struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    pub fn item(&mut self) -> Result<Item<'a>, Error> {
        item(&mut self.0)
    }

    pub fn skip(&mut self) -> Result<(), Error> {
        check(&mut self.0, MAX_DEPTH)
    }

    pub fn map(&mut self) -> Result<u64, Error> {
        match self.item()? {
            Item::Map(count) => Ok(count),
            _ => Err(Error::Type),
        }
    }

    pub fn array(&mut self) -> Result<u64, Error> {
        match self.item()? {
            Item::Array(count) => Ok(count),
            _ => Err(Error::Type),
        }
    }

    pub fn unsigned(&mut self) -> Result<u64, Error> {
        match self.item()? {
            Item::Unsigned(value) => Ok(value),
            _ => Err(Error::Type),
        }
    }

    pub fn bytes(&mut self) -> Result<&'a [u8], Error> {
        match self.item()? {
            Item::Bytes(value) => Ok(value),
            _ => Err(Error::Type),
        }
    }

    pub fn text(&mut self) -> Result<&'a str, Error> {
        match self.item()? {
            Item::Text(value) => Ok(value),
            _ => Err(Error::Type),
        }
    }

    pub fn bool(&mut self) -> Result<bool, Error> {
        match self.item()? {
            Item::Bool(value) => Ok(value),
            _ => Err(Error::Type),
        }
    }
}

/// Writes items into a fixed buffer. The caller gives map keys in the order of the standard.
pub struct Writer<'a> {
    buffer: &'a mut [u8],
    used: usize,
    full: bool,
}

impl<'a> Writer<'a> {
    pub fn new(buffer: &'a mut [u8]) -> Self {
        Self {
            buffer,
            used: 0,
            full: false,
        }
    }

    /// The length, or nothing when the buffer was too small.
    pub fn finish(self) -> Option<usize> {
        (!self.full).then_some(self.used)
    }

    pub fn raw(&mut self, bytes: &[u8]) -> &mut Self {
        match self
            .buffer
            .get_mut(self.used..)
            .and_then(|rest| rest.get_mut(..bytes.len()))
        {
            Some(target) if !self.full => {
                target.copy_from_slice(bytes);
                self.used += bytes.len();
            }
            _ => self.full = true,
        }
        self
    }

    fn head(&mut self, major: u8, value: u64) -> &mut Self {
        let bytes = value.to_be_bytes();
        let (low, width) = match value {
            0..=23 => return self.raw(&[major << 5 | bytes[7]]),
            24..=0xff => (24, 1),
            0x100..=0xffff => (25, 2),
            0x1_0000..=0xffff_ffff => (26, 4),
            _ => (27, 8),
        };
        self.raw(&[major << 5 | low]).raw(&bytes[8 - width..])
    }

    pub fn unsigned(&mut self, value: u64) -> &mut Self {
        self.head(0, value)
    }

    /// Writes -1 minus `value`.
    pub fn negative(&mut self, value: u64) -> &mut Self {
        self.head(1, value)
    }

    pub fn bytes(&mut self, value: &[u8]) -> &mut Self {
        self.head(2, value.len() as u64).raw(value)
    }

    pub fn text(&mut self, value: &str) -> &mut Self {
        self.head(3, value.len() as u64).raw(value.as_bytes())
    }

    pub fn array(&mut self, count: u64) -> &mut Self {
        self.head(4, count)
    }

    pub fn map(&mut self, count: u64) -> &mut Self {
        self.head(5, count)
    }

    pub fn bool(&mut self, value: bool) -> &mut Self {
        self.raw(&[if value { 0xf5 } else { 0xf4 }])
    }
}
