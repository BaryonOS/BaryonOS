//! Two windows beside or above each other, with one line between them.
//!
//! No pair is kept: windows on opposite halves or quarters meet at the same line,
//! however they got there. Moving that line sizes all of them.
use super::size::Place;
use super::*;
use crate::window_size::MIN;

/// The line stays between 30 and 70 percent of the desktop.
const FIFTH: u32 = 5;

impl Scene {
    /// How far the line may move from the middle: left and right, up and down.
    /// Negative when two windows do not fit.
    fn split_limit(&self) -> (i32, i32) {
        let s = self.scale;
        let work = self.work_body();
        let edges = (TITLE_HEIGHT + FRAME_BOTTOM) * s;
        let wide = (self.width / 2) as i32 - ((2 * FRAME_SIDE + MIN.0) * s) as i32;
        let high = ((work.height + edges) / 2) as i32 - (edges + MIN.1 * s) as i32;
        (
            wide.min((self.width / FIFTH) as i32),
            high.min((work.height / FIFTH) as i32),
        )
    }
    /// Whether another window stands at the other side of the line: beside this one,
    /// and above or below it.
    fn meets(&self, index: usize) -> (bool, bool) {
        let Some(Place(x, y)) = self.current_place(index) else {
            return (false, false);
        };
        let others = (0..self.active_count)
            .filter(|&i| i != index && self.visible(i) && !self.retired[i])
            .filter_map(|i| self.current_place(i));
        others.fold((false, false), |(beside, above), Place(ox, oy)| {
            (
                beside || x * ox < 0 && y * oy >= 0,
                above || y * oy < 0 && x * ox >= 0,
            )
        })
    }
    /// The edges of this window that lie on a line it shares.
    pub(super) fn shared_edges(&self, index: usize) -> (i32, i32) {
        let Some(Place(x, y)) = self.current_place(index) else {
            return (0, 0);
        };
        let (beside, above) = self.meets(index);
        (
            if beside { -i32::from(x) } else { 0 },
            if above { -i32::from(y) } else { 0 },
        )
    }
    /// How far the line really moves for this distance.
    pub(super) fn split_step(&self, (dx, dy): (i32, i32)) -> (i32, i32) {
        let now = self.sizes.split;
        let step = |now: i32, by: i32, limit: i32| {
            let limit = limit.max(0);
            (now + by).clamp(-limit, limit) - now
        };
        let limit = self.split_limit();
        (step(now.0, dx, limit.0), step(now.1, dy, limit.1))
    }
    /// Moves the line. Without room for every new picture nothing changes.
    pub(super) fn move_split(&mut self, by: (i32, i32), keyboard: bool) {
        let old = self.sizes.split;
        let (dx, dy) = self.split_step(by);
        self.sizes.split = (old.0 + dx, old.1 + dy);
        // After the ordinary pass a confirmed keyboard jump may still need
        // to wait for the other half to shrink. Only ask for missing sizes.
        if !(self.fill_places(None) || keyboard && self.fill_places(Some(old))) {
            self.sizes.split = old;
            self.fill_places(None);
        }
    }
    /// Asks every window with a place for the size of that place now.
    fn fill_places(&mut self, old: Option<(i32, i32)>) -> bool {
        let mut all = true;
        for index in 0..self.active_count {
            if self.shell.closed[index] || self.retired[index] {
                continue;
            }
            if let Some(place) = self.current_place(index) {
                let body = self.fit_body(self.place_body(place));
                if self.coming_body(index) != body {
                    self.request_body(index, body, Some(place), old);
                    all &= self.coming_body(index) == body;
                }
            }
        }
        all
    }
    /// A window that gets a place alone starts in the middle again.
    pub(super) fn center_split(&mut self, index: usize) {
        let mut others = (0..self.active_count)
            .filter(|&i| i != index && !self.retired[i])
            .filter_map(|i| self.current_place(i));
        let (beside, above) = others
            .try_fold((false, false), |(x, y), place| {
                Some((x || place.0 != 0, y || place.1 != 0))
            })
            .unwrap_or_default();
        if !beside {
            self.sizes.split.0 = 0;
        }
        if !above {
            self.sizes.split.1 = 0;
        }
    }
    fn pairable(&self, index: usize) -> bool {
        self.visible(index)
            && !self.retired[index]
            && self.shell.run[index] == crate::shell::Run::Running
            && resizable(index)
    }

