//! Desktop actions share their geometry with hit testing and SEM1.
use super::{
    AuthBroker, Command, Effect, Font, KeyAction, KeyboardEvent, Orbit, Page, PhysicalKey,
    ProfileEnrolment, Rect, Run, Shell, Size, Symbol, Weight, RESTORE_WINDOWS, UI,
};
use crate::{input::Queue, recent_documents::Answered};
use nieuw_os_input_core::Error;
use nieuw_os_surface_protocol::{Opened, MAX_DOCUMENTS};

pub(super) const NOW: u8 = 109;
pub(super) const LIBRARY: u8 = 110;
pub(super) const EMPTY: u8 = 111;
pub(super) const FIND: u8 = 46;
pub(super) const FILES: u8 = 47;
pub(super) const MENU: u8 = 48;
pub(super) const SETTINGS: u8 = 49;

/// The names of documents, the first line first.
pub(super) const DOCUMENT: u8 = 112;
pub(super) const WINDOW: u8 = 128;
/// Where the window cards are in `desktop_actions`.
const NAMES_AT: usize = 8;
const CARDS: usize = NAMES_AT + MAX_DOCUMENTS;
type Actions<'a> = [Option<Action<'a>>; CARDS + super::MAX_APPS];

/// The longest begin of `text` that fits in `room`, with room for the sign that it goes on.
pub(super) fn part(text: &str, font: Font, room: u32) -> &str {
    if font.measure(text) <= room {
        return text;
    }
    let room = room.saturating_sub(font.measure("…"));
    let ends = text.char_indices().map(|(at, _)| &text[..at]);
    ends.take_while(|begin| font.measure(begin) <= room)
        .last()
        .unwrap_or("")
}

pub(crate) struct Action<'a> {
    pub id: u8,
    pub bounds: Rect,
    pub label: &'a str,
    pub icon: Symbol,
    pub description: &'static str,
}

impl<B: AuthBroker, E: ProfileEnrolment> Shell<B, E> {
    pub(super) fn choose_desktop_action(&mut self, id: u8) -> Command {
        self.desktop_focus = None;
        match id {
            NOW..=EMPTY => {
                self.documents_withdrawn |= self.desktop_mode == LIBRARY && id != LIBRARY;
                self.just_created = None;
                self.desktop_mode = id;
                self.keep_document(false);
                self.desktop_focus = Some(id);
            }
            super::OPEN_WINDOWS => return Command::Windows,
            super::OPEN_NOTIFICATIONS => return Command::Notifications,
            MENU => self.open(Page::Launcher),
            SETTINGS => self.open(Page::Settings),
            FIND => self.open(Page::Search),
            FILES => return self.activate_window(0),
            RESTORE_WINDOWS => {
                self.toggle_desktop();
            }
            DOCUMENT..WINDOW => return Command::OpenDocument(usize::from(id - DOCUMENT) + 1),
            WINDOW.. => {
                let index = usize::from(id - WINDOW);
                if index < self.app_count && self.run[index] == Run::Running && !self.closed[index]
                {
                    if self.desktop_restore.is_some() {
                        self.toggle_desktop();
                    }
                    return self.activate_window(index);
                }
            }
            _ => {}
        }
        Command::None
    }

    pub(super) fn desktop_key(
        &mut self,
        key: KeyboardEvent,
        width: u32,
        height: u32,
        scale: u32,
    ) -> Option<Effect> {
        use PhysicalKey::{Down, Enter, Escape, KeypadEnter, Left, Right, Space, Tab, Up};
        let m = key.modifiers;
        if !matches!(
            key.key,
            Tab | Enter | KeypadEnter | Space | Escape | Left | Right | Up | Down
        ) || key.action != KeyAction::Press
            || m.control()
            || m.alt()
            || m.super_key()
            || (m.shift() && key.key != Tab)
            || self.keyboard.is_some()
        {
            return None;
        }
        // Recheck the visible actions. A closed window can change the row between keys.
        let mut actions = self.desktop_actions(width, height, scale);
        let mut command = Command::None;
        if key.key == Tab {
            if m.shift() {
                actions.reverse();
            }
            let mut ids = actions.iter().flatten().map(|a| a.id);
            let first = ids.clone().next()?;
            ids.find(|&id| Some(id) == self.desktop_focus);
            self.desktop_focus = Some(ids.next().unwrap_or(first));
        } else if matches!(key.key, Left | Right | Up | Down) {
            let id = self.desktop_focus?;
            let visible = actions.iter().flatten();
            let from = visible.clone().find(|a| a.id == id)?.bounds;
            let center = |r: Rect| r.x + (r.width / 2) as i32;
            // Each row is centered independently. Prefer the closest column
            // in the adjacent row, breaking ties in reading order.
            let next = visible
                .filter(|a| match key.key {
                    Left => a.bounds.y == from.y && a.bounds.x < from.x,
                    Right => a.bounds.y == from.y && a.bounds.x > from.x,
                    Up => a.bounds.y < from.y,
                    _ => a.bounds.y > from.y,
                })
                .min_by_key(|a| {
                    (
                        a.bounds.y.abs_diff(from.y),
                        center(a.bounds).abs_diff(center(from)),
                    )
                });
            if let Some(action) = next {
                self.desktop_focus = Some(action.id);
            }
        } else {
            let id = self.desktop_focus?;
            let there = actions.iter().flatten().any(|a| a.id == id);
            self.desktop_focus = None;
            if key.key != Escape && there {
                command = self.choose_desktop_action(id);
            }
        }
        self.activators |= 1u128 << key.key as u8;
        Some(Effect::take(true, command))
    }

