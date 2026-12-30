//! Desktop actions share their geometry with hit testing and SEM1.
use super::{
    AuthBroker, Command, Effect, KeyAction, KeyboardEvent, Orbit, Page, PhysicalKey,
    ProfileEnrolment, Rect, Run, Shell, Size, Symbol, Weight, RESTORE_WINDOWS, UI,
};

pub(super) const FIND: u8 = 46;
pub(super) const FILES: u8 = 47;

pub(crate) struct Action {
    pub id: u8,
    pub bounds: Rect,
    pub label: &'static str,
    pub icon: Symbol,
    pub shortcut: &'static str,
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
        use PhysicalKey::{Enter, Escape, KeypadEnter, Space, Tab};
        let m = key.modifiers;
        if !matches!(key.key, Tab | Enter | KeypadEnter | Space | Escape)
            || key.action != KeyAction::Press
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
        } else {
            let id = self.desktop_focus.take()?;
            if key.key != Escape && actions.iter().flatten().any(|a| a.id == id) {
                command = self.choose_desktop_action(id);
            }
        }
        self.activators |= 1u128 << key.key as u8;
        Some(Effect::take(true, command))
    }

    pub(crate) fn desktop_actions(
        &self,
        width: u32,
        height: u32,
        scale: u32,
    ) -> [Option<Action>; 3] {
        let mut actions = [None, None, None];
        if self.hidden[..self.app_count].contains(&false) {
            return actions;
        }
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
                shortcut: "Super+D",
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
                shortcut,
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
