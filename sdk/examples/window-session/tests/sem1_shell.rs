//! U04 S2: the trusted shell as SEM1 snapshots. Host evidence only: no SEM1
//! channel, session view, screen reader or native run, and no U04 acceptance.
use nieuw_os_window_session::{
    clipboard::Notice,
    scene::{
        sem1::{self, Error, MAX_SHELL_NODES},
        Damage, Scene,
    },
    shell::Page,
};
use ui_core::semantics::{
    self as sem, decode, Actions, Assembler, Live, Node, Role, States, CHUNK, MAX_SNAPSHOT_BYTES,
};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

const SIZES: [(u32, u32, u32); 5] = [
    (800, 500, 1),
    (1280, 720, 1),
    (1920, 1080, 1),
    (1600, 1000, 2),
    (1920, 1080, 2),
];
const PAGES: [Page; 10] = [
    Page::Launcher,
    Page::Lock,
    Page::Users,
    Page::Auth,
    Page::Unlocking,
    Page::Search,
    Page::Settings,
    Page::Session,
    Page::Capability,
    Page::Desktop,
];

fn press(key: PhysicalKey) -> KeyboardEvent {
    KeyboardEvent {
        key,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers::default(),
    }
}

fn nodes(scene: &Scene) -> Vec<Node<'_>> {
    let mut out = [Node::default(); MAX_SHELL_NODES];
    let count = scene.sem1_nodes(&mut out).unwrap();
    out[..count].to_vec()
}

/// Encodes, reassembles in `CHUNK` pieces and decodes; returns the body.
fn round_trip(scene: &Scene) -> Vec<u8> {
    let tree = nodes(scene);
    let mut body = vec![0; MAX_SNAPSHOT_BYTES];
    let length = scene.sem1_encode(&mut body).unwrap();
    body.truncate(length);
    let mut buffer = vec![0; length];
    let mut asm = Assembler::new(&mut buffer);
    asm.begin(1, length as u32).unwrap();
    for (index, part) in body.chunks(CHUNK).enumerate() {
        asm.chunk(1, (index * CHUNK) as u32, part).unwrap();
    }
    let committed = asm.commit(1).unwrap();
    let mut decoded = vec![Node::default(); MAX_SHELL_NODES];
    let count = decode(committed, (scene.width, scene.height), &mut decoded).unwrap();
    assert_eq!(&decoded[..count], &tree[..]);
    // Trusted shell nodes advertise no action before the S3 ACT path.
    assert!(tree.iter().all(|n| n.actions == Actions::NONE));
    body
}

fn find<'a>(tree: &'a [Node<'a>], id: u32) -> Option<&'a Node<'a>> {
    tree.iter().find(|n| n.id == id)
}

#[test]
fn every_shell_page_round_trips_at_every_size() {
    for (w, h, s) in SIZES {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        for page in PAGES {
            scene.shell.open(page);
            round_trip(&scene);
            let tree = nodes(&scene);
            assert_eq!(tree[0].id, sem1::ROOT);
            let focused = tree
                .iter()
                .filter(|n| n.states.contains(States::FOCUSED))
                .count();
            if page == Page::Desktop {
                // App windows own keyboard focus; the shell marks none.
                assert_eq!(focused, 0);
                assert!(find(&tree, sem1::PANEL).is_none());
                assert_eq!(find(&tree, sem1::DOCK).unwrap().role, Role::Toolbar);
            } else {
                let panel = find(&tree, sem1::PANEL).unwrap();
                assert_eq!(panel.role, Role::Dialog);
                assert!(panel.states.contains(States::MODAL));
                assert!(find(&tree, sem1::DOCK).is_none());
                assert!(find(&tree, sem1::FRAME).is_none());
                let controls = scene.shell.controls(w, h, s).into_iter().flatten().count();
                assert_eq!(focused, usize::from(controls > 0), "{page:?}");
                assert_eq!(
                    tree.iter().filter(|n| n.parent == sem1::PANEL).count(),
                    controls
                        + match page {
                            Page::Capability => 4,
                            Page::Search => 1,
                            _ => 0,
                        },
                );
            }
        }
    }
}

#[test]
fn lock_title_search_query_and_notice_follow_shell_state() {
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    scene.shell.open(Page::Lock);
    assert_eq!(
        find(&nodes(&scene), sem1::PANEL).unwrap().label,
        match nieuw_os_graphics::text::labels::UI.language_tag() {
            "en" => "Welcome",
            "nl" => "Welkom",
            tag => panic!("Missing lock heading for {tag}"),
        }
    );
    scene.shell.set_clock(Some(951_825_600));
    let clock = scene.shell.clock();
    let tree = nodes(&scene);
    assert_eq!(find(&tree, sem1::PANEL).unwrap().label, clock);
    assert_eq!(find(&tree, sem1::CLOCK).unwrap().label, clock);

    scene.shell.open(Page::Search);
    for key in [PhysicalKey::R, PhysicalKey::E, PhysicalKey::K] {
        scene.shell.key(press(key), 1280, 720, 1);
    }
    let tree = nodes(&scene);
    let field = find(&tree, sem1::CONTROL).unwrap();
    assert_eq!(field.role, Role::TextField);
    let close = find(&tree, sem1::SEARCH_CLOSE).unwrap();
    assert_eq!(close.role, Role::Button);
    assert_eq!(close.label, nieuw_os_graphics::text::labels::UI.close());
    assert_eq!(close.parent, sem1::PANEL);
    assert_eq!(
        (close.bounds.x, close.bounds.width, close.bounds.height),
        (804, 44, 44)
    );
    assert!(close.bounds.y + close.bounds.height < field.bounds.y);
    assert_eq!(field.value, Some("rek"));
    assert!(field.states.contains(States::FOCUSED));
    round_trip(&scene);

    scene.shell.open(Page::Settings);
    assert!(find(&nodes(&scene), sem1::NOTICE).is_none());
    // Accessibility, then its first row: the theme.
    for tabs in [9, 4] {
        for _ in 0..tabs {
            scene.shell.key(press(PhysicalKey::Tab), 1280, 720, 1);
        }
        scene.shell.key(press(PhysicalKey::Enter), 1280, 720, 1);
    }
    let tree = nodes(&scene);
    let notice = find(&tree, sem1::NOTICE).unwrap();
    assert_eq!(notice.role, Role::Status);
    assert_eq!(notice.live, Live::Polite);
    assert_eq!(notice.label, scene.shell.notice());
    round_trip(&scene);
}

/// The painted text may be shortened or wrapped; the tree has all of it.
#[test]
fn settings_tell_the_whole_text_and_whether_the_choices_are_kept() {
    use nieuw_os_graphics::text::labels::UI;
    for (w, h, s) in SIZES {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        scene.shell.open(Page::Settings);
        let long = [PhysicalKey::D, PhysicalKey::I, PhysicalKey::S];
        for key in long.iter().cycle().take(30) {
            scene.shell.key(press(*key), w, h, s);
        }
        let tree = nodes(&scene);
        assert!(tree.iter().any(|n| n.value == Some(&"dis".repeat(10))));
        assert!(!tree.iter().any(|n| n.label == UI.temporary()));
        round_trip(&scene);

        scene.shell.open(Page::Settings);
        for key in long {
            scene.shell.key(press(key), w, h, s);
        }
        for key in [PhysicalKey::P, PhysicalKey::Enter] {
            scene.shell.key(press(key), w, h, s);
        }
        let tree = nodes(&scene);
        let panel = find(&tree, sem1::PANEL).unwrap();
        assert_eq!(panel.label, UI.display());
        assert_eq!(panel.description, Some(UI.display_scope()));
        let note = tree.iter().find(|n| n.label == UI.temporary()).unwrap();
        assert_eq!((note.role, note.parent), (Role::Text, sem1::PANEL));
        let row = tree
            .iter()
            .find(|n| {
                n.label
                    .starts_with(UI.blank_5().split(" · ").next().unwrap())
            })
            .unwrap();
        assert!(note.bounds.y + note.bounds.height + 12 * s <= row.bounds.y);
        round_trip(&scene);
    }
}