    /// Whether the desktop itself is in view: every window is closed or minimized.
    pub(crate) fn desktop_is_bare(&self) -> bool {
        !self.hidden[..self.app_count].contains(&false)
    }
    /// Whether this person left the names of documents on. Unknown is no.
    pub(crate) fn wants_documents(&self) -> bool {
        let client = self.service.as_ref();
        self.desktop_mode == LIBRARY && client.is_some_and(|client| !client.region().hide_documents)
    }
    /// See [`RecentDocuments::turn`]. A press or the focus never moves to another name.
    pub fn follow_documents(
        &mut self,
        files: Option<u64>,
        queue: &mut Queue,
    ) -> Result<bool, Error> {
        // The input batch can switch away and back before the next queue turn.
        let withdrawn = self.documents_withdrawn && self.documents.turn(None, queue)?;
        self.documents_withdrawn = false;
        let changed = self.documents.turn(files, queue)? || withdrawn;
        self.keep_document(!changed);
        Ok(changed)
    }
    /// See [`RecentDocuments::opened`].
    pub fn document_opened(
        &mut self,
        (list, line): (u64, usize),
        opened: Opened,
        front: usize,
        queue: &mut Queue,
    ) -> Result<Answered, Error> {
        let answered = self.documents.opened(list, line, opened, front, queue)?;
        self.keep_document(answered != Answered::Repaint);
        Ok(answered)
    }
    fn keep_document(&mut self, same: bool) {
        let keep = |id: &u8| same || !(DOCUMENT..WINDOW).contains(id);
        if self.page == Page::Desktop {
            self.pressed = self.pressed.filter(keep);
        }
        self.desktop_focus = self.desktop_focus.filter(keep);
    }
    /// Everything that the bare desktop shows above Orbit.
    pub(crate) fn desktop_area(&self, width: u32, height: u32, scale: u32) -> Rect {
        let row = self.desktop_row(width, scale);
        let end = Orbit::bounds(width, height, scale).y;
        Rect {
            height: end.saturating_sub(row.y).max(0) as u32,
            ..row
        }
    }

    fn desktop_windows_band(&self, width: u32, height: u32, scale: u32) -> Rect {
        // Include the old row even when closing a window changes the wrap.
        let rows = if self.app_count >= 5 { 3 } else { 2 };
        let h = (rows * (self.row(scale) * 2 + 12) - 12) * scale;
        Rect::new(
            0,
            Orbit::bounds(width, height, scale).y - (h + 24 * scale) as i32,
            width,
            h,
        )
    }

