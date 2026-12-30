//! Opening an app again after it was closed or stopped (#1758).
//!
//! The compositor names a slot and nothing else. Init decides whether the app may
//! start, and the kernel gives it the same image and rights as before.
use super::*;
use crate::app_exit::OPEN_REQUEST;
use crate::apps::opens_again;
use crate::shell::{Page, Run};
use nieuw_os_surface_protocol::RESIZE_EPOCH;

/// Without a key for this long, somebody is no longer typing.
const PAUSE: u64 = nieuw_os_sdk_runtime::clock::MONOTONIC_HZ;

impl Scene {
    /// The process of this app ended without a clean exit. Its window can stay.
    pub fn app_stopped(&mut self, index: usize) {
        if self.is_retired(index) && index < self.active_count {
            self.shell.set_run(index, Run::Ended);
            // Another app that stops later says nothing about the keys meant for this one.
            if self.focused == index {
                self.struck = Some(index);
            }
        }
    }
    pub fn ask_open(&mut self, index: usize) {
        self.open_request = Some(index);
        self.awaited = Some(index);
    }
    /// Every key and click of the person, before anything else sees it.
    pub(super) fn person_acts(&mut self, event: Event, now: u64) {
        let acts = match event {
            Event::Key(key) if key.action != KeyAction::Release => {
                let before = self.last_key.replace(now);
                self.typing = before.is_some_and(|at| now.saturating_sub(at) < PAUSE);
                key.action == KeyAction::Press
            }
            Event::Mouse { input, .. } => input.buttons.bits() & input.changed.bits() != 0,
            _ => false,
        };
        if acts {
            self.awaited = None;
        }
    }
    /// Enter or Space on the window of a stopped app. Somebody who was typing in it when
    /// it stopped did not ask for a start: that needs a pause first.
    pub fn stopped_key(&mut self, key: KeyboardEvent) {
        if key.action == KeyAction::Press
            && matches!(
                key.key,
                PhysicalKey::Enter | PhysicalKey::KeypadEnter | PhysicalKey::Space
            )
            && !(self.typing && self.struck == Some(self.focused))
            && self.open_button(self.focused).is_some()
        {
            self.ask_open(self.focused);
        }
    }
    /// The request for init, once. The room for the window is kept until the answer.
    pub fn take_open_request(&mut self, damage: &mut Damage) -> Option<[u8; 2]> {
        let index = self.open_request.take()?;
        if index >= self.active_count
            || !opens_again(index, self.active_count)
            || self.shell.signs_in()
            || matches!(self.shell.run[index], Run::Running | Run::Starting)
        {
            return None;
        }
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
    /// Init did not start the app: 1 it did not work, 2 it started too often. The kernel
    /// starts nothing during a lock; that is no failure to report after the sign-in.
    pub fn open_refused(&mut self, index: usize, outcome: u8, damage: &mut Damage) {
        if self.is_starting(index) {
            let run = if self.shell.signs_in() {
                Run::Ended
            } else if outcome == 2 {
                Run::TooOften
            } else {
                Run::NotStarted
            };
            self.shell.set_run(index, run);
            self.undo_start(index);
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
        self.note_app(index, false, damage);
        self.restore_size(index);
        self.shell.reveal(index);
        self.reopened[index] = true;
        // It comes to the front, unless the person did something else meanwhile.
        if self.awaited.take_if(|app| *app == index).is_some()
            && matches!(
                self.shell.page(),
                Page::Desktop | Page::Launcher | Page::Search
            )
            && !self.keyboard_move_is_active()
            && !self.overlay_is_open()
            && !self.switcher_is_open()
        {
            if self.shell.page() != Page::Desktop {
                self.shell.open(Page::Desktop);
            }
            self.focus(index)?;
        }
        damage.mark(Rect::new(0, 0, self.width, self.height));
        Ok(geometry)
    }
    fn status_lines(&self, index: usize) -> impl Iterator<Item = &'static str> {
        let text = self.shell.run_status(index).unwrap_or(UI.not_responding());
        settings::wrap(
            text,
            self.open_font(),
            self.windows[index].body.width - 32 * self.scale,
        )
    }
    // Keep the warning, the button and its hit target below the complete reason.
    fn status_extra(&self, index: usize) -> u32 {
        let extra = self.status_lines(index).count().saturating_sub(1) as u32;
        extra * settings::line_height(self.open_font(), self.scale)
    }
    /// Only for an app whose process ended. One that still runs cannot start twice.
    pub(super) fn open_button(&self, index: usize) -> Option<Rect> {
        if self.shell.closed[index]
            || !opens_again(index, self.active_count)
            || matches!(self.shell.run[index], Run::Running | Run::Starting)
            || !self.visible(index)
        {
            return None;
        }
        let s = self.scale;
        let body = self.windows[index].body;
        let width = self.open_font().measure(UI.app_open_again()) + 32 * s;
        let extra = if self.shell.run[index] == Run::Ended {
            let font = self.shell.font(Size::Small, Weight::Regular, s);
            let rows = settings::wrap(UI.app_loss(), font, body.width - 32 * s).count();
            rows.saturating_sub(1) as u32 * settings::line_height(font, s)
        } else {
            0
        };
        Some(Rect::new(
            body.x + 16 * s as i32,
            body.y
                + ((80
                    + extra
                    + self.status_extra(index)
                    + self.shell.taller(Size::Body, s)
                    + self.shell.taller(Size::Small, s))
                    * s) as i32,
            width.min(body.width.saturating_sub(32 * s)),
            (self.shell.row(s) - 4) * s,
        ))
    }
    fn open_font(&self) -> Font {
        self.shell.font(Size::Body, Weight::Semibold, self.scale)
    }
    pub(super) fn render_stopped(&self, c: &mut Canvas<'_>, index: usize) {
        let s = self.scale;
        let chrome = self.shell.chrome();
        let palette = chrome.palette;
        let body = self.windows[index].body;
        let font = self.open_font();
        let mut y = body.y + 20 * s as i32;
        for line in self.status_lines(index) {
            c.text(body.x + 16 * s as i32, y, line, font, palette.text);
            y += (settings::line_height(font, s) * s) as i32;
        }
        let Some(button) = self.open_button(index) else {
            return;
        };
        if self.shell.run[index] == Run::Ended {
            let font = self.shell.font(Size::Small, Weight::Regular, s);
            let mut y = body.y
                + ((46 + self.status_extra(index) + self.shell.taller(Size::Body, s)) * s) as i32;
            for line in settings::wrap(UI.app_loss(), font, body.width - 32 * s) {
                c.text(body.x + 16 * s as i32, y, line, font, palette.muted);
                y += (settings::line_height(font, s) * s) as i32;
            }
        }
        c.rounded_rect(button, 12 * s, chrome.raised);
        if self.focused == index {
            c.stroke_rounded_rect(button, 12 * s, 2 * s, palette.accent);
        }
        c.text(
            button.x + 16 * s as i32,
            button.y + (button.height as i32 - font.height() as i32) / 2,
            UI.app_open_again(),
            font,
            palette.text,
        );
    }
}
