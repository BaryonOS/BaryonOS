//! Changes of input on their way from the controller to the one program that reads them.
use nieuw_os_usb_core::boot_session::Changes;

/// One change of input, as call 0x85 returns it. See `docs/implementation/NATIVE-USB-HID.md`.
pub type Record = [u8; 4];
/// Kind of a record: usage of the key, then 1 for down, then 1 when the keyboard is also a
/// security key, which types by itself when its owner touches it.
pub const KEY: u8 = 1;
/// Kind of a record: number of the button, then 1 for down.
pub const BUTTON: u8 = 2;
/// Kind of a record: signed steps to the right, then down.
pub const MOVE: u8 = 3;
/// Everything that was held down is up.
pub const RELEASE_ALL: Record = [4, 0, 0, 0];

/// Changes that wait for the reader. When some are lost, all go, and the reader first gets
/// one [`RELEASE_ALL`]: no key can stay down.
pub struct Queue {
    records: [Record; 128],
    first: usize,
    count: usize,
    lost: bool,
    // At most 16 devices with two boot interfaces each. A session supplies
    // transitions exactly once, including its final releases on detach.
    keys: [u8; 256],
    // Input maps both usages to Backslash. Keep the first usage through the last release.
    backslash: u8,
    buttons: [u8; 8],
}
impl Queue {
    /// An empty queue.
    pub const NEW: Self = Self {
        records: [[0; 4]; 128],
        first: 0,
        count: 0,
        lost: false,
        keys: [0; 256],
        backslash: 0,
        buttons: [0; 8],
    };
    /// Drops what waits: input was lost, stopped, or was meant for another reader.
    pub fn lose(&mut self) {
        // Keep physical counts. A second device must not revive an old hold.
        self.records.fill([0; 4]);
        self.count = 0;
        self.lost = true;
    }
    fn push(&mut self, record: Record) {
        if self.count == self.records.len() {
            self.lose();
        }
        self.records[(self.first + self.count) % self.records.len()] = record;
        self.count += 1;
    }
    /// The next change for the reader.
    pub fn pop(&mut self) -> Option<Record> {
        if core::mem::take(&mut self.lost) {
            return Some(RELEASE_ALL);
        }
        if self.count == 0 {
            return None;
        }
        // Can be a key of a password.
        let record = core::mem::take(&mut self.records[self.first]);
        self.first = (self.first + 1) % self.records.len();
        self.count -= 1;
        Some(record)
    }
    /// Deliver only the first press and last release across USB interfaces.
    /// Relative movement always passes through.
    pub fn change(&mut self, changes: Changes, security_key: bool) {
        // At most six old and six new usages, plus two eight-bit modifier masks.
        let mut batch = [[0; 4]; 6 + 6 + 8 + 8];
        let mut count = 0;
        let mut emit = |mut record: Record| {
            let [kind, code, value, _] = record;
            let changed = match kind {
                KEY if matches!(code, 0x31 | 0x32) => {
                    // Up to two usages per interface. Keep their combined count across loss.
                    let held = &mut self.keys[0x31];
                    if *held == 0 && value != 0 {
                        self.backslash = code;
                    }
                    record[1] = self.backslash;
                    transition(held, value != 0)
                }
                KEY => transition(&mut self.keys[code as usize], value != 0),
                BUTTON => transition(&mut self.buttons[code as usize], value != 0),
                _ => true,
            };
            if changed {
                if kind == KEY {
                    record[3] = security_key.into();
                }
                batch[count] = record;
                count += 1;
            }
        };
        match changes {
            Changes::Keyboard(keys) => {
                // An alias swap in one report has no intervening key-up state.
                let swap = keys.released().contains(&0x31) && keys.pressed().contains(&0x32)
                    || keys.released().contains(&0x32) && keys.pressed().contains(&0x31);
                let changed = |key: &&u8| !swap || !matches!(**key, 0x31 | 0x32);
                for &key in keys.released().iter().filter(changed) {
                    emit([KEY, key, 0, 0]);
                }
                bits(KEY, 0xe0, keys.modifiers_released, false, &mut emit);
                bits(KEY, 0xe0, keys.modifiers_pressed, true, &mut emit);
                for &key in keys.pressed().iter().filter(changed) {
                    emit([KEY, key, 1, 0]);
                }
            }
            Changes::Mouse(mouse) => {
                if (mouse.dx, mouse.dy) != (0, 0) {
                    emit([MOVE, mouse.dx as u8, mouse.dy as u8, 0]);
                }
                bits(BUTTON, 0, mouse.buttons_released, false, &mut emit);
                bits(BUTTON, 0, mouse.buttons_pressed, true, &mut emit);
            }
        }
        // Never split a chord or a movement and click across a queue reset.
        if count > self.records.len() - self.count {
            self.lose();
        }
        for &record in &batch[..count] {
            self.push(record);
        }
    }
}