    pub(crate) fn desktop_actions(&self, width: u32, height: u32, scale: u32) -> Actions<'_> {
        let mut actions = core::array::from_fn(|_| None);
        if self.desktop_is_bare() {
            self.place_cards(&mut actions, width, height, scale);
            let inset = self.place_modes(&mut actions, width, height, scale);
            if (self.desktop_mode == NOW || self.welcoming()) && inset != 0 {
                self.place_today(&mut actions, width, height, scale);
            } else if self.desktop_mode == LIBRARY && !self.documents_withdrawn {
                self.place_documents(&mut actions, width, height, scale, inset);
            }
        }
        actions
    }

    pub(crate) fn selected_desktop_mode(&self, id: u8) -> bool {
        self.desktop_mode == id
    }

    fn welcoming(&self) -> bool {
        self.desktop_mode == EMPTY
            && self.just_created.is_some()
            && self.just_created == self.local_account()
    }

    fn welcome_header(&self, scale: u32) -> u32 {
        self.font(Size::Title, Weight::Semibold, scale).height() + 48 * scale
    }

    pub(super) fn welcome_panel(&self, actions: &Actions<'_>, scale: u32) -> Option<Rect> {
        if !self.welcoming() {
            return None;
        }
        let modes = actions[3].as_ref()?.bounds;
        let left = actions[6].as_ref()?.bounds;
        let right = actions[7].as_ref()?.bounds;
        let header = self.welcome_header(scale);
        let y = left.y - header as i32;
        // The compact layout keeps the title beside the mode controls.
        if left.y != right.y || y < modes.y + modes.height as i32 {
            return None;
        }
        Some(Rect::new(
            left.x - 24 * scale as i32,
            y,
            (right.x - left.x) as u32 + right.width + 48 * scale,
            header + left.height + 24 * scale,
        ))
    }

    /// Reuse the local date of the signed-in session. Never invent a day without a clock.
    pub(crate) fn desktop_date<'a>(
        &'a self,
        actions: &Actions<'_>,
        scale: u32,
    ) -> Option<(&'a str, Rect, Font)> {
        let welcome = self.welcoming();
        if self.desktop_mode != NOW && !welcome {
            return None;
        }
        let row = actions[3].as_ref()?.bounds;
        let x = 24 * scale;
        let panel = self.welcome_panel(actions, scale);
        let room = panel
            .map_or(row.x.max(0) as u32, |r| r.width)
            .saturating_sub(2 * x);
        let font = self.font(Size::Title, Weight::Semibold, scale);
        let label = if welcome {
            [UI.welcome(), UI.lock_welcome()]
        } else {
            [self.lock_date.as_str(), self.orbit_date()]
        }
        .into_iter()
        .find(|label| !label.is_empty() && font.measure(label) <= room)?;
        let width = font.measure(label);
        let (x, y) = if let Some(panel) = panel {
            (
                panel.x + ((panel.width - width) / 2) as i32,
                panel.y + x as i32,
            )
        } else {
            (
                x as i32,
                row.y + (row.height as i32 - font.height() as i32) / 2,
            )
        };
        Some((label, Rect::new(x, y, width, font.height()), font))
    }

    pub(crate) fn date_band(&self, width: u32, scale: u32) -> Option<Rect> {
        if self.desktop_mode != NOW
            || !self.desktop_is_bare()
            || !(self.page == Page::Desktop || self.shows_desktop())
        {
            return None;
        }
        let row = self.desktop_row(width, scale);
        // Include both the old and new date, including loss of the clock.
        Some(Rect::new(
            0,
            row.y + row.height as i32,
            width,
            row.height + 24 * scale,
        ))
    }

    fn place_today(&self, actions: &mut Actions<'_>, width: u32, height: u32, scale: u32) {
        let Some(modes) = actions[3].as_ref().map(|a| a.bounds) else {
            return;
        };
        let gap = 16 * scale;
        let start = modes.y + modes.height as i32;
        let end = actions[CARDS..]
            .iter()
            .flatten()
            .map(|a| a.bounds.y)
            .min()
            .unwrap_or(Orbit::bounds(width, height, scale).y);
        let room = width.saturating_sub(48 * scale);
        let columns = if width >= 900 * scale { 2 } else { 1 };
        let mut w = ((room + gap) / columns).saturating_sub(gap);
        if w < 80 * scale {
            return;
        }
        let rows = 2 / columns;
        let (h, vertical) =
            if start + (gap + (self.row(scale) * scale + 2 * gap) * rows) as i32 <= end {
                (self.row(scale) * scale + gap, gap)
            } else {
                (44 * scale, 6 * scale)
            };
        // Expand the two real actions only when their summaries fit above the windows.
        let line = self.font(Size::Small, Weight::Regular, scale).height() + 8 * scale;
        let space = (end - start).max(0) as u32;
        let extra = (space.saturating_sub(vertical) / rows).saturating_sub(h + vertical);
        let h = if self.welcoming() {
            h
        } else {
            h + (extra / line).min(4) * line
        };
        let mut top = start + vertical as i32;
        if top + ((h + vertical) * rows) as i32 > end {
            return;
        }
        let mut left = 24 * scale;
        if self.welcoming() && columns == 2 {
            let header = self.welcome_header(scale);
            let panel = header + h + 24 * scale;
            if space >= panel + 2 * gap {
                w = w.min(336 * scale);
                left = (width - 2 * w - gap) / 2;
                let middle = (Orbit::bounds(width, height, scale).y - panel as i32) / 2;
                top = middle.clamp(start + gap as i32, end - (panel + gap) as i32) + header as i32;
            }
        }
        let choices = if self.welcoming() {
            [
                (MENU, UI.menu(), Symbol::Apps, "Super"),
                (SETTINGS, UI.settings(), Symbol::Settings, "Super+I"),
            ]
        } else {
            [
                (
                    super::OPEN_WINDOWS,
                    UI.show_windows(),
                    Symbol::Window,
                    UI.windows(),
                ),
                (
                    super::OPEN_NOTIFICATIONS,
                    UI.system_notifications(),
                    Symbol::Clock,
                    "Alt+N",
                ),
            ]
        };
        for (i, (id, label, icon, hint)) in choices.into_iter().enumerate() {
            let x = left + (i as u32 % columns) * (w + gap);
            let y = top + (i as u32 / columns * (h + vertical)) as i32;
            actions[6 + i] = Some(Action {
                id,
                label,
                icon,
                description: hint,
                bounds: Rect::new(x as i32, y, w, h),
            });
        }
        // On a spacious desktop the saved layout itself is the work card.
        // Leave the compact row alone when the summary has no space.
        if h > (self.row(scale) + 16) * scale {
            let (top, cards) = actions.split_at_mut(6);
            if let (Some(restore), Some(windows)) = (&mut top[2], &mut cards[0]) {
                windows.label = UI.windows();
                windows.description = UI.show_windows();
                core::mem::swap(&mut restore.bounds, &mut windows.bounds);
                actions.swap(2, 6);
            }
        }
    }

    /// Summary lines belong to the same click target as the heading.
    pub(crate) fn today_lines<'a>(
        &'a self,
        width: u32,
        height: u32,
        scale: u32,
        notice: &'static str,
    ) -> [Option<(&'a str, Rect)>; 8] {
        let mut lines = [None; 8];
        if self.desktop_mode != NOW
            || self.page != Page::Desktop
            || !self.desktop_is_bare()
            || self.keyboard.is_some()
        {
            return lines;
        }
        let actions = self.desktop_actions(width, height, scale);
        let font = self.font(Size::Small, Weight::Regular, scale);
        let line = font.height() + 8 * scale;
        for (i, slot) in actions[6..8].iter().enumerate() {
            let Some(card) = slot else { continue };
            let r = card.bounds;
            let first = (self.row(scale) + 16) * scale;
            let count = (r.height.saturating_sub(first) / line).min(4) as usize;
            if count == 0 {
                continue;
            }
            let mut work = (0..self.app_count)
                .filter(|&j| {
                    self.is_window(j)
                        && self.run[j] == Run::Running
                        && (card.id != RESTORE_WINDOWS || !self.minimized(j))
                })
                .map(|j| super::APP_SLOTS[j].label())
                .peekable();
            let room = r.width.saturating_sub(48 * scale);
            let gap = 16 * scale;
            let half = room.saturating_sub(gap) / 2;
            // Keep the summary in reading order. Never squeeze a translated
            // name to make a second column fit.
            let windows = if i == 0 { work.clone().count() } else { 0 };
            let split = windows > count && work.clone().all(|label| font.measure(label) <= half);
            let rows = if split {
                count.min(windows.div_ceil(2))
            } else {
                count
            };
            let capacity = if split {
                (2 * rows).min(super::APP_SLOTS.len())
            } else {
                rows
            };
            let room = if split { half } else { room };
            for row in 0..capacity {
                let text = if i == 0 {
                    match work.next() {
                        Some(_) if row > 0 && row + 1 == capacity && work.peek().is_some() => "…",
                        Some(label) => label,
                        None if row == 0 => UI.no_windows(),
                        None => break,
                    }
                } else {
                    match row {
                        0 => notice,
                        1 if self.clock_valid() => self.named_clock(),
                        _ => break,
                    }
                };
                if font.measure(text) <= room {
                    let x = 24 * scale + if row >= rows { room + gap } else { 0 };
                    lines[super::APP_SLOTS.len() * i + row] = Some((
                        text,
                        Rect::new(
                            r.x + x as i32,
                            r.y + (first + (row % rows) as u32 * line) as i32,
                            room,
                            font.height(),
                        ),
                    ));
                }
            }
        }
        lines
    }

    fn place_modes(&self, actions: &mut Actions<'_>, width: u32, height: u32, scale: u32) -> u32 {
        if !self.authenticated_session() {
            return 0;
        }
        let row = self.desktop_row(width, scale);
        let y = row.y + (row.height + 12 * scale) as i32;
        let h = self.row(scale) * scale;
        let end = actions[CARDS..]
            .iter()
            .flatten()
            .map(|a| a.bounds.y)
            .min()
            .unwrap_or(Orbit::bounds(width, height, scale).y);
        if y + (h + 8 * scale) as i32 > end {
            return 0;
        }
        let font = self.font(Size::Small, Weight::Semibold, scale);
        let labels = [UI.desktop_now(), UI.files(), UI.desktop_empty()];
        let gap = 6 * scale;
        let mut x = width.saturating_sub(24 * scale);
        let available = x.saturating_sub(24 * scale + 2 * gap) / 3;
        for (i, label) in labels.into_iter().enumerate().rev() {
            let w = (font.measure(label) + 32 * scale)
                .max(80 * scale)
                .min(available);
            x = x.saturating_sub(w);
            actions[3 + i] = Some(Action {
                id: NOW + i as u8,
                bounds: Rect::new(x as i32, y, w, h),
                label,
                icon: Symbol::Files,
                description: UI.desktop(),
            });
            x = x.saturating_sub(gap);
        }
        h + 12 * scale
    }

    /// As many of the names as fit between the first row and the window cards.
    fn place_documents<'a>(
        &'a self,
        actions: &mut Actions<'a>,
        width: u32,
        height: u32,
        scale: u32,
        inset: u32,
    ) {
        let (s, gap) = (scale as i32, 12 * scale);
        let area = self.desktop_area(width, height, scale);
        let title = self.font(Size::Small, Weight::Regular, scale).height() + 6 * scale;
        let top =
            area.y + (self.desktop_row(width, scale).height + 16 * scale + title + inset) as i32;
        let cards = actions[CARDS..].iter().flatten().map(|card| card.bounds.y);
        let end = cards.min().unwrap_or(area.y + area.height as i32) - 16 * s;
        let h = self.row(scale) * scale;
        let rows = ((end - top).max(0) as u32 + gap) / (h + gap);
        let room = width.saturating_sub(48 * scale);
        let columns = (room / (self.wide(240) * scale)).clamp(1, 3);
        let w = ((room + gap) / columns - gap).min(self.wide(360) * scale);
        let places = (0..rows).flat_map(|row| (0..columns).map(move |column| (row, column)));
        let slots = actions[NAMES_AT..CARDS].iter_mut().zip(places);
        for (id, ((slot, (row, column)), name)) in
            (DOCUMENT..).zip(slots.zip(self.documents.names()))
        {
            *slot = Some(Action {
                id,
                bounds: Rect::new(
                    24 * s + (column * (w + gap)) as i32,
                    top + (row * (h + gap)) as i32,
                    w,
                    h,
                ),
                label: name,
                icon: Symbol::Document,
                description: UI.editor_document(),
            });
        }
    }

    fn place_cards(&self, actions: &mut Actions<'_>, width: u32, height: u32, scale: u32) {
        let [search, files, restore] = self.desktop_controls(width, height, scale);
        actions[0] = search;
        actions[1] = files;
        actions[2] = restore;
        let band = self.desktop_windows_band(width, height, scale);
        let top = self.desktop_row(width, scale);
        let running =
            (0..self.app_count).filter(|&i| self.is_window(i) && self.run[i] == Run::Running);
        let name = self.font(Size::Body, Weight::Semibold, scale);
        let status = self.font(Size::Small, Weight::Regular, scale);
        let mut minimum = 160 * scale;
        let mut n = 0u32;
        for i in running {
            let label = super::APP_SLOTS[i].label();
            let description = self.window_status(i);
            let required = (name.measure(label).max(status.measure(description)) + 60 * scale)
                .max(160 * scale);
            minimum = minimum.max(required);
            n += 1;
            actions[CARDS + i] = Some(Action {
                id: WINDOW + i as u8,
                bounds: Rect {
                    width: required,
                    ..band
                },
                label,
                icon: crate::apps::symbol(i),
                description,
            });
        }
        let gap = 12 * scale;
        let room = width.saturating_sub(36 * scale);
        if n == 0 {
            return;
        }
        // Try the actual widths before wrapping. One long translation
        // should not reserve the same space for every other window.
        let required = |start: u32, count: u32| {
            actions[CARDS..]
                .iter()
                .flatten()
                .skip(start as usize)
                .take(count as usize)
                .map(|c| c.bounds.width + gap)
                .sum::<u32>()
        };
        let half = n.div_ceil(2);
        let columns = if n * (minimum + gap) <= room || required(0, n) <= room {
            n
        } else if n >= 5 && (required(0, half) > room || required(half, half) > room) {
            n.div_ceil(3)
        } else {
            half
        };
        let rows = n.div_ceil(columns);
        let full = self.row(scale) * 2 * scale;
        let bottom = band.y + band.height as i32;
        // Keep the mode switch and both Now actions reachable even with three
        // rows of windows. The compact cards retain their full accessible status.
        let controls = if width < 900 * scale { 2 } else { 1 };
        let needed = top.y
            + (top.height
                + 12 * scale
                + self.row(scale) * scale
                + controls * 50 * scale
                + 6 * scale) as i32;
        let compact =
            self.authenticated_session() && bottom - ((rows * (full + gap) - gap) as i32) < needed;
        let (h, vertical) = if compact {
            (44 * scale, 6 * scale)
        } else {
            (full, gap)
        };
        let mut y = bottom - (rows * (h + vertical) - vertical) as i32;
        if y < top.y + (top.height + 24 * scale) as i32 {
            actions[CARDS..].fill_with(|| None);
            return;
        }
        // Keep equal columns where possible. A long label on the shorter
        // second row need not force every card on the first row off screen.
        let uniform = columns * (minimum + gap) <= room;
        let w = (room / columns)
            .saturating_sub(gap)
            .min(minimum.max(208 * scale));
        let mut offset = 0;
        while n > 0 {
            let count = n.min(columns) as usize;
            let card_width = |c: &Action| if uniform { w } else { c.bounds.width };
            let used: u32 = actions[CARDS..]
                .iter()
                .flatten()
                .skip(offset)
                .take(count)
                .map(|c| card_width(c) + gap)
                .sum();
            if used > room {
                actions[CARDS..].fill_with(|| None);
                return;
            }
            let mut x = (width - (used - gap)) / 2;
            for card in actions[CARDS..]
                .iter_mut()
                .flatten()
                .skip(offset)
                .take(count)
            {
                let w = card_width(card);
                card.bounds = Rect::new(x as i32, y, w, h);
                x += w + gap;
            }
            offset += count;
            n -= count as u32;
            y += (h + vertical) as i32;
        }
    }

    /// The title left of the first control: the chosen size, or the largest that fits there.
    pub(super) fn desktop_title(&self, first: Rect, scale: u32) -> Option<Font> {
        nieuw_os_input_core::wire::TEXT_STEPS
            .into_iter()
            .rev()
            .filter(|&percent| percent <= self.text_percent())
            .map(|percent| Font::new(Size::Title, Weight::Semibold, scale == 2).percent(percent))
            .find(|font| {
                font.height() <= first.height
                    && font.measure(UI.desktop()) + 48 * scale <= first.x as u32
            })
    }

    fn desktop_controls(
        &self,
        width: u32,
        height: u32,
        scale: u32,
    ) -> [Option<Action<'static>>; 3] {
        let mut actions = [None, None, None];
        let row = self.desktop_row(width, scale);
        if row.y + row.height as i32 > Orbit::bounds(width, height, scale).y {
            return actions;
        }
        let font = self.font(Size::Body, Weight::Semibold, scale);
        let gap = 8 * scale;
        let mut left = width as i32 - (24 * scale) as i32;
        // Manual minimisation has no saved layout to restore.
        if self.desktop_restore.is_some() && self.has_desktop_windows() {
            let w = font.measure(UI.restore_windows()) + 60 * scale;
            if w > width {
                return actions;
            }
            left -= w as i32;
            actions[2] = Some(Action {
                id: RESTORE_WINDOWS,
                bounds: Rect::new(((width - w) / 2) as i32, row.y, w, row.height),
                label: UI.restore_windows(),
                icon: Symbol::Window,
                description: "Super+D",
            });
        }
        // Distinguish the app from the Files mode without displacing another action.
        let files = if self.authenticated_session()
            && left
                >= (font.measure(UI.app_files()) + font.measure(UI.search()) + 160 * scale) as i32
        {
            UI.app_files()
        } else {
            UI.files()
        };
        // Keep the centred return button alone when space is limited.
        for (i, id, label, icon, shortcut) in [
            (1, FILES, files, Symbol::Files, "Super+E"),
            (0, FIND, UI.search(), Symbol::Search, "F3"),
        ] {
            if id == FILES {
                let available = match self.run[0] {
                    Run::Running => self.app_count != 0 && !self.closed[0],
                    Run::Ended => self.closed[0] && crate::apps::opens_again(0, self.app_count),
                    _ => false,
                };
                if !available {
                    continue;
                }
            }
            let w = font.measure(label) + 60 * scale;
            left -= (w + gap) as i32;
            if left < (24 * scale) as i32 {
                return [None, None, actions[2].take()];
            }
            actions[i] = Some(Action {
                id,
                bounds: Rect::new(left, row.y, w, row.height),
                label,
                icon,
                description: shortcut,
            });
        }
        if let Some(action) = &mut actions[2] {
            action.bounds.x = width as i32 - (24 * scale + action.bounds.width) as i32;
        }
        actions
    }
}

