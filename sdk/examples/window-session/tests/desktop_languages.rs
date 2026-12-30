//! Language selection is process-wide. Keep this shell check in its own test binary.
use nieuw_os_graphics::{probe, text::labels::UI, Canvas, Rect};
use nieuw_os_settings_core::{Settings, Theme};
use nieuw_os_settings_volume_example::{encode, proto};
use nieuw_os_window_session::{
    scene::{sem1, Scene},
    shell::Command,
};
use ui_core::{
    semantics::{Node, Role, States},
    KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey,
};

fn desktop(scale: u32, apps: usize) -> Scene {
    sized_desktop(800, 500, scale, apps)
}

fn sized_desktop(width: u32, height: u32, scale: u32, apps: usize) -> Scene {
    let (w, h) = (width * scale, height * scale);
    let mut scene = Scene::with_apps(w, h, scale, &[1, 2, 3, 4, 5][..apps]).unwrap();
    let shell = &mut scene.shell;
    shell.connect_settings(31, 1, 100, 0);
    let mut reply = shell.take_settings_request().unwrap();
    let value = encode(Settings::new(Theme::Dark, 200, false).unwrap());
    reply[6..8].copy_from_slice(&(proto::OP_GET | proto::REPLY).to_le_bytes());
    reply[24..32].copy_from_slice(&proto::COMMITTED.to_le_bytes());
    reply[32..40].copy_from_slice(&value.to_le_bytes());
    assert!(shell.settings_reply(31, 0, proto::TAG, &reply));
    assert_eq!(shell.text_percent(), 200);
    let key = KeyboardEvent {
        key: PhysicalKey::D,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers {
            left_super: true,
            ..Default::default()
        },
    };
    assert!(shell.key(key, w, h, scale).changed);
    scene
}