#[test]
fn settings_expose_only_the_checked_motion_choice_as_pressed() {
    use nieuw_os_graphics::text::labels::UI;
    let (w, h, s) = (1920, 1080, 1);
    let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
    scene.shell.open(Page::Settings);
    let click = |scene: &mut Scene, label: &str| {
        let tree = nodes(scene);
        let b = tree
            .iter()
            .find(|n| n.label == label && n.role == Role::Button)
            .unwrap()
            .bounds;
        let at = (b.x + b.width / 2, b.y + b.height / 2);
        scene.shell.mouse(at, true, true, w, h, s);
        scene.shell.mouse(at, false, false, w, h, s);
    };
    click(&mut scene, UI.accessibility());
    for (i, stopped) in [false, true, false].into_iter().enumerate() {
        let tree = nodes(&scene);
        let motion = if stopped {
            UI.motion_normal()
        } else {
            UI.reduce_on()
        };
        let stop = if stopped {
            UI.motion_stopped()
        } else {
            UI.motion_stop()
        };
        for (label, pressed) in [(motion, !stopped), (stop, stopped)] {
            let button = tree
                .iter()
                .find(|n| n.label == label && n.role == Role::Button)
                .unwrap();
            assert_eq!(button.states.contains(States::PRESSED), pressed, "{label}");
        }
        if i < 2 {
            click(&mut scene, stop);
        }
    }
}

#[test]
fn orbit_windows_counts_open_slots_including_minimized_and_has_no_hidden_targets() {
    let label = match nieuw_os_graphics::text::labels::UI.language_tag() {
        "nl" => "Vensters",
        _ => "Windows",
    };
    let mut scene = Scene::with_apps(1280, 720, 1, &[1, 2, 3]).unwrap();
    let mut damage = Damage::new(1280, 720).unwrap();
    scene.minimize(2, &mut damage).unwrap();
    for (index, count) in [(2, "3"), (1, "2"), (0, "1")] {
        let tree = nodes(&scene);
        let button = find(&tree, sem1::WINDOWS).unwrap();
        assert_eq!(button.parent, sem1::DOCK);
        assert_eq!(button.role, Role::Button);
        assert_eq!(button.label, label);
        assert_eq!(button.value, Some(count));
        assert_eq!(button.description, Some("Super+Tab"));
        round_trip(&scene);
        scene.close_leaf(index, &mut damage).unwrap();
    }
    scene.shell.open(Page::Desktop);
    assert_eq!(
        find(&nodes(&scene), sem1::WINDOWS).unwrap().value,
        Some("0")
    );
    scene.shell.lock();
    assert!(find(&nodes(&scene), sem1::WINDOWS).is_none());
    // The app buttons become signs before Windows gives way.
    let scaled = Scene::with_apps(1920, 1080, 2, &[1, 2, 3]).unwrap();
    assert!(find(&nodes(&scaled), sem1::WINDOWS).is_some());
    let narrow = Scene::with_apps(800, 500, 1, &[1, 2, 3, 4, 5, 6]).unwrap();
    assert!(!nodes(&narrow).iter().any(|n| n.label == label));
}

#[test]
fn orbit_desktop_and_super_d_share_one_restore_state() {
    use nieuw_os_graphics::text::labels::UI;
    use nieuw_os_window_session::shell::Command;

    for (w, h, s) in SIZES {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        let mut damage = Damage::new(w, h).unwrap();
        scene.minimize(0, &mut damage).unwrap();
        let before = scene.shell.hidden;
        let focus = scene.focused;
        let tree = nodes(&scene);
        let home = tree
            .iter()
            .find(|n| n.parent == sem1::DOCK && n.label == UI.desktop())
            .unwrap();
        assert_eq!(home.role, Role::Button);
        assert!(!home.states.contains(States::SELECTED));
        let id = home.id;
        let b = home.bounds;
        let at = (b.x + b.width / 2, b.y + b.height / 2);
        let down = scene.shell.mouse(at, true, true, w, h, s);
        assert!(down.consumed && down.changed);
        assert_eq!(down.command, Command::None);
        assert!(!scene.shell.mouse(at, false, false, w, h, s).changed);
        assert!(!scene.visible(0) && !scene.visible(1));
        assert!(find(&nodes(&scene), id)
            .unwrap()
            .states
            .contains(States::SELECTED));
        round_trip(&scene);
        let mut key = press(PhysicalKey::D);
        key.modifiers.left_super = true;
        assert!(scene.shell.key(key, w, h, s).changed);
        assert_eq!(scene.shell.hidden, before);
        assert_eq!(scene.focused, focus);
        scene.shell.lock();
        assert!(find(&nodes(&scene), id).is_none());
        scene.shell.mouse(at, true, true, w, h, s);
        assert_eq!(scene.shell.page(), Page::Lock);
        assert_eq!(scene.shell.hidden, before);
    }
}

#[test]
fn desktop_restore_button_follows_the_snapshot_and_preserves_focus() {
    use nieuw_os_graphics::text::labels::UI;
    for (w, h, s) in SIZES {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        scene.minimize(0, &mut Damage::new(w, h).unwrap()).unwrap();
        let before = scene.shell.hidden;
        let focus = scene.focused;
        assert!(scene.visible(1));
        assert!(find(&nodes(&scene), sem1::RESTORE_DESKTOP).is_none());
        let mut key = press(PhysicalKey::D);
        key.modifiers.left_super = true;
        assert!(scene.shell.key(key, w, h, s).changed);
        assert_eq!(scene.shell.page(), Page::Desktop);
        assert!(!scene.visible(0) && !scene.visible(1));
        let tree = nodes(&scene);
        let button = find(&tree, sem1::RESTORE_DESKTOP).unwrap();
        assert_eq!(button.label, UI.restore_windows());
        assert_eq!(button.role, Role::Button);
        assert!(button.states.contains(States::ENABLED));
        let b = button.bounds;
        let at = (b.x + b.width / 2, b.y + b.height / 2);
        let status = find(&tree, sem1::HEADER_STATUS).unwrap().bounds;
        let outside = (status.x + status.width / 2, status.y + status.height / 2);
        assert!(scene.veld_owns_pointer(outside.0, outside.1));
        assert!(scene.shell.mouse(at, true, true, w, h, s).consumed);
        assert!(!scene.visible(1));
        assert!(!scene.veld_owns_pointer(outside.0, outside.1));
        assert!(scene.shell.mouse(outside, false, true, w, h, s).consumed);
        assert!(scene.shell.mouse(outside, false, false, w, h, s).consumed);
        assert!(scene.veld_owns_pointer(outside.0, outside.1));
        scene.shell.mouse(at, false, false, w, h, s);
        assert!(!scene.visible(1));

        scene.shell.mouse(at, true, true, w, h, s);
        scene.cancel_shell_pointer(&mut Damage::new(w, h).unwrap());
        scene.shell.mouse(at, false, false, w, h, s);
        assert!(!scene.visible(1));
        scene.shell.mouse(at, true, true, w, h, s);
        assert!(scene.shell.key(press(PhysicalKey::F3), w, h, s).changed);
        scene.shell.key(press(PhysicalKey::Escape), w, h, s);
        scene.shell.mouse(at, false, false, w, h, s);
        assert!(!scene.visible(1));
        scene.shell.mouse(at, true, true, w, h, s);
        assert!(scene.shell.mouse(at, false, false, w, h, s).consumed);
        assert_eq!(scene.shell.hidden, before);
        assert_eq!(scene.focused, focus);
        assert!(!scene.visible(0) && scene.visible(1));
        assert!(find(&nodes(&scene), sem1::RESTORE_DESKTOP).is_none());
        assert!(scene.shell.key(key, w, h, s).changed);
        scene.shell.lock();
        assert!(find(&nodes(&scene), sem1::RESTORE_DESKTOP).is_none());
    }
}

