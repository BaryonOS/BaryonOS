//! Desktop actions share their geometry with hit testing and SEM1.
use super::{
    AuthBroker, Command, Effect, Font, KeyAction, KeyboardEvent, Orbit, Page, PhysicalKey,
    ProfileEnrolment, Rect, Run, Shell, Size, Symbol, Weight, RESTORE_WINDOWS, UI,
};

pub(super) const FIND: u8 = 46;
pub(super) const FILES: u8 = 47;

pub(super) const WINDOW: u8 = 128;

pub(crate) struct Action {
    pub id: u8,
    pub bounds: Rect,
    pub label: &'static str,
    pub icon: Symbol,
    pub description: &'static str,
}

impl<B: AuthBroker, E: ProfileEnrolment> Shell<B, E> {
    pub(super) fn choose_desktop_action(&mut self, id: u8) -> Command {
        self.desktop_focus = None;
        match id {
            FIND => self.open(Page::Search),
            FILES => return self.activate_window(0),
            RESTORE_WINDOWS => {
                self.toggle_desktop();
            }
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
            let id = self.desktop_focus.take()?;
            if key.key != Escape && actions.iter().flatten().any(|a| a.id == id) {
                command = self.choose_desktop_action(id);
            }
        }
        self.activators |= 1u128 << key.key as u8;
        Some(Effect::take(true, command))
    }

    pub(crate) fn desktop_windows_band(&self, width: u32, height: u32, scale: u32) -> Rect {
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

    pub(crate) fn desktop_actions(
        &self,
        width: u32,
        height: u32,
        scale: u32,
    ) -> [Option<Action>; 3 + super::MAX_APPS] {
        let mut actions = core::array::from_fn(|_| None);
        if self.hidden[..self.app_count].contains(&false) {
            return actions;
        }
        let [search, files, restore] = self.desktop_controls(width, height, scale);
        actions[0] = search;
        actions[1] = files;
        actions[2] = restore;
        let band = self.desktop_windows_band(width, height, scale);
        let top = self.desktop_row(width, scale);
        let running =
            (0..self.app_count).filter(|&i| !self.closed[i] && self.run[i] == Run::Running);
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
            actions[3 + i] = Some(Action {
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
            return actions;
        }
        // Try the actual widths before wrapping. One long translation
        // should not reserve the same space for every other window.
        let required = |start: u32, count: u32| {
            actions[3..]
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
        let h = self.row(scale) * 2 * scale;
        let mut y = band.y + (band.height + gap) as i32 - (n.div_ceil(columns) * (h + gap)) as i32;
        if y < top.y + (top.height + 24 * scale) as i32 {
            actions[3..].fill_with(|| None);
            return actions;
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
            let used: u32 = actions[3..]
                .iter()
                .flatten()
                .skip(offset)
                .take(count)
                .map(|c| card_width(c) + gap)
                .sum();
            if used > room {
                actions[3..].fill_with(|| None);
                return actions;
            }
            let mut x = (width - (used - gap)) / 2;
            for card in actions[3..].iter_mut().flatten().skip(offset).take(count) {
                let w = card_width(card);
                card.bounds = Rect::new(x as i32, y, w, h);
                x += w + gap;
            }
            offset += count;
            n -= count as u32;
            y += (h + gap) as i32;
        }
        actions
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

    fn desktop_controls(&self, width: u32, height: u32, scale: u32) -> [Option<Action>; 3] {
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
        // Keep the centred return button alone when space is limited.
        for (i, id, label, icon, shortcut) in [
            (1, FILES, UI.files(), Symbol::Files, "Super+E"),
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
                let cards = actions[3..].iter().flatten().count();
                assert!(cards > 0 || band.y < plain, "{at:?}");
            }
        }
    }
}
