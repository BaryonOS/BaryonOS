//! Key combinations, one key at a time. A modifier key stays down for the next
//! key, and pressed twice until it is pressed again. The rest of the desktop
//! sees an ordinary combination: the filter only holds back the release.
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
    /// A finger is on the key.
    held: bool,
    /// What the desktop sees.
    down: bool,
    stay: Stay,
    /// Another key was pressed since this one went down.
    used: bool,
}

/// `Copy`, so a caller can try an event that the input service may still withdraw.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StickyKeys {
    keys: [Modifier; 8],
    /// Caps Lock and the other locks of the last event.
    locks: KeyboardModifiers,
}

impl StickyKeys {
    /// The event as the desktop must see it, or `None` when it must not.
    pub fn map(&mut self, event: Event, on: bool) -> Option<Event> {
        let Event::Key(mut key) = event else {
            if matches!(event, Event::Cancel(_)) {
                *self = Self::default();
            }
            return Some(event);
        };
        self.locks = key.modifiers;
        if !on {
            self.keys.iter_mut().for_each(|k| k.stay = Stay::No);
        }
        match KEYS.iter().position(|&modifier| modifier == key.key) {
            Some(index) => key.action = self.modifier(index, key.action, on)?,
            None => {
                for modifier in &mut self.keys {
                    match key.action {
                        KeyAction::Press => modifier.used = modifier.down,
                        KeyAction::Release if modifier.used && modifier.stay == Stay::Once => {
                            modifier.stay = Stay::No;
                        }
                        _ => {}
                    }
                }
            }
        }
        key.modifiers = self.modifiers();
        Some(Event::Key(key))
    }

    fn modifier(&mut self, index: usize, action: KeyAction, on: bool) -> Option<KeyAction> {
        let key = &mut self.keys[index];
        match action {
            KeyAction::Press => {
                key.held = true;
                if !key.down {
                    key.down = true;
                    key.used = false;
                    key.stay = if on { Stay::Once } else { Stay::No };
                    return Some(action);
                }
                // Super alone opens Search, so twice is a tap and not a lock.
                if key.stay == Stay::Once && index < 6 {
                    key.stay = Stay::Locked;
                    return None;
                }
                key.down = false;
                key.stay = Stay::No;
                Some(KeyAction::Release)
            }
            KeyAction::Release => {
                key.held = false;
                // Held together with another key it was an ordinary combination.
                if key.used && key.stay == Stay::Once {
                    key.stay = Stay::No;
                }
                let released = key.down && key.stay == Stay::No;
                if released || !key.down {
                    *key = Modifier::default();
                }
                released.then_some(action)
            }
            KeyAction::Repeat | KeyAction::Pulse => key.down.then_some(action),
        }
    }

    /// The release of a modifier key that no longer has to stay down. Take these
    /// before the next event.
    pub fn release(&mut self, on: bool) -> Option<Event> {
        let index = self
            .keys
            .iter()
            .position(|k| k.down && !k.held && (k.stay == Stay::No || !on))?;
        self.keys[index] = Modifier::default();
        Some(Event::Key(KeyboardEvent {
            key: KEYS[index],
            action: KeyAction::Release,
            modifiers: self.modifiers(),
        }))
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
        let down = self.keys.map(|key| key.down);
        KeyboardModifiers {
            left_shift: down[0],
            right_shift: down[1],
            left_control: down[2],
            right_control: down[3],
            left_alt: down[4],
            right_alt: down[5],
            left_super: down[6],
            right_super: down[7],
            ..self.locks
        }
    }
}
