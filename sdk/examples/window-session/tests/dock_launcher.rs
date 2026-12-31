//! S2: Orbitaal dock Frost cache, opaque path, launcher slots, keyboard and
//! mouse flow, and SEM1 entries. Host evidence only.
use nieuw_os_graphics::Rect;
use nieuw_os_window_session::{
    apps::{Launch, APP_SLOTS},
    scene::{sem1, Scene, MAX_PIXELS, WINDOWS},
    shell::{Command, Page, Shell, DOCK_BAR, DOCK_TEXT},
};
use ui_core::semantics::{Node, Role};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

fn event(key: PhysicalKey, action: KeyAction, modifiers: KeyboardModifiers) -> KeyboardEvent {
    KeyboardEvent {
        key,
        action,
        modifiers,
    }
}
fn press(shell: &mut Shell, key: PhysicalKey) -> Command {
    let e = shell.key(
        event(key, KeyAction::Press, KeyboardModifiers::default()),
        1280,
        720,
        1,
    );
    assert!(e.consumed);
    e.command
}
fn super_a(shell: &mut Shell) {
    let modifiers = KeyboardModifiers {
        left_super: true,
        ..KeyboardModifiers::default()
    };
    let e = shell.key(
        event(PhysicalKey::A, KeyAction::Press, modifiers),
        1280,
        720,
        1,
    );
    assert!(e.consumed && e.changed);
}
fn render(scene: &Scene, backing: &[u32]) -> Vec<u32> {
    let (w, h) = (scene.width, scene.height);
    let mut pixels = vec![0; (w * h) as usize];
    scene
        .render(Rect::new(0, 0, w, h), &mut pixels, backing)
        .unwrap();
    pixels
}

fn expected_apps() -> [&'static str; 6] {
    match nieuw_os_graphics::text::labels::UI.language_tag() {
        "en" => [
            "Files",
            "Calculator",
            "Photos",
            "Spreadsheets",
            "Diagnostics",
            "Downloads",
        ],
        "nl" => [
            "Bestanden",
            "Rekenmachine",
            "Foto's",
            "Spreadsheets",
            "Diagnostiek",
            "Downloads",
        ],
        tag => panic!("missing launcher labels for {tag}"),
    }
}

#[test]
fn slot_metadata_names_only_manifest_addressable_apps() {
    let labels: Vec<_> = APP_SLOTS.iter().map(|s| s.label()).collect();
    assert_eq!(labels, expected_apps());
    for (i, slot) in APP_SLOTS.iter().enumerate() {
        assert!(!slot.id.is_empty() && !slot.row().is_empty());
        assert!(APP_SLOTS[..i].iter().all(|other| other.id != slot.id));
        assert_eq!(slot.launch, Launch::Window(i));
        assert!(i < WINDOWS);
    }
    // Action codes 40..=47 address the slots.
    assert!(APP_SLOTS.len() <= 8);
}

#[test]
fn launcher_keyboard_flow_activates_once_and_escape_closes() {
    let mut shell = Shell::new(false);
    assert_eq!(shell.page(), Page::Desktop);
    super_a(&mut shell);
    assert_eq!(shell.page(), Page::Launcher);
    assert_eq!(shell.heading(), "Menu");
    let rows: Vec<_> = shell
        .controls(1280, 720, 1)
        .into_iter()
        .flatten()
        .map(|c| c.label)
        .collect();
    let [files, calculator, ..] = expected_apps();
    let back = match nieuw_os_graphics::text::labels::UI.language_tag() {
        "nl" => "Terug naar bureaublad",
        _ => "Back to Desktop",
    };
    assert_eq!(rows, [files, calculator, back]);
    // Both rows identify active manifest apps; no placeholder row is exposed.
    press(&mut shell, PhysicalKey::Tab);
    assert_eq!(press(&mut shell, PhysicalKey::Space), Command::Activate(1));
    assert_eq!(shell.page(), Page::Desktop);
    super_a(&mut shell);
    assert_eq!(press(&mut shell, PhysicalKey::Escape), Command::None);
    assert_eq!(shell.page(), Page::Desktop);
    // Materiaal activates window 0 once per physical press.
    shell.hidden[0] = true;
    super_a(&mut shell);
    assert_eq!(press(&mut shell, PhysicalKey::Enter), Command::Activate(0));
    assert_eq!(shell.page(), Page::Desktop);
    assert!(!shell.hidden[0]);
    super_a(&mut shell);
    let repeat = shell.key(
        event(
            PhysicalKey::Enter,
            KeyAction::Repeat,
            KeyboardModifiers::default(),
        ),
        1280,
        720,
        1,
    );
    assert_eq!(repeat.command, Command::None);
    assert_eq!(shell.page(), Page::Launcher);
    // The back row returns to the desktop.
    press(&mut shell, PhysicalKey::Up);
    assert_eq!(press(&mut shell, PhysicalKey::Enter), Command::None);
    assert_eq!(shell.page(), Page::Desktop);
}