#[test]
#[cfg(feature = "project-keys")]
fn project_files_needs_fresh_links_before_it_can_restart() {
    use crate::scene::{Damage, Scene};

    let mut scene = Scene::with_apps(1280, 720, 1, &[1, 2, 3, 4, 5]).unwrap();
    let mut damage = Damage::new(1280, 720).unwrap();
    assert!(scene.shell.toggle_desktop());
    assert!(scene.shell.desktop_actions(1280, 720, 1)[1].is_some());
    scene.close_leaf(0, &mut damage).unwrap();
    assert!(scene.shell.desktop_actions(1280, 720, 1)[1].is_none());
}

#[test]
fn the_title_stays_at_every_text_size_and_costs_no_window_card() {
    use crate::scene::Scene;
    for (w, h, s) in [
        (800, 500, 1),
        (1024, 768, 1),
        (1280, 720, 1),
        (1920, 1080, 1),
        (1920, 1080, 2),
    ] {
        // The window store holds five apps at display scale 1 only.
        let apps: &[u64] = if s == 1 { &[1, 2, 3, 4, 5] } else { &[1, 2] };
        for percent in nieuw_os_input_core::wire::TEXT_STEPS {
            for restore in [false, true] {
                let mut scene = Scene::with_apps(w, h, s, apps).unwrap();
                scene.shell.settings.text_percent = percent;
                if restore {
                    assert!(scene.shell.toggle_desktop());
                } else {
                    scene.shell.hidden.fill(true);
                }
                let at = (w, h, s, percent, restore);
                let row = scene.shell.desktop_row(w, s);
                let actions = scene.shell.desktop_actions(w, h, s);
                let first = actions[..3].iter().flatten().next().unwrap().bounds;
                // Only the smallest screen with all three controls has no room for 200 percent.
                let narrow = (w, percent, restore) == (800, 200, true);
                let full = scene.shell.font(Size::Title, Weight::Semibold, s);
                let title = scene.shell.desktop_title(first, s);
                let smaller = title.is_none_or(|font| font.height() < full.height());
                let english = nieuw_os_graphics::text::labels::ENGLISH.restore_windows();
                if UI.restore_windows() == english {
                    assert_eq!(smaller, narrow, "{at:?}");
                } else if smaller {
                    // Longer controls need the room on more small screens.
                    assert!(restore && w / s <= 960 && percent >= 150, "{at:?}");
                }
                assert!(title.is_some() || narrow, "{at:?}");
                assert_eq!(first.height, row.height, "{at:?}");
                // A card needs this much room above it; the taller row must not take it.
                let band = scene.shell.desktop_windows_band(w, h, s);
                let plain = row.y + (scene.shell.row(s) * s + 24 * s) as i32;
                let cards = actions[CARDS..].iter().flatten().count();
                assert!(cards > 0 || band.y < plain, "{at:?}");
            }
        }
    }
}