    /// Keep row identity stable even if the foreground order changes.
    pub(super) fn partners(&self, index: usize) -> u8 {
        if !self.pairable(index) {
            return 0;
        }
        (0..self.active_count)
            .filter(|&i| i != index && self.pairable(i))
            .fold(0, |mask, i| mask | (1 << i))
    }

    /// Quick action with the most recent eligible peer.
    pub(super) fn beside(&self, index: usize) -> Result<(usize, bool), &'static str> {
        if !resizable(index) {
            return Err(UI.windows_beside_fixed());
        }
        let partners = self.partners(index);
        let other = self.order[..self.active_count]
            .iter()
            .rev()
            .copied()
            .find(|&i| partners & (1 << i) != 0)
            .ok_or(UI.windows_beside_none())?;
        let above = match self.meets(index) {
            (true, _) => true,
            (_, true) => false,
            _ => self.height > self.width || self.split_limit().0 < 0,
        };
        self.pair_fits(index, other, above)
            .then_some((other, above))
            .ok_or(UI.windows_beside_room())
    }

    pub(super) fn pair_fits(&self, index: usize, other: usize, above: bool) -> bool {
        if index == other || !self.pairable(index) || !self.pairable(other) {
            return false;
        }
        let (wide, high) = self.split_limit();
        let limit = if above { high } else { wide };
        if limit < 0 {
            return false;
        }
        let grown = self.pair_places(index, above).map(|(second, place)| {
            let body = self.fit_body(self.place_body_at(place, (0, 0)));
            (if second { other } else { index }, body)
        });
        self.can_go_back(&grown, true)
    }
    /// The places of this window and of the other one, which has `true`.
    fn pair_places(&self, index: usize, above: bool) -> [(bool, Place); 2] {
        // A window that already is at the right or below stays there.
        let second = match self.current_place(index) {
            Some(Place(x, y)) => x > 0 || x == 0 && y > 0,
            None => false,
        };
        [(false, second), (true, !second)].map(|(other, second)| {
            let side = if second { 1 } else { -1 };
            (
                other,
                if above {
                    Place(0, side)
                } else {
                    Place(side, 0)
                },
            )
        })
    }
    /// Apply a pair checked by pair_fits in this menu turn, or roll back both requests.
    pub(super) fn show_beside(
        &mut self,
        index: usize,
        other: usize,
        above: bool,
    ) -> Result<bool, Invalid> {
        // Both focus calls use this same order and counter. A resize must
        // not begin if either call could fail after the split is cleared.
        let pair = [index, other];
        let changes = 1 + u64::from(self.focused != other);
        if self.switches.checked_add(changes).is_none()
            || !pair
                .iter()
                .all(|i| self.order[..self.active_count].contains(i))
        {
            return Ok(false);
        }
        let before = pair.map(|i| (self.coming_body(i), self.current_place(i)));
        let places = self.pair_places(index, above);
        let split = core::mem::take(&mut self.sizes.split);
        let mut all = true;
        for (i, (_, place)) in pair.into_iter().zip(places) {
            let body = self.fit_body(self.place_body(place));
            self.want_body(i, body, Some(place));
            all &= self.coming_body(i) == body;
        }
        if !all {
            self.sizes.split = split;
            for (i, (body, place)) in pair.into_iter().zip(before) {
                self.want_body(i, body, place);
            }
            return Ok(false);
        }
        self.focus(other)?;
        // It can come from behind a third window without another frame or focus.
        self.sizes.raised = Some(other);
        self.focus(index)?;
        Ok(true)
    }
}