fn bits(kind: u8, first: u8, bits: u8, down: bool, emit: &mut impl FnMut(Record)) {
    for bit in (0..8).filter(|bit| bits >> bit & 1 != 0) {
        emit([kind, first + bit, down.into(), 0]);
    }
}

fn transition(held: &mut u8, down: bool) -> bool {
    let was_down = *held != 0;
    *held = if down {
        held.saturating_add(1)
    } else {
        held.saturating_sub(1)
    };
    was_down != (*held != 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nieuw_os_usb_core::boot::{KeyboardState, MouseState};
    use std::vec::Vec;

    fn all(queue: &mut Queue) -> Vec<Record> {
        core::iter::from_fn(|| queue.pop()).collect()
    }

    #[test]
    fn a_report_becomes_changes_in_a_useful_order() {
        let mut queue = Queue::NEW;
        let mut keys = KeyboardState::new();
        for report in [[0, 0, 4, 0, 0, 0, 0, 0], [2, 0, 5, 0, 0, 0, 0, 0], [0; 8]] {
            queue.change(Changes::Keyboard(keys.update(&report).unwrap()), false);
        }
        assert_eq!(
            all(&mut queue),
            [
                [KEY, 4, 1, 0],
                [KEY, 4, 0, 0],
                [KEY, 0xe1, 1, 0], // before the key that it changes
                [KEY, 5, 1, 0],
                [KEY, 5, 0, 0],
                [KEY, 0xe1, 0, 0],
            ]
        );
        let mut mouse = MouseState::new();
        for report in [[4, 0x81, 1], [0, 0, 0]] {
            queue.change(Changes::Mouse(mouse.update(&report).unwrap()), false);
        }
        assert_eq!(
            all(&mut queue),
            [[MOVE, 0x81, 1, 0], [BUTTON, 2, 1, 0], [BUTTON, 2, 0, 0]]
        );
    }

    #[test]
    fn the_keys_of_a_security_key_say_where_they_come_from() {
        let mut queue = Queue::NEW;
        let mut keys = KeyboardState::new();
        for report in [[2, 0, 4, 0, 0, 0, 0, 0], [0; 8]] {
            queue.change(Changes::Keyboard(keys.update(&report).unwrap()), true);
        }
        let click = MouseState::new().update(&[1, 3, 0]).unwrap();
        queue.change(Changes::Mouse(click), true);
        assert_eq!(
            all(&mut queue),
            [
                [KEY, 0xe1, 1, 1],
                [KEY, 4, 1, 1],
                [KEY, 4, 0, 1],
                [KEY, 0xe1, 0, 1],
                [MOVE, 3, 0, 0],
                [BUTTON, 0, 1, 0],
            ]
        );
    }

    #[test]
    fn overflow_never_splits_a_keyboard_or_mouse_report() {
        let mut keys = KeyboardState::new();
        let chord = Changes::Keyboard(keys.update(&[2, 0, 4, 0, 0, 0, 0, 0]).unwrap());
        let click = Changes::Mouse(MouseState::new().update(&[1, 3, 0]).unwrap());
        for (report, first, last) in [
            (chord, [KEY, 0xe1, 1, 0], [KEY, 4, 1, 0]),
            (click, [MOVE, 3, 0, 0], [BUTTON, 0, 1, 0]),
        ] {
            for free in 0..=2 {
                let mut queue = Queue::NEW;
                let old = [MOVE, 1, 0, 0];
                for _ in free..queue.records.len() {
                    queue.push(old);
                }
                queue.change(report, false);
                if free == 2 {
                    for _ in free..queue.records.len() {
                        assert_eq!(queue.pop(), Some(old));
                    }
                } else {
                    assert_eq!(queue.pop(), Some(RELEASE_ALL));
                }
                assert_eq!(all(&mut queue), [first, last]);
            }
        }
    }

    #[test]
    fn lost_input_releases_everything_once_and_nothing_old_comes_back() {
        let mut queue = Queue::NEW;
        // Not a multiple of the length, so that the queue also goes round.
        for round in 0..5 {
            for step in 0..100 {
                queue.push([MOVE, round, step, 0]);
            }
            assert_eq!(all(&mut queue).len(), 100);
        }
        for step in 0..129 {
            queue.push([MOVE, 0, step, 0]);
        }
        assert_eq!(all(&mut queue), [RELEASE_ALL, [MOVE, 0, 128, 0]]);
        queue.push([KEY, 4, 1, 0]);
        queue.lose();
        queue.lose();
        assert_eq!(all(&mut queue), [RELEASE_ALL]);
    }
}
