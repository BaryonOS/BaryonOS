//! The letters that a program draws with while it has no letter set, and always for a secret:
//! basic Latin, the other signs of the English texts and the replacement sign at 15, 30 and
//! 48 pixels. They belong to this program
//! alone. Never put them in the language file or on another shared page.
//!
//! They are taken from the letter set `latin` when the program is compiled, so they cannot
//! differ from what the language file has. The other sizes are scaled from these.
use super::{Face, Font, Rows};
use crate::Glyph;

/// The signs outside basic Latin that the English texts use.
pub const SIGNS: [char; 2] = ['\u{b7}', '\u{2026}'];
/// Basic Latin in order, the signs and the replacement sign.
pub const CHARACTERS: usize = 95 + SIGNS.len() + 1;
/// The records of `Font::inter` that are kept: 15r 30r 48r.
const KEPT: [usize; 3] = [1, 6, 4];
const COUNT: usize = CHARACTERS * KEPT.len();
/// Only read while compiling: the file is in no program.
const LATIN: &[u8] = include_bytes!("../assets/letters-latin.bnls");
const fn u16_at(at: usize) -> u16 {
    u16::from_le_bytes([LATIN[at], LATIN[at + 1]])
}
const fn u32_at(at: usize) -> usize {
    u16_at(at) as usize | (u16_at(at + 2) as usize) << 16
}
const LETTERS: usize = u32_at(12);
const SIZES: usize = 36 + 4 * LETTERS;
const GLYPHS: usize = SIZES + 4 * crate::letters::SIZES;
const ROWS: usize = GLYPHS + 12 * LETTERS * crate::letters::SIZES;
/// The em and the line height of each record of `Font::inter`.
const METRICS: [(u16, u16); crate::letters::SIZES] = {
    let mut all = [(0, 0); crate::letters::SIZES];
    let mut n = 0;
    while n < all.len() {
        all[n] = (u16_at(SIZES + 4 * n), u16_at(SIZES + 4 * n + 2));
        n += 1;
    }
    all
};

/// Where the record of a glyph is in the file. The set there is in order; it starts with
/// basic Latin and ends with the replacement sign.
const fn record(index: usize) -> usize {
    let letter = index % CHARACTERS;
    let (mut at, character) = if letter == CHARACTERS - 1 {
        (LETTERS - 1, 0xfffd)
    } else if letter >= 95 {
        (95, SIGNS[letter - 95] as usize)
    } else {
        (letter, 0x20 + letter)
    };
    while u32_at(36 + 4 * at) < character {
        at += 1;
    }
    assert!(u32_at(36 + 4 * at) == character);
    GLYPHS + 12 * (KEPT[index / CHARACTERS] * LETTERS + at)
}
/// Each glyph starts with one bit per row. A set bit reuses the preceding row.
const fn pack<const N: usize>() -> ([u8; N], [u32; COUNT], usize) {
    let mut bytes = [0; N];
    let mut offsets = [0; COUNT];
    let mut out = 0;
    let mut index = 0;
    while index < COUNT {
        let at = record(index);
        let (width, height) = (LATIN[at + 8], LATIN[at + 9] as usize);
        let mask = out;
        offsets[index] = mask as u32;
        out += height.div_ceil(8);
        let mut start = ROWS + u32_at(at);
        let mut previous = start;
        let mut y = 0;
        while y < height {
            let mut end = start;
            let mut column = 0;
            let mut same = y != 0;
            while column < width {
                let run = LATIN[end];
                column += (run >> 4) + 1;
                same = same && run == LATIN[previous + (end - start)];
                end += 1;
            }
            assert!(column == width);
            if same && end - start == start - previous {
                if N != 0 {
                    bytes[mask + y / 8] |= 1 << (y % 8);
                }
            } else {
                let mut from = start;
                while from < end {
                    if N != 0 {
                        bytes[out] = LATIN[from];
                    }
                    from += 1;
                    out += 1;
                }
            }
            previous = start;
            start = end;
            y += 1;
        }
        index += 1;
    }
    (bytes, offsets, out)
}
const SIZE: usize = pack::<0>().2;
static DATA: [u8; SIZE] = pack::<SIZE>().0;
static TABLE: [Glyph; COUNT] = {
    let offsets = pack::<0>().1;
    let mut table = [Glyph {
        offset: 0,
        left: 0,
        top: 0,
        width: 0,
        height: 0,
        advance: 0,
    }; COUNT];
    let mut index = 0;
    while index < COUNT {
        let at = record(index);
        table[index] = Glyph {
            offset: offsets[index],
            left: u16_at(at + 4) as i16,
            top: u16_at(at + 6) as i16,
            width: LATIN[at + 8],
            height: LATIN[at + 9],
            advance: u16_at(at + 10),
        };
        index += 1;
    }
    table
};

