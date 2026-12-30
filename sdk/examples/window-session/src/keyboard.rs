//! Presentation and hit targets for the on-screen keyboard.
//! Field ownership, disclosure and editing stay with the trusted shell.
use crate::settings::Theme;
use nieuw_os_graphics::{
    text::labels::UI, theme::rgb, tokens, Canvas, Font, Icon, Rect, Size, Weight,
};
use ui_core::{us_character, KeyboardModifiers, PhysicalKey};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Key {
    Text(char),
    Shift,
    Control,
    Alt,
    Super,
    Backspace,
    Left,
    Right,
    Up,
    Down,
    Tab,
    Escape,
    Hide,
    Device,
    Search,
    Abc,
    Numbers,
    Symbols,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Layout {
    #[default]
    Abc,
    Numbers,
    Symbols,
}

const LOWER: [&str; 3] = ["qwertyuiop", "asdfghjkl", "zxcvbnm"];
const UPPER: [&str; 3] = ["QWERTYUIOP", "ASDFGHJKL", "ZXCVBNM"];
const NUMBERS: [&str; 3] = ["1234567890", "-/:;()$&@", "¡¿?!'\"%"];
const SYMBOLS: [&str; 3] = ["[]{}#%^*+=", "_\\|~<>€£\u{60}", "éëïöüàè"];
// A password holds only what a physical US keyboard can type, so no key offers
// another character. The two layouts together, with the bottom row, have every
// ASCII sign; no layout has one twice.
const PRIVATE_NUMBERS: [&str; 3] = [NUMBERS[0], NUMBERS[1], "?!'\"%+="];
const PRIVATE_SYMBOLS: [&str; 3] = [SYMBOLS[0], "_\\|~<>\u{60}&@", "?!'\"$;:"];
const BOTTOM: &str = ", .";

impl Key {
    /// Static UTF-8 label for each visible character. Action names and the
    /// spoken name of the space key come from the shell's locale.
    pub fn character(self) -> Option<&'static str> {
        let Self::Text(ch) = self else { return None };
        LOWER
            .into_iter()
            .chain(UPPER)
            .chain(NUMBERS)
            .chain(SYMBOLS)
            .chain([BOTTOM])
            .find_map(|row| row.find(ch).map(|pos| &row[pos..pos + ch.len_utf8()]))
    }

    pub fn modifier_label(self) -> Option<&'static str> {
        match self {
            Self::Control => Some("Ctrl"),
            Self::Alt => Some("Alt"),
            Self::Super => Some("Super"),
            _ => None,
        }
    }

    /// The physical US key and Shift state needed for the displayed character.
    /// The shell adds any modifiers selected for this tap.
    pub fn physical(self) -> Option<(PhysicalKey, bool)> {
        use PhysicalKey::*;
        const TYPES: [PhysicalKey; 48] = [
            A,
            B,
            C,
            D,
            E,
            F,
            G,
            H,
            I,
            J,
            K,
            L,
            M,
            N,
            O,
            P,
            Q,
            R,
            S,
            T,
            U,
            V,
            W,
            X,
            Y,
            Z,
            Digit1,
            Digit2,
            Digit3,
            Digit4,
            Digit5,
            Digit6,
            Digit7,
            Digit8,
            Digit9,
            Digit0,
            Minus,
            Equal,
            LeftBracket,
            RightBracket,
            Backslash,
            Semicolon,
            Quote,
            Backquote,
            Comma,
            Period,
            Slash,
            Space,
        ];
        let typed = match self {
            Self::Backspace => return Some((Backspace, false)),
            Self::Left => return Some((Left, false)),
            Self::Right => return Some((Right, false)),
            Self::Up => return Some((Up, false)),
            Self::Down => return Some((Down, false)),
            Self::Tab => return Some((Tab, false)),
            Self::Escape => return Some((Escape, false)),
            Self::Search => return Some((Enter, false)),
            Self::Text(ch) => u8::try_from(ch).ok(),
            _ => None,
        }?;
        [false, true].into_iter().find_map(|shift| {
            let mut keys = TYPES.into_iter();
            let key = keys.find(|&key| us_character(key, shift, false) == Some(typed))?;
            Some((key, shift))
        })
    }
}

