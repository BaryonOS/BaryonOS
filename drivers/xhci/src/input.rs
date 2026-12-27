//! Changes of input on their way from the controller to the one program that reads them.
use nieuw_os_usb_core::boot_session::Changes;

/// One change of input, as call 0x85 returns it. See `docs/implementation/NATIVE-USB-HID.md`.
pub type Record = [u8; 4];
/// Kind of a record: usage of the key, then 1 for down.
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
}
impl Queue {
    /// An empty queue.
    pub const NEW: Self = Self {
        records: [[0; 4]; 128],
        first: 0,
        count: 0,
        lost: false,
    };
    /// Drops what waits: input was lost, stopped, or was meant for another reader.
    pub fn lose(&mut self) {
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
        let record = self.records[self.first];
        self.first = (self.first + 1) % self.records.len();
        self.count -= 1;
        Some(record)
    }
    fn bits(&mut self, kind: u8, first: u8, bits: u8, down: bool) {
        for bit in (0..8).filter(|bit| bits >> bit & 1 != 0) {
            self.push([kind, first + bit, down.into(), 0]);
        }
    }
    // A reset between a modifier and its key (or movement and a click)
    // changes the meaning of the report. Lose older input before either part.
    fn reserve_report(&mut self, needed: usize) {
        if needed > self.records.len() - self.count {
            self.lose();
        }
    }
    /// Enqueue one complete report, discarding older input if the report would not fit.
    pub fn change(&mut self, changes: Changes) {
        match changes {
            Changes::Keyboard(keys) => {
                self.reserve_report(
                    keys.released().len()
                        + keys.pressed().len()
                        + keys.modifiers_released.count_ones() as usize
                        + keys.modifiers_pressed.count_ones() as usize,
                );
                for key in keys.released() {
                    self.push([KEY, *key, 0, 0]);
                }
                // Modifier keys are the usages 0xe0 to 0xe7.
                self.bits(KEY, 0xe0, keys.modifiers_released, false);
                self.bits(KEY, 0xe0, keys.modifiers_pressed, true);
                for key in keys.pressed() {
                    self.push([KEY, *key, 1, 0]);
                }
            }
            Changes::Mouse(mouse) => {
                let moved = (mouse.dx, mouse.dy) != (0, 0);
                self.reserve_report(
                    usize::from(moved)
                        + mouse.buttons_released.count_ones() as usize
                        + mouse.buttons_pressed.count_ones() as usize,
                );
                if moved {
                    self.push([MOVE, mouse.dx as u8, mouse.dy as u8, 0]);
                }
                self.bits(BUTTON, 0, mouse.buttons_released, false);
                self.bits(BUTTON, 0, mouse.buttons_pressed, true);
            }
        }
    }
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
            queue.change(Changes::Keyboard(keys.update(&report).unwrap()));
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
            queue.change(Changes::Mouse(mouse.update(&report).unwrap()));
        }
        assert_eq!(
            all(&mut queue),
            [[MOVE, 0x81, 1, 0], [BUTTON, 2, 1, 0], [BUTTON, 2, 0, 0]]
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
                queue.change(report);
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
