//! A window after a change of theme, until its app has drawn all of it in the new colours.
//! The app draws in its own time. Its old picture would come back when Settings closes and
//! then change again, tile by tile: a dark window between two light ones is a flash. So the
//! window shows the background of the new theme until then.
use super::*;
use crate::input::{Queue, Shown};
use nieuw_os_input_core::{wire, Error as InputError};

/// 100 Hz ticks. An app that does not take the look, or stops halfway, shows what it has
/// after this time.
const LONGEST: u64 = 500;
/// However many parts come, a window is not blank for longer than this after the change.
const MOST: u64 = 1000;
/// The same as `LONGEST` for an app that took the look and draws nothing. Its own setting for contrast can
/// give it the same colours as before.
const QUIET: u64 = 100;

#[derive(Clone, Copy)]
pub(super) struct Restyle {
    until: u64,
    /// The end of `MOST`.
    end: u64,
    /// The frame of the app, whole or not, when it took the new look: still in the old
    /// colours. `None` before that.
    taken: Option<u64>,
}

impl Scene {
    /// Tells every app the confirmed look. A window waits for its app when the theme is another
    /// one, unless the app gets no message of this change.
    pub fn push_look(
        &mut self,
        queues: &mut [Queue],
        shown: Shown,
        previous: Option<Shown>,
        now: u64,
        damage: &mut Damage,
    ) -> Result<(), InputError> {
        let colours = previous.is_some_and(|old| old.theme != shown.theme);
        for (index, queue) in queues.iter_mut().enumerate() {
            queue.push_look(shown, previous)?;
            if colours && queue.look_waits() {
                self.restyle(index, now, damage);
            }
        }
        Ok(())
    }
    /// Answers an input request of this app. `frame`: its last frame, whole or not. After the
    /// answer that ends the message of the new look, the app has it.
    pub fn answer_input(
        &mut self,
        index: usize,
        queue: &mut Queue,
        (sender, request): (u64, &[u8]),
        frame: u64,
        now: u64,
    ) -> Result<[u8; wire::SIZE], InputError> {
        let waited = queue.look_waits();
        let reply = queue.handle(sender, request)?;
        if waited && !queue.look_waits() {
            self.take_look(index, frame, now);
        }
        Ok(reply)
    }
    /// The app of this window gets a new theme.
    pub fn restyle(&mut self, index: usize, now: u64, damage: &mut Damage) {
        if index < self.active_count && !self.retired[index] && !self.is_starting(index) {
            self.restyles[index] = Some(Restyle {
                until: now.saturating_add(LONGEST),
                end: now.saturating_add(MOST),
                taken: None,
            });
            self.mark_body(index, damage);
        }
    }
    /// The app sent a part of its picture. `true`: it stays out of sight for now.
    pub fn restyle_tile(&mut self, index: usize, now: u64) -> bool {
        let Some(Some(restyle)) = self.restyles.get_mut(index) else {
            return false;
        };
        restyle.until = now.saturating_add(LONGEST).min(restyle.end);
        true
    }
    /// The window does not show the pixels of its app yet.
    pub fn is_restyling(&self, index: usize) -> bool {
        self.restyles.get(index).is_some_and(Option::is_some)
    }
    /// The app takes the new look now, at this `frame`.
    pub fn take_look(&mut self, index: usize, frame: u64, now: u64) {
        if let Some(Some(restyle)) = self.restyles.get_mut(index) {
            restyle.until = now.saturating_add(QUIET).min(restyle.end);
            restyle.taken = Some(frame);
        }
    }
    /// The window has another size, and the frames of its app count from the start again. All of
    /// them are in the new colours when the app took the look before that.
    pub fn restart_frames(&mut self, index: usize) {
        if let Some(Some(restyle)) = self.restyles.get_mut(index) {
            restyle.taken = restyle.taken.map(|_| 0);
        }
    }
    /// Call it in every pass. `frame`: the last frame of the app when it is whole.
    pub fn follow_restyle(
        &mut self,
        index: usize,
        frame: Option<u64>,
        now: u64,
        damage: &mut Damage,
    ) {
        let Some(Some(restyle)) = self.restyles.get(index) else {
            return;
        };
        let drawn = restyle.taken.is_some() && frame.is_some() && frame != restyle.taken;
        if drawn || now >= restyle.until || self.retired[index] {
            self.restyles[index] = None;
            self.mark_body(index, damage);
        }
    }
    fn mark_body(&self, index: usize, damage: &mut Damage) {
        if (!self.shell.blocks_apps() || self.shell.shows_desktop()) && self.visible(index) {
            damage.mark(self.windows[index].body);
        }
        if self.switcher_is_open() {
            damage.mark(self.switcher_bounds());
        }
    }
}
