//! BootInfo record of the language that the firmware of the computer is set to. The desktop
//! proposes it once, at the first start (issue 2378); it is never a choice by itself.
use crate::{
    endorsement::{ENDORSEMENT_OFFSET, ENDORSEMENT_SIZE},
    PAGE_SIZE,
};

/// Byte offset within the BootInfo page, after the record of the endorsement key.
pub const LANGUAGE_OFFSET: u64 = ENDORSEMENT_OFFSET + ENDORSEMENT_SIZE as u64;
/// Bytes of the record.
pub const LANGUAGE_SIZE: usize = 16;
/// The most bytes of the variable that the loader reads.
pub const VARIABLE_MAX: usize = 16;
const MAGIC: [u8; 8] = *b"BOSLANG\0";
const _: () = {
    assert!(LANGUAGE_OFFSET.is_multiple_of(8));
    assert!(LANGUAGE_OFFSET + LANGUAGE_SIZE as u64 <= PAGE_SIZE);
};

/// Two or three small letters, or zeros when the firmware names no language.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Language([u8; 3]);

impl Language {
    pub const NONE: Self = Self([0; 3]);

    /// From the UEFI variable `PlatformLang`, for example `nl-NL` and a zero byte. Only the
    /// letters before the first `-` or zero byte count; anything else is no language.
    pub fn from_variable(value: &[u8]) -> Self {
        let length = value
            .iter()
            .position(|byte| matches!(byte, 0 | b'-'))
            .unwrap_or(value.len());
        let letters = &value[..length];
        if value.len() > VARIABLE_MAX
            || !matches!(length, 2 | 3)
            || !letters.iter().all(u8::is_ascii_lowercase)
        {
            return Self::NONE;
        }
        let mut code = [0; 3];
        code[..length].copy_from_slice(letters);
        Self(code)
    }

    /// The letters in the low bytes, first letter first; 0 for none.
    pub fn word(self) -> u64 {
        let [a, b, c] = self.0;
        u64::from_le_bytes([a, b, c, 0, 0, 0, 0, 0])
    }

    /// The exact bytes the loader writes at `LANGUAGE_OFFSET`.
    pub fn to_bytes(self) -> [u8; LANGUAGE_SIZE] {
        let mut b = [0; LANGUAGE_SIZE];
        b[..8].copy_from_slice(&MAGIC);
        b[8..].copy_from_slice(&self.word().to_le_bytes());
        b
    }

    /// A language only from exactly the bytes of a record with one.
    pub fn decode(b: &[u8; LANGUAGE_SIZE]) -> Self {
        let language = Self::from_variable(&b[8..11]);
        if language.to_bytes() == *b {
            language
        } else {
            Self::NONE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_two_or_three_small_letters_are_a_language() {
        for (value, code) in [
            (&b"nl"[..], &b"nl"[..]),
            (b"nl\0", b"nl"),
            (b"nl-NL\0", b"nl"),
            (b"zh-Hant-TW\0", b"zh"),
            (b"fil-PH\0", b"fil"),
            (b"nl\0\xff\xff", b"nl"),
            (b"nl-NL-abcdefghij", b"nl"),
            (b"nl-NL-abcdefghijk", b""),
            (b"", b""),
            (b"\0", b""),
            (b"-nl", b""),
            (b"n\0l", b""),
            (b"n", b""),
            (b"engl", b""),
            (b"eng;", b""),
            (b"nl_NL\0", b""),
            (b"NL\0", b""),
            (b"nL\0", b""),
            (b"n1\0", b""),
            (b"n\xe9\0", b""),
            (b"\xff\xff\xff", b""),
        ] {
            let language = Language::from_variable(value);
            let mut word = [0; 8];
            word[..code.len()].copy_from_slice(code);
            assert_eq!(language.word(), u64::from_le_bytes(word), "{value:?}");
            assert_eq!(Language::decode(&language.to_bytes()), language);
        }
    }

    #[test]
    fn only_the_exact_bytes_are_a_record() {
        assert_eq!(Language::decode(&[0; LANGUAGE_SIZE]), Language::NONE);
        let good = Language::from_variable(b"nl").to_bytes();
        for at in 0..LANGUAGE_SIZE {
            let mut wrong = good;
            wrong[at] ^= 0x80;
            assert_eq!(Language::decode(&wrong), Language::NONE, "{at}");
        }
        let mut hyphen = good;
        hyphen[10] = b'-';
        assert_eq!(Language::decode(&hyphen), Language::NONE);
    }
}