/// A desktop of the account with this stored setting, and the queue of Files.
#[cfg(test)]
pub(crate) fn with_settings<B: AuthBroker, E: ProfileEnrolment>(
    shell: &mut Shell<B, E>,
    hide_documents: bool,
) {
    use nieuw_os_settings_volume_example::{encode, proto};
    let stored = proto::defaults().with_hide_documents(hide_documents);
    answer(shell, proto::COMMITTED, encode(stored), 0);
}
#[cfg(test)]
fn answer<B: AuthBroker, E: ProfileEnrolment>(
    shell: &mut Shell<B, E>,
    status: u64,
    value: u64,
    read: u8,
) {
    use nieuw_os_settings_volume_example::proto;
    shell.connect_settings(77, 9, 300, 0);
    let mut frame = shell.take_settings_request().unwrap();
    let op = u16::from_le_bytes([frame[6], frame[7]]) | proto::REPLY;
    frame[6..8].copy_from_slice(&op.to_le_bytes());
    frame[24..32].copy_from_slice(&status.to_le_bytes());
    frame[32..40].copy_from_slice(&value.to_le_bytes());
    frame[43] = read;
    assert!(shell.settings_reply(77, 0, proto::TAG, &frame));
}

#[cfg(test)]
mod documents {
    use super::*;
    use crate::scene::Scene;
    use nieuw_os_surface_protocol::Documents;
    use std::{string::*, vec::Vec};

