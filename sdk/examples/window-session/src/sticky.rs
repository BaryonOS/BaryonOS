//! Key combinations, one key at a time. A modifier key stays down for the next
//! key, and pressed twice until it is pressed again. The rest of the desktop
//! sees an ordinary combination: the filter only holds back the release.
//!
//! A click completes a combination as a key does; a click on the on-screen keyboard is one.
//! What stays down is part of the keyboard and not of an app, so the next window gets it, as
//! with a finger on the key. Another page, a lock and a dimmed screen let go. The names on
//! the screen also show Shift while a password is typed, as Caps Lock does.
use nieuw_os_graphics::theme::Palette;
use nieuw_os_graphics::{Canvas, Font, Rect};
use nieuw_os_input_core::Event;
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

const KEYS: [PhysicalKey; 8] = [
    PhysicalKey::LeftShift,
    PhysicalKey::RightShift,
    PhysicalKey::LeftControl,
    PhysicalKey::RightControl,
    PhysicalKey::LeftAlt,
    PhysicalKey::RightAlt,
    PhysicalKey::LeftSuper,
    PhysicalKey::RightSuper,
];
/// What is printed on the keys, in the order of `StickyKeys::shown`.
pub const NAMES: [&str; 4] = ["Shift", "Ctrl", "Alt", "Super"];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Stay {
    /// Down only while a finger is on it.
    #[default]
    No,
    /// Down until the next other key goes up.
    Once,
    /// Down until it is pressed again.
    Locked,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Modifier {
    stay: Stay,
    /// The desktop got its press from this filter and no release yet.
    down: bool,
    /// Another key or button was pressed since the last press of this one.
    used: bool,
    /// Pressed once more while it stayed down.
    again: bool,
}

/// `Copy`, so a caller can try an event that the input service may still withdraw.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StickyKeys {
    keys: [Modifier; 8],
    /// What the last event said about fingers and locks.
    physical: KeyboardModifiers,
}

impl StickyKeys {
    /// The event as the desktop must see it, or `None` when it must not.
    /// While no key stays down, that is the event itself.
    pub fn map(&mut self, event: Event, on: bool) -> Option<Event> {
        let mut key = match event {
            Event::Key(key) => key,
            Event::Mouse { input, .. } => {
                // A click completes a combination just as a key does.
                if input.changed.bits() != 0 {
                    let pressed = input.buttons.bits() & input.changed.bits() != 0;
                    self.other(pressed, !pressed);
                }
                return Some(event);
            }
            Event::Cancel(_) => {
                *self = Self::default();
                return Some(event);
            }
            _ => return Some(event),
        };
        self.physical = key.modifiers;
        if !on {
            self.let_go();
        }
        match KEYS.iter().position(|&modifier| modifier == key.key) {
            Some(index) => {
                if !self.keys[index].take(key.action, on, index >= 6) {
                    return None;
                }
            }
            None => self.other(
                matches!(key.action, KeyAction::Press | KeyAction::Pulse),
                matches!(key.action, KeyAction::Release | KeyAction::Pulse),
            ),
        }
        key.modifiers = self.modifiers();
        Some(Event::Key(key))
    }

    /// Another key or a mouse button goes down or up.
    fn other(&mut self, down: bool, up: bool) {
        for (modifier, held) in self.keys.iter_mut().zip(held(self.physical)) {
            modifier.used |= down && modifier.stay != Stay::No;
            if up && !held {
                modifier.spend();
            }
        }
    }

    /// The release of a modifier key that no longer stays down. Take these before
    /// `next`: the key after a combination must not get its modifiers too.
    pub fn release(&mut self, next: Option<&Event>, on: bool) -> Option<Event> {
        if !on {
            self.let_go();
        }
        let held = held(self.physical);
        if let Some(Event::Key(key)) = next {
            if matches!(key.action, KeyAction::Press | KeyAction::Pulse) && !KEYS.contains(&key.key)
            {
                for (modifier, _) in self.keys.iter_mut().zip(held).filter(|(_, held)| !held) {
                    modifier.spend();
                }
            }
        }
        let index = (0..KEYS.len()).find(|&index| {
            let key = self.keys[index];
            key.down && key.stay == Stay::No && !held[index]
        })?;
        self.keys[index] = Modifier::default();
        Some(Event::Key(KeyboardEvent {
            key: KEYS[index],
            action: KeyAction::Release,
            modifiers: self.modifiers(),
        }))
    }

    /// Nothing stays down any longer, for example when the screen locks.
    pub fn let_go(&mut self) {
        self.keys.iter_mut().for_each(|key| key.stay = Stay::No);
    }

