//! The chosen keyboard layout for the keys of the desktop and its apps: the name of a key,
//! so that a shortcut follows the letter, and the text that an app gets with its key.
use ui_core::{Accent, KeyAction, KeyboardEvent, KeyboardModifiers, Layout, PhysicalKey};

/// UTF-8, filled up with zeros. All zeros is no text.
pub type Text = [u8; 6];

/// A key under the name that it has for the desktop and the apps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Struck {
    place: PhysicalKey,
    name: PhysicalKey,
    action: KeyAction,
}

pub struct Typing {
    /// The name that each key got at its press. Its repeat and release have the same, also
    /// when the layout changes meanwhile.
    names: [Option<PhysicalKey>; 128],
    last: Option<Struck>,
    /// An accent that waits for the next key, with the queue and its generation. Never that
    /// of a password or another field of the desktop.
    accent: Option<(Accent, usize, u64)>,
    /// The press that only took an accent away. Its repeats do nothing either.
    spent: Option<PhysicalKey>,
}

impl Default for Typing {
    fn default() -> Self {
        const _: () = assert!((PhysicalKey::Menu as usize) < 128);
        Self {
            names: [None; 128],
            last: None,
            accent: None,
            spent: None,
        }
    }
}

impl Typing {
    /// Changes nothing: the input service may still withdraw the event.
    pub fn name(&self, layout: &Layout, key: &mut KeyboardEvent) -> Struck {
        let place = key.key;
        let held = self.names[place as usize].filter(|_| key.action != KeyAction::Press);
        key.key = held.unwrap_or_else(|| layout.letter_key(place));
        Struck {
            place,
            name: key.key,
            action: key.action,
        }
    }
    pub fn strike(&mut self, struck: Struck) {
        match struck.action {
            KeyAction::Press => self.names[struck.place as usize] = Some(struck.name),
            KeyAction::Release => self.names[struck.place as usize] = None,
            _ => {}
        }
        self.last = Some(struck);
    }
    /// Where the key is that the desktop handles now.
    pub fn place(&self, name: PhysicalKey) -> PhysicalKey {
        self.last
            .filter(|last| last.name == name)
            .map_or(name, |last| last.place)
    }
    /// A click, another page, a lock: the next letter stands alone.
    pub fn drop_accent(&mut self) {
        self.accent = None;
    }
    /// The text of a key for the app with this queue, or `None` when the app gets no key.
    pub fn text(
        &mut self,
        layout: &Layout,
        key: KeyboardEvent,
        (app, generation): (usize, u64),
    ) -> Option<Text> {
        let waits = self.accent.take();
        let waits = waits.filter(|&(_, a, g)| (a, g) == (app, generation));
        let mut text = Text::default();
        match key.action {
            KeyAction::Press => self.spent = None,
            KeyAction::Repeat if self.spent == Some(key.key) => return None,
            KeyAction::Repeat if waits.is_none() => {}
            // The last press was the accent itself, or a modifier after it.
            _ => {
                self.accent = waits;
                return Some(text);
            }
        }
        let mut accent = waits.map(|(accent, ..)| accent);
        if layout
            .text(&mut accent, self.place(key.key), key.modifiers, &mut text)
            .is_none()
        {
            use PhysicalKey::*;
            if accent.is_some() && matches!(key.key, Backspace | Escape) {
                self.spent = Some(key.key);
                return None;
            }
            accent = accent.filter(|_| {
                matches!(
                    key.key,
                    LeftShift | RightShift | LeftAlt | RightAlt | CapsLock
                )
            });
        }
        self.accent = accent.map(|accent| (accent, app, generation));
        Some(text)
    }
}