    const NAMES: [&str; 6] = [
        "Boodschappen",
        "WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW",
        "Ünï çødé Ж",
        "d",
        "e",
        "f",
    ];
    /// The desktop with these names on it.
    fn desktop(w: u32, h: u32, s: u32, percent: u16, names: &[&str]) -> (Scene, Queue) {
        let apps: &[u64] = if s == 1 { &[1, 2, 3, 4, 5] } else { &[1, 2] };
        let mut scene = Scene::with_apps(w, h, s, apps).unwrap();
        let mut files = Queue::new(40, 1, 7).unwrap();
        scene.shell.settings.text_percent = percent;
        assert!(scene.shell.toggle_desktop());
        show(&mut scene, &mut files, 1, names);
        (scene, files)
    }
    fn show(scene: &mut Scene, files: &mut Queue, list: u64, names: &[&str]) {
        scene.shell.follow_documents(Some(40), files).unwrap();
        let mut documents = Documents::EMPTY;
        assert!(names.iter().all(|name| documents.push(name)));
        scene.shell.documents.take(list, documents);
    }
    fn shown(scene: &Scene, (w, h, s): (u32, u32, u32)) -> Vec<(String, Rect)> {
        let actions = scene.shell.desktop_actions(w, h, s);
        let names = actions[NAMES_AT..CARDS].iter().flatten();
        names.map(|a| (a.label.to_string(), a.bounds)).collect()
    }

