//! How a message appears in the header (motion rule of 24 December 2026). With reduced
//! motion, the default, it only fades in; otherwise it also comes a short way down from
//! the edge. Without enough frames it is simply there: input and paint never wait for it.
use super::*;
use nieuw_os_graphics::tokens;

const TICK_MS: u32 = 10;

pub(super) struct Appearing {
    /// What the header said, and the newest message then.
    label: &'static str,
    message: u64,
    running: bool,
    since: u64,
    last: u64,
    frames: u64,
}

impl Appearing {
    pub(super) fn new() -> Self {
        Self {
            label: "",
            message: 0,
            running: false,
            since: 0,
            last: 0,
            frames: 0,
        }
    }
}

impl Scene {
    fn appear_ticks(&self) -> u64 {
        let ms = if self.shell.reduced_motion {
            tokens::motion_reduce::MOTION_DURATION_BASE_MS
        } else {
            tokens::MOTION_DURATION_BASE_MS
        };
        u64::from(ms / TICK_MS)
    }
    /// Advance the message in the header to `now`. The main loop calls this in every pass
    /// before it paints, so a message is never there before it appears.
    pub fn appear(&mut self, now: u64, damage: &mut Damage) {
        // A brief Alt+Tab commits on release without flashing the window chooser.
        if let Some(switcher) = &mut self.switcher {
            if switcher.pending_since.is_some_and(|start| {
                now.saturating_sub(start) >= u64::from(tokens::MOTION_DURATION_FAST_MS / TICK_MS)
            }) {
                switcher.pending_since = None;
                damage.mark(self.switcher_bounds());
            }
        }
        let label = self.header_status();
        let covered = self.shell.blocks_apps();
        let message = self.notices.last;
        // Only what is new appears: not an older message that comes back into view after
        // a dismissal or the lock, nor the resting title.
        let newer = self.appearing.message != message;
        let new = self.app_is_busy || newer;
        let still = self.shell.motion() == nieuw_os_settings_core::Motion::None;
        self.appearing.message = message;
        // A second app that stops says the same as the first, and is new all the same.
        if self.appearing.label != label || (newer && !self.app_is_busy) {
            self.appearing = Appearing {
                label,
                message,
                running: !still
                    && !covered
                    && new
                    && (self.app_is_busy || self.notification(0).is_some()),
                since: now,
                last: now,
                frames: 0,
            };
            damage.mark(self.clipboard_notice_bounds());
            return;
        }
        if !self.appearing.running || (now == self.appearing.last && !covered && !still) {
            return;
        }
        let duration = self.appear_ticks();
        let gap = now.saturating_sub(self.appearing.last);
        // A frame that takes a quarter of the time leaves fewer than four: show it all.
        let done = still
            || covered
            || gap * 4 > duration
            || now.saturating_sub(self.appearing.since) >= duration;
        if damage.has_pending() && !done {
            return;
        }
        self.appearing.running = !done;
        self.appearing.last = now;
        self.appearing.frames += 1;
        damage.mark(self.appearing_bounds());
    }
    /// Whether a message is still appearing, so the picture is not final yet.
    pub fn is_appearing(&self) -> bool {
        self.appearing.running
    }
    /// How many frames the last message took.
    pub fn appearing_frames(&self) -> u64 {
        self.appearing.frames
    }
    /// Only the letters: the whole header takes more tiles than one pass paints.
    fn appearing_bounds(&self) -> Rect {
        let font = self.shell.font(Size::Small, Weight::Regular, self.scale);
        let all = self.clipboard_notice_bounds();
        let letters = font.measure(self.appearing.label) + 8 * self.scale;
        Rect::new(all.x, 0, letters.min(all.width), 40 * self.scale)
    }
    /// The colour of the message and how far it still is above its place.
    pub(super) fn appearing_look(&self) -> (u32, i32) {
        let palette = self.shell.chrome().palette;
        if !self.appearing.running || self.shell.motion() == nieuw_os_settings_core::Motion::None {
            return (palette.muted, 0);
        }
        let duration = self.appear_ticks();
        let left = duration.saturating_sub(self.appearing.last - self.appearing.since);
        // Fast at first, then calm: the square of what is left.
        let left = (255 * left * left / (duration * duration)) as u32;
        let color = nieuw_os_graphics::blend(palette.background, palette.muted, left as u8);
        let above = if self.shell.reduced_motion {
            0
        } else {
            8 * self.scale * left / 255
        };
        (color, above as i32)
    }
}