#[test]
fn search_shows_and_restores_the_desktop_without_reopening_a_minimized_window() {
    use nieuw_os_graphics::text::labels::UI;
    use PhysicalKey::*;

    for (w, h, s) in SIZES {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        scene.minimize(1, &mut Damage::new(w, h).unwrap()).unwrap();
        let before = scene.shell.hidden;
        let home = nodes(&scene)
            .iter()
            .find(|n| n.parent == sem1::DOCK && n.label == UI.desktop())
            .unwrap()
            .id;
        for (query, label, restore) in [
            (&[D, E, S, K, T, O, P][..], UI.show_desktop(), false),
            (&[B, U, R, E, A, U, B, L, A, D], UI.restore_windows(), true),
        ] {
            scene.shell.key(press(F3), w, h, s);
            assert_eq!(scene.shell.page(), Page::Search);
            if (w, h, s) == (1280, 720, 1) {
                let tree = nodes(&scene);
                for (i, expected) in [
                    UI.files(),
                    UI.calculator(),
                    UI.open_documents(),
                    UI.settings(),
                    UI.cover_screen(),
                ]
                .into_iter()
                .enumerate()
                {
                    assert_eq!(
                        find(&tree, sem1::CONTROL + 1 + i as u32).unwrap().label,
                        expected
                    );
                }
            }
            for &key in query {
                scene.shell.key(press(key), w, h, s);
            }
            let tree = nodes(&scene);
            let result = find(&tree, sem1::CONTROL + 1).unwrap();
            assert_eq!(result.label, label);
            assert_eq!(result.role, Role::Button);
            assert!(result.states.contains(States::SELECTED));
            assert!(result.states.contains(States::ENABLED));
            assert!(find(&tree, sem1::CONTROL)
                .unwrap()
                .states
                .contains(States::FOCUSED));
            let b = result.bounds;
            if restore {
                let at = (b.x + b.width / 2, b.y + b.height / 2);
                scene.shell.mouse(at, true, true, w, h, s);
                scene.shell.mouse(at, false, false, w, h, s);
            } else {
                scene.shell.key(press(Enter), w, h, s);
            }
            assert_eq!(scene.shell.page(), Page::Desktop);
            assert_eq!(scene.visible(0), restore);
            assert!(!scene.visible(1));
            assert_eq!(
                find(&nodes(&scene), home)
                    .unwrap()
                    .states
                    .contains(States::SELECTED),
                !restore
            );
            round_trip(&scene);
        }
        assert_eq!(scene.shell.hidden, before);
    }
}

#[test]
fn desktop_search_omits_restore_when_the_only_visible_window_exits() {
    use nieuw_os_graphics::text::labels::UI;
    use PhysicalKey::*;

    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    let mut damage = Damage::new(1280, 720).unwrap();
    scene.minimize(1, &mut damage).unwrap();
    for key in [F3, D, E, S, K, T, O, P, Enter, F3, D, E, S, K, T, O, P] {
        scene.shell.key(press(key), 1280, 720, 1);
    }
    assert!(nodes(&scene)
        .iter()
        .any(|n| n.label == UI.restore_windows()));
    scene.close_leaf(0, &mut damage).unwrap();
    assert!(!nodes(&scene)
        .iter()
        .any(|n| n.label == UI.restore_windows()));
    // Only the setting about names on the desktop is left.
    scene.shell.key(press(Enter), 1280, 720, 1);
    assert_eq!(scene.shell.page(), Page::Settings);
    assert!(!scene.visible(0) && !scene.visible(1));
    scene.shell.key(press(Escape), 1280, 720, 1);
    assert_eq!(scene.shell.page(), Page::Desktop);
    assert!(find(&nodes(&scene), sem1::RESTORE_DESKTOP).is_none());
    let tree = nodes(&scene);
    let desktop = find(&tree, sem1::DESKTOP).unwrap();
    assert!(desktop.states.contains(States::SELECTED));
    assert!(!desktop.states.contains(States::ENABLED));
    let b = desktop.bounds;
    let at = (b.x + b.width / 2, b.y + b.height / 2);
    let click = scene.shell.mouse(at, true, true, 1280, 720, 1);
    assert!(click.consumed && !click.changed);
    scene.shell.mouse(at, false, false, 1280, 720, 1);
    let mut chord = press(D);
    chord.modifiers.left_super = true;
    let shortcut = scene.shell.key(chord, 1280, 720, 1);
    assert!(shortcut.consumed && !shortcut.changed);
    assert!(!scene.visible(0) && !scene.visible(1));
}

#[test]
fn orbit_power_opens_only_the_trusted_session_and_respects_lock() {
    use nieuw_os_window_session::shell::Command;

    for (w, h, s) in SIZES {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        let tree = nodes(&scene);
        let power = find(&tree, sem1::POWER).unwrap();
        assert_eq!(power.parent, sem1::DOCK);
        assert_eq!(power.role, Role::Button);
        assert_eq!(
            power.label,
            match nieuw_os_graphics::text::labels::UI.language_tag() {
                "nl" => "Aan/uit",
                "en" => "Power",
                _ => panic!("missing power label"),
            }
        );
        assert_eq!(
            power.bounds,
            sem::Rect {
                x: w - 41 * s,
                y: h - 35 * s,
                width: 32 * s,
                height: 32 * s
            }
        );
        let at = (w - 25 * s, h - 19 * s);
        assert!(!scene.desktop_control_at(at.0, at.1), "not notifications");
        let effect = scene.shell.mouse(at, true, true, w, h, s);
        assert!(effect.changed && effect.consumed);
        assert_eq!(effect.command, Command::None);
        assert_eq!(scene.shell.page(), Page::Session);
        assert_eq!(
            scene.shell.mouse(at, false, false, w, h, s).command,
            Command::None
        );
        let activated = round_trip(&scene);
        scene.shell.key(press(PhysicalKey::Escape), w, h, s);
        assert_eq!(scene.shell.page(), Page::Desktop);
        scene.shell.key(press(PhysicalKey::Menu), w, h, s);
        assert_eq!(activated, round_trip(&scene));

        scene.shell.lock();
        assert!(find(&nodes(&scene), sem1::POWER).is_none());
        for held in [true, false] {
            let effect = scene.shell.mouse(at, held, held, w, h, s);
            assert_eq!(effect.command, Command::None);
            assert_eq!(scene.shell.page(), Page::Lock);
        }
    }
}

#[test]
fn orbit_clock_tracks_utc_dates_and_moves_with_its_notification_target() {
    use nieuw_os_graphics::text::labels::UI;
    use nieuw_os_window_session::orbit::Orbit;

    for (w, h, s) in SIZES {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        let status = Orbit::new(w, h, s).status;
        assert_eq!(scene.clock_bounds(), status);
        assert!(scene.desktop_control_at(status.x as u32 + 1, status.y as u32 + 1));
        assert!(!scene.desktop_control_at(w - 100 * s, 12 * s));
        for (unix, en, nl) in [
            (0, "Thu 1 Jan", "do 1 jan"),
            (86_399, "Thu 1 Jan", "do 1 jan"),
            (86_400, "Fri 2 Jan", "vr 2 jan"),
            (951_825_600, "Tue 29 Feb", "di 29 feb"),
            (253_402_300_799, "Fri 31 Dec", "vr 31 dec"),
        ] {
            scene.shell.set_clock(Some(unix));
            // The name of the zone makes the target wider.
            let status = scene.clock_bounds();
            assert!(scene.desktop_control_at(status.x as u32 + 1, status.y as u32 + 1));
            let tree = nodes(&scene);
            let timer = find(&tree, sem1::CLOCK).unwrap();
            assert_eq!(timer.label, scene.shell.named_clock());
            assert!(timer.label.ends_with(" UTC"));
            assert_eq!(timer.bounds.x, status.x as u32);
            assert_eq!(timer.bounds.y, status.y as u32);
            assert_eq!(
                timer.description,
                Some(if UI.language_tag() == "nl" { nl } else { en })
            );
            round_trip(&scene);
        }
        scene.shell.set_clock(None);
        assert_eq!(find(&nodes(&scene), sem1::CLOCK).unwrap().description, None);
        scene.shell.open(Page::Lock);
        scene.shell.set_clock(Some(0));
        assert_eq!(scene.clock_bounds().y, 0);
        assert!(!scene.desktop_control_at(status.x as u32 + 1, status.y as u32 + 1));
        assert_eq!(find(&nodes(&scene), sem1::CLOCK).unwrap().description, None);
    }
}

