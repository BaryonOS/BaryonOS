//! Keyboard layouts: the text of a physical key. No device, focus or desktop state.
use crate::{KeyboardModifiers, PhysicalKey};
use core::num::NonZeroU16;

#[path = "layout_table.rs"]
mod table;
pub use table::LAYOUTS;

const DEAD: u16 = 0x8000;
/// With Caps Lock this key gives the sign of the other Shift state.
const CAPS: u16 = 0x4000;
const ACUTE: u16 = 0x301;
const DIAERESIS: u16 = 0x308;

/// An accent that waits for the next key. In a secret field it is part of the secret:
/// the caller erases it together with the field, and it has no `Debug` and no `Copy`.
/// It is never zero, so `None` overwrites it.
/// Backspace takes away a held accent and nothing else; before Enter or Tab leaves a
/// field and before a password is shown, `Layout::finish` gives the sign that is still missing from the text.
#[derive(PartialEq, Eq)]
pub struct Accent(NonZeroU16);

/// Settings store the position in `LAYOUTS`, which never changes.
pub struct Layout {
    /// In the language of the layout itself.
    pub name: &'static str,
    /// Whether it types the letters of passwords and shortcuts. If not, those use
    /// layout 0.
    pub latin: bool,
    /// Its accents are on the keys of `'`, `"`, `` ` ``, `^` and `~`, which also stand
    /// before letters as signs of their own.
    quotes: bool,
    /// Plain, Shift, right Alt, right Alt with Shift. Zero gives nothing.
    keys: [[u16; 4]; 49],
}

impl Layout {
    /// An unknown number gives US English, so damaged settings never stop typing.
    pub fn numbered(number: u8) -> &'static Self {
        LAYOUTS.get(usize::from(number)).unwrap_or(&LAYOUTS[0])
    }

    /// The text of a pressed key, or `None` for a key or chord without text, which
    /// leaves a held accent alone. An accent gives empty text and waits in `held`.
    /// Before a letter that cannot carry it, and before a space, it stands as a sign.
    /// Right Alt is AltGr here: a caller that looks for shortcuts asks this first, as
    /// `KeyboardModifiers::alt` counts it as Alt.
    /// `out` has room for every answer, always whole signs. A field without room for all
    /// of it takes nothing; the held accent is then gone too. In a secret field the
    /// caller erases `out` after use.
    pub fn text<'a>(
        &self,
        held: &mut Option<Accent>,
        key: PhysicalKey,
        modifiers: KeyboardModifiers,
        out: &'a mut [u8; 6],
    ) -> Option<&'a str> {
        let code = self.code(key, modifiers)?;
        let value = code & !DEAD;
        let (first, second) = match (held.take(), code & DEAD != 0) {
            (None, false) => (value, None),
            (None, true) => {
                *held = NonZeroU16::new(value).map(Accent);
                return Some("");
            }
            (Some(Accent(accent)), dead) => match self.join(accent.get(), value) {
                Some(both) if dead => {
                    *held = NonZeroU16::new(both).map(Accent);
                    return Some("");
                }
                Some(joined) => (joined, None),
                None if dead => (self.sign(accent.get()), Some(self.sign(value))),
                None => (self.sign(accent.get()), Some(value)),
            },
        };
        let mut length = 0;
        for code in [Some(first), second].into_iter().flatten() {
            // Every value of the table is a character of at most three bytes.
            let character = char::from_u32(u32::from(code))?;
            length += character.encode_utf8(&mut out[length..]).len();
        }
        core::str::from_utf8(&out[..length]).ok()
    }

    /// The sign of an accent after which no further key comes.
    pub fn finish(&self, held: &mut Option<Accent>) -> Option<char> {
        char::from_u32(u32::from(self.sign(held.take()?.0.get())))
    }

    /// The key that has the letter of `key` on US English, so that a shortcut follows the
    /// letter. Every other key stays itself, but the M of AZERTY changes places with `;`.
    pub fn letter_key(&self, key: PhysicalKey) -> PhysicalKey {
        use PhysicalKey::*;
        const LETTERS: [PhysicalKey; 26] = [
            A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z,
        ];
        let Some(row) = place(key).filter(|_| self.latin) else {
            return key;
        };
        match (self.keys[row][0] & !CAPS).wrapping_sub(u16::from(b'a')) {
            letter @ 0..26 => LETTERS[usize::from(letter)],
            _ if key == M => Semicolon,
            _ => key,
        }
    }

    fn code(&self, key: PhysicalKey, modifiers: KeyboardModifiers) -> Option<u16> {
        if modifiers.control() || modifiers.super_key() || modifiers.left_alt {
            return None;
        }
        let row = &self.keys[place(key)?];
        let level = usize::from(modifiers.shift()) + 2 * usize::from(modifiers.right_alt);
        let mut code = row[level];
        if modifiers.caps_lock {
            if code & CAPS != 0 {
                code = row[level ^ 1];
            } else if let Some(pair) = table::CAPITALS.iter().find(|pair| pair.0 == code) {
                code = pair.1;
            }
        }
        Some(code & !CAPS).filter(|&code| code != 0)
    }

    fn join(&self, accent: u16, next: u16) -> Option<u16> {
        if self.quotes {
            // The set that people know from this layout: `'s` and `"T` stay as typed.
            match (accent, next) {
                (ACUTE, 0x20) => return Some(0x27),
                (DIAERESIS, 0x20) => return Some(0x22),
                (ACUTE, 0x63) => return Some(0xe7),
                (ACUTE, 0x43) => return Some(0xc7),
                _ => {}
            }
        }
        table::JOINED
            .iter()
            .find(|entry| (entry.0, entry.1) == (accent, next))
            .map(|entry| entry.2)
            .filter(|&joined| {
                !self.quotes || joined <= 0xff || !matches!(accent, 0x300..=0x303 | DIAERESIS)
            })
    }

    /// The accent as a sign of its own.
    fn sign(&self, accent: u16) -> u16 {
        self.join(accent, 0x20).unwrap_or(accent)
    }
}

