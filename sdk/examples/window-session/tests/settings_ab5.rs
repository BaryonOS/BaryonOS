//! Orbitaal ab5 "Privacy en beveiliging" (S7) on the native raster: a pixel
//! oracle per theme, the MF2 no-privacy-tint rule, the Tab order and focus
//! ring, and WCAG ratios computed from the token values.
// shortcut: compiled standalone until lib.rs declares `pub mod settings`; then
// import it from the crate instead.
#[allow(dead_code)]
#[path = "../src/settings.rs"]
mod settings;

use nieuw_os_graphics::{tokens, Canvas, Font, Rect, Size, Weight};
use settings::{
    bounds, cell, colors, Colors, Settings, Target, Theme, APPS, HEIGHT, ORDER, SELECTED, STOPS,
    THEMES, WIDTH,
};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

struct Frame {
    pixels: Vec<u32>,
    width: u32,
}
impl Frame {
    fn at(&self, x: i32, y: i32) -> u32 {
        self.pixels[(y as u32 * self.width + x as u32) as usize] & 0xff_ffff
    }
}
fn area(scale: u32) -> Rect {
    Rect::new(0, 0, WIDTH * scale, HEIGHT * scale)
}
fn render(state: &Settings, theme: Theme, scale: u32) -> Frame {
    let a = area(scale);
    let mut pixels = vec![0; (a.width * a.height) as usize];
    let mut canvas = Canvas::new(a, &mut pixels).unwrap();
    state.draw(&mut canvas, a, scale, theme);
    Frame {
        pixels,
        width: a.width,
    }
}
fn key(key: PhysicalKey, action: KeyAction, shift: bool) -> KeyboardEvent {
    KeyboardEvent {
        key,
        action,
        modifiers: KeyboardModifiers {
            left_shift: shift,
            ..KeyboardModifiers::default()
        },
    }
}
fn tab(state: &mut Settings, shift: bool) {
    assert!(state.key(key(PhysicalKey::Tab, KeyAction::Press, shift)));
}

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
/// MF2: Orbitaal neutrals are grey or cool blue-grey. A place colour, or a
/// mint/teal privacy tint, has red or green above blue, or a strong chroma.
fn neutral(c: u32) -> bool {
    let (r, g, b) = ((c >> 16) & 255, (c >> 8) & 255, c & 255);
    r <= b + 2 && g <= b + 2 && b - r.min(g) <= 60
}

#[test]
fn roles_come_from_the_orbitaal_tokens() {
    let light = colors(Theme::Light);
    assert_eq!(
        (light.panel, light.pane, light.inset),
        (0xedf0f7, 0xfbfcfe, 0xffffff)
    );
    for (theme, places, focus, text) in [
        (
            Theme::Dark,
            [
                tokens::dark::PLACE_DEVICE,
                tokens::dark::PLACE_NAS,
                tokens::dark::PLACE_INTERNET,
            ],
            tokens::dark::COLOR_FOCUS,
            tokens::dark::COLOR_TEXT,
        ),
        (
            Theme::Light,
            [
                tokens::light::PLACE_DEVICE,
                tokens::light::PLACE_NAS,
                tokens::light::PLACE_INTERNET,
            ],
            tokens::light::COLOR_FOCUS,
            tokens::light::COLOR_TEXT,
        ),
        (
            Theme::Contrast,
            [
                tokens::contrast::PLACE_DEVICE,
                tokens::contrast::PLACE_NAS,
                tokens::contrast::PLACE_INTERNET,
            ],
            tokens::contrast::COLOR_FOCUS,
            tokens::contrast::COLOR_TEXT,
        ),
    ] {
        let k = colors(theme);
        assert_eq!(k.places, places.map(|c| c & 0xff_ffff), "{theme:?}");
        assert_eq!(k.focus, focus & 0xff_ffff);
        assert_eq!(k.text, text & 0xff_ffff);
        assert_ne!(k.selection, k.panel, "{theme:?}: selection must show");
    }
}

