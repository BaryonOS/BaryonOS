//! Desktop actions share their geometry with hit testing and SEM1.
use super::{
    AuthBroker, Orbit, ProfileEnrolment, Rect, Run, Shell, Size, Symbol, Weight, RESTORE_WINDOWS,
    UI,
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
            let w = font.measure(UI.restore_windows) + 60 * scale;
            if w > width {
                return actions;
            }
            left -= w as i32;
            actions[2] = Some(Action {
                id: RESTORE_WINDOWS,
                bounds: Rect::new(((width - w) / 2) as i32, row.y, w, row.height),
                label: UI.restore_windows,
                icon: Symbol::Window,
                shortcut: "Super+D",
            });
        }
        // Keep the centred return button alone when space is limited.
        for (i, id, label, icon, shortcut) in [
            (1, FILES, UI.files, Symbol::Files, "Super+E"),
            (0, FIND, UI.search, Symbol::Search, "F3"),
        ] {
            if id == FILES && (self.app_count == 0 || self.closed[0] || self.run[0] != Run::Running)
            {
                continue;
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