#[test]
fn dock_button_and_launcher_rows_are_mouse_targets() {
    for scale in [1, 2] {
        let (w, h) = if scale == 2 {
            (1920, 1080)
        } else {
            (1280, 720)
        };
        let mut shell = Shell::new(false);
        let button = nieuw_os_window_session::orbit::Orbit::new(w, h, scale).menu;
        let at = (button.x as u32 + 24 * scale, button.y as u32 + 24 * scale);
        let e = shell.mouse(at, true, true, w, h, scale);
        assert!(e.consumed && e.changed);
        assert_eq!(shell.page(), Page::Launcher);
        let row = shell.controls(w, h, scale)[0].unwrap().bounds;
        let point = ((row.x + 8) as u32, (row.y + 8) as u32);
        shell.mouse(point, true, true, w, h, scale);
        let e = shell.mouse(point, false, false, w, h, scale);
        assert_eq!(e.command, Command::Activate(0));
        assert_eq!(shell.page(), Page::Desktop);
    }
    let small = nieuw_os_window_session::orbit::Orbit::new(800, 500, 1);
    assert!(small.menu.x + small.menu.width as i32 <= small.search.x);
    assert!(small.settings.x + small.settings.width as i32 <= small.status.x);
}

#[test]
fn frost_is_cached_until_geometry_changes_and_tiles_have_no_seams() {
    let mut backing = vec![0; MAX_PIXELS];
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    assert!(scene.frost_backdrop(&backing).is_none());
    assert_eq!(scene.refresh_frost(&mut backing), Ok(true));
    let (dock, frost) = scene.frost_backdrop(&backing).unwrap();
    assert_eq!(dock, scene.dock());
    let cached = frost.to_vec();
    // Second frame: nothing behind the dock changed, nothing recomputed.
    assert_eq!(scene.refresh_frost(&mut backing), Ok(false));
    assert_eq!(scene.frost_renders, 1);
    let full = render(&scene, &backing);
    // Sample the top padding inside the rim and clear of the active blade.
    let y = dock.y + 4;
    assert_eq!(
        full[(y * 1280 + dock.x + 32) as usize],
        cached[(4 * dock.width + 32) as usize]
    );
    assert_ne!(cached[0], DOCK_BAR);
    // Native presents 32x8 tiles; the cache keeps them seamless.
    for ty in (dock.y / 8 * 8..720).step_by(8) {
        for tx in (0..1280).step_by(32) {
            let mut tile = [0u32; 256];
            scene
                .render(Rect::new(tx, ty, 32, 8), &mut tile, &backing)
                .unwrap();
            for (i, color) in tile.iter().enumerate() {
                let (x, y) = (tx + (i % 32) as i32, ty + (i / 32) as i32);
                // The pointer is drawn over whichever tile contains it.
                if !scene.pointer_bounds().contains(x, y) {
                    assert_eq!(*color, full[(y * 1280 + x) as usize]);
                }
            }
        }
    }
    // Geometry change: the dock moves, so the backdrop is recomputed.
    scene.height = 700;
    assert!(scene.frost_backdrop(&backing).is_none());
    assert_eq!(scene.refresh_frost(&mut backing), Ok(true));
    assert_eq!(scene.frost_renders, 2);
    assert_eq!(scene.frost_backdrop(&backing).unwrap().0, scene.dock());
}