    #[test]
    fn document_heading_survives_a_tile_ending_before_the_first_card() {
        for percent in nieuw_os_input_core::wire::TEXT_STEPS {
            let (scene, _) = desktop(1280, 720, 1, percent, &NAMES);
            let (_, card) = &shown(&scene, (1280, 720, 1))[0];
            let height = scene.shell.font(Size::Small, Weight::Regular, 1).height() + 6;
            let draw = |rows| {
                let rect = Rect::new(card.x, card.y - height as i32, card.width, rows);
                let mut pixels = std::vec![0; (rect.width * rows) as usize];
                let mut canvas = nieuw_os_graphics::Canvas::new(rect, &mut pixels).unwrap();
                scene
                    .shell
                    .draw_desktop(&mut canvas, (1280, 720, 1), 0, None, None);
                pixels
            };
            let together = draw(height + card.height);
            let alone = draw(height);
            let heading = &together[..alone.len()];
            assert!(heading.iter().any(|&pixel| pixel != 0));
            assert!(alone == heading, "missing heading at {percent}%");
        }
    }

    #[test]
    fn the_names_stand_in_order_and_over_nothing_else() {
        for (w, h, s) in [
            (800, 500, 1),
            (1024, 768, 1),
            (1280, 720, 1),
            (1920, 1080, 1),
            (1920, 1080, 2),
        ] {
            for percent in nieuw_os_input_core::wire::TEXT_STEPS {
                let (scene, _) = desktop(w, h, s, percent, &NAMES);
                let at = (w, h, s, percent);
                let names = shown(&scene, (w, h, s));
                assert!(names
                    .iter()
                    .map(|n| n.0.as_str())
                    .eq(NAMES.into_iter().take(names.len())));
                let actions = scene.shell.desktop_actions(w, h, s);
                let all: Vec<Rect> = actions.iter().flatten().map(|a| a.bounds).collect();
                let orbit = Orbit::bounds(w, h, s);
                for (i, a) in all.iter().enumerate() {
                    assert!(a.x >= 0 && a.x as u32 + a.width <= w, "{at:?}");
                    assert!(!a.intersects(orbit), "{at:?}");
                    assert!(all[..i].iter().all(|b| !a.intersects(*b)), "{at:?}");
                }
                for (_, bounds) in names {
                    assert!(bounds.height >= 44 * s, "{at:?}");
                }
            }
        }
    }

