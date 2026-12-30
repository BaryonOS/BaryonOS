//! Shared palettes and clipped wallpaper for the native desktop.
//! Consumers may pass different palettes; these do not confer trusted UI rights.
use crate::{blend, tokens, Canvas, Rect};

#[path = "binding.rs"]
mod binding;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Palette {
    pub desktop_start: u32,
    pub desktop_end: u32,
    pub glow: u32,
    pub surface: u32,
    pub background: u32,
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
    pub accent_soft: u32,
    pub border: u32,
}
/// App-local high contrast: explicit roles, never a filter over default pixels.
pub const HIGH_CONTRAST: Palette = Palette {
    desktop_start: 0,
    desktop_end: 0,
    glow: 0,
    surface: 0,
    background: 0,
    text: 0xffffff,
    muted: 0xb8b8b8,
    accent: 0xffff00,
    accent_soft: 0x00ffff,
    border: 0xffffff,
};
pub const HIGH_CONTRAST_DANGER: u32 = 0xffb4b4;
/// Drops the token alpha: `Palette` roles are opaque `0xRRGGBB`.
pub const fn rgb(argb: u32) -> u32 {
    argb & 0x00ff_ffff
}
/// Source-over composite of a `0xAARRGGBB` token onto an opaque colour, rounded like `blend`.
const fn over(front: u32, back: u32) -> u32 {
    let a = front >> 24;
    let mut result = 0;
    let mut shift = 0;
    while shift < 24 {
        let c = (((front >> shift) & 255) * a + ((back >> shift) & 255) * (255 - a) + 127) / 255;
        result |= c << shift;
        shift += 8;
    }
    result
}
/// Orbitaal palette from the generated `tokens` theme module `$t`. Role mapping:
///
/// | Palette field   | Orbitaal token (`tokens::<theme>::`)                      |
/// |-----------------|-----------------------------------------------------------|
/// | `desktop_start` | `COLOR_BG`                                                |
/// | `desktop_end`   | `COLOR_SURFACE_SURROUND`                                  |
/// | `glow`          | `COLOR_SILVER` (rim light)                                |
/// | `surface`       | `COLOR_SURFACE`                                           |
/// | `background`    | `COLOR_SURFACE_PANEL`                                     |
/// | `text`          | `COLOR_TEXT`                                              |
/// | `muted`         | `COLOR_TEXT_MUTED`                                        |
/// | `accent`        | `COLOR_FOCUS` (Orbitaal has no accent hue: colour = place) |
/// | `accent_soft`   | `COLOR_SELECTION` composited over `COLOR_SURFACE`         |
/// | `border`        | `COLOR_LINE`                                              |
macro_rules! orbitaal {
    ($t:ident) => {
        Palette {
            desktop_start: rgb(tokens::$t::COLOR_BG),
            desktop_end: rgb(tokens::$t::COLOR_SURFACE_SURROUND),
            glow: rgb(tokens::$t::COLOR_SILVER),
            surface: rgb(tokens::$t::COLOR_SURFACE),
            background: rgb(tokens::$t::COLOR_SURFACE_PANEL),
            text: rgb(tokens::$t::COLOR_TEXT),
            muted: rgb(tokens::$t::COLOR_TEXT_MUTED),
            accent: rgb(tokens::$t::COLOR_FOCUS),
            accent_soft: over(tokens::$t::COLOR_SELECTION, tokens::$t::COLOR_SURFACE),
            border: rgb(tokens::$t::COLOR_LINE),
        }
    };
}
/// Orbital dark (default) theme.
pub const ORBITAAL_DARK: Palette = orbitaal!(dark);
/// Orbitaal light theme.
pub const ORBITAAL_LIGHT: Palette = orbitaal!(light);
/// Orbitaal high-contrast theme: opaque black surfaces, white text, yellow focus.
pub const ORBITAAL_CONTRAST: Palette = orbitaal!(contrast);

/// The compositor's confirmed colour choice for an application window.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OrbitalTheme {
    Dark,
    Light,
    Contrast,
}

impl OrbitalTheme {
    pub const fn from_appearance(high_contrast: bool, light: bool) -> Self {
        if high_contrast {
            Self::Contrast
        } else if light {
            Self::Light
        } else {
            Self::Dark
        }
    }