/// One layout shared by the Search renderer, pointer routing and SEM1.
/// The full hit cells meet. The gap between key caps is visual padding.
#[derive(Clone, Copy, Debug, Default)]
pub struct Keyboard {
    bounds: Rect,
    scale: u32,
    layout: Layout,
    upper: bool,
    modifiers: KeyboardModifiers,
    private: bool,
    /// The last key goes to the next step instead of signing in.
    step: bool,
    app: bool,
    types: bool,
    sends: bool,
    wide: bool,
    compact: bool,
    rows_height: u32,
}

impl Keyboard {
    pub fn new(width: u32, height: u32, scale: u32, layout: Layout, upper: bool) -> Self {
        if !matches!(scale, 1 | 2)
            || width / scale < 800
            || height / scale < 500
            || width > 8192
            || height > 8192
        {
            return Self::default();
        }
        let compact = height <= 520 * scale;
        let wide = width >= 900 * scale && height >= 521 * scale;
        // Round the four rows together. In particular 6.45vh should not
        // lose almost two physical pixels on a 720px display.
        let (rows_height, chrome) = if compact {
            ((height * 42 + 50) / 100, 32 + 4)
        } else {
            ((height * 258 + 500) / 1000, 44 + 10)
        };
        let rows_height = if compact {
            rows_height.clamp(128 * scale, 176 * scale)
        } else {
            rows_height.clamp(176 * scale, 240 * scale)
        };
        let total = rows_height + chrome * scale;
        Self {
            bounds: Rect::new(0, (height - total) as i32, width, total),
            scale,
            layout,
            upper,
            modifiers: KeyboardModifiers::default(),
            private: false,
            step: false,
            app: false,
            types: true,
            sends: true,
            wide,
            compact,
            rows_height,
        }
    }

    /// The board for a secret: only characters that the field accepts, and no
    /// picture of which character was pressed.
    pub fn private(self, private: bool) -> Self {
        Self { private, ..self }
    }

    /// The private board for a page of several steps.
    pub fn private_step(self) -> Self {
        Self {
            private: true,
            step: true,
            ..self
        }
    }
    pub fn is_step(&self) -> bool {
        self.step
    }

    /// The board for the app in front: the characters of a physical US keyboard.
    pub fn for_app(self, app: bool) -> Self {
        Self { app, ..self }
    }

    pub fn with_modifiers(self, modifiers: KeyboardModifiers) -> Self {
        Self { modifiers, ..self }
    }

    pub fn active(&self, key: Key) -> bool {
        match key {
            Key::Shift => self.upper,
            Key::Control => self.modifiers.control(),
            Key::Alt => self.modifiers.alt(),
            Key::Super => self.modifiers.super_key(),
            _ => false,
        }
    }

    /// Whether nothing may tell which character was pressed: no log, and no app.
    pub fn is_quiet(&self) -> bool {
        self.private || self.app
    }

    pub fn is_for_app(&self) -> bool {
        self.app
    }

    /// Whether the field takes characters now, and whether the last key does something.
    pub fn accepts(self, types: bool, sends: bool) -> Self {
        Self {
            types,
            sends,
            ..self
        }
    }

    pub fn works(&self, key: Key) -> bool {
        match key {
            Key::Search => self.sends,
            Key::Text(_) | Key::Backspace => self.types,
            _ => true,
        }
    }

    pub fn is_private(&self) -> bool {
        self.private
    }

    pub fn bounds(&self) -> Rect {
        self.bounds
    }