#[test]
fn desktop_frames_dock_and_header_follow_window_state() {
    for (w, h, s) in SIZES {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        let mut damage = Damage::new(w, h).unwrap();
        let tree = nodes(&scene);
        let frames: Vec<_> = tree.iter().filter(|n| n.role == Role::Window).collect();
        assert_eq!(frames.len(), 3, "root and two frames");
        let focused = scene.focused as u32;
        let active = find(&tree, sem1::DOCK_ITEM + focused).unwrap();
        assert!(active.states.contains(States::SELECTED));
        let other = find(&tree, sem1::DOCK_ITEM + (1 - focused)).unwrap();
        assert!(!other.states.contains(States::SELECTED));
        assert_eq!(
            find(&tree, sem1::HEADER_STATUS).unwrap().label,
            match nieuw_os_graphics::text::labels::UI.language_tag() {
                "en" => "Notifications · Alt+N",
                "nl" => "Meldingen · Alt+N",
                tag => panic!("missing label for {tag}"),
            }
        );

        scene.minimize(scene.focused, &mut damage).unwrap();
        let tree = nodes(&scene);
        assert!(find(&tree, sem1::FRAME + focused).is_none());
        assert!(!find(&tree, sem1::DOCK_ITEM + focused)
            .unwrap()
            .states
            .contains(States::SELECTED));
        round_trip(&scene);

        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        scene.toggle_focus(&mut damage);
        let tree = nodes(&scene);
        assert!(find(&tree, sem1::FRAME + scene.focused as u32).is_some());
        assert!(find(&tree, sem1::FRAME + 1 - scene.focused as u32).is_none());
        round_trip(&scene);

        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        scene.retire_leaf(1, &mut damage).unwrap();
        let tree = nodes(&scene);
        if let Some(frame) = find(&tree, sem1::FRAME + 1) {
            assert!(!frame.states.contains(States::ENABLED));
        }
        assert!(scene.set_clipboard_notice(Notice::Copied));
        let tree = nodes(&scene);
        let status = find(&tree, sem1::HEADER_STATUS).unwrap();
        assert_eq!(status.label, Notice::Copied.label());
        assert_eq!(status.live, Live::Polite);
        assert!(scene.set_app_is_busy(true) && !scene.set_app_is_busy(true));
        let busy = nieuw_os_graphics::text::labels::UI.app_is_busy();
        assert_eq!(
            find(&nodes(&scene), sem1::HEADER_STATUS).unwrap().label,
            busy
        );
        round_trip(&scene);
    }
}

#[test]
fn the_window_filter_exposes_only_matching_hit_targets_and_keeps_field_focus() {
    use nieuw_os_graphics::text::labels::UI;
    for (w, h, s) in SIZES {
        // Six surfaces exceed the backing budget at 2x.
        let count = if s == 1 { 6 } else { 3 };
        let mut scene = Scene::with_apps(w, h, s, &[1, 2, 3, 4, 5, 6][..count]).unwrap();
        let mut damage = Damage::new(w, h).unwrap();
        let mut open = press(PhysicalKey::K);
        open.modifiers.left_control = true;
        assert!(scene.palette_key(open, &mut damage).unwrap());
        round_trip(&scene);
        let id = sem1::PALETTE_ROW + 1;
        let tree = nodes(&scene);
        assert!(find(&tree, sem1::DOCK).is_none());
        assert_eq!(find(&tree, id).unwrap().label, UI.calculator());
        assert_eq!(
            tree.iter()
                .filter(|n| n.parent == sem1::PALETTE && n.role == Role::Button)
                .count(),
            count
        );

        for key in [PhysicalKey::R, PhysicalKey::E, PhysicalKey::K] {
            scene.palette_key(press(key), &mut damage).unwrap();
        }
        round_trip(&scene);
        let tree = nodes(&scene);
        let field = find(&tree, sem1::PALETTE_FIELD).unwrap();
        assert_eq!(field.role, Role::TextField);
        assert!(field.states.contains(States::FOCUSED));
        assert_eq!(field.value, Some("rek"));
        assert_eq!(field.selection, Some((3, 3)));
        assert!(find(&tree, sem1::PALETTE_ROW).is_none());
        let row = find(&tree, id).unwrap();
        assert!(row.states.contains(States::SELECTED));
        assert_eq!(row.label, UI.calculator());
        let bounds = row.bounds;
        let x = bounds.x + bounds.width / 2;
        let y = bounds.y + bounds.height / 2;
        assert_eq!(scene.palette_hit(x, y), Some(1));
        for down in [true, false] {
            scene
                .mouse_with_damage(x, y, down, down, &mut damage)
                .unwrap();
        }
        assert_eq!(scene.focused, 1);
        assert!(scene.palette_query().is_empty());
        assert!(find(&nodes(&scene), sem1::PALETTE_FIELD).is_none());
    }
}

#[test]
fn an_empty_result_is_named_and_a_stale_query_never_crosses_lock() {
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    assert!(scene.palette_open());
    for byte in b"zzz" {
        assert!(scene.palette_insert(*byte));
    }
    round_trip(&scene);
    let tree = nodes(&scene);
    let field = find(&tree, sem1::PALETTE_FIELD).unwrap();
    assert_eq!(
        field.description,
        Some(nieuw_os_graphics::text::labels::UI.no_matching_window())
    );
    assert!(!tree
        .iter()
        .any(|n| n.parent == sem1::PALETTE && n.role == Role::Button));
    // Exercise both halves of Scene::lock. Even before input revocation
    // clears the query, the locked shell must refuse this stale tree.
    scene.shell.lock();
    assert_eq!(
        scene.sem1_encode(&mut [0; MAX_SNAPSHOT_BYTES]),
        Err(Error::Unsupported)
    );
    let mut damage = Damage::new(1280, 720).unwrap();
    scene
        .revoke_cover_input(
            &mut damage,
            [&mut None, &mut None],
            &mut [],
            &mut Default::default(),
        )
        .unwrap();
    assert!(scene.palette_query().is_empty());
    assert!(!scene.palette_is_open());
    assert!(find(&nodes(&scene), sem1::PALETTE_FIELD).is_none());
}

#[test]
fn unmodelled_overlays_refuse_the_tree() {
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    let mut out = [Node::default(); MAX_SHELL_NODES];
    let mut key = press(PhysicalKey::F7);
    key.modifiers.left_alt = true;
    scene
        .palette_key(key, &mut Damage::new(1280, 720).unwrap())
        .unwrap();
    assert!(scene.keyboard_move_is_active());
    assert_eq!(scene.sem1_nodes(&mut out), Err(Error::Unsupported));
    let mut body = vec![0; MAX_SNAPSHOT_BYTES];
    assert_eq!(scene.sem1_encode(&mut body), Err(Error::Unsupported));
}

fn open_notifications(scene: &mut Scene, damage: &mut Damage) {
    for action in [KeyAction::Press, KeyAction::Release] {
        scene
            .palette_key(
                KeyboardEvent {
                    key: PhysicalKey::N,
                    action,
                    modifiers: KeyboardModifiers {
                        left_alt: true,
                        ..Default::default()
                    },
                },
                damage,
            )
            .unwrap();
    }
    assert!(scene.notifications_are_open());
}

