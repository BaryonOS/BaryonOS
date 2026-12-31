//! What the kernel tells about the console (ADR-SECRET-ENTRY-20261231). The word grants
//! nothing: the kernel checks every call by itself.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Console {
    /// Another one after every change. What belongs to an older number counts no more.
    pub number: u64,
    /// The process that asks for secrets has it; otherwise the desktop.
    pub entry: bool,
    /// The input source holds nothing from before this number.
    pub source_clean: bool,
    /// Nor does the input policy, and the screen is blank. The owner may begin.
    pub clean: bool,
}
impl Console {
    pub const fn word(self) -> u64 {
        self.number << 3
            | self.entry as u64
            | (self.source_clean as u64) << 1
            | (self.clean as u64) << 2
    }
    pub const fn from_word(word: u64) -> Self {
        Self {
            number: word >> 3,
            entry: word & 1 != 0,
            source_clean: word & 2 != 0,
            clean: word & 4 != 0,
        }
    }
}

#[test]
fn the_word_keeps_everything() {
    for flags in 0..8 {
        for number in [1, 2, u64::MAX >> 3] {
            let word = number << 3 | flags;
            assert_eq!(Console::from_word(word).word(), word);
        }
    }
}
