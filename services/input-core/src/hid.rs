//! Changes from USB keyboards and mice, as the kernel gives them.
//! Keys without a `PhysicalKey` do nothing.
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

/// All USB keyboards together. The router decides who gets a key and which modifiers count.
pub struct Keyboard {
    held: [u32; 8],
    // shortcut: USB and PS/2 keyboards each have their own lock keys, until lock lights exist.
    locks: KeyboardModifiers,
}

impl Keyboard {
    pub fn new() -> Self {
        Self {
            held: [0; 8],
            locks: KeyboardModifiers::default(),
        }
    }

    pub fn is_down(&self, key: PhysicalKey) -> bool {
        for (index, &word) in self.held.iter().enumerate() {
            let mut bits = word;
            while bits != 0 {
                let usage = index as u8 * 32 + bits.trailing_zeros() as u8;
                if physical(usage) == Some(key) {
                    return true;
                }
                bits &= bits - 1;
            }
        }
        false
    }

    pub fn change(&mut self, usage: u8, down: bool) -> Option<KeyboardEvent> {
        let key = physical(usage)?;
        let (word, bit) = (&mut self.held[usize::from(usage / 32)], 1 << (usage % 32));
        if down == (*word & bit != 0) {
            return None;
        }
        *word ^= bit;
        if down {
            match key {
                PhysicalKey::CapsLock => self.locks.caps_lock ^= true,
                PhysicalKey::NumLock => self.locks.num_lock ^= true,
                PhysicalKey::ScrollLock => self.locks.scroll_lock ^= true,
                _ => {}
            }
        }
        Some(KeyboardEvent {
            key,
            action: if down {
                KeyAction::Press
            } else {
                KeyAction::Release
            },
            modifiers: self.locks,
        })
    }
}

fn physical(usage: u8) -> Option<PhysicalKey> {
    use PhysicalKey::*;
    const LETTERS: [PhysicalKey; 26] = [
        A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z,
    ];
    const DIGITS: [PhysicalKey; 10] = [
        Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9, Digit0,
    ];
    const FUNCTIONS: [PhysicalKey; 12] = [F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12];
    Some(match usage {
        0x04..=0x1d => LETTERS[usize::from(usage - 4)],
        0x1e..=0x27 => DIGITS[usize::from(usage - 0x1e)],
        0x28 => Enter,
        0x29 => Escape,
        0x2a => Backspace,
        0x2b => Tab,
        0x2c => Space,
        0x2d => Minus,
        0x2e => Equal,
        0x2f => LeftBracket,
        0x30 => RightBracket,
        // The key next to Enter has either usage; it is one key.
        0x31 | 0x32 => Backslash,
        0x33 => Semicolon,
        0x34 => Quote,
        0x35 => Backquote,
        0x36 => Comma,
        0x37 => Period,
        0x38 => Slash,
        0x39 => CapsLock,
        0x3a..=0x45 => FUNCTIONS[usize::from(usage - 0x3a)],
        0x46 => PrintScreen,
        0x47 => ScrollLock,
        0x48 => Pause,
        0x49 => Insert,
        0x4a => Home,
        0x4b => PageUp,
        0x4c => Delete,
        0x4d => End,
        0x4e => PageDown,
        0x4f => Right,
        0x50 => Left,
        0x51 => Down,
        0x52 => Up,
        0x53 => NumLock,
        0x54 => KeypadDivide,
        0x55 => KeypadMultiply,
        0x56 => KeypadSubtract,
        0x57 => KeypadAdd,
        0x58 => KeypadEnter,
        0x59 => Keypad1,
        0x5a => Keypad2,
        0x5b => Keypad3,
        0x5c => Keypad4,
        0x5d => Keypad5,
        0x5e => Keypad6,
        0x5f => Keypad7,
        0x60 => Keypad8,
        0x61 => Keypad9,
        0x62 => Keypad0,
        0x63 => KeypadDecimal,
        0x64 => IsoBackslash,
        0x65 => Menu,
        0xe0 => LeftControl,
        0xe1 => LeftShift,
        0xe2 => LeftAlt,
        0xe3 => LeftSuper,
        0xe4 => RightControl,
        0xe5 => RightShift,
        0xe6 => RightAlt,
        0xe7 => RightSuper,
        _ => return None,
    })
}