    /// Visible targets in reading order. No allocation or retained input.
    pub fn keys(&self) -> impl Iterator<Item = (Key, Rect)> + '_ {
        let scale = self.scale;
        let numbers = self.wide && self.layout == Layout::Abc;
        let tools = if numbers { 14 } else { 4 };
        let count = if self.bounds.width == 0 {
            0
        } else {
            tools + 33
        };
        let width = (if self.wide { 800 } else { 660 }) * scale;
        let x = ((self.bounds.width - width) / 2) as i32;
        let y = self.bounds.y + scale as i32;
        let bar = Rect::new(x, y, width, (if self.compact { 32 } else { 44 }) * scale);
        // The reference sets flex-grow on Device as well. Its natural
        // 13.6px label gets a share of the free space in addition to the
        // intrinsic text width. Reserve the complete 10 x 44px digit strip.
        // The layout is logical. The 2x atlas uses its own optical metrics.
        let label = Font::new(Size::Small, Weight::Regular, false).measure(UI.system_keyboard());
        let natural = ((label * 136 + 65) / 130 + 10) * scale;
        let available = width - 26 * scale; // 5px padding at each end and four 4px gaps.
        let share = if numbers {
            available
                .saturating_sub((440 + 24) * scale + natural)
                .clamp(4 * 44 * scale, 4 * 52 * scale)
        } else {
            4 * 52 * scale
        };
        let arrow = (share + 2) / 4;
        let left = width - 9 * scale - share.div_ceil(2);
        let device_start = 9 * scale + arrow;
        let device = if numbers {
            left - (440 + 2 * 16) * scale - device_start
        } else {
            // Without the digit strip, a spacer shares the remaining width.
            (available - 3 * arrow + natural) / 2
        };
        // The insertion point of a secret is always at its end.
        let first_arrow = if self.private { tools - 2 } else { count };
        // Hide already closes the app board. Split its duplicate Device target
        // into three one-shot modifiers, keeping the digit strip and arrows.
        let shortcuts = self.app && !self.private && count > 0;
        let extra = if shortcuts { 2 } else { 0 };
        let navigation = if shortcuts { 4 } else { 0 };
        (0..count + extra + navigation)
            .filter(move |index| !(first_arrow..tools).contains(index))
            .map(move |index| {
                if shortcuts && (1..=3).contains(&index) {
                    let keys = [Key::Control, Key::Alt, Key::Super];
                    let area = Rect::new(x + device_start as i32, y, device, bar.height);
                    return (keys[index as usize - 1], cell(area, index - 1, index, 3));
                }
                let index = index.saturating_sub(extra);
                if index < tools {
                    let (key, start, w) = match index {
                        0 => (Key::Hide, 5 * scale, arrow),
                        1 => (Key::Device, device_start, device),
                        n if n == tools - 2 => (Key::Left, left, share.div_ceil(2) - arrow),
                        n if n == tools - 1 => (Key::Right, width - 5 * scale - arrow, arrow),
                        n => {
                            let start = device_start + device + 16 * scale;
                            let end = left - 16 * scale;
                            let area = Rect::new(x + start as i32, y, end - start, bar.height);
                            return (Key::Text(digit(n - 2)), cell(area, n - 2, n - 1, 10));
                        }
                    };
                    return (key, Rect::new(x + start as i32, y, w, bar.height));
                }
                let n = index - tools;
                let (row, col) = match n {
                    0..=9 => (0, n),
                    10..=18 => (1, n - 10),
                    19..=27 => (2, n - 19),
                    _ => (3, n - 28),
                };
                let edge = |i: u32| (self.rows_height * i + 2) / 4;
                let inset = if row == 1 { 32 * scale } else { 0 };
                let area = Rect::new(
                    x + inset as i32,
                    y + (bar.height + edge(row)) as i32,
                    width - 2 * inset,
                    edge(row + 1) - edge(row),
                );
                self.row_key(row, col, area)
            })
    }

    fn row_key(&self, row: u32, col: u32, area: Rect) -> (Key, Rect) {
        use Key::*;
        let switch = match self.layout {
            Layout::Abc => Shift,
            Layout::Numbers => Symbols,
            Layout::Symbols => Numbers,
        };
        if row == 3 {
            let mode = if self.layout == Layout::Abc {
                Numbers
            } else {
                Abc
            };
            let i = col as usize;
            if self.app && !self.private {
                // Divide just the old space key. Each navigation key gets at
                // least 46 logical pixels and the surrounding keys stay put.
                let keys = [
                    mode,
                    Text(','),
                    Escape,
                    Tab,
                    Text(' '),
                    Up,
                    Down,
                    Text('.'),
                    Search,
                ];
                let edges = [0, 165, 265, 335, 405, 565, 635, 705, 805, 1000];
                return (keys[i], cell(area, edges[i], edges[i + 1], 1000));
            }
            let key = match i {
                0 => mode,
                4 => Search,
                _ => Text(char::from(BOTTOM.as_bytes()[i - 1])),
            };
            // Reference flex weights 1.65 / 1 / 4.4 / 1 / 1.95.
            let edges = [0, 165, 265, 705, 805, 1000];
            return (key, cell(area, edges[i], edges[i + 1], 1000));
        }
        let (index, rect) = match (row, col) {
            (2, 0) => return (switch, cell(area, 0, 3, 20)),
            (2, 8) => return (Backspace, cell(area, 17, 20, 20)),
            (2, i) => (i - 1, cell(area, 2 * i + 1, 2 * i + 3, 20)),
            _ => (col, cell(area, col, col + 1, 10 - row)),
        };
        let letters = match self.layout {
            Layout::Abc if self.upper => UPPER,
            Layout::Abc => LOWER,
            Layout::Numbers if self.is_quiet() => PRIVATE_NUMBERS,
            Layout::Symbols if self.is_quiet() => PRIVATE_SYMBOLS,
            Layout::Numbers => NUMBERS,
            Layout::Symbols => SYMBOLS,
        };
        let ch = letters[row as usize]
            .chars()
            .nth(index as usize)
            .expect("fixed row character");
        (Text(ch), rect)
    }

    pub fn key_at(&self, x: i32, y: i32) -> Option<Key> {
        if !self.bounds.contains(x, y) {
            return None;
        }
        self.keys()
            .find_map(|(key, r)| r.contains(x, y).then_some(key))
    }
}