    pub const fn palette(self) -> Palette {
        match self {
            Self::Dark => ORBITAAL_DARK,
            Self::Light => ORBITAAL_LIGHT,
            Self::Contrast => ORBITAAL_CONTRAST,
        }
    }
}
/// Shell text roles over the actual wallpaper, including its haze and ribbon.
/// SHELL_MUTED preserves main's current status-grey role; clipping tests cover
/// the integrated palette.
pub const SHELL_TEXT: u32 = 0xf0eee8;
pub const SHELL_MUTED: u32 = 0xaaa9b2;
pub const SHELL_LINE: u32 = 0x565861;
pub const SHADOW: u32 = 0x000000;
/// Soft radial light: `max` at the centre, fading to 0 at `radius2` (squared).
fn glow(x: i64, y: i64, cx: i64, cy: i64, radius2: i64, max: i64) -> u8 {
    let d = (x - cx).pow(2) + (y - cy).pow(2);
    ((radius2 - d).max(0) * max / radius2) as u8
}
/// Draw Binding for Orbital dark and Dageraad for light.
pub fn wallpaper(canvas: &mut Canvas<'_>, screen: Rect, p: Palette) {
    if screen.width == 0 || screen.height == 0 {
        return;
    }
    if p == ORBITAAL_DARK || p == ORBITAAL_LIGHT {
        binding::wallpaper(canvas, screen, p == ORBITAAL_LIGHT);
        return;
    }
    // High contrast has no decorative backdrop: one opaque background colour.
    if p == ORBITAAL_CONTRAST {
        canvas.fill_rect(screen, p.desktop_start);
        return;
    }
    let (w, h) = (i64::from(screen.width), i64::from(screen.height));
    let (cx, cy, radius) = (w / 2, h * 12 / 5, h * 7 / 4);
    let rim = (h / 360).max(1);
    // Every fade remains defined, including on screens only one pixel high.
    let upper_haze = (h / 3).max(1);
    let thin_haze = (h / 40).max(1);
    let planet_fade = (h / 7).max(1);
    let glow_radius2 = ((h * h) / 3).max(1);
    let b = canvas.bounds();
    for dy in 0..b.height {
        for dx in 0..b.width {
            let x = b.x.saturating_add(dx as i32);
            let y = b.y.saturating_add(dy as i32);
            if !screen.contains(x, y) {
                continue;
            }
            let (px, py) = (
                i64::from(x) - i64::from(screen.x),
                i64::from(y) - i64::from(screen.y),
            );
            // Distance in 1/16 px keeps the thin rim line antialiased.
            let fine = ((px - cx).pow(2) * 256 + (py - cy).pow(2) * 256)
                .unsigned_abs()
                .isqrt() as i64
                - radius * 16;
            let d = fine / 16;
            let c = if d > 0 {
                // Sky: near-black above, the deep token blue towards the horizon.
                let mut c = blend(
                    p.desktop_start,
                    0x01040a,
                    (255 - (d * 255 / h).min(255)) as u8,
                );
                c = blend(p.glow, c, glow(px, py, w / 6, h * 3 / 5, glow_radius2, 120));
                c = blend(
                    0x1fa58f,
                    c,
                    ((upper_haze - d).max(0) * 170 / upper_haze) as u8,
                );
                c = blend(
                    0x7fe6cf,
                    c,
                    ((thin_haze - d).max(0) * 150 / thin_haze) as u8,
                );
                let hash = ((px * 73_856_093) ^ (py * 19_349_663)).rem_euclid(1_543);
                if hash == 0 && d > h / 4 {
                    c = blend(0xffffff, c, (90 + (px + py).rem_euclid(120)) as u8);
                }
                c
            } else {
                // Planet: almost black, faintly lit just under the rim.
                blend(
                    0x0d3036,
                    0x02060b,
                    ((planet_fade + d).max(0) * 200 / planet_fade) as u8,
                )
            };
            let line = ((rim * 32 - fine.abs()).max(0) * 255 / (rim * 32)) as u8;
            canvas.pixel(x, y, blend(0xe6fff8, c, line));
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    /// WCAG 2.x relative luminance of a `0xRRGGBB` colour.
    fn luminance(c: u32) -> f64 {
        let lin = |v: u32| {
            let s = f64::from(v & 255) / 255.0;
            if s <= 0.040_45 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c >> 16) + 0.7152 * lin(c >> 8) + 0.0722 * lin(c)
    }
    fn ratio(a: u32, b: u32) -> f64 {
        let (x, y) = (luminance(a), luminance(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn anchors_match_tokens_source() {
        assert_eq!(tokens::dark::COLOR_BG, 0xff07_0912);
        assert_eq!(tokens::light::COLOR_TEXT, 0xff11_1726);
        assert_eq!(tokens::contrast::COLOR_FOCUS, 0xffff_e34d);
        // rgba(255,93,80,.5): alpha 127.5 rounds half up to 0x80.
        assert_eq!(tokens::dark::PLACE_INTERNET_LINE, 0x80ff_5d50);
        assert_eq!(tokens::contrast::COLOR_BLADE_GLOW, 0);
        assert_eq!(
            tokens::dark::contrast_increased::COLOR_TEXT_MUTED,
            0xffe2_e6f0
        );
        assert_eq!(
            tokens::light::transparency_opaque::MATERIAL_GLASS,
            0xfff2_f5fa
        );
        assert_eq!(tokens::RADIUS_WINDOW, 16);
        assert_eq!(tokens::TYPE_BODY_SIZE, 15);
        assert_eq!(ORBITAAL_DARK.text, 0xeef1f8);
        assert_eq!(ORBITAAL_CONTRAST.accent_soft, 0x333333);
    }

    #[test]
    fn contrast_theme_text_keeps_seven_to_one() {
        use tokens::contrast as c;
        for bg in [
            c::COLOR_BG,
            c::COLOR_SURFACE,
            c::COLOR_SURFACE_RAISED,
            c::COLOR_SURFACE_PANEL,
        ] {
            for fg in [
                c::COLOR_TEXT,
                c::COLOR_TEXT_MUTED,
                c::COLOR_TEXT_SUBTLE,
                c::COLOR_FOCUS,
            ] {
                assert!(ratio(rgb(fg), rgb(bg)) >= 7.0, "{fg:08x} on {bg:08x}");
            }
        }
        assert!(ratio(rgb(c::MATERIAL_KERN_TX2), rgb(c::MATERIAL_KERN_BG)) >= 7.0);
        assert!(
            ratio(
                rgb(c::COLOR_BUTTON_PRIMARY_TEXT),
                rgb(c::COLOR_BUTTON_PRIMARY_BG_START)
            ) >= 7.0
        );
        let p = ORBITAAL_CONTRAST;
        for bg in [p.surface, p.background, p.accent_soft] {
            assert!(ratio(p.text, bg) >= 7.0 && ratio(p.muted, bg) >= 7.0);
        }
    }

    #[test]
    fn dawn_centres_and_crops_the_board_without_stretching_its_charges() {
        for (w, h, dx, dy) in [(1440, 900, 0, 0), (1440, 720, 0, 90), (960, 900, 240, 0)] {
            let screen = Rect::new(-20, 33, w, h);
            for (x, y) in [(878, 198), (605, 630), (1296, 477)] {
                let x = x - dx + screen.x;
                let y = y - dy + screen.y;
                if !screen.contains(x, y) {
                    continue;
                }
                let mut tile = [0; 32 * 8];
                wallpaper(
                    &mut Canvas::new(Rect::new(x - 16, y - 4, 32, 8), &mut tile).unwrap(),
                    screen,
                    ORBITAAL_LIGHT,
                );
                assert_eq!(tile[4 * 32 + 16], rgb(u32::MAX));
                assert_ne!(tile[4 * 32], rgb(u32::MAX));
                for (i, pixel) in tile.iter().enumerate() {
                    let one = Rect::new(x - 16 + i as i32 % 32, y - 4 + i as i32 / 32, 1, 1);
                    let mut sample = [0];
                    wallpaper(
                        &mut Canvas::new(one, &mut sample).unwrap(),
                        screen,
                        ORBITAAL_LIGHT,
                    );
                    assert_eq!(*pixel, sample[0]);
                }
            }
        }
    }

    #[test]
    fn contrast_wallpaper_is_one_opaque_colour_and_respects_clipping() {
        // Any value the contrast fill cannot produce.
        let sentinel = u32::MAX;
        let mut pixels = [sentinel; 64];
        let mut canvas = Canvas::new(Rect::new(0, 0, 8, 8), &mut pixels).unwrap();
        wallpaper(&mut canvas, Rect::new(0, 0, 8, 4), ORBITAAL_CONTRAST);
        assert!(pixels[..32]
            .iter()
            .all(|p| *p == ORBITAAL_CONTRAST.desktop_start));
        assert!(pixels[32..].iter().all(|p| *p == sentinel));
        // The dark wallpaper is not a flat fill.
        let mut dark = [0; 64];
        let mut canvas = Canvas::new(Rect::new(0, 0, 8, 8), &mut dark).unwrap();
        wallpaper(&mut canvas, Rect::new(0, 0, 8, 8), ORBITAAL_DARK);
        assert!(dark.iter().any(|p| *p != 0));
    }
}