fn choose_search_action(
    scene: &mut Scene,
    (w, h, s): (u32, u32, u32),
    query: &[PhysicalKey],
    click: bool,
    label: &str,
    expected: nieuw_os_window_session::shell::Command,
) {
    use nieuw_os_window_session::shell::Command;
    use PhysicalKey::*;
    scene.shell.key(press(F3), w, h, s);
    assert_eq!(scene.shell.page(), Page::Search);
    for &key in query {
        scene.shell.key(press(key), w, h, s);
    }
    let tree = nodes(scene);
    let result = find(&tree, sem1::CONTROL + 1).unwrap();
    assert_eq!(result.label, label);
    assert!(result.states.contains(States::SELECTED));
    assert!(result.states.contains(States::ENABLED));
    let b = result.bounds;
    let effect = if click {
        let at = (b.x + b.width / 2, b.y + b.height / 2);
        assert_eq!(
            scene.shell.mouse(at, true, true, w, h, s).command,
            Command::None
        );
        scene.shell.mouse(at, false, false, w, h, s)
    } else {
        scene.shell.key(press(Enter), w, h, s)
    };
    assert_eq!(effect.command, expected);
    assert_eq!(scene.shell.page(), Page::Desktop);
}

#[test]
fn search_keypad_enter_activates_once_and_keeps_the_release() {
    use nieuw_os_window_session::shell::Command;
    use PhysicalKey::*;
    let (w, h, s) = SIZES[0];
    let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
    let shell = &mut scene.shell;
    for key in [F3, W, I, N, D, O, W, S] {
        shell.key(press(key), w, h, s);
    }
    let mut enter = press(KeypadEnter);
    enter.modifiers.left_alt = true;
    assert_eq!(shell.key(enter, w, h, s).command, Command::None);
    enter.action = KeyAction::Release;
    shell.key(enter, w, h, s);
    assert_eq!(shell.page(), Page::Search);
    assert_eq!(
        shell.key(press(KeypadEnter), w, h, s).command,
        Command::Windows
    );
    for action in [KeyAction::Repeat, KeyAction::Release] {
        let effect = shell.key(
            KeyboardEvent {
                action,
                ..press(KeypadEnter)
            },
            w,
            h,
            s,
        );
        assert!(effect.consumed);
        assert_eq!(effect.command, Command::None);
    }
    assert_eq!(shell.page(), Page::Desktop);
}

#[test]
fn search_opens_the_window_overview_without_switching_or_crossing_a_cover() {
    use nieuw_os_graphics::text::labels::UI;
    use nieuw_os_window_session::shell::Command;
    use PhysicalKey::*;
    for size @ (w, h, s) in SIZES {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        let mut damage = Damage::new(w, h).unwrap();
        let focused = scene.focused;
        for (query, click) in [
            (&[W, I, N, D, O, W, S][..], false),
            (&[V, E, N, S, T, E, R, S], true),
        ] {
            choose_search_action(
                &mut scene,
                size,
                query,
                click,
                UI.show_windows(),
                Command::Windows,
            );
            scene.show_windows(&mut damage);
            assert!(scene.switcher_is_open());
            let tree = nodes(&scene);
            let dialog = find(&tree, sem1::SWITCHER).unwrap();
            assert_eq!(dialog.description, Some(UI.windows_hint()));
            assert_overview_close(&tree);
            assert_eq!(scene.focused, focused);
            assert!(scene.switcher_key(press(Escape), &mut damage).unwrap());
            assert!(!scene.switcher_is_open());
            assert_eq!(scene.focused, focused);
            assert_eq!(scene.shell.page(), Page::Desktop);
        }
        scene.open_notifications(&mut damage);
        scene.show_windows(&mut damage);
        assert!(scene.notifications_are_open());
        assert!(!scene.switcher_is_open());
        scene.palette_key(press(Escape), &mut damage).unwrap();
        assert!(!scene.notifications_are_open());
        scene.shell.lock();
        scene.show_windows(&mut damage);
        assert!(!scene.switcher_is_open());
        assert_eq!(scene.shell.page(), Page::Lock);
    }
}

#[test]
fn overview_cancel_preserves_desktop_restore_and_selection_consumes_it() {
    use nieuw_os_graphics::text::labels::UI;
    use nieuw_os_window_session::shell::Command;
    use PhysicalKey::*;

    for size @ (w, h, s) in SIZES {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        let mut damage = Damage::new(w, h).unwrap();
        let mut desktop = press(D);
        desktop.modifiers.left_super = true;
        assert!(scene.shell.key(desktop, w, h, s).changed);
        for key in [Escape, Enter] {
            assert!(find(&nodes(&scene), sem1::RESTORE_DESKTOP).is_some());
            choose_search_action(
                &mut scene,
                size,
                &[W, I, N, D, O, W, S],
                false,
                UI.show_windows(),
                Command::Windows,
            );
            scene.show_windows(&mut damage);
            assert!(scene.switcher_is_open());
            assert!(find(&nodes(&scene), sem1::RESTORE_DESKTOP).is_none());
            assert!(!scene.visible(0) && !scene.visible(1));
            assert!(scene.switcher_key(press(key), &mut damage).unwrap());
            assert!(!scene.switcher_is_open());
        }
        assert!(scene.visible(scene.focused));
        assert!(!scene.visible(1 - scene.focused));
        assert!(find(&nodes(&scene), sem1::RESTORE_DESKTOP).is_none());
    }
}

#[test]
fn search_opens_notifications_only_from_the_desktop() {
    use nieuw_os_graphics::text::labels::UI;
    use nieuw_os_window_session::shell::Command;
    use PhysicalKey::*;
    for (w, h, s) in SIZES {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        let mut damage = Damage::new(w, h).unwrap();
        for (query, click) in [
            (&[N, O, T, I, F, I, C, A, T, I, O, N, S][..], false),
            (&[M, E, L, D, I, N, G, E, N], true),
        ] {
            choose_search_action(
                &mut scene,
                (w, h, s),
                query,
                click,
                UI.system_notifications(),
                Command::Notifications,
            );
            scene.open_notifications(&mut damage);
            assert!(scene.notifications_are_open());
            scene.palette_key(press(Escape), &mut damage).unwrap();
            assert!(!scene.notifications_are_open());
            assert_eq!(scene.shell.page(), Page::Desktop);
        }
        scene.shell.lock();
        scene.open_notifications(&mut damage);
        assert!(!scene.notifications_are_open());
    }
}

#[test]
fn the_notifications_tree_tracks_the_selected_source_and_hides_it_on_lock() {
    use nieuw_os_graphics::text::labels::UI;
    for (w, h, s) in SIZES {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        let mut damage = Damage::new(w, h).unwrap();
        scene.set_clipboard_notice(Notice::Copied);
        open_notifications(&mut scene, &mut damage);
        let id = find(&nodes(&scene), sem1::DISMISS)
            .unwrap()
            .described_by
            .unwrap();
        scene.retire_leaf(1, &mut damage).unwrap();
        round_trip(&scene);
        let tree = nodes(&scene);
        assert_eq!(
            find(&tree, sem1::NOTIFICATIONS).unwrap().description,
            Some(UI.notice_hint())
        );
        let selected = find(&tree, id).unwrap();
        assert_eq!(selected.label, UI.clipboard_title());
        assert_eq!(selected.description, Some(Notice::Copied.label()));
        assert!(selected.states.contains(States::SELECTED));
        assert_eq!(selected.bounds.y, scene.notification_row(1).y as u32);
        let button = find(&tree, sem1::DISMISS).unwrap();
        assert_eq!(button.described_by, Some(id));
        assert!(button.states.contains(States::FOCUSED));
        assert!(tree
            .iter()
            .any(|n| n.label == UI.calculator() && n.role == Role::ListItem));
        assert!(find(&tree, sem1::FRAME).is_none());
        scene
            .palette_key(press(PhysicalKey::Delete), &mut damage)
            .unwrap();
        assert!(find(&nodes(&scene), id).is_none());
        scene.shell.lock();
        assert_eq!(
            scene.sem1_encode(&mut [0; MAX_SNAPSHOT_BYTES]),
            Err(Error::Unsupported)
        );
    }
}

