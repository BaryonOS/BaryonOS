//! Another window size, between the compositor, init and one app.
//!
//! The compositor asks init, init checks and tells the app, and the app starts a
//! later epoch on its own endpoints. The old size stays on screen until the first
//! whole frame of the later epoch, so an app that does not answer keeps its window.
//! Init sends each app one change at a time and never ends an app over it.
use crate::apps::MAX_APPS;
use crate::boot::CONTROL;

/// Compositor to init: slot, width and height in pixels.
const REQUEST: u8 = 20;
/// Init to the app, and back when the app has changed over.
pub const APP_RESIZE: u8 = nieuw_os_surface_protocol::RESIZE_CONTROL;
/// Init to the compositor: the app was not asked.
pub const REFUSED: u8 = 21;
pub const MIN: (u32, u32) = (320, 240);
pub const MAX: (u32, u32) = (1920, 1080);

/// Whether the app in this slot can take another size.
pub const fn resizable(slot: usize) -> bool {
    // Only Files, Calculator, Sheets and Diagnostics handle APP_RESIZE.
    matches!(slot, 0 | 1 | 3 | 4)
}
pub fn request(slot: usize, width: u32, height: u32) -> [u8; 6] {
    let (w, h) = ((width as u16).to_le_bytes(), (height as u16).to_le_bytes());
    [REQUEST, slot as u8, w[0], w[1], h[0], h[1]]
}
/// Decodes a request of the current compositor: the window, and whether it can get
/// this size. A malformed one is `None`.
pub fn accept(
    sender: Option<usize>,
    tag: u64,
    payload: &[u8],
    apps: usize,
) -> Option<(usize, bool)> {
    let &[REQUEST, slot, a, b, c, d] = payload else {
        return None;
    };
    let width = u32::from(u16::from_le_bytes([a, b]));
    let height = u32::from(u16::from_le_bytes([c, d]));
    let slot = usize::from(slot);
    let fits =
        resizable(slot) && (MIN.0..=MAX.0).contains(&width) && (MIN.1..=MAX.1).contains(&height);
    (sender == Some(apps) && tag == CONTROL && slot < apps.min(MAX_APPS)).then_some((slot, fits))
}
/// The changes that init has sent and the refusals it still owes, one bit per app.
#[derive(Default)]
pub struct Changes {
    sent: u8,
    owed: u8,
}
impl Changes {
    /// `may` is whether the app runs and is bound to this display, with no
    /// replacement or stop going on. `send` asks the app.
    pub fn ask(&mut self, slot: usize, may: bool, send: impl FnOnce() -> bool) {
        let bit = 1 << slot;
        if may && self.sent & bit == 0 && send() {
            self.sent |= bit;
        } else {
            self.owed |= bit;
        }
    }
    /// The app changed over. `false` when it was not asked.
    pub fn done(&mut self, slot: usize) -> bool {
        let known = self.sent & 1 << slot != 0;
        self.sent &= !(1 << slot);
        known
    }
    /// A new process in this slot starts at the first size.
    pub fn started(&mut self, slot: usize) {
        self.sent &= !(1 << slot);
        self.owed &= !(1 << slot);
    }
    /// A replaced display starts every app at its first size.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    /// Tries to send each refusal once; a full queue is tried again later.
    pub fn send(&mut self, mut send: impl FnMut(&[u8]) -> bool) {
        for slot in 0..MAX_APPS {
            if self.owed & 1 << slot != 0 && send(&[REFUSED, slot as u8]) {
                self.owed &= !(1 << slot);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_compositor_asks_and_only_within_the_limits() {
        let good = request(1, 640, 480);
        assert_eq!(accept(Some(5), CONTROL, &good, 5), Some((1, true)));
        for (sender, tag, payload) in [
            // An app, another service, an unknown sender, a foreign tag and no app.
            (Some(0), CONTROL, good),
            (Some(6), CONTROL, good),
            (None, CONTROL, good),
            (Some(5), CONTROL + 1, good),
            (Some(5), CONTROL, request(5, 640, 480)),
        ] {
            assert_eq!(accept(sender, tag, &payload, 5), None);
        }
        // An app that cannot, and four sizes outside the limits, get a refusal.
        for (slot, width, height) in [
            (2, 640, 480),
            (0, 319, 480),
            (0, 640, 239),
            (0, 1921, 480),
            (0, 640, 1081),
        ] {
            let asked = request(slot, width, height);
            assert_eq!(accept(Some(5), CONTROL, &asked, 5), Some((slot, false)));
        }
        assert_eq!(accept(Some(5), CONTROL, &good[..5], 5), None);
    }

    #[test]
    fn every_message_on_control_has_its_own_number() {
        use crate::{app_exit, quantum};
        let mut numbers = [
            // Ready, go, done, stop, refused, paused, rebind, shut down and restart.
            1,
            2,
            3,
            5,
            app_exit::STOP_REFUSED,
            7,
            8,
            9,
            10,
            app_exit::APP_ENDED,
            app_exit::APP_CLOSE_REQUEST,
            quantum::RUN,
            quantum::RESULT,
            quantum::AVAILABLE,
            quantum::FAILED,
            quantum::RETIRED,
            app_exit::SESSION_OPEN[0],
            APP_RESIZE,
            REQUEST,
            REFUSED,
            volume_core::notice::OPEN,
            app_exit::SHOW_APP,
            app_exit::OPEN_REQUEST,
            app_exit::OPEN_ANSWER,
            app_exit::STOP_CHECK,
            app_exit::STOP_ANSWERED,
        ];
        numbers.sort_unstable();
        assert!(numbers.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn an_app_gets_one_change_at_a_time_and_every_refusal_arrives() {
        let mut changes = Changes::default();
        assert!(!changes.done(1));
        changes.ask(1, true, || true);
        changes.ask(1, true, || {
            panic!("a second change before the first is done")
        });
        changes.ask(0, false, || panic!("not while the display is replaced"));
        let mut seen = std::vec::Vec::new();
        changes.send(|_| false);
        changes.send(|m| {
            seen.push(m.to_vec());
            true
        });
        changes.send(|_| panic!("once"));
        assert_eq!(seen, [[REFUSED, 0], [REFUSED, 1]]);
        assert!(changes.done(1) && !changes.done(1));
        // A full queue of the app is a refusal, not a change that never ends.
        changes.ask(1, true, || false);
        changes.ask(1, true, || true);
        changes.clear();
        changes.ask(1, true, || true);
        changes.send(|_| panic!("nothing owed"));
    }
}
