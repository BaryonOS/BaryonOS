//! Orbitaal settings token and native raster contracts. The old illustrative
//! permission matrix is deliberately absent: a product cannot display grants
//! or recovery material that no trusted service supplied.
use nieuw_os_graphics::text::labels::UI;
use nieuw_os_graphics::{tokens, Canvas, Font, Rect, Size, Weight};
use nieuw_os_window_session::settings::{self, colors, Settings, Target, Theme, View, THEMES};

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
fn roles_come_from_the_orbitaal_tokens() {
    let light = colors(Theme::Light);
    assert_eq!(
        (light.panel, light.pane, light.inset),
        (0xfffdf9, 0xfffdf9, 0xffffff)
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
            tokens::dark::HORIZON_INK,
        ),
        (
            Theme::Light,
            [
                tokens::light::PLACE_DEVICE,
                tokens::light::PLACE_NAS,
                tokens::light::PLACE_INTERNET,
            ],
            tokens::light::COLOR_FOCUS,
            tokens::light::HORIZON_INK,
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

fn render(state: &Settings, scale: u32) -> Vec<u32> {
    let area = Rect::new(0, 0, 960 * scale, 690 * scale);
    let mut pixels = vec![0; (area.width * area.height) as usize];
    let mut c = Canvas::new(area, &mut pixels).unwrap();
    state.draw(
        &mut c,
        area,
        scale,
        View {
            query: "",
            focus: 0,
            reduced_motion: true,
            pointer: (settings::PointerSize::Standard, false),
            app_count: 2,
            network_detail: "Netwerk niet beschikbaar",
            persistent: false,
            kept: UI.temporary(),
        },
    );
    pixels
}

#[test]
fn keyboard_focus_distinguishes_controls_from_rows() {
    let mut state = Settings::new();
    for theme in THEMES {
        assert_eq!(state.theme(), theme);
        let k = colors(theme);
        for scale in [1, 2] {
            let area = Rect::new(0, 0, 960 * scale, 690 * scale);
            let mut view = View {
                query: "",
                focus: 0,
                reduced_motion: true,
                pointer: (settings::PointerSize::Standard, false),
                app_count: 2,
                network_detail: "",
                persistent: false,
                kept: UI.temporary(),
            };
            let shown = state;
            let entries = shown.controls(area, scale, view);
            for target in [
                Target::Search,
                Target::Category(0),
                Target::Lock,
                Target::Back,
            ] {
                let (index, entry) = entries
                    .iter()
                    .flatten()
                    .enumerate()
                    .find(|(_, entry)| entry.target == target)
                    .unwrap();
                view.focus = index;
                let b = entry.bounds;
                let x = b.x as u32;
                let mid = b.y as u32 + b.height / 2;
                for visible in [true, false] {
                    state.set_focus_visible(visible);
                    let mut pixels = vec![0; (area.width * area.height) as usize];
                    let mut c = Canvas::new(area, &mut pixels).unwrap();
                    state.draw(&mut c, area, scale, view);
                    let at = |x: u32| pixels[(mid * area.width + x) as usize] & 0xff_ffff;
                    if matches!(target, Target::Category(_) | Target::Back) {
                        assert_eq!(at(x + scale) == k.focus, visible, "{theme:?} {target:?}");
                        assert_ne!(at(x - scale), k.focus);
                    } else {
                        for distance in 1..=4 * scale {
                            assert_eq!(
                                at(x - distance) == k.focus,
                                visible && distance > 2 * scale,
                                "{theme:?} {target:?} scale={scale} distance={distance}"
                            );
                        }
                    }
                }
            }
        }
        state.cycle_theme();
    }
}

#[test]
fn settings_use_orbital_symbols() {
    use nieuw_os_graphics::icon::orbital::Symbol;
    let mut state = Settings::new();
    state.select(8);
    let k = colors(state.theme());
    for scale in [1, 2] {
        let s = scale as i32;
        let width = 960 * scale;
        let selected = render(&state, scale);
        let initial = render(&Settings::new(), scale);
        let area = Rect::new(0, 0, width, 690 * scale);
        let entries = state.controls(
            area,
            scale,
            View {
                query: "",
                focus: 0,
                reduced_motion: true,
                pointer: (settings::PointerSize::Standard, false),
                app_count: 2,
                network_detail: "",
                persistent: false,
                kept: UI.temporary(),
            },
        );
        let row = |target| {
            let b = entries
                .iter()
                .flatten()
                .find(|e| e.target == target)
                .unwrap()
                .bounds;
            Rect::new(
                b.x + 10 * s,
                b.y + (b.height as i32 - 18 * s) / 2,
                18 * scale,
                18 * scale,
            )
        };
        let header = Rect::new(16 * s, 12 * s, 20 * scale, 20 * scale);
        for (pixels, r, symbol, color, background) in [
            (&initial, header, Symbol::Settings, k.text, k.panel),
            (
                &initial,
                row(Target::Category(8)),
                Symbol::Accessibility,
                k.muted,
                k.panel,
            ),
            (
                &selected,
                row(Target::Category(8)),
                Symbol::Accessibility,
                k.muted,
                k.selection,
            ),
            (
                &selected,
                row(Target::Motion),
                Symbol::Check,
                k.muted,
                k.inset,
            ),
            (
                &selected,
                row(Target::StickyKeys),
                Symbol::Keyboard,
                k.muted,
                k.inset,
            ),
            (
                &selected,
                row(Target::KeepPointer),
                Symbol::Visible,
                k.muted,
                k.inset,
            ),
            (
                &selected,
                row(Target::TextSize),
                Symbol::Accessibility,
                k.muted,
                k.inset,
            ),
        ] {
            let mut expected = vec![background; (r.width * r.height) as usize];
            Canvas::new(r, &mut expected)
                .unwrap()
                .symbol(r, symbol, color);
            for y in 0..r.height {
                for x in 0..r.width {
                    let got =
                        pixels[((r.y as u32 + y) * width + r.x as u32 + x) as usize] & 0xff_ffff;
                    let want = expected[(y * r.width + x) as usize] & 0xff_ffff;
                    assert_eq!(got, want, "{symbol:?} {scale}x at {x},{y}");
                }
            }
        }
    }
}

#[test]
fn raster_uses_the_selected_theme_in_both_columns_at_both_scales() {
    let mut state = Settings::new();
    for theme in THEMES {
        assert_eq!(state.theme(), theme);
        let k = colors(theme);
        for scale in [1, 2] {
            let pixels = render(&state, scale);
            let at =
                |x: u32, y: u32| pixels[(y * scale * 960 * scale + x * scale) as usize] & 0xff_ffff;
            assert_eq!(at(4, 300), k.panel);
            assert_eq!(at(950, 300), k.pane);
            assert_eq!(at(264, 300), k.line);
            let area = Rect::new(0, 0, 960 * scale, 690 * scale);
            let selected = state
                .controls(
                    area,
                    scale,
                    View {
                        query: "",
                        focus: 0,
                        reduced_motion: true,
                        pointer: (settings::PointerSize::Standard, false),
                        app_count: 2,
                        network_detail: "Netwerk niet beschikbaar",
                        persistent: false,
                        kept: UI.temporary(),
                    },
                )
                .into_iter()
                .flatten()
                .find(|e| e.target == Target::Category(settings::SELECTED))
                .unwrap();
            let x = selected.bounds.x as u32 + selected.bounds.width - 8 * scale;
            let y = selected.bounds.y as u32 + selected.bounds.height / 2;
            assert_eq!(
                pixels[(y * 960 * scale + x) as usize] & 0xff_ffff,
                k.selection
            );
        }
        state.cycle_theme();
    }
}

#[test]
fn settings_do_not_draw_the_old_invented_permission_matrix() {
    let mut state = Settings::new();
    for _ in THEMES {
        let theme = state.theme();
        let k = colors(theme);
        for scale in [1, 2] {
            let pixels = render(&state, scale);
            // Place colours signalled invented per-app grants in the prototype.
            // No provider has supplied such a grant, so none may be drawn.
            for place in k.places {
                assert!(!pixels.iter().any(|pixel| pixel & 0xff_ffff == place));
            }
            // The approved Light base is warm. Only accept its actual
            // antialiasing ramps alongside the existing neutral colours.
            let mut warm = std::collections::BTreeSet::new();
            if theme == Theme::Light {
                for fg in [
                    k.text,
                    k.muted,
                    k.selection,
                    k.line,
                    k.line_strong,
                    k.inset,
                    k.focus,
                ] {
                    for alpha in 0..=255 {
                        warm.insert(nieuw_os_graphics::blend(fg, k.panel, alpha));
                    }
                }
            }
            for (index, pixel) in pixels.iter().enumerate() {
                let rgb = pixel & 0xff_ffff;
                let r = (rgb >> 16) & 0xff;
                let g = (rgb >> 8) & 0xff;
                let b = rgb & 0xff;
                assert!(
                    (r <= b + 2 && g <= b + 2 && b.abs_diff(r.min(g)) <= 60) || warm.contains(&rgb),
                    "{theme:?} scale={scale} pixel {index} colour {rgb:06x} is tinted"
                );
            }
        }
        state.cycle_theme();
    }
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

#[test]
fn settings_search_keeps_the_same_action_for_both_languages() {
    use nieuw_os_graphics::text::labels::{DUTCH, ENGLISH, UI};

    let state = Settings::new();
    for (index, aliases) in [
        (0, [ENGLISH.system(), DUTCH.system()]),
        (1, [ENGLISH.devices(), DUTCH.devices()]),
        (2, ["network", "NETWERK"]),
        (3, [ENGLISH.display(), DUTCH.display()]),
        (4, ["Apps", "apps"]),
        (5, [ENGLISH.users(), DUTCH.users()]),
        (6, ["storage", "opslag"]),
        (7, ["language", "taal"]),
        (8, [ENGLISH.accessibility(), DUTCH.accessibility()]),
        (9, ["security", "beveiliging"]),
        (10, ["Updates", "updates"]),
    ] {
        for query in aliases {
            assert_eq!(state.first_match(query), Some(index), "{query}");
            let entry = state.controls(
                Rect::new(0, 0, 960, 690),
                1,
                View {
                    query,
                    focus: 0,
                    reduced_motion: true,
                    pointer: (settings::PointerSize::Standard, false),
                    app_count: 2,
                    network_detail: "",
                    persistent: false,
                    kept: UI.temporary(),
                },
            )[1]
            .unwrap();
            assert_eq!(entry.target, Target::Category(index), "{query}");
            assert_eq!(entry.label, settings::categories(&UI)[index].0);
        }
    }
    assert_eq!(state.first_match("no such category"), None);
}

#[test]
fn about_aliases_keep_the_active_label_and_open_on_enter() {
    use nieuw_os_graphics::text::labels::{DUTCH, ENGLISH, UI};
    use nieuw_os_window_session::shell::{Page, Shell};
    use ui_core::{KeyAction, KeyboardEvent, PhysicalKey};

    let state = Settings::new();
    for labels in [&ENGLISH, &DUTCH] {
        assert_eq!(labels.product(), "Baryon OS");
        for text in [
            labels.about(),
            labels.welcome(),
            labels.identity(),
            labels.desktop_title(),
        ] {
            assert!(text.contains(labels.product()), "{text}");
        }
    }
    for query in [
        ENGLISH.about(),
        DUTCH.about(),
        "About BaryonOS",
        "Over BaryonOS",
        "Over Baryon OS",
        "about",
        "OVER BARYON",
        "over",
    ] {
        let result = state.controls(
            Rect::new(0, 0, 960, 690),
            1,
            View {
                query,
                focus: 0,
                reduced_motion: true,
                pointer: (settings::PointerSize::Standard, false),
                app_count: 2,
                network_detail: "",
                persistent: false,
                kept: UI.temporary(),
            },
        )[1]
        .unwrap();
        assert_eq!(result.target, Target::About, "{query}");
        assert_eq!(result.label, UI.about());
    }

    let mut shell = Shell::new(false);
    for key in [
        PhysicalKey::F3,
        PhysicalKey::I,
        PhysicalKey::N,
        PhysicalKey::S,
        PhysicalKey::Enter,
        PhysicalKey::O,
        PhysicalKey::V,
        PhysicalKey::E,
        PhysicalKey::R,
        PhysicalKey::Enter,
    ] {
        shell.key(
            KeyboardEvent {
                key,
                action: KeyAction::Press,
                modifiers: Default::default(),
            },
            1280,
            720,
            1,
        );
    }
    assert_eq!(shell.page(), Page::Settings);
    assert_eq!(shell.heading(), UI.about());
    assert!(shell.query().is_empty());
}

#[test]
fn privacy_search_opens_the_category_without_activating_a_control() {
    use nieuw_os_graphics::text::labels::UI;
    use nieuw_os_window_session::shell::{Command, Page, Shell};
    use ui_core::{KeyAction, KeyboardEvent, PhysicalKey::*};

    for query in [[P, R, I, V]] {
        let mut shell = Shell::new(false);
        shell.open(Page::Settings);
        for key in query.into_iter().chain([Enter]) {
            let effect = shell.key(
                KeyboardEvent {
                    key,
                    action: KeyAction::Press,
                    modifiers: Default::default(),
                },
                1280,
                720,
                1,
            );
            assert_eq!(effect.command, Command::None);
        }
        assert_eq!(shell.page(), Page::Settings);
        assert!(shell.query().is_empty());
        assert_eq!(shell.heading(), UI.privacy());
        assert!(shell.notice().is_empty());
        let controls = shell.controls(1280, 720, 1);
        assert_eq!(controls[shell.focus()].unwrap().label, UI.privacy());
        let labels: Vec<_> = controls.into_iter().flatten().map(|c| c.label).collect();
        assert_eq!(
            &labels[1 + settings::CATEGORIES..],
            &[UI.about(), UI.lock(), UI.desktop_documents_on(), UI.close()]
        );
    }
}

#[test]
fn action_aliases_follow_existing_matches_without_duplicate_categories() {
    let state = Settings::new();
    for (query, first) in [
        ("i", Target::Category(1)), // Devices, and privacy by its name
        ("privacy", Target::Category(9)),
    ] {
        let entries = state.controls(
            Rect::new(0, 0, 960, 690),
            1,
            View {
                query,
                focus: 0,
                reduced_motion: true,
                pointer: (settings::PointerSize::Standard, false),
                app_count: 5,
                network_detail: "",
                persistent: false,
                kept: UI.temporary(),
            },
        );
        let rows: Vec<_> = entries.iter().flatten().map(|e| e.target).collect();
        assert_eq!(rows[1], first, "{query}");
        let first_index = state.first_match(query).unwrap();
        assert_eq!(first.action(), 65 + first_index as u8);
        let mut bottom = 0;
        for entry in entries
            .iter()
            .flatten()
            .filter(|e| e.target != Target::Back)
        {
            assert!(entry.bounds.y >= bottom, "{query} {:?}", entry.target);
            bottom = entry.bounds.y + entry.bounds.height as i32;
        }
        assert_eq!(
            rows.iter().filter(|&&t| t == Target::Category(9)).count(),
            1,
            "{query}"
        );
        assert_eq!(rows.last(), Some(&Target::Back));
    }
}

#[test]
fn horizon_navigation_keeps_category_ids_and_uses_space_for_group_headings() {
    let settings = Settings::new();
    let view = View {
        query: "",
        focus: 0,
        reduced_motion: false,
        pointer: (settings::PointerSize::Standard, false),
        app_count: 2,
        network_detail: "",
        persistent: true,
        kept: UI.saved(),
    };
    for scale in [1, 2] {
        for h in [456, 540, 610, 676, 690] {
            let area = Rect::new(0, 0, 800 * scale, h * scale);
            let controls = settings.controls(area, scale, view);
            let rows: Vec<_> = controls.iter().flatten().take(13).collect();
            assert_eq!(rows[0].target, Target::Search);
            assert_eq!(rows[12].target, Target::About);
            for (row, id) in [0, 3, 1, 2, 6, 4, 5, 9, 8, 7, 10].into_iter().enumerate() {
                let t = rows[row + 1].target;
                assert_eq!(t, Target::Category(id));
                assert_eq!(t.action(), 65 + id as u8);
            }
            for i in 1..=12 {
                let b = rows[i].bounds;
                let prev = rows[i - 1].bounds;
                assert!(b.y >= prev.y + prev.height as i32);
                assert!(b.height >= 24 * scale);
                assert!(b.y as u32 + b.height <= area.height);
                if h >= 676 && [1, 4, 9, 10].contains(&i) {
                    assert!(b.y - prev.y - prev.height as i32 >= 28 * scale as i32);
                }
            }
        }
    }
}

/// A long language: the explanation takes the lines it needs, and the rows
/// make room instead of being drawn over.
#[test]
fn rows_start_below_the_whole_explanation_and_close_keeps_its_text() {
    let long = "Het netwerk is niet beschikbaar. ".repeat(12);
    for (w, h) in [(800, 456), (960, 690)] {
        for scale in [1, 2] {
            let area = Rect::new(0, 0, w * scale, h * scale);
            for category in 0..11 {
                let mut state = Settings::default();
                state.select(category);
                for (query, network_detail) in [("", "Netwerk"), ("", long.as_str()), ("a", "")] {
                    let view = View {
                        query,
                        focus: 0,
                        reduced_motion: true,
                        pointer: (settings::PointerSize::Standard, false),
                        app_count: 8,
                        network_detail,
                        persistent: true,
                        kept: UI.saved(),
                    };
                    let [detail, note, ..] = state.text_bounds(area, scale, view);
                    let end = |b: Rect| b.y + b.height as i32;
                    // Devices and Display have more than one line.
                    let noted = matches!(category, 1 | 3) && query.is_empty();
                    assert_eq!(note.height > 0, noted, "{category}");
                    assert!(!noted || note.y > end(detail) - 1);
                    let text = end(detail).max(end(note));
                    if category == 2 && network_detail.len() > 100 {
                        assert!(detail.height > 4 * 16 * scale, "{detail:?}");
                    }
                    let controls = state.controls(area, scale, view);
                    for control in controls.into_iter().flatten() {
                        let b = control.bounds;
                        assert!(
                            b.y + b.height as i32 <= area.height as i32,
                            "{category} {b:?}"
                        );
                        if control.target == Target::Back {
                            let font = Font::new(Size::Body, Weight::Regular, scale == 2);
                            assert!(b.width >= 118 * scale);
                            assert!(font.measure(control.label) + 44 * scale <= b.width);
                            assert_eq!(b.x + b.width as i32, (area.width - 12 * scale) as i32);
                        } else if b.x > detail.x - 1 {
                            assert!(b.y >= text + 12 * scale as i32, "{category} {b:?}");
                            assert!(b.y >= 144 * scale as i32);
                        }
                    }
                }
            }
        }
    }
}

/// A setting that fits is one text, so its value stays on the same pixels. In a
/// narrow window the whole value goes below the name.
#[test]
fn a_row_shows_the_whole_value_of_its_setting() {
    let (mut whole, mut cut) = (0, 0);
    for width in [960, 450] {
        let area = Rect::new(0, 0, width, 690);
        for category in 0..11 {
            let mut state = Settings::default();
            state.select(category);
            let view = View {
                query: "",
                focus: 0,
                reduced_motion: true,
                pointer: (settings::PointerSize::Standard, false),
                app_count: 2,
                network_detail: "",
                persistent: true,
                kept: UI.saved(),
            };
            let mut pixels = vec![0; (area.width * area.height) as usize];
            let mut c = Canvas::new(area, &mut pixels).unwrap();
            let drawn = nieuw_os_graphics::probe::record(|| state.draw(&mut c, area, 1, view));
            let font = Font::new(Size::Body, Weight::Regular, false);
            for control in state.controls(area, 1, view).into_iter().flatten() {
                let (label, b) = (control.label, control.bounds);
                let Some(at) = label.rfind(" · ") else {
                    continue;
                };
                let fits = font.measure(label) + 44 <= b.width;
                let text = if fits {
                    label
                } else {
                    &label[at + " · ".len()..]
                };
                let on_row = drawn.iter().any(|d| {
                    d.text == text
                        && d.ink.y >= b.y
                        && d.ink.y + d.ink.height as i32 <= b.y + b.height as i32
                        && d.ink.x + d.ink.width as i32 <= b.x + b.width as i32
                });
                assert!(on_row, "{width} {label}");
                *(if fits { &mut whole } else { &mut cut }) += 1;
            }
        }
    }
    assert!(whole > 0 && cut > 0, "{whole} {cut}");
}

/// Every page at every text size: no text is cut or covered, and every control comes
/// into view when it gets the focus.
#[test]
fn every_page_can_be_read_and_reached_at_every_text_size() {
    use nieuw_os_graphics::probe;
    let mut wrong = std::collections::BTreeSet::new();
    for (width, height, scale) in [(800, 456, 1), (960, 676, 1), (1600, 912, 2)] {
        let area = Rect::new(0, 0, width, height);
        let mut pixels = vec![0; (width * height) as usize];
        for percent in nieuw_os_graphics::scale::TEXT_STEPS {
            for category in 0..=settings::CATEGORIES {
                let mut state = Settings::default();
                state.text_percent = percent;
                state.select(category);
                let mut view = View {
                    query: "",
                    focus: 0,
                    reduced_motion: true,
                    pointer: (settings::PointerSize::Standard, false),
                    app_count: 5,
                    network_detail: "",
                    persistent: true,
                    kept: UI.saved(),
                };
                let count = state.controls(area, scale, view).iter().flatten().count();
                for focus in 0..count {
                    view.focus = focus;
                    state.settle(area, scale, view);
                    let control = state.controls(area, scale, view)[focus].unwrap();
                    if state.skips(control.target) {
                        continue;
                    }
                    let what = format!("{width}@{scale} {percent}% page {category}");
                    let b = control.bounds;
                    if b.width == 0 || b.y + b.height as i32 > height as i32 {
                        wrong.insert(format!("{what}: {} at {b:?}", control.label));
                    }
                    let mut c = Canvas::new(area, &mut pixels).unwrap();
                    let drawn = probe::record(|| state.draw(&mut c, area, scale, view));
                    for text in probe::overlaps(&drawn) {
                        wrong.insert(format!("{what}: {text}"));
                    }
                    for text in drawn.iter().filter(|t| t.lost > 0 || t.text.ends_with('…')) {
                        wrong.insert(format!("{what}: lost {:?}", text.text));
                    }
                }
            }
        }
    }
    for line in wrong.iter().take(30) {
        println!("{line}");
    }
    assert!(wrong.is_empty(), "{}", wrong.len());
}

#[test]
fn settings_page_keys_move_only_when_another_page_is_available() {
    let mut state = Settings::new();
    state.select(8);
    state.text_percent = 200;
    let mut view = View {
        query: "",
        focus: 0,
        reduced_motion: false,
        pointer: (settings::PointerSize::Standard, false),
        app_count: 5,
        network_detail: "",
        persistent: true,
        kept: UI.saved(),
    };
    let area = Rect::new(0, 0, 800, 456);
    view.focus = state
        .controls(area, 1, view)
        .iter()
        .flatten()
        .position(|c| c.target == Target::Category(8))
        .unwrap();
    state.settle(area, 1, view);
    assert_eq!(state.turn(false, area, 1, view), view.focus);
    let next = state.turn(true, area, 1, view);
    assert_ne!(next, view.focus);
    view.focus = next;
    let current = state.controls(area, 1, view)[next].unwrap();
    assert!(current.bounds.width > 0);
    assert_ne!(state.turn(false, area, 1, view), next);
}

#[test]
fn compact_empty_search_on_a_small_panel_has_no_page() {
    let mut state = Settings::new();
    state.text_percent = 200;
    let view = View {
        query: "no-such-category",
        focus: 0,
        reduced_motion: false,
        pointer: (settings::PointerSize::Standard, false),
        app_count: 5,
        network_detail: "",
        persistent: true,
        kept: UI.saved(),
    };
    for width in [800, 200] {
        assert!(state.turns(Rect::new(0, 0, width, 112), 1, view).is_none());
    }
}

#[test]
fn about_names_the_last_day_of_a_preview_and_nothing_without_one() {
    use nieuw_os_graphics::text::labels::UI;
    use nieuw_os_window_session::settings::preview;

    assert_eq!(preview(None), [""; 4]);
    let [ends, day, after, rest] = preview(Some("2027-06-29"));
    assert_eq!(
        [ends, day, after, rest],
        [UI.preview_end(), "2027-06-29", UI.preview_after(), ""]
    );
    // A source that compares the day would be a lock on the date (D-8).
    let source = include_str!("../src/settings.rs");
    assert_eq!(source.matches("PREVIEW_END").count(), 2);
}