    /// What stays down without a finger, for Shift, Ctrl, Alt and Super.
    pub fn shown(&self) -> [Stay; 4] {
        core::array::from_fn(|class| {
            let pair = [self.keys[2 * class].stay, self.keys[2 * class + 1].stay];
            if pair.contains(&Stay::Locked) {
                Stay::Locked
            } else if pair.contains(&Stay::Once) {
                Stay::Once
            } else {
                Stay::No
            }
        })
    }

    fn modifiers(&self) -> KeyboardModifiers {
        let [left_shift, right_shift, left_control, right_control, left_alt, right_alt, left_super, right_super] =
            self.keys.map(|key| key.down);
        let mut all = self.physical;
        all.left_shift |= left_shift;
        all.right_shift |= right_shift;
        all.left_control |= left_control;
        all.right_control |= right_control;
        all.left_alt |= left_alt;
        all.right_alt |= right_alt;
        all.left_super |= left_super;
        all.right_super |= right_super;
        all
    }
}

impl Modifier {
    /// Whether the desktop gets this event of the key itself.
    fn take(&mut self, action: KeyAction, on: bool, is_super: bool) -> bool {
        match action {
            KeyAction::Press if self.stay != Stay::No => {
                (self.used, self.again) = (false, true);
                false
            }
            KeyAction::Press if on => {
                *self = Self {
                    stay: Stay::Once,
                    down: true,
                    ..Self::default()
                };
                true
            }
            // Only when the finger lifts is it clear whether this was a tap.
            KeyAction::Release if self.stay != Stay::No && !self.used && !self.again => false,
            // Super alone opens Search, so twice is a tap and not a lock.
            KeyAction::Release
                if self.stay == Stay::Once && !self.used && self.again && !is_super =>
            {
                self.stay = Stay::Locked;
                false
            }
            KeyAction::Release => {
                *self = Self::default();
                true
            }
            _ => true,
        }
    }

    /// The combination is complete.
    fn spend(&mut self) {
        if self.stay == Stay::Once && self.used {
            self.stay = Stay::No;
        }
    }
}

/// The fingers on the modifier keys, in the order of `KEYS`.
fn held(m: KeyboardModifiers) -> [bool; 8] {
    [
        m.left_shift,
        m.right_shift,
        m.left_control,
        m.right_control,
        m.left_alt,
        m.right_alt,
        m.left_super,
        m.right_super,
    ]
}
/// The names of the keys that stay down, at the top in the middle, over everything.
#[derive(Clone, Copy)]
pub(crate) struct Row {
    shown: [Stay; 4],
    font: Font,
    scale: u32,
    width: u32,
}
impl Row {
    pub(crate) fn new(keys: &StickyKeys, font: Font, scale: u32, width: u32) -> Self {
        Self {
            shown: keys.shown(),
            font,
            scale,
            width,
        }
    }
    fn names(self) -> impl Iterator<Item = (Stay, &'static str, u32)> {
        self.shown
            .into_iter()
            .zip(NAMES)
            .filter(|(stay, _)| *stay != Stay::No)
            .map(move |(stay, name)| (stay, name, self.font.measure(name) + 24 * self.scale))
    }
    /// Empty while no key stays down.
    pub(crate) fn bounds(self) -> Rect {
        let s = self.scale;
        let names: u32 = self.names().map(|(_, _, width)| width).sum();
        if names == 0 {
            return Rect::new(0, 0, 0, 0);
        }
        let width = names + 8 * s;
        let x = self.width.saturating_sub(width) / 2;
        Rect::new(x as i32, 8 * s as i32, width, 36 * s)
    }
    pub(crate) fn keys(self) -> impl Iterator<Item = (Stay, &'static str, Rect)> {
        let s = self.scale;
        let mut x = self.bounds().x + 4 * s as i32;
        self.names().map(move |(stay, name, width)| {
            let key = Rect::new(x, 12 * s as i32, width, 28 * s);
            x += width as i32;
            (stay, name, key)
        })
    }
    pub(crate) fn draw(self, c: &mut Canvas<'_>, p: Palette) {
        let r = self.bounds();
        if !r.intersects(c.bounds()) {
            return;
        }
        let (s, font) = (self.scale, self.font);
        c.rounded_rect(r, 8 * s, p.surface);
        c.stroke_rounded_rect(r, 8 * s, s, p.border);
        for (stay, name, key) in self.keys() {
            // Filled for one key, with a line around it until it is pressed again.
            c.rounded_rect(key, 6 * s, p.accent_soft);
            if stay == Stay::Locked {
                c.stroke_rounded_rect(key, 6 * s, 3 * s, p.accent);
            }
            c.text(
                key.x + 12 * s as i32,
                key.y + (key.height as i32 - font.height() as i32) / 2,
                name,
                font,
                p.text,
            );
        }
    }
}