/// The kept letters for `font`, and the font that draws with them in the asked size.
pub fn face(font: Font) -> (Font, Face) {
    let wanted = font.inter();
    // 13 15 15 22 48 26 30 30 44 pixels, from the nearest that is kept.
    let kept = [0, 0, 0, 1, 2, 1, 1, 1, 2][wanted];
    let (em, height) = METRICS[KEPT[kept]];
    let mut font = font;
    if font.scaled_em == 0 && METRICS[wanted] != (em, height) {
        (font.scaled_em, font.line_height) = METRICS[wanted];
    }
    let record = kept * CHARACTERS;
    let set = None;
    (
        font,
        Face {
            set,
            record,
            em,
            height,
        },
    )
}
pub fn glyph(index: usize) -> Glyph {
    TABLE[index]
}
pub fn rows(glyph: Glyph) -> Rows {
    let (mask, rest) =
        DATA[glyph.offset as usize..].split_at(usize::from(glyph.height).div_ceil(8));
    let mut bits = [0; 8];
    bits[..mask.len()].copy_from_slice(mask);
    Rows {
        repeats: u64::from_le_bytes(bits),
        ..Rows::raw(rest)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::{
        probe,
        text::{Size, Weight},
        Canvas, Rect,
    };
    use std::{string::String, vec, vec::Vec};

    fn picture(font: Font, text: &str) -> Vec<u32> {
        let (width, height) = (font.measure(text) + 8, font.height() + 8);
        let mut pixels = vec![0; (width * height) as usize];
        let area = Rect::new(0, 0, width, height);
        Canvas::new(area, &mut pixels).unwrap().text(
            4,
            4,
            text,
            font,
            crate::theme::ORBITAAL_DARK.text,
        );
        pixels
    }
    fn all() -> String {
        (' '..='~').collect()
    }

    #[test]
    fn a_secret_in_body_text_looks_the_same_and_reads_no_shared_letter() {
        for double in [false, true] {
            for percent in [100, 125, 150, 200] {
                let font = Font::new(Size::Body, Weight::Regular, double).percent(percent);
                let shared = probe::letter_reads(|| drop(picture(font, &all())));
                assert!(!shared.is_empty());
                assert_eq!(font.private().measure(&all()), font.measure(&all()));
                assert_eq!(picture(font.private(), &all()), picture(font, &all()));
                let reads = probe::letter_reads(|| {
                    picture(font.private(), &all());
                    font.private().measure("p\u{e9}\u{3b1}");
                    font.private().supports('\u{e9}');
                    font.private().advance('x');
                    font.private().em();
                    font.private().height();
                });
                assert_eq!(reads, []);
            }
        }
    }
    #[test]
    fn every_font_keeps_its_size_and_line_in_the_emergency_set() {
        for size in [Size::Small, Size::Body, Size::Title] {
            for weight in [Weight::Regular, Weight::Semibold] {
                for double in [false, true] {
                    for percent in [100, 125, 150, 200] {
                        let font = Font::new(size, weight, double).percent(percent);
                        let own = font.private();
                        assert_eq!((own.em(), own.height()), (font.em(), font.height()));
                        let (a, b) = (own.measure(&all()), font.measure(&all()));
                        assert!(a.abs_diff(b) * 100 <= b * 9, "{font:?}: {a} for {b}");
                        for ch in ' '..='~' {
                            let ink = picture(own, ch.encode_utf8(&mut [0; 4]));
                            assert_eq!(ink.iter().any(|&p| p != 0), ch != ' ', "{font:?} {ch}");
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn a_character_outside_the_set_shows_the_replacement_sign() {
        let font = Font::new(Size::Body, Weight::Regular, false).private();
        assert_eq!(picture(font, "\u{e9}"), picture(font, "\u{fffd}"));
        assert!(!font.supports('\u{e9}') && font.supports('e'));
    }
    #[test]
    fn every_english_text_is_whole_in_the_emergency_set() {
        let font = Font::new(Size::Body, Weight::Regular, false).private();
        let texts = include_str!("../../locales/en.json");
        for ch in texts.chars().filter(|ch| !ch.is_control()) {
            assert!(font.supports(ch), "{ch:?} is in no emergency letter");
        }
        for ch in SIGNS {
            assert_ne!(
                picture(font, ch.encode_utf8(&mut [0; 4])),
                picture(font, "\u{fffd}")
            );
        }
    }
}