fn digit(i: u32) -> char {
    char::from(NUMBERS[0].as_bytes()[i as usize])
}

fn cell(area: Rect, start: u32, end: u32, parts: u32) -> Rect {
    let edge = |n| (area.width * n + parts / 2) / parts;
    Rect::new(
        area.x + edge(start) as i32,
        area.y,
        edge(end) - edge(start),
        area.height,
    )
}

struct Palette {
    tray: u32,
    cap: u32,
    aux: u32,
    label: u32,
    focus: u32,
    on_focus: u32,
    hair: u32,
}

fn palette(theme: Theme) -> Palette {
    macro_rules! keys {
        ($name:ident) => {{
            use tokens::$name as t;
            Palette {
                tray: rgb(t::HORIZON_KEYS_TRAY),
                cap: rgb(t::HORIZON_KEYS_CAP),
                aux: rgb(t::HORIZON_KEYS_AUX),
                label: rgb(t::HORIZON_KEYS_LABEL),
                focus: rgb(t::HORIZON_KEYS_FOCUS),
                on_focus: rgb(t::HORIZON_KEYS_ON_FOCUS),
                hair: t::HORIZON_HAIR,
            }
        }};
    }
    match theme {
        Theme::Dark => keys!(dark),
        Theme::Light => keys!(light),
        Theme::Contrast => keys!(contrast),
    }
}

