//! S2: Orbitaal dock Frost cache, opaque path, launcher slots, keyboard and
//! mouse flow, and SEM1 entries. Host evidence only.
use nieuw_os_graphics::Rect;
use nieuw_os_window_session::{
    apps::{Launch, APP_SLOTS},
    scene::{sem1, Scene, MAX_PIXELS, WINDOWS},
    shell::{Command, Page, Shell, DOCK_BAR, DOCK_LAUNCHER, DOCK_TEXT},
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

#[test]
fn slot_metadata_names_only_manifest_addressable_apps() {
    let labels: Vec<_> = APP_SLOTS.iter().map(|s| s.label).collect();
    assert_eq!(
        labels,
        [
            "Materiaal",
            "Rekenmachine",
            "Afbeeldingen",
            "Tabellen",
            "Diagnostiek",
            "Downloads"
        ]
    );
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
    assert_eq!(shell.heading(), "Apps");
    let rows: Vec<_> = shell
        .controls(1280, 720, 1)
        .into_iter()
        .flatten()
        .map(|c| c.label)
        .collect();
    assert_eq!(rows, ["Materiaal", "Rekenmachine", "Terug naar werkruimte"]);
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
        let (x, width) = DOCK_LAUNCHER;
        let at = ((x as u32 + width / 2) * scale, h - 32 * scale);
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
    // The button ends before Systeem at the smallest width.
    let (x, width) = DOCK_LAUNCHER;
    assert!(x + width as i32 <= 800 - 180);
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
    // The left dock edge shows the cache (no item is drawn there).
    let y = dock.y + 4;
    assert_eq!(full[(y * 1280) as usize], cached[(4 * dock.width) as usize]);
    assert_ne!(cached[0], DOCK_BAR);
    // Native presents 32x8 tiles; the cache keeps them seamless.
    for ty in (dock.y..720).step_by(8) {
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
    assert_eq!(pixels[(y * 1280) as usize], DOCK_BAR);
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
        (Role::Button, "Apps", sem1::DOCK)
    );
    let (x, width) = DOCK_LAUNCHER;
    assert_eq!((button.bounds.x, button.bounds.width), (x as u32, width));
    scene.shell.open(Page::Launcher);
    let mut out = [Node::default(); sem1::MAX_SHELL_NODES];
    let count = scene.sem1_nodes(&mut out).unwrap();
    let tree = &out[..count];
    let panel = tree.iter().find(|n| n.id == sem1::PANEL).unwrap();
    assert_eq!((panel.role, panel.label), (Role::Dialog, "Apps"));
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
                rows.iter().any(|row| row.label == "Afbeeldingen"),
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