    #[test]
    fn a_click_and_the_keyboard_choose_the_same_line() {
        let at = (1280, 720, 1);
        let (mut scene, mut files) = desktop(1280, 720, 1, 100, &NAMES[..3]);
        let second = shown(&scene, at)[1].1;
        let (x, y) = (second.x as u32 + 5, second.y as u32 + 5);
        let click = |scene: &mut Scene, down| {
            let effect = scene.shell.mouse((x, y), down, down, at.0, at.1, at.2);
            assert!(effect.consumed || !down);
            effect.command
        };
        let press = |scene: &mut Scene, key| {
            let event = KeyboardEvent {
                key,
                action: KeyAction::Press,
                modifiers: Default::default(),
            };
            scene.shell.key(event, at.0, at.1, at.2).command
        };
        assert_eq!(click(&mut scene, true), Command::None);
        assert_eq!(click(&mut scene, false), Command::OpenDocument(2));
        // Search, Files and the button for the windows come first.
        for _ in 0..5 {
            assert_eq!(press(&mut scene, PhysicalKey::Tab), Command::None);
        }
        assert_eq!(scene.shell.desktop_focus, Some(DOCUMENT + 1));
        press(&mut scene, PhysicalKey::Left);
        press(&mut scene, PhysicalKey::Right);
        assert_eq!(
            press(&mut scene, PhysicalKey::Enter),
            Command::OpenDocument(2)
        );

        // Other names came between the press and the release, or under the focus.
        click(&mut scene, true);
        scene.shell.desktop_focus = Some(DOCUMENT + 1);
        scene.shell.follow_documents(None, &mut files).unwrap();
        show(&mut scene, &mut files, 3, &["x", "y"]);
        assert_eq!(shown(&scene, at).len(), 2);
        assert_eq!(click(&mut scene, false), Command::None);
        assert_eq!(scene.shell.desktop_focus, None);
        // A document that is gone does the same.
        scene.shell.documents.open(2, 0, &mut files).unwrap();
        click(&mut scene, true);
        let answered = scene
            .shell
            .document_opened((3, 2), Opened::Gone, 0, &mut files);
        assert_eq!(answered, Ok(Answered::Repaint));
        show(&mut scene, &mut files, 4, &["x", "z"]);
        assert_eq!(click(&mut scene, false), Command::None);
    }

    #[test]
    fn a_reader_gets_the_whole_name_and_nothing_with_a_window_open_or_the_screen_locked() {
        use crate::scene::sem1;
        use ui_core::semantics::Node;
        let labels = |scene: &Scene| {
            let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
            let n = scene.sem1_nodes(&mut nodes).unwrap();
            let ids = sem1::DESKTOP_DOCUMENT..sem1::DESKTOP_DOCUMENT + MAX_DOCUMENTS as u32;
            let names = nodes[..n].iter().filter(|node| ids.contains(&node.id));
            names.map(|node| node.label.to_string()).collect::<Vec<_>>()
        };
        let (mut scene, _) = desktop(1280, 720, 1, 100, &NAMES);
        assert_eq!(labels(&scene), NAMES);
        let long = part(
            NAMES[1],
            scene.shell.font(Size::Body, Weight::Semibold, 1),
            100,
        );
        assert!(!long.is_empty() && NAMES[1].starts_with(long) && long.len() < 20);
        scene.shell.toggle_desktop();
        assert!(labels(&scene).is_empty() && !scene.shell.desktop_is_bare());
        scene.shell.toggle_desktop();
        scene.shell.lock();
        assert!(labels(&scene).is_empty());
    }

    #[test]
    fn the_setting_turns_the_names_off_and_a_reset_leaves_it_off() {
        let mut shell = Shell::new(false);
        assert!(!shell.wants_documents(), "not read yet");
        // The page always says what the desktop does: also in a store without a record yet,
        // in a damaged one, which may hide that the names are off, and in one that is not read.
        // The record of a newer version (2) tells it.
        use nieuw_os_settings_volume_example::{encode, proto};
        let usual = encode(proto::defaults());
        let hidden = encode(proto::defaults().with_hide_documents(true));
        for (status, value, damaged, on) in [
            (proto::DEFAULTED, usual, 0, true),
            (proto::DEFAULTED, usual, 1, false),
            (proto::DEFAULTED, usual, 2, true),
            (proto::DEFAULTED, hidden, 2, false),
            (proto::UNAVAILABLE, 0, 0, false),
        ] {
            answer(&mut shell, status, value, damaged);
            assert_eq!(shell.wants_documents(), on, "{status} {damaged}");
            assert_eq!(
                !shell.settings.region.hide_documents, on,
                "{status} {damaged}"
            );
        }
        with_settings(&mut shell, false);
        assert!(shell.wants_documents());
        shell.activate_setting(super::super::SettingTarget::Documents.action());
        let asked = shell.take_settings_request().unwrap();
        let wanted = u64::from_le_bytes(asked[32..40].try_into().unwrap());
        let wanted = nieuw_os_settings_core::Settings::from_word(wanted).unwrap();
        assert!(wanted.hide_documents());
        let mut shell = Shell::new(false);
        with_settings(&mut shell, true);
        assert!(!shell.wants_documents());
        let stored = shell.service.as_ref().unwrap().stored().unwrap();
        assert!(<Shell>::usual(stored).hide_documents());
    }
}