impl Keyboard {
    pub fn draw(&self, c: &mut Canvas<'_>, theme: Theme, pressed: Option<Key>) {
        if !self.bounds.intersects(c.bounds()) {
            return;
        }
        let s = self.scale;
        let p = palette(theme);
        c.fill_rect(self.bounds, p.tray);
        c.translucent_rounded_rect(
            Rect::new(0, self.bounds.y, self.bounds.width, s),
            0,
            rgb(p.hair),
            (p.hair >> 24) as u8,
        );
        for (key, rect) in self.keys() {
            if !rect.intersects(c.bounds()) {
                continue;
            }
            let tool = matches!(key, Key::Hide | Key::Device | Key::Left | Key::Right);
            let digit =
                self.wide && self.layout == Layout::Abc && matches!(key, Key::Text('0'..='9'));
            let shown = !(self.private && matches!(key, Key::Text(_) | Key::Device));
            let active = shown && Some(key) == pressed
                || (key == Key::Search && self.sends && !self.app)
                || self.active(key);
            let label = if active { p.on_focus } else { p.label };
            let (dx, top, bottom) = if digit {
                (2, 1, 3)
            } else if self.compact {
                (3, 2, 2)
            } else {
                (2, 3, 3)
            };
            let cap = Rect::new(
                rect.x + (dx * s) as i32,
                rect.y + (top * s) as i32,
                rect.width - 2 * dx * s,
                rect.height - (top + bottom) * s,
            );
            if active || !tool {
                let fill = if active {
                    p.focus
                } else if digit || key == Key::Text(' ') || !matches!(key, Key::Text(_)) {
                    p.aux
                } else {
                    p.cap
                };
                if fill != p.tray {
                    c.rounded_rect(cap, 8 * s, fill);
                }
            }
            if theme == Theme::Contrast {
                c.stroke_rounded_rect(cap, 8 * s, s, label);
            }
            let (text, size, weight) = match key {
                Key::Device if self.private => (UI.private_typing(), Size::Small, Weight::Regular),
                Key::Search if self.step => (UI.setup_next(), Size::Body, Weight::Semibold),
                Key::Search if self.private => (UI.unlock(), Size::Body, Weight::Semibold),
                Key::Search if self.app => (UI.enter_key(), Size::Body, Weight::Semibold),
                Key::Device => (UI.system_keyboard(), Size::Small, Weight::Regular),
                Key::Text(' ') => (UI.space(), Size::Body, Weight::Semibold),
                Key::Text(_) => (
                    key.character().expect("visible keyboard character"),
                    if digit { Size::Body } else { Size::Title },
                    Weight::Regular,
                ),
                Key::Tab => ("Tab", Size::Small, Weight::Semibold),
                Key::Escape => ("Esc", Size::Small, Weight::Semibold),
                Key::Abc => ("ABC", Size::Body, Weight::Semibold),
                Key::Numbers => ("123", Size::Body, Weight::Semibold),
                Key::Symbols => ("#+=", Size::Body, Weight::Semibold),
                _ => match key.modifier_label() {
                    Some(name) => (name, Size::Small, Weight::Semibold),
                    None => {
                        draw_icon(c, key, rect, s, label);
                        continue;
                    }
                },
            };
            let font = Font::new(size, weight, s == 2);
            let left = rect.x + (rect.width.saturating_sub(font.measure(text)) / 2) as i32;
            if self.private && key == Key::Device {
                let edge = 16 * s;
                let y = rect.y + ((rect.height - edge) / 2) as i32;
                c.symbol(
                    Rect::new(left - (edge + 6 * s) as i32, y, edge, edge),
                    Icon::Lock.symbol(),
                    label,
                );
            }
            c.text(
                left,
                rect.y + (rect.height.saturating_sub(font.height()) / 2) as i32,
                text,
                font,
                label,
            );
        }
    }
}