/// The row of a key in `Layout::keys`; tools/gen_keyboard_layouts.py has the same order.
fn place(key: PhysicalKey) -> Option<usize> {
    use PhysicalKey::*;
    let (first, row) = match key {
        Digit1 | Digit2 | Digit3 | Digit4 | Digit5 | Digit6 | Digit7 | Digit8 | Digit9 | Digit0
        | Minus | Equal => (Digit1, 0),
        Q | W | E | R | T | Y | U | I | O | P | LeftBracket | RightBracket => (Q, 12),
        A | S | D | F | G | H | J | K | L | Semicolon | Quote | Backquote => (A, 24),
        Backslash | Z | X | C | V | B | N | M | Comma | Period | Slash => (Backslash, 36),
        IsoBackslash => (IsoBackslash, 47),
        Space => (Space, 48),
        _ => return None,
    };
    Some(row + key as usize - first as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{us_accent, us_character, Set1Keyboard};
    extern crate std;
    use std::{collections::BTreeSet, string::String, vec::Vec};

    /// Every key of a keyboard, by its scan code.
    fn keys() -> Vec<PhysicalKey> {
        let one = |extended: bool, scan| {
            let mut keyboard = Set1Keyboard::new();
            if extended {
                keyboard.feed(0xe0).ok()?;
            }
            Some(keyboard.feed(scan).ok()??.key)
        };
        let plain = (1..0x59).filter_map(|scan| one(false, scan));
        plain
            .chain((1..0x59).filter_map(|scan| one(true, scan)))
            .collect()
    }
    fn state(bits: usize) -> KeyboardModifiers {
        KeyboardModifiers {
            left_shift: bits & 1 != 0,
            right_alt: bits & 2 != 0,
            caps_lock: bits & 4 != 0,
            ..KeyboardModifiers::default()
        }
    }
    fn layout(name: &str) -> &'static Layout {
        LAYOUTS.iter().find(|layout| layout.name == name).unwrap()
    }
    /// The text of keys pressed one after another.
    fn typed(layout: &Layout, presses: &[(PhysicalKey, usize)]) -> String {
        let mut held = None;
        let text = |&(key, bits): &(PhysicalKey, usize)| {
            String::from(
                layout
                    .text(&mut held, key, state(bits), &mut [0; 6])
                    .unwrap(),
            )
        };
        presses.iter().map(text).collect()
    }

    #[test]
    fn the_numbers_in_stored_settings_keep_their_layout() {
        let names: Vec<_> = LAYOUTS.iter().map(|layout| layout.name).collect();
        assert_eq!(
            names,
            [
                "English (US)",
                "English (US, international)",
                "English (UK)",
                "English, Gaeilge (Éire)",
                "België, Belgique (AZERTY)",
                "Français (AZERTY)",
                "Français (Suisse)",
                "Deutsch (Schweiz)",
                "Deutsch (QWERTZ)",
                "Español",
                "Português",
                "Italiano",
                "Dansk",
                "Norsk",
                "Svenska",
                "Suomi",
                "Eesti",
                "Latviešu",
                "Lietuvių",
                "Polski",
                "Čeština (QWERTZ)",
                "Čeština (QWERTY)",
                "Slovenčina (QWERTZ)",
                "Slovenčina (QWERTY)",
                "Magyar (QWERTZ)",
                "Slovenščina (QWERTZ)",
                "Hrvatski (QWERTZ)",
                "Română",
                "Malti",
                "Ελληνικά",
                "Български (BDS)",
                "Български (QWERTY)",
            ]
        );
        assert_eq!(Layout::numbered(5).name, "Français (AZERTY)");
        assert_eq!(Layout::numbered(u8::MAX).name, "English (US)");
    }

    #[test]
    fn a_shortcut_follows_the_letter_and_no_key_is_lost() {
        use PhysicalKey::*;
        for layout in LAYOUTS.iter() {
            let moved: BTreeSet<_> = keys().iter().map(|&k| layout.letter_key(k) as u8).collect();
            let all: BTreeSet<_> = keys().iter().map(|&k| k as u8).collect();
            assert_eq!(moved, all, "{}", layout.name);
            for key in keys() {
                let letter = layout
                    .code(key, state(0))
                    .and_then(|code| u8::try_from(code).ok());
                if let Some(letter) = letter.filter(u8::is_ascii_lowercase) {
                    let us = us_character(layout.letter_key(key), false, false);
                    assert_eq!(us, Some(letter), "{}", layout.name);
                }
            }
        }
        let moves = |name, key| layout(name).letter_key(key);
        assert_eq!(moves("Français (AZERTY)", Q), A);
        assert_eq!(moves("Français (AZERTY)", M), Semicolon);
        assert_eq!(moves("Français (AZERTY)", Digit1), Digit1);
        assert_eq!(moves("Deutsch (QWERTZ)", Y), Z);
        assert_eq!(moves("Ελληνικά", Q), Q);
        assert_eq!(moves("Български (BDS)", C), C);
    }

    #[test]
    fn us_english_types_what_it_always_did() {
        // The key beside the left Shift was silent before.
        for key in keys()
            .into_iter()
            .filter(|&key| key != PhysicalKey::IsoBackslash)
        {
            for bits in 0..8 {
                let mut held = None;
                let mut out = [0; 6];
                let text = LAYOUTS[0].text(&mut held, key, state(bits), &mut out);
                if bits & 2 != 0 {
                    let old = us_accent(key, state(bits)).map(char::from);
                    assert_eq!(text, old.map(|_| ""));
                    assert_eq!(LAYOUTS[0].finish(&mut held), old);
                    continue;
                }
                let old = us_character(key, bits & 1 != 0, bits & 4 != 0);
                assert_eq!(text, old.map(char::from).map(String::from).as_deref());
                assert!(held.is_none());
            }
        }
    }

    #[test]
    fn every_layout_gives_what_the_generator_read() {
        let mut order = Vec::from([None; 49]);
        for key in keys() {
            if let Some(place) = place(key) {
                assert!(order[place].replace(key).is_none());
            }
        }
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for layout in &LAYOUTS {
            for key in &order {
                for bits in 0..8 {
                    let code = layout.code(key.unwrap(), state(bits)).unwrap_or(0);
                    hash = (hash ^ u64::from(code)).wrapping_mul(0x100_0000_01b3);
                }
            }
        }
        assert_eq!(hash, table::REFERENCE);
    }

    #[test]
    fn every_ascii_character_can_be_typed_where_a_password_is_asked() {
        for layout in LAYOUTS.iter().filter(|layout| layout.latin) {
            let mut reached = BTreeSet::new();
            for key in keys().into_iter().filter(|&key| place(key).is_some()) {
                for bits in 0..4 {
                    let mut held = None;
                    for key in [key, PhysicalKey::Space] {
                        let bits = if held.is_some() { 0 } else { bits };
                        if let Some(text) = layout.text(&mut held, key, state(bits), &mut [0; 6]) {
                            reached.extend(text.chars());
                        }
                    }
                }
            }
            let missing: String = (' '..='~').filter(|c| !reached.contains(c)).collect();
            assert_eq!(missing, "", "{}", layout.name);
        }
        let other = |layout: &&Layout| !layout.latin;
        assert_eq!(LAYOUTS.iter().filter(other).count(), 3);
        assert!(LAYOUTS[0].latin);
    }

    #[test]
    fn an_accent_waits_joins_or_stands_as_a_sign() {
        use PhysicalKey::*;
        let us = layout("English (US, international)");
        for (presses, text) in [
            (&[(Quote, 0), (E, 0)][..], "é"),
            (&[(Quote, 1), (O, 1)], "Ö"),
            (&[(Quote, 0), (C, 0)], "ç"),
            (&[(Quote, 0), (Space, 0)], "'"),
            (&[(Quote, 1), (Space, 0)], "\""),
            (&[(Quote, 0), (S, 0)], "'s"),
            (&[(Quote, 0), (M, 0)], "'m"),
            (&[(Quote, 1), (W, 1)], "\"W"),
            (&[(Quote, 0), (Quote, 0)], "''"),
            (&[(Digit6, 1), (Space, 0)], "^"),
            (&[(Backquote, 0), (A, 0)], "à"),
            (&[(Period, 3), (S, 0)], "š"),
            (&[(Digit2, 3), (O, 0)], "ő"),
        ] {
            assert_eq!(typed(us, presses), text);
        }
        assert_eq!(typed(&LAYOUTS[0], &[(Quote, 2), (E, 0), (Quote, 0)]), "é'");
        assert_eq!(
            typed(layout("België, Belgique (AZERTY)"), &[(Backslash, 4)]),
            "µ"
        );
        let french = layout("Français (AZERTY)");
        assert_eq!(typed(french, &[(LeftBracket, 0), (E, 0)]), "ê");
        assert_eq!(typed(french, &[(Digit0, 2), (Digit3, 2), (Q, 0)]), "@#a");
        assert_eq!(
            typed(french, &[(Digit2, 0), (Digit2, 4), (Digit2, 1)]),
            "éÉ2"
        );
        let polish = layout("Polski");
        assert_eq!(typed(polish, &[(S, 2), (Semicolon, 2), (S, 0)]), "śś");
        let greek = layout("Ελληνικά");
        for both in [
            [(Semicolon, 0), (Semicolon, 1)],
            [(Semicolon, 1), (Semicolon, 0)],
        ] {
            assert_eq!(typed(greek, &[both[0], both[1], (I, 0)]), "ΐ");
        }
    }

    #[test]
    fn a_key_without_text_leaves_the_accent_and_a_chord_types_nothing() {
        let us = layout("English (US, international)");
        let mut held = None;
        let mut out = [0; 6];
        let none = KeyboardModifiers::default();
        assert_eq!(
            us.text(&mut held, PhysicalKey::Quote, none, &mut out),
            Some("")
        );
        assert_eq!(
            us.text(&mut held, PhysicalKey::LeftShift, none, &mut out),
            None
        );
        for chord in [
            KeyboardModifiers {
                left_control: true,
                ..none
            },
            KeyboardModifiers {
                left_alt: true,
                ..none
            },
            KeyboardModifiers {
                right_super: true,
                ..none
            },
        ] {
            assert_eq!(us.text(&mut held, PhysicalKey::E, chord, &mut out), None);
        }
        assert!(held.is_some());
        assert_eq!(
            us.text(&mut held, PhysicalKey::E, none, &mut out),
            Some("é")
        );
        assert!(held.is_none());
        us.text(&mut held, PhysicalKey::Quote, none, &mut out);
        assert_eq!(us.finish(&mut held), Some('\''));
        assert_eq!(us.finish(&mut held), None);
        // Right Alt is an ordinary Alt where the layout gives it no signs.
        assert_eq!(
            LAYOUTS[0].text(&mut held, PhysicalKey::E, state(2), &mut out),
            None
        );
    }

    #[test]
    fn no_layout_turns_a_system_chord_into_text() {
        // Every key, so also Ctrl+Alt+Delete with either Alt, and Super+L.
        let keys = keys();
        assert!(keys.contains(&PhysicalKey::Delete) && keys.contains(&PhysicalKey::L));
        for (layout, &key) in LAYOUTS
            .iter()
            .flat_map(|l| keys.iter().map(move |k| (l, k)))
        {
            for bits in 0..8 {
                let state = state(bits);
                for chord in [
                    KeyboardModifiers {
                        left_control: true,
                        ..state
                    },
                    KeyboardModifiers {
                        left_alt: true,
                        ..state
                    },
                    KeyboardModifiers {
                        left_super: true,
                        ..state
                    },
                ] {
                    let mut held = NonZeroU16::new(ACUTE).map(Accent);
                    assert_eq!(layout.text(&mut held, key, chord, &mut [0; 6]), None);
                    assert!(held == NonZeroU16::new(ACUTE).map(Accent));
                }
            }
        }
    }

    #[test]
    fn every_accent_has_a_sign_and_every_character_fits() {
        for layout in &LAYOUTS {
            let codes: BTreeSet<_> = layout
                .keys
                .iter()
                .flatten()
                .map(|code| code & !CAPS)
                .collect();
            for &accent in codes.iter().filter(|&&code| code & DEAD != 0) {
                assert_ne!(
                    layout.sign(accent & !DEAD),
                    accent & !DEAD,
                    "{}",
                    layout.name
                );
            }
            for code in codes {
                let character = char::from_u32(u32::from(code & !DEAD)).unwrap();
                assert!(character.len_utf8() <= 3);
            }
        }
    }
}