#[test]
fn older_notifications_are_reachable_without_dismissing_newer_sources() {
    use nieuw_os_graphics::text::labels::UI;
    let mut scene = Scene::with_apps(1280, 720, 1, &[17, 29, 31, 37, 41, 43]).unwrap();
    let mut damage = Damage::new(1280, 720).unwrap();
    scene.set_clipboard_notice(Notice::Copied);
    for app in [1, 2, 3] {
        scene.retire_leaf(app, &mut damage).unwrap();
    }
    open_notifications(&mut scene, &mut damage);
    let selected = |scene: &Scene| {
        round_trip(scene);
        let tree = nodes(scene);
        let next = find(&tree, sem1::NEXT_NOTIFICATION).unwrap();
        assert_eq!((next.role, next.label), (Role::Button, UI.setup_next()));
        let id = find(&tree, sem1::DISMISS).unwrap().described_by.unwrap();
        assert!(find(&tree, id).unwrap().states.contains(States::SELECTED));
        id
    };
    let newest = selected(&scene);
    for _ in 0..3 {
        scene
            .palette_key(press(PhysicalKey::Down), &mut damage)
            .unwrap();
    }
    let oldest = selected(&scene);
    assert_eq!(
        find(&nodes(&scene), oldest).unwrap().label,
        UI.clipboard_title()
    );
    for _ in 0..3 {
        scene
            .palette_key(press(PhysicalKey::Up), &mut damage)
            .unwrap();
    }
    assert_eq!(selected(&scene), newest);
    scene
        .palette_key(press(PhysicalKey::Delete), &mut damage)
        .unwrap();
    let tree = nodes(&scene);
    assert!(find(&tree, newest).is_none());
    assert!(find(&tree, oldest).is_some());
    assert!(find(&tree, sem1::NEXT_NOTIFICATION).is_none());
}

#[test]
fn empty_notifications_offer_only_close() {
    use nieuw_os_graphics::text::labels::UI;
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    open_notifications(&mut scene, &mut Damage::new(1280, 720).unwrap());
    round_trip(&scene);
    let tree = nodes(&scene);
    let panel = find(&tree, sem1::NOTIFICATIONS).unwrap();
    assert_eq!(panel.value, Some(UI.no_notifications()));
    assert_eq!(panel.description, Some(UI.esc_back()));
    assert!(find(&tree, sem1::CLOSE_NOTIFICATIONS)
        .unwrap()
        .states
        .contains(States::FOCUSED));
    assert!(find(&tree, sem1::DISMISS).is_none());
}

#[test]
fn small_outputs_are_refused() {
    let scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    let mut out = [Node::default(); 3];
    assert_eq!(scene.sem1_nodes(&mut out), Err(Error::Capacity));
    let mut body = [0u8; 16];
    assert_eq!(
        scene.sem1_encode(&mut body),
        Err(Error::Semantics(sem::Error::Buffer))
    );
}

// Use the published hit areas, not a second set of keyboard coordinates.
#[test]
fn search_keyboard_edits_only_its_field_and_never_crosses_the_lock() {
    use nieuw_os_window_session::{
        keyboard::{Key::*, Keyboard, Layout},
        orbit::Orbit,
        shell::Command,
    };
    for (w, h, s) in [(1280, 720, 1), (1920, 1080, 2)] {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        scene.shell.open(Page::Desktop);
        let button = Orbit::new(w, h, s).keyboard;
        let open = |scene: &mut Scene| {
            assert_ne!(button.width, 0);
            let xy = (button.x as u32 + 1, button.y as u32 + 1);
            scene.shell.mouse(xy, true, true, w, h, s);
            scene.shell.mouse(xy, false, false, w, h, s);
            assert_eq!(scene.shell.page(), Page::Search);
        };
        let pos = |layout, key| {
            let r = Keyboard::new(w, h, s, layout, false)
                .keys()
                .find(|(k, _)| *k == key)
                .unwrap()
                .1;
            (r.x as u32 + r.width / 2, r.y as u32 + r.height / 2)
        };
        let tap = |scene: &mut Scene, layout, key| {
            let xy = pos(layout, key);
            assert!(scene.shell.mouse(xy, true, true, w, h, s).consumed);
            scene.shell.mouse(xy, false, false, w, h, s).command
        };
        let abc = Layout::Abc;
        open(&mut scene);
        let tree = nodes(&scene);
        for (_, r) in Keyboard::new(w, h, s, abc, false).keys() {
            assert!(tree.iter().any(|n| n.role == Role::Button
                && !n.label.is_empty()
                && n.bounds.x == r.x as u32
                && n.bounds.y == r.y as u32
                && n.bounds.width == r.width
                && n.bounds.height == r.height));
        }
        round_trip(&scene);
        let a = pos(abc, Text('a'));
        scene.shell.mouse(a, true, true, w, h, s);
        scene
            .shell
            .mouse(pos(abc, Text('z')), false, false, w, h, s);
        scene.shell.mouse(a, true, true, w, h, s);
        scene.shell.cancel_pointer();
        scene.shell.mouse(a, false, false, w, h, s);
        assert!(scene.shell.query().is_empty());
        // The 64-byte limit must never split or partially insert a scalar.
        for _ in 0..63 {
            tap(&mut scene, abc, Text('a'));
        }
        tap(&mut scene, abc, Numbers);
        tap(&mut scene, Layout::Numbers, Symbols);
        tap(&mut scene, Layout::Symbols, Text('€'));
        assert_eq!(scene.shell.query().len(), 63);
        tap(&mut scene, Layout::Symbols, Abc);
        let erase = pos(abc, Backspace);
        scene.shell.mouse(erase, true, true, w, h, s);
        assert!(!scene.shell.repeat_backspace(10));
        assert!(!scene.shell.repeat_backspace(54));
        assert!(scene.shell.repeat_backspace(55));
        assert!(!scene.shell.repeat_backspace(63));
        assert!(scene.shell.repeat_backspace(64));
        scene.shell.cancel_pointer();
        assert!(!scene.shell.repeat_backspace(110));
        assert_eq!(scene.shell.query().len(), 61);
        scene.shell.key(press(PhysicalKey::Escape), w, h, s);
        assert_eq!(scene.shell.page(), Page::Search);
        assert_eq!(scene.shell.query().len(), 61);
        scene.shell.key(press(PhysicalKey::Escape), w, h, s);
        open(&mut scene);
        tap(&mut scene, abc, Shift);
        tap(&mut scene, abc, Text('a'));
        tap(&mut scene, abc, Numbers);
        tap(&mut scene, Layout::Numbers, Symbols);
        tap(&mut scene, Layout::Symbols, Text('é'));
        tap(&mut scene, Layout::Symbols, Text('€'));
        tap(&mut scene, Layout::Symbols, Left);
        tap(&mut scene, Layout::Symbols, Backspace);
        assert_eq!(scene.shell.query(), "A€");
        round_trip(&scene);
        scene.shell.key(press(PhysicalKey::B), w, h, s);
        assert_eq!(scene.shell.query(), "Ab€");
        assert!(nodes(&scene).len() < 20);
        scene.shell.key(press(PhysicalKey::Right), w, h, s);
        scene.shell.key(press(PhysicalKey::Backspace), w, h, s);
        assert_eq!(scene.shell.query(), "Ab");
        scene.shell.key(press(PhysicalKey::Escape), w, h, s);
        open(&mut scene);
        for ch in "calc".chars() {
            tap(&mut scene, abc, Text(ch));
        }
        assert_eq!(tap(&mut scene, abc, Search), Command::Activate(1));
        assert_eq!(scene.shell.page(), Page::Desktop);
        open(&mut scene);
        tap(&mut scene, abc, Text('a'));
        scene.shell.mouse(a, true, true, w, h, s);
        scene.shell.lock();
        scene.shell.mouse(a, false, false, w, h, s);
        assert_eq!(scene.shell.page(), Page::Lock);
        assert_eq!(scene.shell.query(), "");
        assert!(nodes(&scene).len() < 20);
    }
}

