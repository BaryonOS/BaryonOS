//! Native design constants from the one Orbital v2 token source:
//! `ui/design/system/tokens.source.json`, generated into
//! `nieuw_os_graphics::tokens` by `tools/gen_design_tokens.py`. Colours are the
//! default (dark) Orbital theme roles of `theme::ORBITAAL_DARK`; renderers that
//! switch theme take their roles from the active `Palette` instead.
use nieuw_os_graphics::{
    theme::{rgb, ORBITAAL_DARK as THEME},
    tokens::{self, component},
};

pub const BACKGROUND: u32 = THEME.background;
pub const SURFACE: u32 = THEME.surface;
pub const TEXT: u32 = THEME.text;
pub const MUTED: u32 = THEME.muted;
pub const ACCENT: u32 = THEME.accent;
pub const BORDER: u32 = THEME.border;
/// The error colour the native shell draws today. `--color-danger` (no status
/// hue, S0 D1) is not used yet: the status text needs a non-colour error cue
/// first, and the Kern warning icon token is reserved for trusted surfaces.
pub const DANGER: u32 = rgb(tokens::dark::MATERIAL_KERN_WARN_IC);
pub const SPACE: u32 = tokens::SPACE_1;
pub const PAD: u32 = tokens::SPACE_6;
/// `--space-panel`: the inset of controls inside a workspace panel or dialog.
pub const PANEL_INSET: u32 = tokens::SPACE_PANEL;
/// `--space-gap`: between neighbouring rows and options of a grid.
pub const GAP: u32 = tokens::SPACE_GAP;
// Board component geometry (`tokens::component`, from the board selectors).
/// `.btn`: toolbar, list and form actions.
pub const BUTTON_HEIGHT: u32 = component::button::HEIGHT;
/// `.btn.lg`: confirm/cancel actions of dialogs and workspace forms.
pub const DIALOG_BUTTON_HEIGHT: u32 = component::button_large::HEIGHT;
/// Icon-only `.btn`: a square of the button height.
pub const ICON_BUTTON: u32 = component::button::HEIGHT;
pub const BUTTON_GAP: u32 = component::button::GAP;
/// `.inp`: search and form text fields.
pub const FIELD_HEIGHT: u32 = component::field::HEIGHT;
/// `.row`: option and list rows of the workspace forms.
pub const ROW_HEIGHT: u32 = component::row::HEIGHT;
/// Stacked rows and `.btn.lg` footers: the 44 px control plus `--space-1`.
pub const ROW_PITCH: u32 = ROW_HEIGHT + SPACE;
/// Below this height a page with one task puts its title and controls in one row.
pub const COMPACT: u32 = 400;
/// `.inp` text inset.
pub const FIELD_INSET: u32 = component::field::INSET;
/// `.btn` and `.inp` corners (`--radius-control`).
pub const CONTROL_RADIUS: u32 = component::button::RADIUS;
/// `.btn.lg` corners (`--radius-control-large`).
pub const DIALOG_BUTTON_RADIUS: u32 = component::button_large::RADIUS;
/// `.row` corners (`--radius-row`).
pub const ROW_RADIUS: u32 = component::row::RADIUS;
/// `.ds-menu` (`--radius-card`).
pub const MENU_RADIUS: u32 = tokens::RADIUS_CARD;
/// Dialogs (`--radius-window`).
pub const DIALOG_RADIUS: u32 = component::window::RADIUS;

// shortcut: hand-written PRODUCT-SPEC text line height (no board line token for
// the mono editor yet), replace when the editor moves to a `--type-*-line` token.
pub const LINE_HEIGHT: u32 = 24;
// Shell, dock and menu navigation retain their continuous outline.
pub const NAVIGATION_FOCUS_WIDTH: u32 = 3;
// Canvas strokes inward. Include the 2 px gap in the total outset.
pub const FOCUS_WIDTH: u32 = 2;
pub const FOCUS_OFFSET: u32 = FOCUS_WIDTH + 2;

#[cfg(test)]
mod tests {
    use super::*;
    use nieuw_os_graphics::tokens::dark;

    #[test]
    fn constants_come_from_the_orbital_token_source() {
        assert_eq!(BACKGROUND, rgb(dark::COLOR_SURFACE_PANEL));
        assert_eq!(SURFACE, rgb(dark::COLOR_SURFACE));
        assert_eq!(TEXT, rgb(dark::COLOR_TEXT));
        assert_eq!(MUTED, rgb(dark::COLOR_TEXT_MUTED));
        assert_eq!(ACCENT, rgb(dark::COLOR_FOCUS));
        assert_eq!(BORDER, rgb(dark::COLOR_LINE));
        assert_eq!(DANGER, rgb(dark::MATERIAL_KERN_WARN_IC));
        // Board geometry: 4/8/16/24 spacing, `.btn` 36, `.btn.lg`/`.row` 44 at a
        // 48 pitch, 10/11/13/14/16 corners.
        assert_eq!((SPACE, GAP, PANEL_INSET, PAD), (4, 8, 16, 24));
        assert_eq!((ROW_PITCH, FIELD_INSET), (48, 12));
        assert_eq!((ROW_RADIUS, DIALOG_BUTTON_RADIUS), (10, 13));
        assert_eq!((BUTTON_HEIGHT, FIELD_HEIGHT, ICON_BUTTON), (36, 36, 36));
        assert_eq!((DIALOG_BUTTON_HEIGHT, ROW_HEIGHT), (44, 44));
        assert_eq!((CONTROL_RADIUS, MENU_RADIUS, DIALOG_RADIUS), (11, 14, 16));
    }
}