#[test]
fn opaque_path_paints_dock_bar_and_never_computes_frost() {
    let mut backing = vec![0; MAX_PIXELS];
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    scene.transparency_opaque = true;
    assert_eq!(scene.refresh_frost(&mut backing), Ok(false));
    assert_eq!(scene.frost_renders, 0);
    let pixels = render(&scene, &backing);
    let y = scene.dock().y + 4;
    assert_eq!(pixels[(y * 1280 + scene.dock().x + 32) as usize], DOCK_BAR);
    // Switching transparency back computes once; toggling reuses the cache.
    scene.transparency_opaque = false;
    assert_eq!(scene.refresh_frost(&mut backing), Ok(true));
    scene.transparency_opaque = true;
    assert!(scene.frost_backdrop(&backing).is_none());
    scene.transparency_opaque = false;
    assert_eq!(scene.refresh_frost(&mut backing), Ok(false));
    assert_eq!(scene.frost_renders, 1);
}

#[test]
fn frost_fits_the_largest_viewports_and_keeps_text_contrast() {
    fn luminance(color: u32) -> f64 {
        let linear = |shift: u32| {
            let c = f64::from((color >> shift) & 255) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(16) + 0.7152 * linear(8) + 0.0722 * linear(0)
    }
    for (w, h, s) in [(1920, 1080, 1), (1920, 1080, 2), (800, 500, 1)] {
        let mut backing = vec![0; MAX_PIXELS];
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        assert_eq!(scene.refresh_frost(&mut backing), Ok(true));
        let (_, frost) = scene.frost_backdrop(&backing).unwrap();
        let text = luminance(DOCK_TEXT);
        let worst = frost
            .iter()
            .map(|&c| (text + 0.05) / (luminance(c) + 0.05))
            .fold(f64::INFINITY, f64::min);
        assert!(worst >= 4.5, "{w}x{h}@{s}: {worst}");
    }
}

#[test]
fn semantics_name_the_dock_button_and_launcher_rows() {
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    let mut out = [Node::default(); sem1::MAX_SHELL_NODES];
    let count = scene.sem1_nodes(&mut out).unwrap();
    let button = out[..count]
        .iter()
        .find(|n| n.id == sem1::LAUNCHER)
        .unwrap();
    assert_eq!(
        (button.role, button.label, button.parent),
        (Role::Button, "Menu", sem1::DOCK)
    );
    let menu = nieuw_os_window_session::orbit::Orbit::new(1280, 720, 1).menu;
    assert_eq!(
        (button.bounds.x, button.bounds.width),
        (menu.x as u32, menu.width)
    );
    scene.shell.open(Page::Launcher);
    let mut out = [Node::default(); sem1::MAX_SHELL_NODES];
    let count = scene.sem1_nodes(&mut out).unwrap();
    let tree = &out[..count];
    let panel = tree.iter().find(|n| n.id == sem1::PANEL).unwrap();
    assert_eq!((panel.role, panel.label), (Role::Dialog, "Menu"));
    for (i, slot) in APP_SLOTS.iter().take(scene.active_count()).enumerate() {
        let row = tree
            .iter()
            .find(|n| n.id == sem1::CONTROL + i as u32)
            .unwrap();
        assert_eq!((row.role, row.label), (Role::Button, slot.row()));
    }
    assert!(tree.iter().all(|n| n.id != sem1::LAUNCHER));
}

#[test]
fn typing_in_menu_keeps_the_first_letter_and_follows_filtered_activation() {
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    super_a(&mut scene.shell);
    let modifiers = KeyboardModifiers {
        left_super: true,
        ..Default::default()
    };
    scene.shell.key(
        event(PhysicalKey::A, KeyAction::Repeat, modifiers),
        1280,
        720,
        1,
    );
    assert_eq!(scene.shell.page(), Page::Launcher);
    assert_eq!(press(&mut scene.shell, PhysicalKey::C), Command::None);
    assert_eq!(scene.shell.page(), Page::Search);
    assert_eq!(scene.shell.query(), "c");
    for key in [PhysicalKey::A, PhysicalKey::L] {
        assert_eq!(press(&mut scene.shell, key), Command::None);
    }
    let rows = scene.shell.controls(1280, 720, 1);
    assert_eq!(rows.iter().flatten().count(), 2);
    assert_eq!(rows[1].unwrap().label, expected_apps()[1]);
    let selection = rows[1].unwrap().bounds;
    let backing = vec![0; MAX_PIXELS];
    let first = render(&scene, &backing);
    assert_eq!(press(&mut scene.shell, PhysicalKey::Tab), Command::None);
    let second = render(&scene, &backing);
    // Tab focuses the already selected result. Its status and hint stay put.
    for y in selection.y as usize..selection.y as usize + selection.height as usize {
        let start = y * 1280 + selection.x as usize;
        let end = start + selection.width as usize;
        assert!(first[start..end] == second[start..end]);
    }
    assert_eq!(
        press(&mut scene.shell, PhysicalKey::Enter),
        Command::Activate(1)
    );
}

#[test]
fn search_sheet_close_only_acts_on_a_matching_release() {
    for s in [1, 2] {
        let (w, h) = (1280 * s, 720 * s);
        let mut shell = Shell::new(false);
        shell.open(Page::Search);
        let p = shell.panel(w, h, s);
        assert_eq!((p.width, p.x), (480 * s, (400 * s) as i32));
        let controls = shell.controls(w, h, s);
        let field = controls[0].unwrap().bounds;
        assert_eq!(
            field,
            Rect::new(
                p.x + (32 * s) as i32,
                p.y + (93 * s) as i32,
                416 * s,
                48 * s
            )
        );
        assert_eq!(controls.iter().flatten().count(), 6);
        let close = (p.x as u32 + 426 * s, p.y as u32 + 54 * s);
        let first = (p.x as u32 + 60 * s, p.y as u32 + 180 * s);
        for (start, end) in [(close, first), (first, close), (close, close)] {
            shell.mouse(start, true, true, w, h, s);
            let e = shell.mouse(end, false, false, w, h, s);
            assert!(e.consumed);
            assert_eq!(e.command, Command::None);
            assert_eq!(
                shell.page(),
                if start == end {
                    Page::Desktop
                } else {
                    Page::Search
                }
            );
        }
    }
}

#[test]
fn search_uses_tiles_for_apps_and_a_plain_glyph_for_open_documents() {
    use nieuw_os_graphics::{icon::orbital::Symbol, tokens::dark, Canvas};
    let mut shell = Shell::new(false);
    shell.open(Page::Search);
    for scale in [1, 2] {
        let (w, h) = (960 * scale, 540 * scale);
        let rows = shell.controls(w, h, scale);
        for (i, icon) in [
            Symbol::Files,
            Symbol::Calculator,
            Symbol::Document,
            Symbol::Settings,
        ]
        .into_iter()
        .enumerate()
        {
            let b = rows[i + 1].unwrap().bounds;
            let r = Rect::new(
                b.x + (6 * scale) as i32,
                b.y + (6 * scale) as i32,
                32 * scale,
                32 * scale,
            );
            let mut pixels = vec![0; (r.width * r.height) as usize];
            shell.render(&mut Canvas::new(r, &mut pixels).unwrap(), w, h, scale, 0);
            let particle = dark::MATERIAL_TILE_PC & 0x00ff_ffff;
            let fg = dark::MATERIAL_TILE_FG & 0x00ff_ffff;
            let surface = if i == 0 {
                nieuw_os_graphics::theme::ORBITAAL_DARK.accent_soft
            } else {
                dark::COLOR_SURFACE_RAISED & 0x00ff_ffff
            };
            let mut expected = vec![surface; pixels.len()];
            let mut canvas = Canvas::new(r, &mut expected).unwrap();
            if icon == Symbol::Document {
                assert!(!pixels.contains(&particle));
                assert!(!pixels.contains(&fg));
                let inset = (6 * scale) as i32;
                canvas.symbol(
                    Rect::new(r.x + inset, r.y + inset, 20 * scale, 20 * scale),
                    icon,
                    nieuw_os_graphics::theme::ORBITAAL_DARK.muted,
                );
                assert!(pixels.iter().any(|&v| v != surface));
            } else {
                assert_eq!(
                    pixels.contains(&particle),
                    icon != Symbol::Files,
                    "{icon:?} at {scale}x"
                );
                canvas.app_tile(r, scale, icon, r);
            }
            assert!(pixels == expected, "{icon:?} at {scale}x");
        }
    }
}

#[test]
fn enter_hint_and_selected_semantics_follow_only_the_actionable_result() {
    use nieuw_os_graphics::{text::labels::UI, theme::ORBITAAL_DARK, Font, Size, Weight};
    use ui_core::semantics::States;

    let backing = vec![0; MAX_PIXELS];
    for scale in [1, 2] {
        let (w, h) = (960 * scale, 540 * scale);
        let mut scene = Scene::new(w, h, scale, [1, 2]).unwrap();
        scene.pointer = (0, 0);
        scene.shell.open(Page::Search);
        let font = Font::new(Size::Small, Weight::Regular, scale == 2);
        for focus in 0..=2 {
            if focus != 0 {
                scene.shell.key(
                    event(
                        PhysicalKey::Tab,
                        KeyAction::Press,
                        KeyboardModifiers::default(),
                    ),
                    w,
                    h,
                    scale,
                );
            }
            let mut out = [Node::default(); sem1::MAX_SHELL_NODES];
            let count = scene.sem1_nodes(&mut out).unwrap();
            let tree = &out[..count];
            let has = |state| {
                tree.iter()
                    .filter(|n| n.states.contains(state))
                    .map(|n| n.id)
                    .collect::<Vec<_>>()
            };
            assert_eq!(has(States::FOCUSED), [scene.shell.control_id(focus)]);
            assert_eq!(
                has(States::SELECTED),
                [scene.shell.control_id(focus.max(1))]
            );
            let frame = render(&scene, &backing);
            for (i, row) in scene
                .shell
                .controls(w, h, scale)
                .into_iter()
                .flatten()
                .enumerate()
                .skip(1)
            {
                let b = row.bounds;
                let x = b.x as u32 + b.width - 22 * scale - font.measure(UI.enter_key()) / 2;
                let y = b.y as u32 + (b.height - 24 * scale) / 2;
                assert_eq!(
                    frame[(y * w + x) as usize] == ORBITAAL_DARK.muted,
                    i == focus.max(1)
                );
            }
        }
        let enter = scene.shell.key(
            event(
                PhysicalKey::Enter,
                KeyAction::Press,
                KeyboardModifiers::default(),
            ),
            w,
            h,
            scale,
        );
        assert_eq!(enter.command, Command::Activate(1));
    }
}

#[test]
fn menu_search_respects_the_boot_manifest() {
    use nieuw_os_graphics::text::labels::UI;
    for (count, closed) in [(2, false), (3, false), (3, true)] {
        let mut shell = Shell::new(false);
        assert!(shell.configure_apps(count));
        if closed {
            shell.closed[2] = true;
        }
        super_a(&mut shell);
        for key in [PhysicalKey::P, PhysicalKey::H, PhysicalKey::O] {
            assert_eq!(press(&mut shell, key), Command::None);
        }
        assert_eq!(shell.query(), "pho");
        let rows = shell.controls(1280, 720, 1);
        assert_eq!(rows.iter().flatten().count(), 1 + usize::from(count == 3));
        if count == 3 {
            assert_eq!(rows[1].unwrap().label, UI.photos());
        }
        if count == 3 && !closed {
            assert_eq!(press(&mut shell, PhysicalKey::Enter), Command::Activate(2));
            assert_eq!(shell.page(), Page::Desktop);
        } else {
            assert_eq!(press(&mut shell, PhysicalKey::Enter), Command::None);
            assert_eq!(shell.page(), Page::Search);
            assert_eq!(
                shell.notice(),
                if closed {
                    UI.closed()
                } else {
                    UI.search_empty()
                }
            );
        }
    }
}

#[test]
fn filtered_app_click_uses_manifest_identity_at_both_scales() {
    use PhysicalKey::*;
    for scale in [1, 2] {
        let (w, h) = (960 * scale, 540 * scale);
        for (keys, index) in [
            ([F, O, T], 2),
            ([S, P, R], 3),
            ([D, I, A], 4),
            ([D, O, W], 5),
        ] {
            let mut shell = Shell::new(false);
            assert!(shell.configure_apps(APP_SLOTS.len()));
            press(&mut shell, F3);
            for key in keys {
                press(&mut shell, key);
            }
            let rows = shell.controls(w, h, scale);
            let row = rows
                .iter()
                .flatten()
                .find(|row| row.label == APP_SLOTS[index].label())
                .unwrap();
            let point = (
                row.bounds.x as u32 + 8 * scale,
                row.bounds.y as u32 + 8 * scale,
            );
            shell.mouse(point, true, true, w, h, scale);
            let effect = shell.mouse(point, false, false, w, h, scale);
            assert_eq!(effect.command, Command::Activate(index));
            assert_eq!(shell.page(), Page::Desktop);
        }
    }
}

#[test]
fn menu_search_empty_result_does_not_activate_a_stale_row() {
    let mut shell = Shell::new(false);
    super_a(&mut shell);
    // A single x now matches Text size. The second x removes that result.
    press(&mut shell, PhysicalKey::X);
    assert!(shell.controls(1280, 720, 1).iter().flatten().count() > 1);
    press(&mut shell, PhysicalKey::X);
    assert_eq!(press(&mut shell, PhysicalKey::Enter), Command::None);
    assert_eq!(shell.page(), Page::Search);
    assert!(!shell.notice().is_empty());
    assert_eq!(shell.controls(1280, 720, 1).iter().flatten().count(), 1);
    press(&mut shell, PhysicalKey::Backspace);
    assert!(shell.notice().is_empty());
    press(&mut shell, PhysicalKey::Backspace);
    assert_eq!(press(&mut shell, PhysicalKey::Enter), Command::Activate(0));
    super_a(&mut shell);
    assert!(shell.query().is_empty());
}

#[test]
fn menu_preview_follows_focus_and_never_samples_app_pixels() {
    for (w, h, scale) in [(1280, 720, 1), (1920, 1080, 2)] {
        let mut scene = Scene::new(w, h, scale, [1, 2]).unwrap();
        super_a(&mut scene.shell);
        let panel = scene.shell.panel(w, h, scale);
        assert_eq!(panel.width, 860 * scale);
        let divider = panel.x as u32 + 520 * scale;
        for row in scene.shell.controls(w, h, scale).into_iter().flatten() {
            assert!(row.bounds.x as u32 + row.bounds.width < divider);
        }
        let mut backing = vec![0; MAX_PIXELS];
        let first = render(&scene, &backing);
        backing.fill(0x00fe_23d8);
        // The apps show dimmed beside the panel, and never in it.
        let other = render(&scene, &backing);
        for y in panel.y as u32 + 26 * scale..panel.y as u32 + panel.height - 26 * scale {
            let start = (y * w) as usize + panel.x as usize;
            let row = start..start + panel.width as usize;
            assert!(first[row.clone()] == other[row]);
        }
        assert_eq!(press(&mut scene.shell, PhysicalKey::Tab), Command::None);
        let second = render(&scene, &backing);
        let changed = (panel.y as u32..panel.y as u32 + panel.height).any(|y| {
            let start = (y * w + divider + scale) as usize;
            let end = (y * w + panel.x as u32 + panel.width) as usize;
            first[start..end] != second[start..end]
        });
        assert!(changed, "changing focus must update the preview");
        assert_eq!(
            press(&mut scene.shell, PhysicalKey::Enter),
            Command::Activate(1)
        );
    }
    let mut shell = Shell::new(false);
    shell.open(Page::Launcher);
    let p = shell.panel(800, 500, 1);
    let first = shell.controls(800, 500, 1)[0].unwrap().bounds;
    assert_eq!(first.width + 24, p.width);
}

#[test]
fn third_app_launcher_row_exists_only_when_present_in_the_manifest() {
    for (width, height, scale) in [(800, 500, 1), (1600, 1000, 2)] {
        let mut shell = Shell::new(false);
        for count in [2, 3] {
            assert!(shell.configure_apps(count));
            shell.open(Page::Launcher);
            let controls = shell.controls(width, height, scale);
            let rows: Vec<_> = controls.into_iter().flatten().collect();
            assert_eq!(rows.len(), count + 1);
            assert_eq!(
                rows.iter().any(|row| row.label == expected_apps()[2]),
                count == 3
            );
            assert!(rows.iter().all(|row| row.bounds.height >= 24 * scale));
            if count == 3 {
                let row = rows[2].bounds;
                let point = ((row.x + 8) as u32, (row.y + 8) as u32);
                shell.mouse(point, true, true, width, height, scale);
                let effect = shell.mouse(point, false, false, width, height, scale);
                assert_eq!(effect.command, Command::Activate(2));
                assert_eq!(shell.page(), Page::Desktop);
            }
        }
    }
}

/// `cargo test --release --test dock_launcher -- --ignored --nocapture`
#[test]
#[ignore]
fn bench_frost_refresh_and_cached_dock_frame() {
    use std::time::Instant;
    for (w, h, s) in [(1280, 720, 1), (1920, 1080, 2)] {
        let mut backing = vec![0; MAX_PIXELS];
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        let start = Instant::now();
        scene.refresh_frost(&mut backing).unwrap();
        let refresh = start.elapsed();
        let dock = scene.dock();
        let mut pixels = vec![0; (dock.width * dock.height) as usize];
        let rounds = 20;
        let start = Instant::now();
        for _ in 0..rounds {
            scene.refresh_frost(&mut backing).unwrap();
            scene.render(dock, &mut pixels, &backing).unwrap();
        }
        println!(
            "{w}x{h}@{s}: refresh {:.2} ms, cached dock frame {:.2} ms",
            refresh.as_secs_f64() * 1e3,
            start.elapsed().as_secs_f64() * 1e3 / f64::from(rounds)
        );
    }
}

#[test]
fn diagnostics_launcher_uses_the_device_tile_at_both_scales() {
    use nieuw_os_graphics::{icon::orbital::Symbol, tokens::dark, Canvas};
    let mut shell = Shell::new(false);
    assert!(shell.configure_apps(5));
    shell.open(Page::Launcher);
    for scale in [1, 2] {
        let (w, h) = (960 * scale, 540 * scale);
        let row = shell.controls(w, h, scale)[4].unwrap();
        assert_eq!(row.label, nieuw_os_graphics::text::labels::UI.diagnostics());
        let b = row.bounds;
        let r = Rect::new(
            b.x + (6 * scale) as i32,
            b.y + (b.height - 32 * scale) as i32 / 2,
            32 * scale,
            32 * scale,
        );
        let mut pixels = vec![0; (r.width * r.height) as usize];
        shell.render(&mut Canvas::new(r, &mut pixels).unwrap(), w, h, scale, 0);
        let mut expected = vec![dark::COLOR_SURFACE_RAISED & 0x00ff_ffff; pixels.len()];
        Canvas::new(r, &mut expected)
            .unwrap()
            .app_tile(r, scale, Symbol::Device, r);
        assert!(pixels == expected, "Diagnostics at {scale}x");
    }
}