#[test]
fn pixel_oracle_per_theme() {
    let a = area(1);
    let state = Settings::new();
    let body = Font::new(Size::Body, Weight::Regular, false);
    for theme in THEMES {
        let k = colors(theme);
        let f = render(&state, theme, 1);
        // ab5 geometry: 264 px navigation, 640 px cards at x 292.
        let nav = bounds(a, 1, Target::Category(SELECTED));
        assert_eq!((nav.x, nav.width, nav.height), (12, 240, 36));
        let card = settings::matrix_card(a, 1);
        assert_eq!((card.x, card.width), (292, 640));
        // Selected category fill versus an unselected one.
        let other = bounds(a, 1, Target::Category(0));
        let (sx, sy) = (nav.x + nav.width as i32 - 6, nav.y + 18);
        assert_eq!(f.at(sx, sy), k.selection, "{theme:?} selected fill");
        assert_eq!(f.at(sx, other.y + 18), k.panel, "{theme:?} unselected");
        // Notities: device filled, NAS ring and dot, internet unlit.
        let (dev, _) = cell(a, 1, 1, 0);
        assert_eq!(f.at(dev.x + 6, dev.y + 6), k.places[0], "{theme:?} device");
        let (nas, _) = cell(a, 1, 1, 1);
        assert_eq!(
            f.at(nas.x + 1, nas.y + 6),
            k.places[1],
            "{theme:?} NAS ring"
        );
        assert_eq!(f.at(nas.x + 5, nas.y + 5), k.places[1], "{theme:?} NAS dot");
        assert_eq!(f.at(nas.x + 3, nas.y + 6), k.inset, "{theme:?} NAS gap");
        let (off, off_icon) = cell(a, 1, 1, 2);
        assert_eq!(f.at(off.x + 1, off.y + 6), k.subtle, "{theme:?} unlit node");
        assert_eq!(f.at(off.x + 6, off.y + 6), k.inset, "{theme:?} unlit open");
        // Webvenster asks for internet: an open ring in the place colour.
        let (ask, _) = cell(a, 1, 2, 2);
        assert_eq!(
            f.at(ask.x + 1, ask.y + 6),
            k.places[2],
            "{theme:?} ask ring"
        );
        assert_eq!(f.at(ask.x + 6, ask.y + 6), k.inset, "{theme:?} ask open");
        // "geen" in the subtle text colour, granted text in the text colour.
        let glyphs = |icon: Rect, ink: u32, text: &str| {
            let w = body.measure(text) as i32;
            (icon.x + 22..icon.x + 22 + w)
                .flat_map(|x| (icon.y - 4..icon.y + 20).map(move |y| (x, y)))
                .filter(|&(x, y)| f.at(x, y) == ink)
                .count()
        };
        assert!(glyphs(off_icon, k.subtle, "geen") > 0, "{theme:?} geen ink");
        if k.subtle != k.text {
            assert_eq!(glyphs(off_icon, k.text, "geen"), 0, "{theme:?} geen");
        }
        let (_, rw_icon) = cell(a, 1, 1, 0);
        assert!(glyphs(rw_icon, k.text, "lezen, wijzigen") > 0, "{theme:?}");
    }
}

#[test]
fn ask_cell_has_no_halo() {
    let a = area(1);
    for theme in THEMES {
        let k = colors(theme);
        let f = render(&Settings::new(), theme, 1);
        let (node, icon) = cell(a, 1, 2, 2);
        assert_eq!(APPS[1].access[2], settings::Access::Ask);
        let (cx, cy) = (node.x as f64 + 6.0, node.y as f64 + 6.0);
        let mut checked = 0;
        for y in node.y - 7..node.y + 19 {
            for x in node.x - 7..icon.x {
                let d = ((x as f64 + 0.5 - cx).powi(2) + (y as f64 + 0.5 - cy).powi(2)).sqrt();
                if (7.0..=12.5).contains(&d) {
                    assert_eq!(f.at(x, y), k.inset, "{theme:?} halo at {x},{y}");
                    checked += 1;
                }
            }
        }
        assert!(checked > 150, "{checked}");
    }
}

/// MF2: outside the place nodes and place icons every pixel is neutral, in
/// every theme and at 100 % and 200 %.
#[test]
fn no_privacy_tint_outside_nodes_and_icons() {
    for scale in [1, 2] {
        let a = area(scale);
        let mut marks = Vec::new();
        for row in 0..=APPS.len() {
            for col in 0..3 {
                let (node, icon) = cell(a, scale, row, col);
                marks.extend([node, icon]);
            }
        }
        for theme in THEMES {
            let f = render(&Settings::new(), theme, scale);
            let mut tinted = 0;
            for y in 0..a.height as i32 {
                for x in 0..a.width as i32 {
                    if !marks.iter().any(|m| m.contains(x, y)) && !neutral(f.at(x, y)) {
                        tinted += 1;
                    }
                }
            }
            assert_eq!(tinted, 0, "{theme:?} at {scale}x: tinted pixels");
            // The place colours do appear on the marks.
            let k: Colors = colors(theme);
            for place in k.places {
                assert!(f.pixels.iter().any(|&p| p & 0xff_ffff == place));
            }
        }
    }
}

