//! Window sizes: halves, quarters, the whole desktop, and dragging an edge.
//!
//! Only an outline follows the pointer. The app gets its new size once, on release
//! (see `window_size`), and the window changes when the app has drawn all of it.
//! `beside` moves the line that two windows share.
use super::*;
use crate::shell::Run;
use crate::window_size::{request, MIN};
use nieuw_os_input_core::wire::TEXT_STEPS;
use nieuw_os_surface_protocol::RESIZE_EPOCH;

/// How far outside the frame an edge can still be taken. Inside it is as thick as the
/// frame, so the app keeps every pixel of its own.
const GRIP: u32 = 4;
/// The part of an edge that belongs to the corner.
const CORNER: u32 = 16;

/// A half, a quarter or all of the desktop: -1 is the left or top half, 1 the right
/// or bottom half and 0 both.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Place(pub(super) i8, pub(super) i8);
#[derive(Clone, Copy)]
struct Wanted {
    growth: Option<Grown>,
    body: Rect,
    /// Its part of the backing store; `None` waits for room.
    offset: Option<usize>,
    place: Option<Place>,
    /// Where the window was when it was asked.
    from: (i32, i32),
    sent: bool,
    /// Divider expansion waiting for a smaller peer frame, with the old split for refusal.
    after: Option<(usize, (i32, i32))>,
    /// Peer and its expected body before this half of a swap.
    swap: Option<(usize, Rect, u64)>,
    /// The app draws in the later epoch; the window still shows the old one.
    bound: bool,
}
#[derive(Clone, Copy)]
struct Sizing {
    index: usize,
    /// Which edges move: -1 left or top, 1 right or bottom.
    edge: (i32, i32),
    from: (i32, i32),
    origin: Rect,
    body: Rect,
    keyboard: bool,
    /// The edge is the line between windows, so all of them change.
    shared: bool,
    reset_divider: bool,
}
#[derive(Default)]
pub(super) struct Sizes {
    wanted: [Option<Wanted>; WINDOWS],
    /// Asked while the app already draws another size: the last one follows.
    next: [Option<(Rect, Option<Place>)>; WINDOWS],
    place: [Option<Place>; WINDOWS],
    before_full: [Option<Place>; WINDOWS],
    /// How far the line between two places is from the middle: right and down.
    pub(super) split: (i32, i32),
    /// A window that came forward and has to be drawn again.
    pub(super) raised: Option<usize>,
    /// The body from before the window got a place.
    normal: [Rect; WINDOWS],
    sizing: Option<Sizing>,
    lifted: [Option<Lifted>; WINDOWS],
    /// Where a window was when its app ended.
    last: [Option<(Rect, Option<Place>)>; WINDOWS],
    /// Init refused a size at this time; a way back is asked again after the next input.
    refused: Option<Option<u64>>,
    refused_growth: [Option<(Option<u64>, u16)>; WINDOWS],
    grown: [Option<Grown>; WINDOWS],
}
/// A window that changed size with the text.
#[derive(Clone, Copy)]
struct Grown {
    percent: u16,
    reached: u16,
    /// The text size and the body from before, and what the text made of it. As long as
    /// the person leaves that alone, a way back is exact.
    from: (u16, Rect),
    to: Rect,
}
/// A window that makes room for the on-screen keyboard.
#[derive(Clone, Copy)]
struct Lifted {
    body: Rect,
    /// It goes back to this place, or else to `Sizes::normal`.
    place: Option<Place>,
    /// The board is open for it now.
    up: bool,
}
impl Sizing {
    /// How far the edges are from where they were.
    fn moved(&self) -> (i32, i32) {
        let (now, from) = (self.body, self.origin);
        (
            now.x - from.x + i32::from(self.edge.0 > 0) * (now.width as i32 - from.width as i32),
            now.y - from.y + i32::from(self.edge.1 > 0) * (now.height as i32 - from.height as i32),
        )
    }
}
const fn area(body: Rect) -> usize {
    body.width as usize * body.height as usize
}
impl Place {
    /// The place after an arrow key; `None` is the size from before.
    fn after(now: Option<Self>, key: PhysicalKey) -> Option<Self> {
        let Self(x, y) = now.unwrap_or(Self(0, 0));
        match (key, x) {
            (PhysicalKey::Left, _) => Some(Self(-1, y)),
            (PhysicalKey::Right, _) => Some(Self(1, y)),
            (PhysicalKey::Up, 0) => Some(Self(0, 0)),
            (PhysicalKey::Up, _) if y < 0 => Some(Self(0, 0)),
            (PhysicalKey::Up, _) => Some(Self(x, y - 1)),
            (_, 0) => None,
            _ if y > 0 => None,
            _ => Some(Self(x, y + 1)),
        }
    }
}
impl Scene {
    /// The body of a window that fills the desktop between the header and the dock.
    pub(super) fn work_body(&self) -> Rect {
        let s = self.scale;
        let y = self.header().height + (TITLE_HEIGHT + 8) * s;
        Rect::new(
            (FRAME_SIDE * s) as i32,
            y as i32,
            self.width - 2 * FRAME_SIDE * s,
            (self.dock().y as u32).saturating_sub(FRAME_BOTTOM * s + y),
        )
    }
    pub(super) fn place_body(&self, place: Place) -> Rect {
        self.place_body_at(place, self.sizes.split)
    }
    /// The same with the shared line this far from the middle.
    pub(super) fn place_body_at(&self, Place(x, y): Place, split: (i32, i32)) -> Rect {
        let s = self.scale;
        let mut body = self.work_body();
        // Both frames use the same divider. The second keeps any odd pixel.
        let divide = |start: &mut i32, length: &mut u32, edges: u32, side: i8, offset: i32| {
            let first = ((*length + edges) / 2).saturating_add_signed(offset);
            if side > 0 {
                *start += first as i32;
                *length -= first;
            } else if side < 0 {
                *length = first - edges;
            }
        };
        divide(&mut body.x, &mut body.width, 2 * FRAME_SIDE * s, x, split.0);
        divide(
            &mut body.y,
            &mut body.height,
            (TITLE_HEIGHT + FRAME_BOTTOM) * s,
            y,
            split.1,
        );
        body
    }
    /// Within the limits of an app and on the desktop.
    pub(super) fn fit_body(&self, body: Rect) -> Rect {
        let work = self.work_body();
        let width = body.width.max(MIN.0 * self.scale).min(work.width);
        let height = body.height.max(MIN.1 * self.scale).min(work.height);
        Rect::new(
            body.x.clamp(work.x, work.x + (work.width - width) as i32),
            body.y.clamp(work.y, work.y + (work.height - height) as i32),
            width,
            height,
        )
    }
    /// The parts of the backing store that are in use: owner, start and length. The
    /// owner is a window, a window's next size from `WINDOWS` on, or last the Frost.
    fn regions(&self) -> impl Iterator<Item = (usize, usize, usize)> + '_ {
        let windows = (0..self.active_count)
            .filter(|&i| self.holds_pixels(i))
            .map(|i| (i, self.windows[i].offset, area(self.windows[i].body)));
        let wanted = self.sizes.wanted.iter().enumerate();
        let wanted = wanted
            .filter_map(|(i, w)| w.and_then(|w| Some((WINDOWS + i, w.offset?, area(w.body)))));
        let frost = (
            2 * WINDOWS,
            self.frost_offset,
            frost_len(self.width, self.scale),
        );
        windows.chain(wanted).chain([frost])
    }
    /// The lowest free part of the backing store for `len` pixels.
    fn free_backing(&self, index: usize, len: usize) -> Option<usize> {
        let used = || self.regions().filter(move |r| r.0 != WINDOWS + index);
        used()
            .map(|(_, at, size)| at + size)
            .chain([0])
            .filter(|&at| {
                at + len <= MAX_PIXELS
                    && used().all(|(_, other, size)| at + len <= other || other + size <= at)
            })
            .min()
    }
    /// Closes the gaps in the backing store, so that free room is one piece. It costs
    /// nothing while there are none.
    pub fn compact(&mut self, backing: &mut [u32]) {
        let mut to = 0;
        while let Some((owner, at, len)) = self
            .regions()
            .filter(|r| r.1 >= to && r.2 != 0)
            .min_by_key(|r| r.1)
        {
            if at != to {
                backing.copy_within(at..at + len, to);
                if owner < WINDOWS {
                    self.windows[owner].offset = to;
                } else if let Some(Some(wanted)) = self.sizes.wanted.get_mut(owner - WINDOWS) {
                    wanted.offset = Some(to);
                } else {
                    self.frost_offset = to;
                }
            }
            to += len;
        }
    }
    fn default_body(&self, index: usize) -> Rect {
        let s = self.scale;
        let (x, y, w, h) = window_definition(index, self.width / s, self.height / s);
        Rect::new((x * s) as i32, (y * s) as i32, w * s, h * s)
    }
    /// Whether every window can still go back to its own size after these have
    /// grown. The old picture stays in the store until the new one is whole.
    pub(super) fn can_go_back(&self, grown: &[(usize, Rect)], placed: bool) -> bool {
        let (pixels, exchange) = self.backing_needed(grown, placed);
        pixels + exchange <= MAX_PIXELS
    }
    fn backing_needed(&self, grown: &[(usize, Rect)], placed: bool) -> (usize, usize) {
        // Reserving a restart and undoing a failed start exchange one window,
        // just like resizing it. Pair placement and text planning stay conservative.
        let single_resize = grown.len() == 1;
        let (mut total, mut back) = (frost_len(self.width, self.scale), 0);
        for i in (0..self.active_count).filter(|&i| {
            // A window that is about to open again has no pixels yet.
            grown.iter().any(|g| g.0 == i) || self.holds_pixels(i)
        }) {
            // The first frame of a restarting app is at its default size. Until
            // restore_size queues its remembered size, protect that pending
            // change from competing resizes. Text growth reserves it separately.
            let restarting = if !grown.is_empty() && self.is_starting(i) {
                self.sizes.last[i]
            } else {
                None
            };
            let next = self.sizes.wanted[i]
                .map_or(0, |w| area(w.body))
                .max(restarting.map_or(0, |(body, _)| area(body)));
            let mine = grown.iter().find(|g| g.0 == i);
            total += mine
                .map_or(next, |g| area(g.1))
                .max(area(self.windows[i].body));
            if resizable(i) {
                // The larger of the live and proposed pictures is already in total.
                // For a single resize, a default picture that is already live needs
                // no second copy. If it is either end of this change, the smaller
                // picture is the exchange space in both directions. Never count a
                // pending or temporary picture as a settled default.
                let default = self.default_body(i);
                let old = self.windows[i].body;
                let same_size = |r: Rect| (r.width, r.height) == (default.width, default.height);
                let settled_default = same_size(old)
                    && self.sizes.wanted[i].is_none()
                    && self.sizes.next[i].is_none()
                    && self.sizes.lifted[i].is_none()
                    && self.sizes.last[i].is_none()
                    && self.sizes.grown[i].is_none();
                // When returning (including from above the keyboard), the
                // default is the requested picture itself, not another copy.
                let reuse =
                    single_resize && (settled_default || mine.is_some_and(|g| same_size(g.1)));
                let reserve = |r| {
                    if reuse && same_size(r) {
                        mine.map_or(0, |g| area(g.1).min(area(old)))
                    } else {
                        area(r)
                    }
                };
                back = back.max(reserve(default));
                // A window that leaves its place gets its own size now.
                if mine.map_or(self.current_place(i).is_some(), |_| placed)
                    || matches!(restarting, Some((_, Some(_))))
                {
                    back = back.max(reserve(self.sizes.normal[i]));
                }
                if self.current_place(i).is_none() && mine.is_some() && placed {
                    back = back.max(reserve(self.coming_body(i)));
                }
            }
        }
        (total, back)
    }
    /// Asks for another size. A change can wait for room or an earlier request.
    pub(super) fn want_body(&mut self, index: usize, body: Rect, place: Option<Place>) -> bool {
        self.request_body(index, body, place, None)
    }
    pub(super) fn request_body(
        &mut self,
        index: usize,
        body: Rect,
        place: Option<Place>,
        old_split: Option<(i32, i32)>,
    ) -> bool {
        if index >= self.active_count || self.retired[index] || !resizable(index) {
            return false;
        }
        let body = self.fit_body(body);
        if body.width < MIN.0 * self.scale || body.height < MIN.1 * self.scale {
            return false;
        }
        let old = self.windows[index].body;
        let running = self.sizes.wanted[index];
        if place.is_some() && self.current_place(index).is_none() {
            let now = self.coming_body(index);
            // Above the board `normal` already is the size from before.
            if self.sizes.lifted[index].is_none_or(|l| l.body != now) {
                self.sizes.normal[index] = now;
            }
        }
        if running.is_some_and(|w| w.bound) {
            self.sizes.next[index] = Some((body, place));
            return false;
        }
        let sent = running.is_some_and(|w| w.sent);
        if !sent && (old.width, old.height) == (body.width, body.height) {
            self.sizes.wanted[index] = None;
            self.windows[index].body = body;
            self.sizes.place[index] = place;
            return true;
        }
        // Leaving the default size can need new exchange space even when
        // shrinking. Reject a request that could never get a second picture.
        let default = self.default_body(index);
        let mut after = None;
        if area(body) > area(old) || (old.width, old.height) == (default.width, default.height) {
            let (pixels, exchange) = self.backing_needed(&[(index, body)], place.is_some());
            if pixels + exchange > MAX_PIXELS {
                // A large divider move can require the smaller frame to finish first.
                // Keep both live pictures. Recheck actual capacity before dispatch.
                let Some(split) = old_split else {
                    return false;
                };
                if running.is_some() || place != self.sizes.place[index] || area(body) <= area(old)
                {
                    return false;
                }
                let Some(peer) = (0..self.active_count).find(|&i| {
                    let Some(w) = self.sizes.wanted[i] else {
                        return false;
                    };
                    !w.sent
                        && w.place == self.sizes.place[i]
                        && w.place
                            .is_some_and(|p| self.fit_body(self.place_body(p)) == w.body)
                        && self.holds_pixels(i)
                        && !self.is_starting(i)
                        && pixels + exchange
                            <= MAX_PIXELS + area(self.windows[i].body).saturating_sub(area(w.body))
                }) else {
                    return false;
                };
                after = Some((peer, split));
            }
        }
        let offset = if after.is_some() {
            None
        } else {
            self.free_backing(index, area(body))
        };
        if sent && offset.is_none() {
            return false;
        }
        self.sizes.wanted[index] = Some(Wanted {
            // A placement may replace a text resize before the app binds it.
            growth: running.and_then(|wanted| wanted.growth),
            body,
            offset,
            place,
            from: (old.x, old.y),
            sent,
            after,
            swap: None,
            bound: false,
        });
        !sent
    }
    fn place_window(&mut self, index: usize, place: Option<Place>) {
        if let Some(place) = place {
            let previous = self.current_place(index);
            if place == Place(0, 0) {
                if previous != Some(place) {
                    self.sizes.before_full[index] = previous;
                }
            } else if previous != Some(Place(0, 0)) || self.sizes.before_full[index] != Some(place)
            {
                self.center_split(index);
            }
            self.want_body(index, self.place_body(place), Some(place));
        } else if self.current_place(index).is_some() {
            self.want_body(index, self.sizes.normal[index], None);
        }
    }
    pub(super) fn current_place(&self, index: usize) -> Option<Place> {
        let wanted = self.sizes.wanted[index].map(|w| w.place);
        let next = self.sizes.next[index].map(|n| n.1);
        next.or(wanted).unwrap_or(self.sizes.place[index])
    }
    /// The body that the window has, or gets when its app is ready.
    pub fn coming_body(&self, index: usize) -> Rect {
        let next = self.sizes.next[index].map(|n| n.0);
        next.or(self.sizes.wanted[index].map(|w| w.body))
            .unwrap_or(self.windows[index].body)
    }
    fn lifted_back(&self, index: usize, lifted: Lifted) -> Rect {
        lifted.place.map_or(self.sizes.normal[index], |place| {
            self.fit_body(self.place_body(place))
        })
    }
    /// The window that the on-screen keyboard types into stays above the board. Every
    /// other one goes back, and asks again until it is back, unless the person moved or
    /// sized it.
    /// shortcut: an app with one size only moves up, so the board can cover its lower
    /// part; it follows when that app can change its size.
    pub(super) fn keep_above(&mut self, board: Option<(usize, Rect)>, damage: &mut Damage) {
        for index in 0..self.active_count {
            let Some(lifted) = self.sizes.lifted[index] else {
                continue;
            };
            let up = board.is_some_and(|b| b.0 == index);
            if up && lifted.up {
                continue;
            }
            let back = self.lifted_back(index, lifted);
            let coming = self.coming_body(index);
            let body = self.windows[index].body;
            let settled = self.sizes.wanted[index].is_none() && self.sizes.next[index].is_none();
            if self.shell.closed[index]
                || coming != lifted.body && coming != back
                || !up && settled && body == back
            {
                self.sizes.lifted[index] = None;
                continue;
            }
            self.sizes.lifted[index] = Some(Lifted {
                up: false,
                ..lifted
            });
            if up || coming == back || self.sizes.refused == Some(self.last_activity) {
                continue;
            }
            if self.retired[index] || !resizable(index) {
                self.windows[index].body.x = back.x;
                self.windows[index].body.y = back.y;
                self.sizes.lifted[index] = None;
            } else {
                self.want_body(index, back, lifted.place);
            }
            if self.windows[index].body != body {
                damage.mark(Rect::new(0, 0, self.width, self.height));
            }
        }
        let Some((index, board)) = board else {
            return;
        };
        let lifted = self.sizes.lifted[index].unwrap_or_else(|| {
            let place = self.current_place(index);
            if place.is_none() {
                self.sizes.normal[index] = self.coming_body(index);
            }
            Lifted {
                body: Rect::default(),
                place,
                up: false,
            }
        });
        if lifted.up {
            return;
        }
        let back = self.lifted_back(index, lifted);
        let bottom = board.y - (FRAME_BOTTOM * self.scale) as i32;
        let covered = back.y + back.height as i32 - bottom;
        let mut body = back;
        if covered > 0 {
            body.y = (back.y - covered).max(self.work_body().y);
            if resizable(index) {
                body.height = back.height.min((bottom - body.y).max(0) as u32);
                body = self.fit_body(body);
                self.want_body(index, body, None);
            } else if !self.retired[index] {
                self.windows[index].body = body;
            }
        }
        self.sizes.lifted[index] = Some(Lifted {
            body,
            up: true,
            ..lifted
        });
        damage.mark(Rect::new(0, 0, self.width, self.height));
    }
    /// Super with F11 or an arrow key: a half, a quarter, all of the desktop or back.
    pub(super) fn place_key(&mut self, key: PhysicalKey) {
        let index = self.focused;
        if self.visible(index) {
            if key == PhysicalKey::F11 {
                self.toggle_full(index);
            } else {
                self.place_window(index, Place::after(self.current_place(index), key));
            }
        }
    }
    /// A double press on a title: all of the desktop, or the size from before.
    pub(super) fn toggle_full(&mut self, index: usize) {
        let full = Some(Place(0, 0));
        let place = if self.current_place(index) == full {
            self.sizes.before_full[index]
        } else {
            full
        };
        self.place_window(index, place);
    }
    /// Whether the window on screen fills the desktop.
    pub(super) fn is_full(&self, index: usize) -> bool {
        self.sizes.place[index] == Some(Place(0, 0))
    }
    /// The first size and place. A window that keeps its size gets at least the place.
    pub(super) fn restore_body(&mut self, index: usize) {
        let body = self.default_body(index);
        if !self.want_body(index, body, None) {
            self.windows[index].body.x = body.x;
            self.windows[index].body.y = body.y;
        }
    }
    /// A window that is dragged to an edge of the screen gets that half, all of the
    /// desktop at the top, or a quarter in a corner.
    pub(super) fn drop_window(&mut self, index: usize) {
        let near = (GRIP * self.scale) as i32;
        let (x, y) = (self.pointer.0 as i32, self.pointer.1 as i32);
        let side =
            |at: i32, size: u32| i8::from(at >= size as i32 - 1 - near) - i8::from(at <= near);
        let quarter = self.height / 4;
        let place = match side(x, self.width) {
            0 if y <= near => Place(0, 0),
            0 => return,
            x if (y as u32) < quarter => Place(x, -1),
            x if y as u32 >= self.height - quarter => Place(x, 1),
            x => Place(x, 0),
        };
        self.place_window(index, Some(place));
    }
    /// A window that is dragged out of its place gets its own size back. `false`
    /// until the pointer has really moved, so that a press on a title moves nothing.
    pub(super) fn drag_out(&mut self, index: usize, x: i32, y: i32) -> bool {
        let far = (8 * self.scale) as i32;
        let body = self.windows[index].body;
        if self.current_place(index).is_some() {
            if (x - body.x).abs() < far && (y - body.y).abs() < far {
                return false;
            }
            self.place_window(index, None);
        }
        true
    }

    /// Only settled, live halves can exchange places. Never guess which of
    /// several overlapping windows the user meant.
    pub(super) fn swap_peer(&self, index: usize) -> Option<usize> {
        let ready = |i: usize| {
            self.visible(i)
                && self.show_resize_grip(i)
                && self.shell.run[i] == Run::Running
                && self.sizes.wanted[i].is_none()
                && self.sizes.next[i].is_none()
                && self.sizes.lifted[i].is_none()
                && self.sizes.place[i].is_some_and(|p| self.windows[i].body == self.place_body(p))
        };
        let Place(x, y) = self.sizes.place[index]?;
        if (x == 0) == (y == 0) || !ready(index) {
            return None;
        }
        let mut peers = (0..self.active_count)
            .filter(|&i| self.visible(i) && self.current_place(i) == Some(Place(-x, -y)));
        let peer = peers.next()?;
        (peers.next().is_none() && ready(peer)).then_some(peer)
    }

    pub(super) fn swap_places(&mut self, index: usize, peer: usize) {
        if self.swap_peer(index) != Some(peer) {
            return;
        }
        let (a, b) = (self.windows[index].body, self.windows[peer].body);
        if area(a) == area(b) {
            self.windows[index].body = b;
            self.windows[peer].body = a;
            self.sizes.place.swap(index, peer);
            return;
        }
        // Keep both apps on their own side until the smaller picture has
        // arrived. Only the second confirmation exchanges the two positions.
        let (small, large) = if area(a) < area(b) {
            (index, peer)
        } else {
            (peer, index)
        };
        let target = self.windows[large].body;
        let old = self.windows[small].body;
        let shrink = Rect {
            width: old.width,
            height: old.height,
            ..target
        };
        if self.want_body(large, shrink, self.sizes.place[large]) {
            if let Some(first) = &mut self.sizes.wanted[large] {
                first.swap = Some((small, old, self.windows[small].geometry.epoch));
            }
        }
    }

    /// The first frame shrinks in place. The other app can grow only once
    /// that frame is complete and the original pair is still present.
    fn finish_swap(
        &mut self,
        index: usize,
        old: Rect,
        previous_place: Option<Place>,
        wanted: Wanted,
        damage: &mut Damage,
    ) {
        let Some((peer, original, epoch)) = wanted.swap else {
            return;
        };
        let same = self.windows[peer].body == original
            && self.windows[peer].geometry.epoch == epoch
            && !self.retired[peer]
            && self.shell.run[peer] == Run::Running;
        if area(wanted.body) < area(old) {
            if same
                && self.sizes.wanted[peer].is_none()
                && self.sizes.next[peer].is_none()
                && self.visible(index)
                && self.visible(peer)
                && self.sizes.next[index].is_none()
                && self.sizes.place[peer].is_some_and(|p| self.place_body(p) == original)
                && wanted.place.is_some_and(|p| self.place_body(p) == old)
                && self.want_body(peer, old, wanted.place)
            {
                if let Some(second) = &mut self.sizes.wanted[peer] {
                    second.swap = Some((index, wanted.body, self.windows[index].geometry.epoch));
                }
            } else if self.sizes.next[index].is_none() {
                self.want_body(index, old, wanted.place);
            }
        } else if same && self.sizes.place[peer] == wanted.place {
            damage.mark(self.paint_bounds(peer));
            // A later resize may still be refused. Keep the completed swap
            // underneath it and distinguish this move from a title drag.
            if let Some(next) = &mut self.sizes.wanted[peer] {
                if next.from == (original.x, original.y) {
                    next.from = (old.x, old.y);
                }
            }
            self.windows[peer].body = old;
            self.sizes.place[peer] = previous_place;
            damage.mark(self.paint_bounds(peer));
        }
    }

    /// The next request for init, once per change. `whole` is whether the app has
    /// drawn all of its window, so that a complete picture stays on screen. A change
    /// without room waits until another one is finished.
    pub fn take_size_request(&mut self, whole: impl Fn(usize) -> bool) -> Option<[u8; 6]> {
        (0..self.active_count).find_map(|i| {
            let wanted = self.sizes.wanted[i].filter(|w| !w.sent && whole(i))?;
            if let Some((peer, _)) = wanted.after {
                if self.sizes.wanted[peer].is_some() {
                    return None;
                }
                if !self.sizes.place[peer]
                    .is_some_and(|p| self.fit_body(self.place_body(p)) == self.windows[peer].body)
                    || !self.can_go_back(&[(i, wanted.body)], true)
                {
                    self.sizes.wanted[i] = None;
                    return None;
                }
            }
            let offset = wanted
                .offset
                .or_else(|| self.free_backing(i, area(wanted.body)))?;
            self.sizes.wanted[i] = Some(Wanted {
                offset: Some(offset),
                sent: true,
                ..wanted
            });
            Some(request(i, wanted.body.width, wanted.body.height))
        })
    }
    /// Init did not ask the app: the window keeps its size.
    pub fn refuse_size(&mut self, index: usize) {
        let Some(refused) = self
            .sizes
            .wanted
            .get_mut(index)
            .and_then(|w| w.take_if(|r| r.sent && !r.bound))
        else {
            return;
        };
        if let Some(growth) = refused.growth {
            self.sizes.refused_growth[index] = Some((self.last_activity, growth.percent));
        }
        self.sizes.refused = Some(self.last_activity);
        if let Some((peer, body, epoch)) = refused.swap {
            if self.windows[peer].geometry.epoch == epoch
                && self.windows[peer].body == body
                && self.sizes.place[peer] == refused.place
                && self.sizes.wanted[peer].is_none()
                && !self.retired[peer]
                && refused
                    .place
                    .is_some_and(|p| self.place_body(p) == refused.body)
            {
                self.want_body(peer, refused.body, refused.place);
            }
        }
        if let Some((peer, split)) = refused.after {
            // The peer has already shrunk. Undo only this move, never a later layout.
            if let Some(place) = self.sizes.place[peer].filter(|&p| {
                self.sizes.wanted[peer].is_none()
                    && self.windows[peer].body == self.fit_body(self.place_body(p))
                    && refused
                        .place
                        .is_some_and(|q| self.fit_body(self.place_body(q)) == refused.body)
            }) {
                self.sizes.split = split;
                self.want_body(peer, self.place_body(place), Some(place));
            }
        }
        for pending in &mut self.sizes.wanted {
            if let Some((_, split)) = pending.and_then(|w| w.after).filter(|a| a.0 == index) {
                *pending = None;
                self.sizes.split = split;
            }
        }
    }
    /// The first request of the app in the epoch of its new size. From here the old
    /// epoch is refused.
    pub fn bind_size(&mut self, index: usize, epoch: u64) -> Option<Geometry> {
        let wanted = self.sizes.wanted.get_mut(index)?.as_mut()?;
        let geometry = &mut self.windows[index].geometry;
        if !wanted.sent || wanted.bound || geometry.epoch.checked_add(RESIZE_EPOCH) != Some(epoch) {
            return None;
        }
        wanted.bound = true;
        geometry.epoch = epoch;
        geometry.assigned.width = wanted.body.width as u16;
        geometry.assigned.height = wanted.body.height as u16;
        Some(*geometry)
    }
    /// Whether the app draws a size that is not on screen yet.
    pub fn size_is_bound(&self, index: usize) -> bool {
        self.sizes.wanted[index].is_some_and(|w| w.bound)
    }
    /// The frame that counts as drawn for a sign-in. While an app draws another size,
    /// its last whole picture still shows. An app that was opened again and draws nothing
    /// must not keep the person out: its window is empty until then.
    pub fn shown_frame(&self, index: usize, completed: Option<u64>) -> Option<u64> {
        if self.size_is_bound(index) || self.reopened.get(index) == Some(&true) {
            Some(1)
        } else {
            completed
        }
    }
    fn growth_origin(&self, index: usize, now: Rect) -> (u16, Rect) {
        match self.sizes.grown[index] {
            Some(grown) if grown.to == now => grown.from,
            // Moving a window keeps its original size, even if growth hit a screen edge.
            Some(g) if g.to.width == now.width && g.to.height == now.height => {
                let (percent, body) = g.from;
                (percent, Rect::new(now.x, now.y, body.width, body.height))
            }
            grown => (grown.map_or(100, |g| g.percent), now),
        }
    }

    // Calculator and Sheets both fit 320 × 183 logical pixels. Plan the same
    // double-text body whether the app is running or still has to open.
    fn compact_body(&self, index: usize, (base, body): (u16, Rect), percent: u16) -> Option<Rect> {
        if percent != 200 || base != 100 || self.active_count <= 3 || !matches!(index, 1 | 3) {
            return None;
        }
        let default = self.default_body(index);
        ((body.width, body.height) == (default.width, default.height)).then(|| {
            self.fit_body(Rect {
                width: default.width * 2,
                height: 366 * self.scale,
                ..body
            })
        })
    }

    /// A window takes the size of the text along, as far as the desktop and the backing
    /// store have room; with less room it takes a smaller step. One in a half or a
    /// quarter stays there.
    pub(super) fn grow_with_text(&mut self, damage: &mut Damage) {
        let percent = self.shell.text_percent();
        // Plan from the original sizes so intermediate steps cannot consume the
        // space needed by an earlier window. Actual resizes still wait for free pixels.
        let mut origins = [None; WINDOWS];
        let mut reclaimed = 0;
        // Files (slot zero) reflows documents within the existing file browser.
        for index in 1..self.active_count {
            // A refusal lasts until new input or a different text setting.
            if self.sizes.refused_growth[index] != Some((self.last_activity, percent)) {
                self.sizes.refused_growth[index] = None;
            }
            let grown = self.sizes.grown[index];
            let now = self.windows[index].body;
            // One that got less room asks again, unless the person changed its size.
            if grown.map_or(percent == 100, |g| {
                g.percent == percent
                    && (g.reached == percent
                        || g.to.width != now.width
                        || g.to.height != now.height)
            }) || self.shell.closed[index]
                || !self.holds_pixels(index)
                || !resizable(index)
                || self.retired[index]
                || self.sizes.lifted[index].is_some()
                || self.sizes.wanted[index].is_some()
            {
                continue;
            }
            let from = self.growth_origin(index, now);
            if self.current_place(index).is_some() {
                continue;
            }
            reclaimed += area(now).saturating_sub(area(from.1));
            origins[index] = Some(from);
        }
        if origins.iter().all(Option::is_none) {
            return;
        }
        let (pixels, mut exchange) = self.backing_needed(&[], false);
        let mut needed = pixels - reclaimed;
        // Automatic growth must not take the room needed to reopen an app.
        // Explicit resizes can still use the pixels of a closed window.
        for index in 0..self.active_count {
            // Keep the reservation through the first frame at a remembered intermediate size.
            if let Some(growth) = self.sizes.wanted[index].and_then(|w| w.growth) {
                if let Some(target) = self.compact_body(index, growth.from, percent) {
                    let held = area(self.windows[index].body).max(area(growth.to));
                    needed += area(target).saturating_sub(held);
                }
            }
            let Some((body, _)) = self.sizes.last[index] else {
                continue;
            };
            if crate::apps::opens_again(index, self.active_count) {
                // Starting already counts the default body, but the first frame
                // still has to give way to the remembered one.
                let held = if self.holds_pixels(index) {
                    area(self.windows[index].body)
                } else {
                    0
                };
                let start = area(self.default_body(index));
                let mut reserve = area(body).max(start);
                let from = self.growth_origin(index, body);
                if let Some(target) = self.compact_body(index, from, percent) {
                    reserve = reserve.max(area(target));
                }
                needed += reserve.saturating_sub(held);
                // Reopening may raise the shared exchange buffer above the
                // largest one needed by windows that are still open.
                if resizable(index) {
                    exchange = exchange.max(start);
                }
            }
        }
        needed += exchange;
        for (index, origin) in origins.into_iter().enumerate() {
            let Some(from) = origin else { continue };
            let now = self.windows[index].body;
            needed -= area(now).min(area(from.1));
            let to = |percent: u16| {
                let size = |length: u32| length * u32::from(percent) / u32::from(from.0);
                if let Some(body) = self.compact_body(index, from, percent) {
                    return body;
                }
                self.fit_body(Rect {
                    width: size(from.1.width),
                    height: size(from.1.height),
                    ..from.1
                })
            };
            // Compaction can close gaps, but the live picture stays until the new one is ready.
            let occupied: usize = self.regions().map(|(_, _, len)| len).sum();
            let steps = TEXT_STEPS.map(to).into_iter().zip(TEXT_STEPS).rev();
            let (to, reached) = steps
                .filter(|step| step.1 <= percent)
                .find(|(body, _)| {
                    needed + area(*body) <= MAX_PIXELS
                        && ((body.width, body.height) == (now.width, now.height)
                            || occupied + area(*body) <= MAX_PIXELS)
                })
                .unwrap_or((now, 0));
            // Reserve the planned step even if it must wait for later windows to shrink.
            // Otherwise those windows keep the space and the first one can never grow.
            needed += area(to);
            if self.sizes.refused_growth[index].is_some() {
                continue;
            }
            if to != now && !self.want_body(index, to, None) {
                continue;
            }
            let grown = self.sizes.grown[index];
            let growth = Some(Grown {
                percent,
                reached,
                from,
                to,
            });
            if let Some(wanted) = &mut self.sizes.wanted[index] {
                wanted.growth = growth;
            } else {
                self.sizes.grown[index] = growth;
            }
            if to != now || grown.is_none_or(|g| g.percent != percent) {
                damage.mark(Rect::new(0, 0, self.width, self.height));
            }
        }
    }
    /// Where the pixels of the app go: its size and its part of the backing store.
    pub(super) fn target(&self, index: usize) -> (Rect, usize) {
        self.sizes.wanted[index]
            .filter(|w| w.bound)
            .and_then(|w| Some((w.body, w.offset?)))
            .unwrap_or((self.windows[index].body, self.windows[index].offset))
    }
    /// The app has drawn all of its new size: show it.
    pub fn finish_size(&mut self, index: usize, damage: &mut Damage) {
        let Some(wanted) = self.sizes.wanted[index].take_if(|w| w.bound) else {
            return;
        };
        damage.mark(self.paint_bounds(index));
        let old = self.windows[index].body;
        if wanted.growth.is_some() {
            self.sizes.grown[index] = wanted.growth;
        }
        let previous_place = self.sizes.place[index];
        self.sizes.place[index] = wanted.place;
        self.windows[index].offset = wanted.offset.unwrap_or(self.windows[index].offset);
        self.windows[index].body = wanted.body;
        if (old.x, old.y) != wanted.from {
            // The person moved it meanwhile: it stays there.
            self.sizes.place[index] = None;
            self.windows[index].body = self.fit_body(Rect {
                x: old.x,
                y: old.y,
                ..wanted.body
            });
        }
        if let Some((_, dx, dy)) = self.drag.filter(|d| d.0 == index) {
            // Keep the title under the pointer that drags it.
            let dx = dx.min(wanted.body.width as i32 / 2);
            self.drag = Some((index, dx, dy));
            let body = Rect {
                x: self.pointer.0 as i32 - dx,
                y: self.pointer.1 as i32 - dy,
                ..wanted.body
            };
            self.windows[index].body = self.fit_body(body);
        }
        if self.windows[index].body == wanted.body && (old.x, old.y) == wanted.from {
            self.finish_swap(index, old, previous_place, wanted, damage);
        }
        if let Some((body, place)) = self.sizes.next[index].take() {
            self.want_body(index, body, place);
        }
        damage.mark(self.paint_bounds(index));
    }
    /// A closed window has no pixels, unless its app is starting again.
    fn holds_pixels(&self, index: usize) -> bool {
        !self.shell.closed[index] || self.shell.run[index] == Run::Starting
    }
    /// Keep the place of a window whose app ends, without what the board did to it.
    pub(super) fn remember_size(&mut self, index: usize) {
        if self.sizes.last[index].is_none() {
            let now = (self.coming_body(index), self.current_place(index));
            let lifted = self.sizes.lifted[index].take();
            let last = lifted.map_or(now, |l| (self.lifted_back(index, l), l.place));
            // The remembered target can include a resize that has not finished drawing.
            if let Some(growth) = self.sizes.wanted[index].and_then(|w| w.growth) {
                self.sizes.grown[index] = Some(growth);
            }
            self.sizes.last[index] = Some(last);
        }
    }
    /// A stopped window that is moved comes back at its new place.
    pub(super) fn keep_move(&mut self, index: usize) {
        let body = self.windows[index].body;
        if let Some((last, place)) = &mut self.sizes.last[index] {
            (last.x, last.y, *place) = (body.x, body.y, None);
        }
    }
    /// An app always starts at the size of its first window. False without room for it.
    pub(super) fn reserve_start(&mut self, index: usize) -> bool {
        let work = self.work_body();
        let mut body = self.default_body(index);
        let len = area(body);
        if !self.can_go_back(&[(index, body)], false) {
            return false;
        }
        let old = self.windows[index];
        // The picture of the earlier process is gone, so its room counts as free.
        self.windows[index].body.width = 0;
        let Some(offset) = self.free_backing(index, len) else {
            self.windows[index] = old;
            return false;
        };
        let last = self.sizes.last[index].map_or(old.body, |last| last.0);
        let right = work.x + work.width.saturating_sub(body.width) as i32;
        let bottom = work.y + work.height.saturating_sub(body.height) as i32;
        body.x = last.x.clamp(work.x, right);
        body.y = last.y.clamp(work.y, bottom);
        self.windows[index].body = body;
        self.windows[index].offset = offset;
        self.sizes.place[index] = None;
        true
    }
    /// The app did not start: its window is as large as before, if there is still room.
    pub(super) fn undo_start(&mut self, index: usize) {
        let Some((body, place)) = self.sizes.last[index] else {
            return;
        };
        if self.shell.closed[index] || !self.can_go_back(&[(index, body)], place.is_some()) {
            return;
        }
        let small = self.windows[index];
        self.windows[index].body.width = 0;
        if let Some(offset) = self.free_backing(index, area(body)) {
            self.windows[index].body = body;
            self.windows[index].offset = offset;
            self.sizes.place[index] = place;
        } else {
            self.windows[index] = small;
        }
    }
    /// Ask for the size from before as soon as the app has drawn its first one.
    pub(super) fn restore_size(&mut self, index: usize) {
        let normal = self.sizes.normal[index];
        if let Some((body, place)) = self.sizes.last[index].take() {
            // Reopening at full size must not remember the temporary startup bounds.
            if place.is_some() && place != Some(Place(0, 0)) {
                // The line that it shares with another window can have moved meanwhile.
                self.place_window(index, place);
            } else {
                self.want_body(index, body, place);
            }
            self.sizes.normal[index] = normal;
            // The new process starts at its default size. Only a completed restore
            // can make the remembered growth apply to it.
            if let Some(wanted) = &mut self.sizes.wanted[index] {
                wanted.growth = self.sizes.grown[index].take();
            } else if self.windows[index].body != body {
                self.sizes.grown[index] = None;
            }
        }
    }
    pub(super) fn forget_size(&mut self, index: usize) {
        self.sizes.wanted[index] = None;
        self.sizes.next[index] = None;
        if self.sizes.sizing.is_some_and(|s| s.index == index) {
            self.sizes.sizing = None;
        }
    }

    pub(super) fn show_resize_grip(&self, index: usize) -> bool {
        resizable(index) && !self.retired[index]
    }

    /// The edges of the topmost window under this point.
    pub(super) fn edge_at(&self, x: u32, y: u32) -> Option<(usize, (i32, i32))> {
        let grip = (GRIP * self.scale) as i32;
        let corner = (CORNER * self.scale) as i32;
        let (x, y) = (x as i32, y as i32);
        if self.shell.blocks_apps()
            || self.overlay_is_open()
            || self.switcher_is_open()
            || self.dock().contains(x, y)
            || self.on_app_board(x as u32, y as u32)
        {
            return None;
        }
        for index in self.order.into_iter().take(self.active_count).rev() {
            if !self.visible(index) {
                continue;
            }
            let f = self.frame(index);
            let (right, bottom) = (f.x + f.width as i32, f.y + f.height as i32);
            let outer = Rect::new(
                f.x - grip,
                f.y - grip,
                f.width + 2 * grip as u32,
                f.height + 2 * grip as u32,
            );
            if !outer.contains(x, y) {
                continue;
            }
            let side = (FRAME_SIDE * self.scale) as i32;
            let below = (FRAME_BOTTOM * self.scale) as i32;
            let on = (
                i32::from(x >= right - side) - i32::from(x < f.x + side),
                i32::from(y >= bottom - below) - i32::from(y < f.y + side),
            );
            if on == (0, 0) || self.retired[index] || !resizable(index) {
                // A window without edges still covers the ones behind it.
                return None;
            }
            let near = (
                i32::from(x >= right - corner) - i32::from(x < f.x + corner),
                i32::from(y >= bottom - corner) - i32::from(y < f.y + corner),
            );
            let edge = if on.0 != 0 {
                (on.0, near.1)
            } else {
                (near.0, on.1)
            };
            // The line between two windows only moves across, also near its ends.
            let shared = self.shared_edges(index);
            let line = (
                if edge.0 == shared.0 { edge.0 } else { 0 },
                if edge.1 == shared.1 { edge.1 } else { 0 },
            );
            return Some((index, if line == (0, 0) { edge } else { line }));
        }
        None
    }
    pub(super) fn sizing_role(&self) -> Option<cursor::Role> {
        let edge = match self.sizes.sizing {
            Some(sizing) => sizing.edge,
            None => self.edge_at(self.pointer.0, self.pointer.1)?.1,
        };
        Some(match edge {
            (_, 0) => cursor::Role::ResizeEw,
            (0, _) => cursor::Role::ResizeNs,
            (x, y) if x == y => cursor::Role::ResizeNwse,
            _ => cursor::Role::ResizeNesw,
        })
    }
    pub(super) fn sizing_is_active(&self) -> bool {
        self.sizes.sizing.is_some()
    }
    /// Whether the arrow keys change the size.
    pub fn keyboard_size_is_active(&self) -> bool {
        self.sizes.sizing.is_some_and(|s| s.keyboard)
    }
    pub(super) fn begin_sizing(
        &mut self,
        index: usize,
        edge: (i32, i32),
        keyboard: bool,
        previous: Option<FramePress>,
    ) {
        if self.visible(index) && !self.retired[index] && resizable(index) {
            let line = self.shared_edges(index);
            let shared = line != (0, 0)
                && (keyboard
                    || (edge.0 == 0 || edge.0 == line.0) && (edge.1 == 0 || edge.1 == line.1));
            let edge = if shared && keyboard { line } else { edge };
            let body = if shared {
                self.coming_body(index)
            } else {
                self.windows[index].body
            };
            self.sizes.sizing = Some(Sizing {
                index,
                edge,
                from: (self.pointer.0 as i32, self.pointer.1 as i32),
                origin: body,
                body,
                keyboard,
                shared,
                reset_divider: shared && !keyboard && self.double_press(previous, index, edge),
            });
        }
    }
    /// Moves the edges by this much, from where they were at the start.
    fn stretch(&mut self, dx: i32, dy: i32) {
        let Some(mut sizing) = self.sizes.sizing else {
            return;
        };
        let (dx, dy) = if sizing.shared {
            self.split_step((dx, dy))
        } else {
            (dx, dy)
        };
        let work = self.work_body();
        let o = sizing.origin;
        let along = |start: i32, size: u32, edge: i32, by: i32, low: i32, room: u32, min: u32| {
            let (mut first, mut last) = (start, start + size as i32);
            let min = min as i32;
            if edge < 0 {
                first = (first + by).min(last - min).max(low);
            } else if edge > 0 {
                last = (last + by).max(first + min).min(low + room as i32);
            }
            (first, (last - first).max(0) as u32)
        };
        let (w, h) = (MIN.0 * self.scale, MIN.1 * self.scale);
        let (x, width) = along(o.x, o.width, sizing.edge.0, dx, work.x, work.width, w);
        let (y, height) = along(o.y, o.height, sizing.edge.1, dy, work.y, work.height, h);
        sizing.body = Rect::new(x, y, width, height);
        self.sizes.sizing = Some(sizing);
    }
    pub(super) fn size_with_pointer(&mut self, x: u32, y: u32, held: bool) {
        if let Some(sizing) = &mut self.sizes.sizing {
            let (dx, dy) = (x as i32 - sizing.from.0, y as i32 - sizing.from.1);
            if dx != 0 || dy != 0 {
                self.frame_press = None;
                sizing.reset_divider = false;
            }
            self.stretch(dx, dy);
            if !held {
                self.finish_sizing(false);
            }
        }
    }
    pub(super) fn sizing_divider(&self) -> bool {
        self.sizes.sizing.is_some_and(|s| s.shared)
    }

    pub(super) fn size_key(&mut self, key: PhysicalKey, fine: bool) {
        use PhysicalKey::{Down, End, Home, Left, Right, Up};
        let Some(sizing) = self.sizes.sizing else {
            return;
        };
        let direction = match key {
            Home | End if sizing.shared => {
                // Stretch clamps the preview to the same limits as dragging.
                let sign = if key == Home { -1 } else { 1 };
                return self.stretch(sign * self.width as i32, sign * self.height as i32);
            }
            Left | Up => -1,
            Right | Down => 1,
            _ => return,
        };
        let horizontal = if sizing.shared && (sizing.edge.0 == 0 || sizing.edge.1 == 0) {
            // Either pair of arrows operates a single separator.
            sizing.edge.0 != 0
        } else {
            matches!(key, Left | Right)
        };
        let step = if fine {
            self.scale
        } else if sizing.shared {
            let span = if horizontal {
                self.width
            } else {
                self.work_body().height + (TITLE_HEIGHT + FRAME_BOTTOM) * self.scale
            };
            (span + 10) / 20
        } else {
            16 * self.scale
        };
        let by = direction * step as i32;
        let (dx, dy) = sizing.moved();
        if horizontal {
            self.stretch(dx + by, dy);
        } else {
            self.stretch(dx, dy + by);
        }
    }
    pub(super) fn finish_sizing(&mut self, cancel: bool) {
        if cancel {
            self.frame_press = None;
        }
        if let Some(sizing) = self.sizes.sizing.take().filter(|_| !cancel) {
            if sizing.shared {
                let mut by = sizing.moved();
                if sizing.reset_divider {
                    let (x, y) = self.sizes.split;
                    by = (
                        if sizing.edge.0 != 0 { -x } else { 0 },
                        if sizing.edge.1 != 0 { -y } else { 0 },
                    );
                }
                self.move_split(by, sizing.keyboard);
            } else if sizing.body != sizing.origin {
                self.want_body(sizing.index, sizing.body, None);
            }
        }
    }
    /// The outline while a size is chosen, as four thin strips.
    pub(super) fn outline(&self) -> [Rect; 4] {
        let Some(sizing) = self.sizes.sizing else {
            return [Rect::default(); 4];
        };
        let s = self.scale;
        let b = sizing.body;
        let f = Rect::new(
            b.x - (FRAME_SIDE * s) as i32,
            b.y - (TITLE_HEIGHT * s) as i32,
            b.width + 2 * FRAME_SIDE * s,
            b.height + (TITLE_HEIGHT + FRAME_BOTTOM) * s,
        );
        let line = 2 * s;
        [
            Rect::new(f.x, f.y, f.width, line),
            Rect::new(f.x, f.y + (f.height - line) as i32, f.width, line),
            Rect::new(f.x, f.y, line, f.height),
            Rect::new(f.x + (f.width - line) as i32, f.y, line, f.height),
        ]
    }
}