#[test]
fn the_window_menu_has_the_same_rows_for_pointer_and_keyboard() {
    use nieuw_os_graphics::text::labels::UI;
    for (w, h, s) in SIZES {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        let mut damage = Damage::new(w, h).unwrap();
        scene.select(0).unwrap();
        scene.minimize(1, &mut damage).unwrap();
        let mut space = press(PhysicalKey::Space);
        space.modifiers.left_alt = true;
        scene.palette_key(space, &mut damage).unwrap();
        let body = round_trip(&scene);
        let menu = scene.window_menu_bounds();
        let hints = nodes(&scene);
        for (i, label) in [UI.move_window(), UI.size_window()].into_iter().enumerate() {
            let hint = find(&hints, sem1::WINDOW_MENU_HINT + i as u32).unwrap();
            assert_eq!(hint.label, label);
            assert_eq!(hint.parent, sem1::WINDOW_MENU);
            assert_eq!(hint.role, Role::Text);
        }
        let labels = [
            UI.minimize_window(),
            UI.arrange_windows(),
            UI.windows_beside(),
            UI.focus_window(),
            UI.close_window(),
        ];
        for (i, label) in labels.into_iter().enumerate() {
            let tree = nodes(&scene);
            let panel = find(&tree, sem1::WINDOW_MENU).unwrap();
            assert!(panel.states.contains(States::MODAL));
            assert_eq!(panel.description, Some(UI.files()));
            assert_eq!(panel.bounds.x, menu.x as u32);
            assert_eq!(panel.bounds.y, menu.y as u32);
            assert!(find(&tree, sem1::FRAME).is_none());
            assert!(find(&tree, sem1::DOCK).is_none());
            let item = find(&tree, sem1::WINDOW_MENU_ITEM + i as u32).unwrap();
            assert_eq!(item.parent, panel.id);
            assert_eq!(item.role, Role::MenuItem);
            assert_eq!(item.label, label);
            assert!(item.states.contains(States::FOCUSED));
            assert_eq!(item.states.contains(States::ENABLED), i != 2);
            assert_eq!(
                item.description,
                (i == 2).then_some(UI.windows_beside_none())
            );
            if i == 2 {
                let disabled = round_trip(&scene);
                scene
                    .palette_key(press(PhysicalKey::Enter), &mut damage)
                    .unwrap();
                assert_eq!(round_trip(&scene), disabled);
            }
            scene
                .palette_key(press(PhysicalKey::Down), &mut damage)
                .unwrap();
        }
        scene
            .palette_key(press(PhysicalKey::Escape), &mut damage)
            .unwrap();
        assert!(find(&nodes(&scene), sem1::WINDOW_MENU).is_none());
        let button = scene.window_menu_button(0);
        let mut click = |scene: &mut Scene, x, y| {
            for down in [true, false] {
                scene
                    .mouse_with_damage(x, y, down, down, &mut damage)
                    .unwrap();
            }
        };
        click(
            &mut scene,
            button.x as u32 + button.width / 2,
            button.y as u32 + button.height / 2,
        );
        assert_eq!(round_trip(&scene), body);
        let bounds = find(&nodes(&scene), sem1::WINDOW_MENU_ITEM).unwrap().bounds;
        click(
            &mut scene,
            bounds.x + bounds.width / 2,
            bounds.y + bounds.height / 2,
        );
        assert!(!scene.visible(0));
    }
}

fn menu_tap(scene: &mut Scene, damage: &mut Damage, mut event: KeyboardEvent) {
    scene.palette_key(event, damage).unwrap();
    event.action = KeyAction::Release;
    scene.palette_key(event, damage).unwrap();
}

#[test]
fn window_pair_chooser_names_the_actual_peer_and_uses_its_announced_bounds() {
    use nieuw_os_graphics::text::labels::UI;
    use PhysicalKey::{Down, Enter, Escape, Space};
    for (width, height) in [(800, 500), (1280, 720)] {
        let mut scene = Scene::with_apps(width, height, 1, &[17, 29, 31, 37, 41]).unwrap();
        let mut damage = Damage::new(width, height).unwrap();
        for i in [4, 3, 2, 1, 0] {
            scene.select(i).unwrap();
        }
        let mut menu = press(Space);
        menu.modifiers.left_alt = true;
        menu_tap(&mut scene, &mut damage, menu);
        for _ in 0..3 {
            menu_tap(&mut scene, &mut damage, press(Down));
        }
        let tree = nodes(&scene);
        let choose = find(&tree, sem1::WINDOW_MENU_CHOOSE).unwrap();
        assert_eq!(choose.label, UI.windows_choose());
        assert!(choose.states.contains(States::FOCUSED));
        let button = choose.bounds;
        menu_tap(&mut scene, &mut damage, press(Enter));
        let tree = nodes(&scene);
        let rows: Vec<_> = tree.iter().filter(|n| n.role == Role::MenuItem).collect();
        assert_eq!(rows.len(), 6);
        for (pair, (slot, name)) in rows.as_chunks::<2>().0.iter().zip([
            (1, UI.calculator()),
            (3, UI.sheets()),
            (4, UI.diagnostics()),
        ]) {
            for (axis, label) in [UI.windows_beside(), UI.windows_above()]
                .into_iter()
                .enumerate()
            {
                let item = pair[axis];
                assert_eq!(item.id, sem1::WINDOW_MENU_PAIR + 2 * slot + axis as u32);
                assert_eq!(item.parent, sem1::WINDOW_MENU);
                assert_eq!(item.label, label);
                assert_eq!(item.description, Some(name));
                if height == 500 && axis == 1 {
                    assert!(!item.states.contains(States::ENABLED));
                }
            }
        }
        if height == 720 {
            assert!(rows[2].states.contains(States::ENABLED));
        }
        let sheets = rows[2].bounds;
        if height == 500 {
            menu_tap(&mut scene, &mut damage, press(Down));
            menu_tap(&mut scene, &mut damage, press(Enter));
            assert!(find(&nodes(&scene), sem1::WINDOW_MENU_PAIR + 3).is_some());
            assert_eq!(scene.take_size_request(|_| true), None);
        }
        let mut escape = press(Escape);
        for action in [KeyAction::Press, KeyAction::Repeat, KeyAction::Release] {
            escape.action = action;
            assert!(scene.palette_key(escape, &mut damage).unwrap());
        }
        assert!(find(&nodes(&scene), sem1::WINDOW_MENU_CHOOSE)
            .unwrap()
            .states
            .contains(States::FOCUSED));
        for b in [button, sheets] {
            for down in [true, false] {
                scene
                    .mouse_with_damage(
                        b.x + b.width / 2,
                        b.y + b.height / 2,
                        down,
                        down,
                        &mut damage,
                    )
                    .unwrap();
            }
            if height == 500 {
                scene.retire_leaf(3, &mut damage).unwrap();
                assert!(!scene.window_menu_is_open());
                assert_eq!(scene.take_size_request(|_| true), None);
                break;
            }
        }
        if height == 720 {
            assert!(!scene.window_menu_is_open());
            assert_eq!(scene.coming_body(3).x, 640 + 4);
            assert_eq!(scene.coming_body(1), scene.windows[1].body);
            assert_eq!(scene.focused, 0);
        }
    }
}

