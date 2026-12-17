//! Native design constants from the one Orbital v2 token source:
//! `ui/design/system/tokens.source.json`, generated into
//! `nieuw_os_graphics::tokens` by `tools/gen_design_tokens.py`. Colours are the
//! default (dark) Orbital theme roles of `theme::ORBITAAL_DARK`; renderers that
//! switch theme take their roles from the active `Palette` instead.
use nieuw_os_graphics::{
    theme::{rgb, ORBITAAL_DARK as THEME},
    tokens,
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
/// Pixel-neutral in slice 1: `--radius-tile-small` (8) keeps today's control
/// corners; slice 2 moves controls to `--radius-control` (11).
pub const CONTROL_RADIUS: u32 = tokens::RADIUS_TILE_SMALL;
/// Menus and dialogs: `--radius-card` (14).
pub const SURFACE_RADIUS: u32 = tokens::RADIUS_CARD;

// These are the existing PRODUCT-SPEC typography/control contracts, not a
// separate color/token table. No animation is introduced in this slice.
pub const LINE_HEIGHT: u32 = 24;
pub const CONTROL_HEIGHT: u32 = 44;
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
        // Slice 1 keeps the shipped geometry: 4/24 spacing, 8/14 corners.
        assert_eq!((SPACE, PAD), (4, 24));
        assert_eq!((CONTROL_RADIUS, SURFACE_RADIUS), (8, 14));
    }
}