#[test]
fn desktop_actions_fit_at_double_text_size_in_every_language() {
    let scenes = [
        desktop(1, 2),
        desktop(2, 2),
        desktop(1, 5),
        sized_desktop(900, 540, 1, 5),
        sized_desktop(800, 600, 1, 5),
        sized_desktop(1280, 720, 1, 5),
        sized_desktop(800, 540, 1, 5),
    ];
    // Constructing the settings fixture also installs its default language.
    let mut pointer = sized_desktop(900, 540, 1, 5);
    let mut keyboard = sized_desktop(800, 540, 1, 5);
    let mut click = sized_desktop(800, 540, 1, 5);
    let mut faults = Vec::new();
    let mut fallback = false;
    probe::in_every_language(|tag| {
        for (i, scene) in scenes.iter().enumerate() {
            let (w, h, s) = (scene.width, scene.height, scene.scale);
            let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
            let n = scene.sem1_nodes(&mut nodes).unwrap();
            // A partial group must never give the impression an app closed.
            let cards = nodes[..n]
                .iter()
                .filter(|node| (sem1::DESKTOP_WINDOW..sem1::DESKTOP_WINDOW + 5).contains(&node.id))
                .count();
            if i >= 2 {
                assert!(cards == 0 || cards == 5, "{tag} partial group");
                fallback |= cards == 0;
                if w == 1280 && tag == "nl" {
                    let mut row = nodes[..n].iter().filter(|n| {
                        (sem1::DESKTOP_WINDOW..sem1::DESKTOP_WINDOW + 5).contains(&n.id)
                    });
                    assert_eq!(cards, 5);
                    let first = row.next().unwrap();
                    assert!(
                        row.all(|card| card.bounds.y == first.bounds.y),
                        "the five measured widths fit on one row"
                    );
                }
                if w == 800 && h >= 540 {
                    assert_eq!(cards, 5, "{tag} tall desktop {s}x");
                }
                if h == 540 && w == 800 && tag == "bg" {
                    let card = |index| {
                        nodes[..n]
                            .iter()
                            .find(|node| node.id == sem1::DESKTOP_WINDOW + index)
                            .unwrap()
                            .bounds
                    };
                    let last = card(4);
                    assert!(card(0).y + card(0).height <= card(2).y);
                    assert!(card(2).y + card(2).height <= last.y);
                    let at = (last.x + last.width / 2, last.y + last.height / 2);
                    click.shell.mouse(at, true, true, w, h, s);
                    assert_eq!(
                        click.shell.mouse(at, false, false, w, h, s).command,
                        Command::Activate(4)
                    );
                    let press = |scene: &mut Scene, key| {
                        let mut event = KeyboardEvent {
                            key,
                            action: KeyAction::Press,
                            modifiers: Default::default(),
                        };
                        let command = scene.shell.key(event, w, h, s).command;
                        event.action = KeyAction::Release;
                        scene.shell.key(event, w, h, s);
                        command
                    };
                    use PhysicalKey::{Down, Enter, Tab};
                    for key in [Tab, Tab, Tab, Tab, Down, Down] {
                        assert_eq!(press(&mut keyboard, key), Command::None);
                    }
                    let mut focused = [Node::default(); sem1::MAX_SHELL_NODES];
                    let count = keyboard.sem1_nodes(&mut focused).unwrap();
                    assert!(focused[..count]
                        .iter()
                        .any(|node| node.id == sem1::DESKTOP_WINDOW + 4
                            && node.states.contains(States::FOCUSED)));
                    assert_eq!(press(&mut keyboard, Enter), Command::Activate(4));
                    for window in 0..5 {
                        assert_eq!(keyboard.visible(window), click.visible(window));
                    }
                    assert!(keyboard.visible(0) && keyboard.visible(4));
                }
                if w == 900 && tag == "es" {
                    assert_eq!(cards, 5, "all five windows fit in two rows");
                    // Reach the last card on the short row using its announced bounds.
                    let b = nodes[..n]
                        .iter()
                        .find(|node| node.id == sem1::DESKTOP_WINDOW + 4)
                        .unwrap()
                        .bounds;
                    let at = (b.x + b.width / 2, b.y + b.height / 2);
                    pointer.shell.mouse(at, true, true, w, h, s);
                    assert_eq!(
                        pointer.shell.mouse(at, false, false, w, h, s).command,
                        Command::Activate(4)
                    );
                }
            }
            let mut pixels = vec![0; (w * h) as usize];
            let mut canvas = Canvas::new(Rect::new(0, 0, w, h), &mut pixels).unwrap();
            let drawn = probe::record(|| scene.shell.render(&mut canvas, w, h, s, scene.focused));
            for node in nodes[..n]
                .iter()
                .filter(|n| (sem1::DESKTOP_WINDOW..sem1::DESKTOP_WINDOW + 5).contains(&n.id))
            {
                let b = node.bounds;
                let r = Rect::new(b.x as i32, b.y as i32, b.width, b.height);
                for label in [node.label, node.description.unwrap()] {
                    assert!(
                        drawn.iter().any(|d| d.text == label
                            && d.lost == 0
                            && r.contains(d.ink.x, d.ink.y)
                            && r.contains(
                                d.ink.x + d.ink.width as i32 - 1,
                                d.ink.y + d.ink.height as i32 - 1
                            )),
                        "{tag} {label}"
                    );
                }
            }
            let mut seen: Vec<Rect> = Vec::new();
            for (id, label) in [
                (sem1::DESKTOP_SEARCH, UI.search()),
                (sem1::DESKTOP_FILES, UI.files()),
                (sem1::RESTORE_DESKTOP, UI.restore_windows()),
            ] {
                let Some(node) = nodes[..n].iter().find(|node| node.id == id) else {
                    faults.push(format!("{tag} {s}x missing {label}"));
                    continue;
                };
                assert_eq!(node.role, Role::Button);
                assert!(node.states.contains(States::ENABLED));
                assert_eq!(node.label, label);
                let b = node.bounds;
                if id == sem1::RESTORE_DESKTOP {
                    assert_eq!(b.x + b.width, w - 24 * s, "{tag} {s}x {label}");
                }
                let rect = Rect::new(b.x as i32, b.y as i32, b.width, b.height);
                assert!(
                    b.width > 0 && b.height > 0 && b.x + b.width <= w && b.y + b.height <= h,
                    "{tag} {s}x {label}"
                );
                assert!(
                    seen.iter().all(|other| !other.intersects(rect)),
                    "{tag} {s}x {label}"
                );
                seen.push(rect);
                if !drawn.iter().any(|d| {
                    d.text == label
                        && d.lost == 0
                        && rect.contains(d.ink.x, d.ink.y)
                        && rect.contains(
                            d.ink.x + d.ink.width as i32 - 1,
                            d.ink.y + d.ink.height as i32 - 1,
                        )
                }) {
                    faults.push(format!("{tag} {s}x text outside {label}"));
                }
            }
        }
    });
    assert!(fallback, "exercise the compact Orbit fallback");
    assert!(faults.is_empty(), "{faults:?}");
}