/// The on-screen keyboard shows US English, so its keys say that on every layout.
pub fn board_text(key: PhysicalKey, modifiers: KeyboardModifiers) -> Text {
    let mut text = Text::default();
    Layout::numbered(0).text(&mut None, key, modifiers, &mut text);
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use KeyAction::{Press, Release, Repeat};
    use PhysicalKey::*;

    const FRENCH: u8 = 5;
    const GERMAN: u8 = 8;
    const APP: (usize, u64) = (0, 1);

    fn stroke(key: PhysicalKey, action: KeyAction) -> KeyboardEvent {
        KeyboardEvent {
            key,
            action,
            modifiers: KeyboardModifiers::default(),
        }
    }
    /// What the app gets for the key at this place.
    fn types(typing: &mut Typing, number: u8, mut key: KeyboardEvent) -> Option<Text> {
        let layout = Layout::numbered(number);
        let struck = typing.name(layout, &mut key);
        typing.strike(struck);
        typing.text(layout, key, APP)
    }
    fn said(text: &str) -> Option<Text> {
        let mut bytes = Text::default();
        bytes[..text.len()].copy_from_slice(text.as_bytes());
        Some(bytes)
    }

    #[test]
    fn a_key_keeps_the_name_of_its_press() {
        let mut typing = Typing::default();
        let mut named = |number, action| {
            let mut key = stroke(Q, action);
            let struck = typing.name(Layout::numbered(number), &mut key);
            typing.strike(struck);
            assert_eq!(typing.place(key.key), Q);
            key.key
        };
        assert_eq!(named(FRENCH, Press), A);
        assert_eq!(named(0, Repeat), A);
        assert_eq!(named(0, Release), A);
        assert_eq!(named(0, Press), Q);
        assert_eq!(named(FRENCH, Release), Q);
    }

    #[test]
    fn only_alt_gr_types_with_a_chord() {
        let mut typing = Typing::default();
        for (number, place, sign) in [(FRENCH, Digit0, "@"), (GERMAN, Q, "@"), (GERMAN, E, "€")] {
            let mut key = stroke(place, Press);
            key.modifiers.right_alt = true;
            assert_eq!(types(&mut typing, number, key), said(sign));
            for chord in [
                KeyboardModifiers {
                    left_control: true,
                    ..key.modifiers
                },
                KeyboardModifiers {
                    right_control: true,
                    ..Default::default()
                },
                KeyboardModifiers {
                    left_alt: true,
                    ..Default::default()
                },
                KeyboardModifiers {
                    left_super: true,
                    ..Default::default()
                },
                KeyboardModifiers {
                    right_super: true,
                    ..Default::default()
                },
            ] {
                key.modifiers = chord;
                assert_eq!(types(&mut typing, number, key), said(""));
            }
        }
    }

    #[test]
    fn an_accent_joins_the_next_letter_and_nothing_else() {
        // On French the ^ is beside the P.
        let accent = stroke(LeftBracket, Press);
        let mut typing = Typing::default();
        let mut next = |key| {
            assert_eq!(types(&mut typing, FRENCH, accent), said(""));
            assert_eq!(
                types(&mut typing, FRENCH, stroke(LeftBracket, Repeat)),
                said("")
            );
            assert_eq!(
                types(&mut typing, FRENCH, stroke(LeftBracket, Release)),
                said("")
            );
            let first = types(&mut typing, FRENCH, stroke(key, Press));
            (
                first,
                types(&mut typing, FRENCH, stroke(key, Repeat)),
                types(&mut typing, FRENCH, stroke(E, Press)),
            )
        };
        assert_eq!(next(E), (said("ê"), said("e"), said("e")));
        assert_eq!(next(Space), (said("^"), said(" "), said("e")));
        for work in [Enter, Tab, Left, Delete, F5, LeftControl] {
            assert_eq!(next(work), (said(""), said(""), said("e")), "{work:?}");
        }
        for takes in [Backspace, Escape] {
            assert_eq!(next(takes), (None, None, said("e")), "{takes:?}");
            assert_eq!(
                types(&mut typing_after(takes), FRENCH, stroke(takes, Press)),
                said("")
            );
        }
        for still in [LeftShift, CapsLock] {
            assert_eq!(next(still).2, said("ê"), "{still:?}");
        }
    }
    /// After the press that took an accent away.
    fn typing_after(key: PhysicalKey) -> Typing {
        let mut typing = Typing::default();
        types(&mut typing, FRENCH, stroke(LeftBracket, Press));
        assert_eq!(types(&mut typing, FRENCH, stroke(key, Press)), None);
        typing
    }

    #[test]
    fn an_accent_stays_with_its_app() {
        let layout = Layout::numbered(FRENCH);
        for other in [(1, 1), (0, 2)] {
            let mut typing = Typing::default();
            typing.text(layout, stroke(LeftBracket, Press), APP);
            assert_eq!(typing.text(layout, stroke(E, Press), other), said("e"));
            assert_eq!(typing.text(layout, stroke(E, Press), APP), said("e"));
        }
        let mut typing = Typing::default();
        typing.text(layout, stroke(LeftBracket, Press), APP);
        typing.drop_accent();
        assert_eq!(typing.text(layout, stroke(E, Press), APP), said("e"));
    }

    #[test]
    fn the_board_says_what_its_keys_show() {
        let shift = KeyboardModifiers {
            left_shift: true,
            ..Default::default()
        };
        let control = KeyboardModifiers {
            left_control: true,
            ..Default::default()
        };
        assert_eq!(Some(board_text(Q, Default::default())), said("q"));
        assert_eq!(Some(board_text(Digit2, shift)), said("@"));
        assert_eq!(Some(board_text(C, control)), said(""));
    }
}