// The entry keyboard uses a 24-unit view box inside a 22px physical icon slot at 1x.
fn draw_icon(c: &mut Canvas<'_>, key: Key, rect: Rect, scale: u32, ink: u32) {
    let edge = 22 * scale;
    let x = rect.x + ((rect.width - edge) / 2) as i32;
    let y = rect.y + ((rect.height - edge) / 2) as i32;
    let stroke = if scale == 2 { 3 } else { 2 };
    let paths: &[&[(i32, i32)]] = match key {
        Key::Search => return c.icon(Rect::new(x, y, edge, edge), Icon::Search, ink, stroke),
        Key::Shift => &[&[
            (12, 3),
            (2, 14),
            (8, 14),
            (8, 21),
            (16, 21),
            (16, 14),
            (22, 14),
            (12, 3),
        ]],
        Key::Backspace => &[
            &[(9, 5), (21, 5), (21, 19), (9, 19), (2, 12), (9, 5)],
            &[(12, 9), (18, 15)],
            &[(18, 9), (12, 15)],
        ],
        Key::Hide => &[&[(5, 8), (12, 15), (19, 8)]],
        Key::Up => &[&[(12, 20), (12, 4), (6, 10)], &[(12, 4), (18, 10)]],
        Key::Down => &[&[(12, 4), (12, 20), (6, 14)], &[(12, 20), (18, 14)]],
        Key::Left => &[&[(20, 12), (4, 12), (10, 6)], &[(4, 12), (10, 18)]],
        Key::Right => &[&[(4, 12), (20, 12), (14, 6)], &[(20, 12), (14, 18)]],
        _ => return,
    };
    let d = |v: i32| (v * edge as i32 + 12) / 24;
    for path in paths {
        for a in path.windows(2) {
            c.line(
                x + d(a[0].0),
                y + d(a[0].1),
                x + d(a[1].0),
                y + d(a[1].1),
                stroke,
                ink,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{string::String, vec, vec::Vec};

    const DISPLAYS: [(u32, u32, u32, u32); 3] = [
        (800, 500, 1, 212),
        (1280, 720, 1, 240),
        (1920, 1080, 2, 460),
    ];

    #[test]
    fn static_character_labels_match_every_visible_text_key() {
        for layout in [Layout::Abc, Layout::Numbers, Layout::Symbols] {
            for upper in [false, true] {
                for (key, _) in Keyboard::new(1280, 720, 1, layout, upper).keys() {
                    let mut buf = [0; 4];
                    let expected = match key {
                        Key::Text(ch) => Some(ch.encode_utf8(&mut buf) as &str),
                        _ => None,
                    };
                    assert_eq!(key.character(), expected);
                }
            }
        }
    }

    #[test]
    fn only_app_boards_offer_modifiers_and_the_labels_fit() {
        for (w, h, s) in [
            (800, 500, 1),
            (1280, 720, 1),
            (1600, 1000, 2),
            (1920, 1080, 2),
        ] {
            let board = Keyboard::new(w, h, s, Layout::Abc, false);
            for field in [board, board.private(true)] {
                assert!(field.keys().all(|(key, _)| key.modifier_label().is_none()));
            }
            let app = board.for_app(true);
            let font = Font::new(Size::Small, Weight::Semibold, s == 2);
            for key in [Key::Control, Key::Alt, Key::Super] {
                let (_, r) = app.keys().find(|&(k, _)| k == key).unwrap();
                assert!(
                    r.width >= 44 * s
                        && r.width >= font.measure(key.modifier_label().unwrap()) + 6 * s
                );
                assert!(r.height >= font.height() + 6 * s);
            }
        }
    }

    #[test]
    fn tools_share_spare_width_without_squeezing_the_digit_strip() {
        for (w, h, s, layout, device, digit) in [
            (800, 500, 1, Layout::Abc, (131, 300), None),
            (1280, 720, 1, Layout::Numbers, (301, 370), None),
            (1280, 720, 1, Layout::Abc, (296, 170), Some(481)),
            (1920, 1080, 2, Layout::Abc, (272, 339), Some(643)),
        ] {
            let k = Keyboard::new(w, h, s, layout, false);
            let target = |key| k.keys().find(|&(visible, _)| visible == key).unwrap().1;
            let r = target(Key::Device);
            assert!(
                r.width
                    >= Font::new(Size::Small, Weight::Regular, s == 2)
                        .measure(UI.system_keyboard())
                        + 10 * s
            );
            if UI.language_tag() == "en" {
                assert!(
                    r.x.abs_diff(device.0) <= 1 && r.width.abs_diff(device.1) <= 2,
                    "{r:?}"
                );
            }
            if let Some(first) = digit {
                let one = target(Key::Text('1'));
                if UI.language_tag() == "en" {
                    assert!(one.x.abs_diff(first) <= 1);
                }
                assert_eq!(one.width, 44 * s);
                assert_eq!(target(Key::Text('0')).x - one.x, 9 * 44 * s as i32);
            }
        }
    }

    #[test]
    fn search_layout_uses_the_compact_and_wide_reference_rows() {
        let compact = Keyboard::new(800, 500, 1, Layout::default(), false);
        assert_eq!(compact.bounds(), Rect::new(0, 288, 800, 212));
        assert_eq!(compact.key_at(70, 321), Some(Key::Text('q')));
        assert_eq!(compact.key_at(69, 321), None);
        assert_eq!(compact.key_at(101, 365), None);
        assert_eq!(compact.key_at(102, 365), Some(Key::Text('a')));
        assert_eq!(compact.key_at(70, 457), Some(Key::Numbers));
        assert_eq!(compact.key_at(400, 457), Some(Key::Text(' ')));
        assert_eq!(compact.key_at(729, 457), Some(Key::Search));
        for (w, h, wide) in [
            (899, 521, false),
            (900, 520, false),
            (900, 521, true),
            (1799, 1042, false),
            (1800, 1042, true),
        ] {
            let k = Keyboard::new(w, h, if w >= 1700 { 2 } else { 1 }, Layout::Abc, true);
            assert_eq!(k.keys().count(), if wide { 47 } else { 37 });
            assert_eq!(k.keys().any(|(key, _)| key == Key::Text('1')), wide);
        }
    }

    #[test]
    fn every_semantic_target_owns_its_whole_cell_and_only_that_cell() {
        for (w, h, s, height) in DISPLAYS {
            for layout in [Layout::Abc, Layout::Numbers, Layout::Symbols] {
                let k = Keyboard::new(w, h, s, layout, false);
                assert_eq!(k.bounds(), Rect::new(0, (h - height) as i32, w, height));
                let keys: Vec<_> = k.keys().collect();
                assert_eq!(
                    keys.len(),
                    if w / s >= 900 && layout == Layout::Abc {
                        47
                    } else {
                        37
                    }
                );
                for (i, &(key, r)) in keys.iter().enumerate() {
                    assert!(r.width >= 44 * s && r.height >= 32 * s, "{key:?} {r:?}");
                    assert!(keys[..i]
                        .iter()
                        .all(|&(other, area)| key != other && !r.intersects(area)));
                    let (right, bottom) = (r.x + r.width as i32, r.y + r.height as i32);
                    for (x, y) in [
                        (r.x, r.y),
                        (right - 1, bottom - 1),
                        ((r.x + right) / 2, (r.y + bottom) / 2),
                    ] {
                        assert!(k.bounds().contains(x, y));
                        assert_eq!(k.key_at(x, y), Some(key));
                    }
                    assert_ne!(k.key_at(right, r.y), Some(key));
                    assert_ne!(k.key_at(r.x, bottom), Some(key));
                }
                assert_eq!(k.key_at(0, k.bounds().y - 1), None);
                assert_eq!(k.key_at(0, h as i32), None);
            }
        }
        for (w, h, s) in [
            (799, 500, 1),
            (800, 499, 1),
            (800, 500, 0),
            (1920, 1080, 3),
            (u32::MAX, u32::MAX, 1),
        ] {
            let k = Keyboard::new(w, h, s, Layout::Abc, false);
            assert_eq!(k.bounds(), Rect::default());
            assert_eq!(k.keys().next(), None);
            assert_eq!(k.key_at(0, 0), None);
        }
    }

    #[test]
    fn each_page_has_the_reference_characters_and_mode_switches() {
        for (layout, upper, letters, toggle) in [
            (Layout::Abc, false, "qwertyuiopasdfghjklzxcvbnm", Key::Shift),
            (Layout::Abc, true, "QWERTYUIOPASDFGHJKLZXCVBNM", Key::Shift),
            (
                Layout::Numbers,
                false,
                "1234567890-/:;()$&@¡¿?!'\"%",
                Key::Symbols,
            ),
            (
                Layout::Symbols,
                true,
                "[]{}#%^*+=_\\|~<>€£\u{60}éëïöüàè",
                Key::Numbers,
            ),
        ] {
            let keys: Vec<_> = Keyboard::new(800, 500, 1, layout, upper)
                .keys()
                .map(|(key, _)| key)
                .collect();
            let text: String = keys
                .iter()
                .filter_map(|&k| match k {
                    Key::Text(c) => Some(c),
                    _ => None,
                })
                .collect();
            assert_eq!(text, String::from(letters) + ", .");
            assert_eq!(&keys[..4], &[Key::Hide, Key::Device, Key::Left, Key::Right]);
            assert_eq!(keys[23], toggle);
            assert_eq!(keys[31], Key::Backspace);
            assert_eq!(
                keys[32],
                if layout == Layout::Abc {
                    Key::Numbers
                } else {
                    Key::Abc
                }
            );
            assert_eq!(keys.last(), Some(&Key::Search));
        }
    }

    #[test]
    fn clipped_repaints_match_the_board_in_each_theme() {
        for ((w, h, s, height), layout, theme, pressed) in [
            (DISPLAYS[0], Layout::Abc, Theme::Dark, Key::Text('A')),
            (DISPLAYS[1], Layout::Abc, Theme::Light, Key::Text('7')),
            (DISPLAYS[1], Layout::Numbers, Theme::Light, Key::Backspace),
            (
                DISPLAYS[2],
                Layout::Symbols,
                Theme::Contrast,
                Key::Text('€'),
            ),
        ] {
            let k = Keyboard::new(w, h, s, layout, true);
            let area = k.bounds();
            let mut full = vec![0; (w * height) as usize];
            k.draw(
                &mut Canvas::new(area, &mut full).unwrap(),
                theme,
                Some(pressed),
            );
            let ink = palette(theme);
            for (key, rect) in k.keys() {
                let at = ((rect.y - area.y) as usize + 8 * s as usize) * w as usize
                    + rect.x as usize
                    + (12 * s) as usize;
                if key == pressed || matches!(key, Key::Search | Key::Shift) {
                    assert_eq!(full[at], ink.focus);
                }
                // Clip through a cap edge, then through the label.
                const END: usize = 1 + 19 * 17;
                let center = (
                    rect.x + rect.width as i32 / 2,
                    rect.y + rect.height as i32 / 2,
                );
                for (x, y) in [(rect.x, rect.y), (center.0 - 9, center.1 - 8)] {
                    let mut tile = [u32::MAX; END + 1];
                    let region = Rect::new(x, y, 19, 17);
                    k.draw(
                        &mut Canvas::new(region, &mut tile[1..END]).unwrap(),
                        theme,
                        Some(pressed),
                    );
                    for (dy, line) in tile[1..END].as_chunks::<19>().0.iter().enumerate() {
                        let start = ((y - area.y) as usize + dy) * w as usize + x as usize;
                        assert_eq!(line, &full[start..start + 19], "{key:?}");
                    }
                    assert_eq!((tile[0], tile[END]), (u32::MAX, u32::MAX));
                }
            }
        }
    }
}
