//! Opening an app again after it was closed or stopped (#1758).
//!
//! The compositor names a slot and nothing else. Init decides whether the app may
//! start, and the kernel gives it the same image and rights as before.
use super::*;
use crate::app_exit::{OPEN_REQUEST, OPEN_WITHDRAW};
use crate::shell::{Page, Run};
use nieuw_os_surface_protocol::RESIZE_EPOCH;

impl Scene {
    /// The process of this app ended without a clean exit. Its window can stay.
    pub fn app_stopped(&mut self, index: usize) {
        if self.is_retired(index) && index < self.active_count {
            self.shell.set_run(index, Run::Ended);
        }
    }
    pub fn ask_open(&mut self, index: usize) {
        self.open_request = Some(index);
    }
    /// Enter or Space on the window of a stopped app.
    pub fn stopped_key(&mut self, key: KeyboardEvent) {
        if key.action == KeyAction::Press
            && matches!(
                key.key,
                PhysicalKey::Enter | PhysicalKey::KeypadEnter | PhysicalKey::Space
            )
            && self.open_button(self.focused).is_some()
        {
            self.ask_open(self.focused);
        }
    }
    /// The request for init, once. The room for the window is kept until the answer.
    pub fn take_open_request(&mut self, damage: &mut Damage) -> Option<[u8; 2]> {
        // After a lock no app starts: init drops what it still holds, and answers that.
        let withdraw = self.shell.signs_in() && self.shell.run.contains(&Run::Starting);
        if withdraw && !core::mem::replace(&mut self.open_withdrawn, true) {
            self.open_request = None;
            return Some([OPEN_REQUEST, OPEN_WITHDRAW]);
        }
        let index = self.open_request.take()?;
        if index >= self.active_count
            || self.shell.signs_in()
            || matches!(self.shell.run[index], Run::Running | Run::Starting)
        {
            return None;
        }
        self.open_withdrawn = false;
        self.mark_leaves(damage);
        let room = self.reserve_start(index);
        let run = if room { Run::Starting } else { Run::NoRoom };
        self.shell.set_run(index, run);
        damage.mark(Rect::new(0, 0, self.width, self.height));
        room.then_some([OPEN_REQUEST, index as u8])
    }
    pub fn is_starting(&self, index: usize) -> bool {
        index < self.active_count && self.shell.run[index] == Run::Starting
    }
    /// Init did not start the app: 1 it did not work, 2 it started too often.
    pub fn open_refused(&mut self, index: usize, outcome: u8, damage: &mut Damage) {
        if self.is_starting(index) {
            let run = if outcome == 2 {
                Run::TooOften
            } else {
                Run::NotStarted
            };
            self.shell.set_run(index, run);
            damage.mark(Rect::new(0, 0, self.width, self.height));
        }
    }
    /// The app runs again, under an epoch that its earlier process never had.
    pub fn reopen(
        &mut self,
        index: usize,
        epoch: u64,
        backing: &mut [u32],
        damage: &mut Damage,
    ) -> Result<Geometry, Invalid> {
        if !self.is_starting(index)
            || epoch % RESIZE_EPOCH == self.windows[index].geometry.epoch % RESIZE_EPOCH
        {
            return Err(Invalid);
        }
        let window = self.windows[index];
        let mut geometry = window.geometry;
        geometry.epoch = epoch;
        geometry.assigned.width = window.body.width as u16;
        geometry.assigned.height = window.body.height as u16;
        geometry.validate().map_err(|_| Invalid)?;
        let area = window.body.width as usize * window.body.height as usize;
        // Nothing of the earlier picture may show.
        backing
            .get_mut(window.offset..window.offset + area)
            .ok_or(Invalid)?
            .fill(theme::ORBITAAL_DARK.background);
        self.windows[index].geometry = geometry;
        self.retired[index] = false;
        self.shell.closed[index] = false;
        self.shell.set_run(index, Run::Running);
        self.restore_size(index);
        self.shell.reveal(index);
        // It comes to the front, except over a page that the person went to meanwhile.
        if matches!(
            self.shell.page(),
            Page::Desktop | Page::Launcher | Page::Search
        ) && !self.keyboard_move_is_active()
        {
            if self.shell.page() != Page::Desktop {
                self.shell.open(Page::Desktop);
            }
            self.focus(index)?;
        }
        damage.mark(Rect::new(0, 0, self.width, self.height));
        Ok(geometry)
    }
    /// Only for an app whose process ended. One that still runs cannot start twice.
    pub(super) fn open_button(&self, index: usize) -> Option<Rect> {
        if self.shell.closed[index]
            || matches!(self.shell.run[index], Run::Running | Run::Starting)
            || !self.visible(index)
        {
            return None;
        }
        let s = self.scale;
        let body = self.windows[index].body;
        let width = self.open_font().measure(UI.app_open_again) + 32 * s;
        Some(Rect::new(
            body.x + 16 * s as i32,
            body.y + 80 * s as i32,
            width.min(body.width.saturating_sub(32 * s)),
            40 * s,
        ))
    }
    fn open_font(&self) -> Font {
        Font::new(Size::Body, Weight::Semibold, self.scale == 2)
    }
    pub(super) fn render_open_button(&self, c: &mut Canvas<'_>, index: usize) {
        let Some(button) = self.open_button(index) else {
            return;
        };
        let s = self.scale;
        let chrome = self.shell.chrome();
        let palette = chrome.palette;
        let body = self.windows[index].body;
        if self.shell.run[index] == Run::Ended {
            c.text(
                body.x + 16 * s as i32,
                body.y + 46 * s as i32,
                UI.app_loss,
                Font::new(Size::Small, Weight::Regular, s == 2),
                palette.muted,
            );
        }
        c.rounded_rect(button, 12 * s, chrome.raised);
        if self.focused == index {
            c.stroke_rounded_rect(button, 12 * s, 2 * s, palette.accent);
        }
        let font = self.open_font();
        c.text(
            button.x + 16 * s as i32,
            button.y + (button.height as i32 - font.height() as i32) / 2,
            UI.app_open_again,
            font,
            palette.text,
        );
    }
}