#[test]
fn tab_order_follows_ab5() {
    let names: Vec<&str> = ORDER.iter().map(|t| t.name()).collect();
    assert_eq!(
        names,
        [
            "Zoek in Instellingen",
            "Systeem",
            "Apparaten",
            "Netwerk en internet",
            "Weergave",
            "Apps",
            "Gebruikers",
            "Opslag en NAS",
            "Tijd en taal",
            "Toegankelijkheid",
            "Privacy en beveiliging",
            "Updates",
            "Over Baryon OS",
            "Notities beheren",
            "Webvenster beheren",
            "Foto's beheren",
            "Assistent gebruiken",
            "Assistent beheren",
            "Na 5 minuten",
            "Herstelcode bewaard op papier · 2 nov.",
        ]
    );
    let mut state = Settings::new();
    assert_eq!(state.focused(), Target::Search);
    assert!(!state.focus_visible());
    for step in 1..=STOPS {
        tab(&mut state, false);
        assert_eq!(state.focused(), ORDER[step % STOPS]);
    }
    tab(&mut state, true);
    assert_eq!(state.focused(), Target::Lock(1));
    // Release and unrelated keys pass through to the shell.
    assert!(!state.key(key(PhysicalKey::Tab, KeyAction::Release, false)));
    assert!(!state.key(key(PhysicalKey::Escape, KeyAction::Press, false)));
}

#[test]
fn focus_ring_is_keyboard_only_outside_controls_inside_rows() {
    let a = area(1);
    for theme in THEMES {
        let k = colors(theme);
        let mut state = Settings::new();
        let manage = ORDER.iter().position(|&t| t == Target::Manage(1)).unwrap();
        for _ in 0..manage {
            tab(&mut state, false);
        }
        let b = bounds(a, 1, Target::Manage(1));
        let mid = b.y + b.height as i32 / 2;
        let f = render(&state, theme, 1);
        // Control: 2 px ring 2 px outside the button.
        assert_eq!(f.at(b.x - 3, mid), k.focus, "{theme:?} outer ring");
        assert_ne!(f.at(b.x - 1, mid), k.focus, "{theme:?} ring offset");
        // Pointer focus on the same control shows no ring.
        assert!(state.pointer(a, 1, b.x + 4, mid));
        assert_eq!(state.focused(), Target::Manage(1));
        let f = render(&state, theme, 1);
        assert_eq!(f.at(b.x - 3, mid), k.inset, "{theme:?} pointer: no ring");
        // Row: the ring sits inside the selected category.
        while state.focused() != Target::Category(SELECTED) {
            tab(&mut state, true);
        }
        let row = bounds(a, 1, Target::Category(SELECTED));
        let f = render(&state, theme, 1);
        let row_mid = row.y + row.height as i32 / 2;
        assert_eq!(f.at(row.x + 1, row_mid), k.focus, "{theme:?} inset ring");
        assert_eq!(f.at(row.x - 1, row_mid), k.panel, "{theme:?} not outside");
    }
}

#[test]
fn switch_toggles_once_per_press() {
    let a = area(1);
    let mut state = Settings::new();
    assert!(state.assistant);
    while state.focused() != Target::Switch {
        tab(&mut state, false);
    }
    assert!(state.key(key(PhysicalKey::Space, KeyAction::Press, false)));
    assert!(state.key(key(PhysicalKey::Space, KeyAction::Repeat, false)));
    assert!(!state.assistant);
    let b = bounds(a, 1, Target::Switch);
    let k = colors(Theme::Light);
    let off = render(&state, Theme::Light, 1);
    assert_eq!(off.at(b.x + b.width as i32 - 8, b.y + 12), k.inset);
    assert!(state.pointer(a, 1, b.x + 4, b.y + 4));
    assert!(state.assistant && !state.focus_visible());
    let on = render(&state, Theme::Light, 1);
    assert_eq!(on.at(b.x + 6, b.y + 12), k.text);
}

#[test]
fn contrast_from_token_values_in_all_themes() {
    for theme in THEMES {
        let k = colors(theme);
        let text_min = if theme == Theme::Contrast { 7.0 } else { 4.5 };
        let backgrounds = [k.panel, k.pane, k.inset, k.selection];
        for bg in backgrounds {
            for fg in [k.text, k.muted, k.subtle] {
                let r = ratio(fg, bg);
                assert!(r >= text_min, "{theme:?} text {fg:06x} on {bg:06x}: {r:.2}");
            }
            let r = ratio(k.focus, bg);
            assert!(r >= 3.0, "{theme:?} focus on {bg:06x}: {r:.2}");
        }
        assert!(ratio(k.tile_fg, k.tile) >= text_min, "{theme:?} tile");
        // UI components on the card: place nodes, field border, switch track.
        for ui in [k.places[0], k.places[1], k.places[2], k.line_strong, k.text] {
            let r = ratio(ui, k.inset);
            assert!(r >= 3.0, "{theme:?} UI {ui:06x}: {r:.2}");
        }
    }
}
