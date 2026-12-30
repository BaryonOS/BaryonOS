//! A window after a change of theme, until its app has drawn all of it in the new colours.
//! The app draws in its own time. Its old picture would come back when Settings closes and
//! then change again, tile by tile: a dark window between two light ones is a flash. So the
//! window shows the background of the new theme until then.
use super::*;

/// 100 Hz ticks. An app that draws nothing in this time shows what it has.
const LONGEST: u64 = 500;

#[derive(Clone, Copy)]
pub(super) struct Restyle {
    until: u64,
    /// The last whole frame before the app took the new look; `None` while it draws one.
    before: Option<u64>,
}

impl Scene {
    /// The app of this window gets a new theme.
    pub fn restyle(&mut self, index: usize, now: u64, damage: &mut Damage) {
        if index < self.active_count && !self.retired[index] && !self.is_starting(index) {
            self.restyles[index] = Some(Restyle {
                until: now.saturating_add(LONGEST),
                before: None,
            });
            self.mark_body(index, damage);
        }
    }
    /// The app sent a part of its picture. `true`: it stays out of sight for now.
    pub fn restyle_tile(&mut self, index: usize, now: u64) -> bool {
        let Some(Some(restyle)) = self.restyles.get_mut(index) else {
            return false;
        };
        restyle.until = now.saturating_add(LONGEST);
        true
    }
    /// The window does not show the pixels of its app yet.
    pub fn is_restyling(&self, index: usize) -> bool {
        self.restyles.get(index).is_some_and(Option::is_some)
    }
    /// Call it in every pass. `waits`: the app has not taken the new look yet. `frame`: the
    /// last frame of the app when it is whole.
    pub fn follow_restyle(
        &mut self,
        index: usize,
        waits: bool,
        frame: Option<u64>,
        now: u64,
        damage: &mut Damage,
    ) {
        let Some(Some(restyle)) = self.restyles.get_mut(index) else {
            return;
        };
        if waits {
            restyle.before = frame;
        }
        let drawn = !waits && frame.is_some() && frame != restyle.before;
        if drawn || now >= restyle.until || self.retired[index] {
            self.restyles[index] = None;
            self.mark_body(index, damage);
        }
    }
    fn mark_body(&self, index: usize, damage: &mut Damage) {
        if !self.shell.blocks_apps() && self.visible(index) {
            damage.mark(self.windows[index].body);
        }
        if self.switcher_is_open() {
            damage.mark(self.switcher_bounds());
        }
    }
}