#[test]
fn paired_window_menu_keeps_action_ids_and_swaps_at_the_announced_bounds() {
    use nieuw_os_graphics::text::labels::UI;
    use nieuw_os_surface_protocol::RESIZE_EPOCH;
    use PhysicalKey::{Down, Enter, Space};
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    let mut damage = Damage::new(1280, 720).unwrap();
    scene.select(0).unwrap();
    let mut menu = press(Space);
    menu.modifiers.left_alt = true;
    menu_tap(&mut scene, &mut damage, menu);
    assert!(find(&nodes(&scene), sem1::WINDOW_MENU_SWAP).is_none());
    for key in [Down, Down, Enter] {
        menu_tap(&mut scene, &mut damage, press(key));
    }
    // Acknowledge both new surfaces. This test observes menu semantics only.
    for _ in 0..2 {
        let index = usize::from(scene.take_size_request(|_| true).unwrap()[1]);
        let epoch = scene.windows[index].geometry.epoch + RESIZE_EPOCH;
        scene.bind_size(index, epoch).unwrap();
        scene.finish_size(index, &mut damage);
    }
    let before = [0, 1].map(|i| scene.frame(i));
    menu_tap(&mut scene, &mut damage, menu);
    let tree = nodes(&scene);
    let swap = find(&tree, sem1::WINDOW_MENU_SWAP).unwrap();
    assert_eq!(swap.label, UI.windows_swap());
    assert_eq!(swap.role, Role::MenuItem);
    assert_eq!(swap.parent, sem1::WINDOW_MENU);
    assert!(swap.states.contains(States::ENABLED));
    let focus = find(&tree, sem1::WINDOW_MENU_ITEM + 3).unwrap();
    let close = find(&tree, sem1::WINDOW_MENU_ITEM + 4).unwrap();
    assert_eq!(focus.label, UI.focus_window());
    assert_eq!(close.label, UI.close_window());
    let b = swap.bounds;
    assert!(b.y < focus.bounds.y && focus.bounds.y < close.bounds.y);
    for down in [true, false] {
        scene
            .mouse_with_damage(
                b.x + b.width / 2,
                b.y + b.height / 2,
                down,
                down,
                &mut damage,
            )
            .unwrap();
    }
    assert!(!scene.window_menu_is_open());
    assert_eq!([1, 0].map(|i| scene.frame(i)), before);
    assert_eq!(scene.focused, 0);
}

#[test]
fn a_lock_never_exposes_a_stale_window_menu() {
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    let mut damage = Damage::new(1280, 720).unwrap();
    let mut space = press(PhysicalKey::Space);
    space.modifiers.left_alt = true;
    scene.palette_key(space, &mut damage).unwrap();
    assert!(scene.window_menu_is_open());
    scene.shell.lock();
    assert_eq!(
        scene.sem1_encode(&mut [0; MAX_SNAPSHOT_BYTES]),
        Err(Error::Unsupported)
    );
}

#[test]
fn the_window_chooser_exposes_only_visible_cards_after_the_preview_delay() {
    use nieuw_os_graphics::text::labels::UI;
    for (w, h, s) in SIZES {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        let mut damage = Damage::new(w, h).unwrap();
        scene.select(0).unwrap();
        scene.minimize(1, &mut damage).unwrap();
        scene
            .lock_if_idle(
                100,
                &mut damage,
                [&mut None, &mut None],
                &mut [],
                &mut Default::default(),
            )
            .unwrap();
        let mut tab = press(PhysicalKey::Tab);
        tab.modifiers.left_alt = true;
        assert!(scene.switcher_key(tab, &mut damage).unwrap());
        let mut out = [Node::default(); MAX_SHELL_NODES];
        assert_eq!(scene.sem1_nodes(&mut out), Err(Error::Unsupported));
        scene.appear(120, &mut damage);
        round_trip(&scene);
        let tree = nodes(&scene);
        let dialog = find(&tree, sem1::SWITCHER).unwrap();
        assert_eq!(dialog.label, UI.switch_window());
        assert_eq!(dialog.description, Some(UI.switch_hint()));
        assert!(find(&tree, sem1::CLOSE_SWITCHER).is_none());
        assert!(find(&tree, sem1::DOCK).is_none());
        assert!(find(&tree, sem1::FRAME).is_none());
        let card = find(&tree, sem1::SWITCHER_CARD + 1).unwrap();
        assert_eq!(card.parent, dialog.id);
        assert_eq!(card.label, UI.calculator());
        assert_eq!(card.description, Some(UI.minimized()));
        assert_eq!(card.value, None);
        assert!(card.states.contains(States::FOCUSED));
        assert!(card.states.contains(States::SELECTED));
        assert_eq!(scene.focused, 0);
        let x = card.bounds.x + card.bounds.width / 2;
        let y = card.bounds.y + card.bounds.height / 2;
        for down in [true, false] {
            scene
                .mouse_with_damage(x, y, down, down, &mut damage)
                .unwrap();
        }
        assert_eq!(scene.focused, 1);
        assert!(scene.visible(1));
        assert!(find(&nodes(&scene), sem1::SWITCHER).is_none());
    }
}

fn assert_overview_close(tree: &[Node<'_>]) {
    let close = find(tree, sem1::CLOSE_SWITCHER).unwrap();
    assert_eq!(close.parent, sem1::SWITCHER);
    assert_eq!(close.role, Role::Button);
    assert_eq!(close.label, nieuw_os_graphics::text::labels::UI.close());
    assert!(close.states.contains(States::ENABLED));
}

#[test]
fn overview_distinguishes_minimized_windows_without_disclosing_app_data() {
    use nieuw_os_graphics::text::labels::UI;
    for (w, h, s) in SIZES {
        for (minimized, expected) in [(false, UI.switch_open()), (true, UI.minimized())] {
            let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
            let mut damage = Damage::new(w, h).unwrap();
            scene.select(0).unwrap();
            if minimized {
                scene.minimize(1, &mut damage).unwrap();
            }
            scene.shell.open(Page::Desktop);
            let mut tab = press(PhysicalKey::Tab);
            tab.modifiers.left_super = true;
            assert!(scene.switcher_key(tab, &mut damage).unwrap());
            let tree = nodes(&scene);
            let selected = find(&tree, sem1::SWITCHER_CARD).unwrap();
            assert_eq!(selected.description, Some(UI.switch_selected()));
            assert!(selected.states.contains(States::SELECTED));
            let card = find(&tree, sem1::SWITCHER_CARD + 1).unwrap();
            assert_eq!(card.description, Some(expected));
            assert_eq!(card.value, None);
            assert!(!card.states.contains(States::SELECTED));
        }
    }
}

#[test]
fn open_windows_keeps_slot_ids_for_stopped_apps_and_never_crosses_lock() {
    use nieuw_os_graphics::text::labels::UI;
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    let mut damage = Damage::new(1280, 720).unwrap();
    scene.close_leaf(0, &mut damage).unwrap();
    scene.retire_leaf(1, &mut damage).unwrap();
    scene.shell.open(Page::Desktop);
    let mut tab = press(PhysicalKey::Tab);
    tab.modifiers.left_super = true;
    assert!(scene.switcher_key(tab, &mut damage).unwrap());
    round_trip(&scene);
    let tree = nodes(&scene);
    let dialog = find(&tree, sem1::SWITCHER).unwrap();
    assert_eq!(dialog.label, UI.resume_work());
    assert_eq!(dialog.description, Some(UI.windows_hint()));
    assert_overview_close(&tree);
    assert!(find(&tree, sem1::SWITCHER_CARD).is_none());
    let card = find(&tree, sem1::SWITCHER_CARD + 1).unwrap();
    assert_eq!(card.description, Some(UI.switch_unavailable()));
    assert!(card.states.contains(States::FOCUSED));
    assert!(find(&tree, sem1::OPEN_AGAIN + 1).is_none());
    scene.shell.lock();
    assert_eq!(
        scene.sem1_encode(&mut [0; MAX_SNAPSHOT_BYTES]),
        Err(Error::Unsupported)
    );
}

#[test]
fn the_empty_chooser_keeps_focus_without_offering_closed_windows() {
    let mut scene = Scene::new(800, 500, 1, [1, 2]).unwrap();
    let mut damage = Damage::new(800, 500).unwrap();
    for index in 0..2 {
        scene.close_leaf(index, &mut damage).unwrap();
    }
    scene.shell.open(Page::Desktop);
    let mut tab = press(PhysicalKey::Tab);
    tab.modifiers.left_super = true;
    assert!(scene.switcher_key(tab, &mut damage).unwrap());
    round_trip(&scene);
    let tree = nodes(&scene);
    let dialog = find(&tree, sem1::SWITCHER).unwrap();
    assert!(dialog.states.contains(States::FOCUSED));
    assert_eq!(
        dialog.description,
        Some(nieuw_os_graphics::text::labels::UI.no_windows())
    );
    assert_overview_close(&tree);
    assert_eq!(tree.iter().filter(|n| n.parent == dialog.id).count(), 1);
}
