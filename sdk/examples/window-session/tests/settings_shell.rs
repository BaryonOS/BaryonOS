//! Settings through the real Shell routes. Host raster/input/SEM1 evidence;
//! native execution and persistence acceptance are separate release checks.
use nieuw_os_graphics::text::labels::UI;
use nieuw_os_graphics::{Canvas, Rect};
use nieuw_os_window_session::{
    apps::{window_slot, APP_SLOTS, MAX_APPS},
    scene::{sem1::MAX_SHELL_NODES, Scene},
    settings::{colors, Theme},
    shell::{Command, Control, Field, Page, Shell},
};
use ui_core::{
    semantics::{Live, Node, Role, States},
    KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey,
};

fn expected(en: &'static str, nl: &'static str) -> &'static str {
    match UI.language_tag() {
        "en" => en,
        "nl" => nl,
        tag => panic!("missing settings labels for {tag}"),
    }
}

type Display = (u32, u32, u32);
const DISPLAYS: [Display; 5] = [
    (800, 500, 1),
    (1280, 720, 1),
    (1920, 1080, 1),
    (1600, 1000, 2),
    (1920, 1080, 2),
];
fn event(key: PhysicalKey, action: KeyAction, shift: bool) -> KeyboardEvent {
    KeyboardEvent {
        key,
        action,
        modifiers: KeyboardModifiers {
            left_shift: shift,
            ..Default::default()
        },
    }
}
fn key(shell: &mut Shell, d: Display, key: PhysicalKey) -> Command {
    shell
        .key(event(key, KeyAction::Press, false), d.0, d.1, d.2)
        .command
}
fn enter(d: Display) -> Shell {
    let mut shell = Shell::new(false);
    for k in [
        PhysicalKey::F3,
        PhysicalKey::I,
        PhysicalKey::N,
        PhysicalKey::S,
        PhysicalKey::Enter,
    ] {
        key(&mut shell, d, k);
    }
    assert_eq!(shell.page(), Page::Settings);
    shell
}
fn controls(shell: &Shell, d: Display) -> Vec<Control<'_>> {
    shell
        .controls(d.0, d.1, d.2)
        .into_iter()
        .flatten()
        .collect()
}
fn by_label<'a>(shell: &'a Shell, d: Display, label: &str) -> Control<'a> {
    controls(shell, d)
        .into_iter()
        .find(|c| c.label == label)
        .unwrap_or_else(|| panic!("missing {label}"))
}
fn focus(shell: &mut Shell, d: Display, label: &str) {
    let wanted = controls(shell, d)
        .iter()
        .position(|c| c.label == label)
        .unwrap();
    for _ in 0..32 {
        if shell.focus() == wanted {
            return;
        }
        key(shell, d, PhysicalKey::Tab);
    }
    panic!("focus did not reach {label}");
}
fn click(shell: &mut Shell, d: Display, label: &str) -> Command {
    let b = by_label(shell, d, label).bounds;
    let p = (
        (b.x + b.width as i32 / 2) as u32,
        (b.y + b.height as i32 / 2) as u32,
    );
    assert_eq!(
        shell.mouse(p, true, true, d.0, d.1, d.2).command,
        Command::None
    );
    shell.mouse(p, false, false, d.0, d.1, d.2).command
}
fn render(shell: &Shell, d: Display) -> Vec<u32> {
    let mut pixels = vec![0; (d.0 * d.1) as usize];
    let mut c = Canvas::new(Rect::new(0, 0, d.0, d.1), &mut pixels).unwrap();
    shell.render(&mut c, d.0, d.1, d.2, 0);
    pixels
}

#[test]
fn real_search_and_dock_routes_draw_the_settings_surface_at_100_and_200_percent() {
    for d in DISPLAYS {
        let shell = enter(d);
        assert_eq!(
            shell.heading(),
            expected("Privacy and security", "Privacy en beveiliging")
        );
        assert_eq!(shell.field(0), Some(Field::Text("")));
        let panel = shell.panel(d.0, d.1, d.2);
        assert!(panel.y >= (44 * d.2) as i32);
        assert!(panel.x as u32 + panel.width <= d.0);
        assert!(panel.y as u32 + panel.height <= d.1);
        let pixels = render(&shell, d);
        let x = panel.x as u32 + panel.width - 4 * d.2;
        let y = panel.y as u32 + 300 * d.2;
        assert_eq!(pixels[(y * d.0 + x) as usize], colors(Theme::Dark).pane);
        let mut dock = Shell::new(false);
        let settings = nieuw_os_window_session::orbit::Orbit::new(d.0, d.1, d.2).settings;
        dock.mouse(
            (settings.x as u32 + 24 * d.2, settings.y as u32 + 24 * d.2),
            true,
            true,
            d.0,
            d.1,
            d.2,
        );
        assert_eq!(dock.page(), Page::Settings);
        assert_eq!(dock.heading(), shell.heading());
    }
}

#[test]
fn every_category_and_runtime_app_control_fits_without_hidden_hit_targets() {
    for d in DISPLAYS {
        let mut shell = enter(d);
        assert!(shell.configure_apps(APP_SLOTS.len().min(MAX_APPS)));
        for category in
            nieuw_os_window_session::settings::categories(&nieuw_os_graphics::text::labels::UI)
        {
            click(&mut shell, d, category.0);
            let list = controls(&shell, d);
            assert!(list.len() <= 32);
            for (i, c) in list.iter().enumerate() {
                assert!(c.bounds.x >= 0 && c.bounds.y >= 0, "{}", c.label);
                assert!(
                    c.bounds.x as u32 + c.bounds.width <= d.0,
                    "{} {d:?}",
                    c.label
                );
                assert!(
                    c.bounds.y as u32 + c.bounds.height <= d.1,
                    "{} {d:?}",
                    c.label
                );
                assert!(c.bounds.height >= 24 * d.2, "{} {d:?}", c.label);
                assert!(
                    list[..i]
                        .iter()
                        .all(|other| !c.bounds.intersects(other.bounds)),
                    "{} {d:?}",
                    c.label
                );
            }
        }
        shell.open(Page::Launcher);
        for c in controls(&shell, d) {
            assert!(c.bounds.height >= 24 * d.2);
            assert!(
                c.bounds.y as u32 + c.bounds.height <= d.1,
                "{} {d:?}",
                c.label
            );
        }
    }
}

#[test]
fn accessibility_actions_are_searchable_in_both_languages() {
    use PhysicalKey::*;
    let d = DISPLAYS[1];
    for keys in [
        &[M, O, T, I, O, N][..],
        &[B, E, W, E, G, I, N, G],
        &[P, O, I, N, T, E, R],
        &[M, O, U, S, E],
        &[M, U, I, S, K, N, O, P],
        &[A, A, N, W, I, J, Z, E, R],
        &[C, O, N, T, R, A, S, T],
        &[D, A, R, K],
        &[D, O, N, K, E, R],
        &[L, I, G, H, T],
        &[L, I, C, H, T],
    ] {
        let mut shell = enter(d);
        let id = shell.control_id(9);
        for &k in keys {
            key(&mut shell, d, k);
        }
        let results = controls(&shell, d);
        // "mouse" also finds Time and language, after this page.
        let rows = 3 + usize::from(shell.query() == "mouse");
        assert_eq!(results.len(), rows, "search, categories, back: {keys:?}");
        assert_eq!(
            results[1].label,
            expected("Accessibility", "Toegankelijkheid")
        );
        assert_eq!(shell.control_id(1), id);
        let uppercase = shell.query().to_ascii_uppercase();
        assert_eq!(shell.settings().first_match(&uppercase), Some(8));
        key(&mut shell, d, Enter);
        assert_eq!(shell.settings().category(), 8);
        assert_eq!(shell.query(), "");
        assert_eq!(shell.settings().theme(), Theme::Dark);
        by_label(
            &shell,
            d,
            expected("Pointer size · Standard", "Aanwijzergrootte · Standaard"),
        );
        focus(&mut shell, d, expected("Theme · Dark", "Thema · Donker"));
        key(&mut shell, d, Enter);
        assert_eq!(shell.settings().theme(), Theme::Light);
        shell.key(event(Enter, KeyAction::Repeat, false), d.0, d.1, d.2);
        assert_eq!(shell.settings().theme(), Theme::Light);
    }
}

#[test]
fn settings_search_reaches_actual_theme_changes_and_keeps_stable_semantic_ids() {
    for d in DISPLAYS {
        let mut shell = enter(d);
        assert_eq!(
            controls(&shell, d)[2].label,
            expected("Display", "Weergave")
        );
        let before = shell.control_id(2);
        assert_eq!(before, 84); // Display keeps its SEM1 identity across the layout change.
        for k in [
            PhysicalKey::W,
            PhysicalKey::E,
            PhysicalKey::E,
            PhysicalKey::R,
        ] {
            key(&mut shell, d, k);
        }
        assert_eq!(shell.field(0), Some(Field::Text("weer")));
        assert_eq!(
            controls(&shell, d)[1].label,
            expected("Display", "Weergave")
        );
        assert_eq!(shell.control_id(1), before);
        key(&mut shell, d, PhysicalKey::Enter);
        assert_eq!(shell.heading(), expected("Display", "Weergave"));
        assert_eq!(shell.query(), "");
        assert_eq!(shell.control_id(shell.focus()), before);
        focus(&mut shell, d, expected("Theme · Dark", "Thema · Donker"));
        let dark = render(&shell, d);
        key(&mut shell, d, PhysicalKey::Enter);
        assert_eq!(shell.settings().theme(), Theme::Light);
        assert!(shell
            .notice()
            .contains(expected("for this session", "voor deze sessie")));
        let light = render(&shell, d);
        assert_ne!(dark, light);
        shell.key(
            event(PhysicalKey::Enter, KeyAction::Repeat, false),
            d.0,
            d.1,
            d.2,
        );
        assert_eq!(
            shell.settings().theme(),
            Theme::Light,
            "repeat must not cycle again"
        );
        key(&mut shell, d, PhysicalKey::Space);
        assert_eq!(shell.settings().theme(), Theme::Contrast);
        assert_ne!(light, render(&shell, d));
        key(&mut shell, d, PhysicalKey::Escape);
        assert_eq!(shell.page(), Page::Desktop);
        shell.open(Page::Settings);
        assert_eq!(
            shell.settings().theme(),
            Theme::Contrast,
            "session state survives closing"
        );
        assert_eq!(
            Shell::new(false).settings().theme(),
            Theme::Dark,
            "no persistence was connected"
        );
    }
}

#[test]
fn pointer_activation_requires_matching_release_and_keyboard_focus_is_visible() {
    for d in DISPLAYS {
        let mut shell = enter(d);
        click(&mut shell, d, expected("Display", "Weergave"));
        let b = by_label(&shell, d, expected("Theme · Dark", "Thema · Donker")).bounds;
        let p = ((b.x + 10) as u32, (b.y + 10) as u32);
        shell.mouse(p, true, true, d.0, d.1, d.2);
        assert_eq!(shell.settings().theme(), Theme::Dark);
        assert!(!shell.settings().focus_visible());
        shell.mouse((1, 1), false, false, d.0, d.1, d.2);
        assert_eq!(shell.settings().theme(), Theme::Dark);
        shell.mouse(p, true, true, d.0, d.1, d.2);
        shell.cancel_pointer();
        shell.mouse(p, false, false, d.0, d.1, d.2);
        assert_eq!(shell.settings().theme(), Theme::Dark);
        click(&mut shell, d, expected("Theme · Dark", "Thema · Donker"));
        assert_eq!(shell.settings().theme(), Theme::Light);
        assert!(!shell.settings().focus_visible());
        let pointer = render(&shell, d);
        key(&mut shell, d, PhysicalKey::Tab);
        shell.key(
            event(PhysicalKey::Tab, KeyAction::Press, true),
            d.0,
            d.1,
            d.2,
        );
        assert!(shell.settings().focus_visible());
        assert_ne!(pointer, render(&shell, d), "keyboard ring must be visible");
    }
}

#[test]
fn escape_and_close_leave_settings() {
    for d in DISPLAYS {
        let mut shell = enter(d);
        assert!(shell.blocks_apps());
        assert_eq!(shell.held_secret_bytes(), 0);
        key(&mut shell, d, PhysicalKey::Escape);
        assert_eq!(shell.page(), Page::Desktop);
        assert!(shell.notice().is_empty());
        shell.open(Page::Settings);
        assert_eq!(
            click(&mut shell, d, expected("Close", "Sluiten")),
            Command::None
        );
        assert_eq!(shell.page(), Page::Desktop);
    }
}

#[test]
fn settings_uses_existing_session_and_app_commands_with_closed_and_inactive_guards() {
    let d = DISPLAYS[1];
    for (label, command) in [
        (expected("Shut down", "Afsluiten"), Command::Shutdown),
        (expected("Restart", "Opnieuw opstarten"), Command::Restart),
    ] {
        let mut shell = enter(d);
        click(&mut shell, d, expected("System", "Systeem"));
        assert_eq!(click(&mut shell, d, label), command);
    }
    let mut shell = enter(d);
    click(
        &mut shell,
        d,
        expected("Lock screen", "Scherm vergrendelen"),
    );
    assert_eq!(shell.page(), Page::Lock);
    shell.open(Page::Settings);
    click(&mut shell, d, expected("Users", "Gebruikers"));
    click(&mut shell, d, expected("Switch user", "Gebruiker wisselen"));
    assert_eq!(shell.page(), Page::Users);

    shell.open(Page::Settings);
    click(&mut shell, d, "Apps");
    assert_eq!(shell.active_count(), 2);
    for index in 2..APP_SLOTS.len() {
        let label = window_slot(index).unwrap().label();
        assert!(!controls(&shell, d).iter().any(|c| c.label == label));
    }
    shell.closed[1] = true;
    assert_eq!(
        click(&mut shell, d, expected("Calculator", "Rekenmachine")),
        Command::None
    );
    assert_eq!(
        shell.notice(),
        expected("This app is closed.", "Deze app is gesloten.")
    );
    assert!(shell.blocks_apps());
    shell.hidden[0] = true;
    assert_eq!(
        click(&mut shell, d, expected("Files", "Bestanden")),
        Command::Activate(0)
    );
    assert!(!shell.hidden[0]);
    assert_eq!(shell.page(), Page::Desktop);
    assert!(!shell.configure_apps(1));
    assert!(!shell.configure_apps(MAX_APPS + 1));
}

#[test]
fn tab_wraps_without_trap_and_no_match_search_retains_a_working_close_control() {
    let d = DISPLAYS[3];
    let mut shell = enter(d);
    let count = controls(&shell, d).len();
    for index in 1..=count {
        key(&mut shell, d, PhysicalKey::Tab);
        assert_eq!(shell.focus(), index % count);
    }
    shell.key(
        event(PhysicalKey::Tab, KeyAction::Press, true),
        d.0,
        d.1,
        d.2,
    );
    assert_eq!(
        controls(&shell, d)[shell.focus()].label,
        expected("Close", "Sluiten")
    );
    key(&mut shell, d, PhysicalKey::Tab);
    for _ in 0..64 {
        key(&mut shell, d, PhysicalKey::Z);
    }
    assert_eq!(shell.query().len(), 64);
    key(&mut shell, d, PhysicalKey::Z);
    assert_eq!(shell.query().len(), 64);
    key(&mut shell, d, PhysicalKey::Enter);
    assert_eq!(
        shell.notice(),
        expected("No settings found.", "Geen instellingen gevonden.")
    );
    assert_eq!(controls(&shell, d).len(), 2);
    key(&mut shell, d, PhysicalKey::Tab);
    key(&mut shell, d, PhysicalKey::Space);
    assert_eq!(shell.page(), Page::Desktop);
}

#[test]
fn timer_review_exposes_both_choices_and_defaults_to_keep_at_double_text_size() {
    use nieuw_os_settings_core::{Settings as Record, Theme as RecordTheme};
    use nieuw_os_settings_volume_example::{encode, proto};
    use PhysicalKey::*;
    let initial = Record::new(RecordTheme::Light, 200, false).unwrap();
    for d in DISPLAYS {
        let mut scene = Scene::new(d.0, d.1, d.2, [1, 2]).unwrap();
        scene.shell.connect_settings(77, 9, 300, 0);
        let frame = scene.shell.take_settings_request().unwrap();
        let mut get = proto::parse_request(&frame).unwrap();
        assert_eq!(get.op, proto::OP_GET);
        get.op |= proto::REPLY;
        get.value = encode(initial);
        assert!(scene.shell.settings_reply(77, 0, proto::TAG, &get.encode()));
        assert_eq!(scene.shell.text_percent(), 200);
        let timers = scene.shell.settings().timers;
        for k in [
            F3, S, C, R, E, E, N, Space, O, F, F, Space, A, F, T, E, R, Space, Digit5, Space, M, I,
            N, Enter,
        ] {
            key(&mut scene.shell, d, k);
        }
        assert_eq!(scene.shell.heading(), UI.blank_proposal());
        for focus in [1, 2] {
            if focus == 2 {
                key(&mut scene.shell, d, Tab);
            }
            assert_eq!(scene.shell.focus(), focus);
            let mut nodes = [Node::default(); MAX_SHELL_NODES];
            let count = scene.sem1_nodes(&mut nodes).unwrap();
            let rows = controls(&scene.shell, d);
            for (index, label) in [(1, UI.keep_blank_never()), (2, UI.apply_blank_5())] {
                let id = scene.shell.control_id(index);
                let node = nodes[..count]
                    .iter()
                    .find(|n| n.id == id)
                    .unwrap_or_else(|| panic!("missing {label} at {d:?}"));
                assert_eq!(node.role, Role::Button);
                assert_eq!(node.label, label);
                assert!(node.states.contains(States::ENABLED));
                assert_eq!(node.states.contains(States::FOCUSED), index == focus);
                assert_eq!(node.states.contains(States::SELECTED), index == focus);
                let b = node.bounds;
                assert!(
                    b.width > 0 && b.height > 0 && b.x + b.width <= d.0 && b.y + b.height <= d.1
                );
                assert_eq!(
                    Rect::new(b.x as i32, b.y as i32, b.width, b.height),
                    rows[index].bounds
                );
            }
            assert_eq!(scene.shell.settings().timers, timers);
            assert!(scene.shell.take_settings_request().is_none());
        }
        let mut chord = event(Enter, KeyAction::Press, false);
        chord.modifiers.left_control = true;
        scene.shell.key(chord, d.0, d.1, d.2);
        assert!(scene.shell.take_settings_request().is_none());
        assert_eq!(scene.shell.heading(), UI.blank_proposal());
        assert_eq!(scene.shell.focus(), 2);
        key(&mut scene.shell, d, Escape);
        assert_eq!(scene.shell.heading(), UI.search_actions());
        assert_eq!(scene.shell.settings().timers, timers);
        assert!(scene.shell.take_settings_request().is_none());
    }
}

#[test]
fn actual_scene_semantics_describe_settings_search_focus_and_notices_without_id_collisions() {
    for d in DISPLAYS {
        let mut scene = Scene::new(d.0, d.1, d.2, [1, 2]).unwrap();
        scene.shell = enter(d);
        click(&mut scene.shell, d, UI.display());
        focus(&mut scene.shell, d, UI.dark());
        key(&mut scene.shell, d, PhysicalKey::Enter);
        let mut nodes = [Node::default(); MAX_SHELL_NODES];
        let count = scene.sem1_nodes(&mut nodes).unwrap();
        let nodes = &nodes[..count];
        let search = nodes.iter().find(|n| n.id == 80).unwrap();
        assert_eq!(search.role, Role::TextField);
        assert_eq!(
            search.label,
            expected("Search settings", "Zoek in Instellingen")
        );
        assert_eq!(search.value, Some(""));
        let focused = nodes
            .iter()
            .find(|n| n.states.contains(States::FOCUSED))
            .unwrap();
        assert_eq!(focused.label, UI.light());
        let notice = nodes.iter().find(|n| n.role == Role::Status).unwrap();
        assert!(!notice.label.is_empty());
        assert_eq!(notice.label, scene.shell.notice());
        assert_eq!(notice.live, Live::Polite);
        for (i, n) in nodes.iter().enumerate() {
            assert!(nodes[..i].iter().all(|p| p.id != n.id));
        }
    }
}

#[test]
fn network_observations_update_the_real_header_and_settings_without_internet_claims() {
    use nieuw_os_graphics::{Font, Size, Weight};
    use nieuw_os_window_session::network::{NetworkStatus, State};
    let without = |state| NetworkStatus {
        state,
        ..Default::default()
    };
    for d in DISPLAYS {
        let mut shell = enter(d);
        assert_eq!(shell.network_status(), NetworkStatus::default());
        assert!(!shell.set_network_status(NetworkStatus::default()));
        click(&mut shell, d, UI.display());
        click(&mut shell, d, UI.dark());
        let notice = shell.notice().to_string();
        assert!(!notice.is_empty());
        assert!(shell.set_network_status(without(State::NoCable)));
        assert_eq!(
            shell.notice(),
            notice,
            "a network refresh must not erase a notice"
        );
        click(
            &mut shell,
            d,
            expected("Network and internet", "Netwerk en internet"),
        );
        assert_eq!(shell.detail(), UI.network_no_cable());
        let no_network = render(&shell, d);
        let obtaining = without(State::Waiting);
        let focus = shell.focus();
        assert!(shell.set_network_status(obtaining));
        assert_eq!(shell.focus(), focus);
        assert_eq!(
            shell.detail(),
            expected("Getting an address", "Adres verkrijgen")
        );
        let connected = NetworkStatus {
            ipv4: u32::from_be_bytes([10, 0, 2, 15]),
            gateway: u32::from_be_bytes([10, 0, 2, 2]),
            prefix: 24,
            minutes: 90,
            ..without(State::Connected)
        };
        assert!(shell.set_network_status(connected));
        assert!(!shell.set_network_status(connected));
        assert_eq!(shell.network_status(), connected);
        assert!(shell.detail().contains("IPv4 10.0.2.15/24"));
        assert!(shell.detail().contains("Gateway 10.0.2.2"));
        assert!(shell.detail().contains(expected(
            "Internet access has not been verified.",
            "Internettoegang is niet vastgesteld."
        )));
        let online = render(&shell, d);
        assert_ne!(no_network, online);
        let later = NetworkStatus {
            minutes: 89,
            ..connected
        };
        assert!(shell.set_network_status(later));
        assert!(shell.detail().contains(" 1 h 29 min"));
        assert_ne!(online, render(&shell, d));
        assert!(shell.set_network_status(without(State::NoCable)));
        assert_eq!(shell.detail(), UI.network_no_cable());
        assert_eq!(shell.network_status().ipv4, 0);
        assert_eq!(no_network, render(&shell, d));
        assert!(shell.set_network_status(obtaining));
        assert_eq!(
            shell.detail(),
            expected("Getting an address", "Adres verkrijgen")
        );
        assert!(shell.set_network_status(connected));
        let small = Font::new(Size::Small, Weight::Regular, d.2 == 2);
        for status in [
            NetworkStatus::default(),
            obtaining,
            connected,
            without(State::NoCable),
        ] {
            assert!(
                small.measure(status.label()) <= 180 * d.2,
                "status overlaps the clock"
            );
        }
        let mut scene = Scene::new(d.0, d.1, d.2, [1, 2]).unwrap();
        scene.shell = shell;
        let mut nodes = [Node::default(); MAX_SHELL_NODES];
        let count = scene.sem1_nodes(&mut nodes).unwrap();
        let panel = nodes[..count]
            .iter()
            .find(|n| n.role == Role::Dialog)
            .unwrap();
        assert_eq!(panel.description, Some(scene.shell.detail()));
        // On another page the time that is left changes nothing on the screen.
        click(
            &mut scene.shell,
            d,
            expected("Accessibility", "Toegankelijkheid"),
        );
        assert!(!scene.shell.set_network_status(later));
        assert_eq!(scene.shell.network_status(), later);
    }
}

#[test]
fn keyboard_can_recover_the_primary_button_with_stable_semantics() {
    for d in DISPLAYS {
        let mut scene = Scene::new(d.0, d.1, d.2, [1, 2]).unwrap();
        scene.shell = enter(d);
        focus(
            &mut scene.shell,
            d,
            expected("Accessibility", "Toegankelijkheid"),
        );
        key(&mut scene.shell, d, PhysicalKey::Enter);
        let left = expected("Primary mouse button · Left", "Primaire muisknop · Links");
        let right = expected("Primary mouse button · Right", "Primaire muisknop · Rechts");
        focus(&mut scene.shell, d, left);
        let id = scene.shell.control_id(scene.shell.focus());
        for (button, label) in [(PhysicalKey::Enter, right), (PhysicalKey::Space, left)] {
            key(&mut scene.shell, d, button);
            let mut nodes = [Node::default(); MAX_SHELL_NODES];
            let count = scene.sem1_nodes(&mut nodes).unwrap();
            let node = nodes[..count]
                .iter()
                .find(|n| n.states.contains(States::FOCUSED))
                .unwrap();
            assert_eq!((node.id, node.label), (id, label));
            assert_eq!(scene.shell.settings().input.right_primary, label == right);
        }
    }
}

#[test]
fn keyboard_reaches_every_timer_choice_with_stable_semantics() {
    let blank = [
        expected("Blank screen · Never", "Zwart scherm · Nooit"),
        expected(
            "Blank screen · After 1 minute",
            "Zwart scherm · Na 1 minuut",
        ),
        expected(
            "Blank screen · After 5 minutes",
            "Zwart scherm · Na 5 minuten",
        ),
        expected(
            "Blank screen · After 15 minutes",
            "Zwart scherm · Na 15 minuten",
        ),
        expected(
            "Blank screen · After 60 minutes",
            "Zwart scherm · Na 60 minuten",
        ),
    ];
    let lock = [
        expected(
            "Automatic lock · After 5 minutes",
            "Automatisch vergrendelen · Na 5 minuten",
        ),
        expected(
            "Automatic lock · After 15 minutes",
            "Automatisch vergrendelen · Na 15 minuten",
        ),
        expected(
            "Automatic lock · After 60 minutes",
            "Automatisch vergrendelen · Na 60 minuten",
        ),
        expected(
            "Automatic lock · After 1 minute",
            "Automatisch vergrendelen · Na 1 minuut",
        ),
    ];
    for d in DISPLAYS {
        let mut scene = Scene::new(d.0, d.1, d.2, [1, 2]).unwrap();
        scene.shell = enter(d);
        focus(&mut scene.shell, d, expected("Display", "Weergave"));
        key(&mut scene.shell, d, PhysicalKey::Enter);
        for choices in [&blank[..], &lock[..]] {
            focus(&mut scene.shell, d, choices[0]);
            let id = scene.shell.control_id(scene.shell.focus());
            for label in choices.iter().cycle().skip(1).take(choices.len()) {
                key(&mut scene.shell, d, PhysicalKey::Enter);
                let mut nodes = [Node::default(); MAX_SHELL_NODES];
                let count = scene.sem1_nodes(&mut nodes).unwrap();
                let node = nodes[..count]
                    .iter()
                    .find(|n| n.states.contains(States::FOCUSED))
                    .unwrap();
                assert_eq!((node.id, node.label), (id, *label));
            }
        }
    }
}

#[test]
fn both_languages_find_the_timers_under_display() {
    for query in ["blank", "zwart scherm", "automatic lock", "vergrendelen"] {
        assert_eq!(
            nieuw_os_window_session::settings::Settings::new().first_match(query),
            Some(3),
            "{query}"
        );
    }
}

fn category_rows(query: &str) -> Vec<usize> {
    use nieuw_os_window_session::settings::{PointerSize, Settings, Target, View};
    let view = View {
        query,
        focus: 0,
        reduced_motion: false,
        pointer: (PointerSize::Standard, false),
        app_count: 2,
        network_detail: "",
        persistent: true,
        kept: UI.saved(),
    };
    let settings = Settings::new();
    let entries = settings.controls(Rect::new(0, 0, 960, 690), 1, view);
    let rows: Vec<_> = entries
        .iter()
        .flatten()
        .filter_map(|entry| match entry.target {
            Target::Category(index) => Some(index),
            Target::About => Some(11),
            _ => None,
        })
        .collect();
    assert_eq!(Settings::new().first_match(query), rows.first().copied());
    rows
}

#[test]
fn every_synonym_is_unique_and_reaches_its_page_once() {
    use nieuw_os_window_session::settings::SYNONYMS;
    let mut seen = Vec::new();
    for (page, words) in SYNONYMS {
        for word in words.split(',') {
            assert!(word.len() >= 2 && !seen.contains(&(page, word)), "{word}");
            // Only what the keyboard can type in the search field.
            let typed = |b: u8| b.is_ascii_lowercase() || b == b' ';
            assert!(word.bytes().all(typed) && word == word.trim(), "{word}");
            seen.push((page, word));
            for query in [word.into(), word.to_ascii_uppercase()] {
                let rows = category_rows(&query);
                assert_eq!(rows.iter().filter(|&&r| r == page).count(), 1, "{query}");
            }
        }
    }
}

#[test]
fn synonyms_open_the_named_page_in_both_languages() {
    use nieuw_os_window_session::settings::{categories, SYNONYMS};
    let categories = categories(&nieuw_os_graphics::text::labels::UI);
    let pages = [
        (expected("System", "Systeem"), ["restart", "afsluiten"]),
        (expected("Devices", "Apparaten"), ["usb", "USB"]),
        (
            expected("Network and internet", "Netwerk en internet"),
            ["ethernet", "verbindingen"],
        ),
        (expected("Display", "Weergave"), ["monitor", "beeldscherm"]),
        ("Apps", ["programs", "programmas"]),
        (expected("Users", "Gebruikers"), ["accounts", "wisselen"]),
        (
            expected("Time and language", "Tijd en taal"),
            ["keyboard", "toetsenbord"],
        ),
        (
            expected("Accessibility", "Toegankelijkheid"),
            ["lefthanded", "uiterlijk"],
        ),
        (
            expected("Privacy and security", "Privacy en beveiliging"),
            ["safety", "veiligheid"],
        ),
        (
            expected("About Baryon OS", "Over Baryon OS"),
            ["information", "informatie"],
        ),
    ];
    assert_eq!(pages.len(), SYNONYMS.len());
    for (name, words) in pages {
        for word in words {
            let rows = category_rows(word);
            assert_eq!(rows.len(), 1, "{word}");
            let label = categories
                .get(rows[0])
                .map_or(expected("About Baryon OS", "Over Baryon OS"), |c| c.0);
            assert_eq!(label, name, "{word}");
        }
    }
}

#[test]
fn synonyms_match_from_the_start_after_names_and_once_per_page() {
    for (query, rows) in [
        ("mo", &[8, 3, 7][..]), // "Motion" by name, then "monitor" and "mouse"
        ("mouse", &[8, 7]),     // "Primary mouse button" by name first
        ("eth", &[2]),
        ("ther", &[]),         // Inside "ethernet"
        ("ethernets", &[]),    // Longer than the synonym
        ("wifi", &[]),         // No driver
        ("dark", &[8]),        // The action name and "dark mode"
        ("donker", &[8]),      // The action name and "donkere modus"
        ("app", &[1, 4, 8]),   // "Apparaten", "Apps", then "appearance"
        ("th", &[8]),          // "theme" and "thema" give one row
        ("pr", &[9, 8, 4, 5]), // Names "Privacy" and "Primary", then synonyms
    ] {
        assert_eq!(category_rows(query), rows, "{query}");
    }
    assert_eq!(category_rows("w"), [2, 3, 8]); // Names only, no synonym
    assert_eq!(category_rows(""), [0, 3, 1, 2, 6, 4, 5, 9, 8, 7, 10, 11]);
}

#[test]
fn a_word_without_a_setting_gives_no_page_and_enter_opens_nothing() {
    use PhysicalKey::*;
    let d = DISPLAYS[1];
    for keys in [&[V, O, L, U, M, E][..], &[G, E, L, U, I, D]] {
        let mut shell = enter(d);
        let category = shell.settings().category();
        for &k in keys {
            key(&mut shell, d, k);
        }
        assert_eq!(category_rows(shell.query()), []);
        assert_eq!(controls(&shell, d).len(), 2, "search and close only");
        assert_eq!(key(&mut shell, d, Enter), Command::None);
        assert_eq!(shell.page(), Page::Settings);
        assert_eq!(shell.settings().category(), category);
        assert_eq!(
            shell.notice(),
            expected("No settings found.", "Geen instellingen gevonden.")
        );
    }
}

#[test]
fn a_synonym_opens_its_page_from_settings_and_from_global_search() {
    use PhysicalKey::*;
    let d = DISPLAYS[1];
    for global in [false, true] {
        let mut shell = enter(d);
        if global {
            shell.open(Page::Search);
        }
        for k in [E, T, H, E, Enter] {
            key(&mut shell, d, k);
        }
        assert_eq!(shell.page(), Page::Settings);
        assert_eq!(shell.settings().category(), 2);
        assert_eq!(shell.query(), "");
    }
}

#[test]
fn both_search_fields_ignore_shortcut_letters_between_plain_keys() {
    use PhysicalKey::*;
    let d = DISPLAYS[1];
    for page in [Page::Settings, Page::Search] {
        let mut shell = enter(d);
        if page == Page::Search {
            shell.open(page);
        }
        key(&mut shell, d, Z);
        let mut ctrl = event(V, KeyAction::Press, false);
        ctrl.modifiers.left_control = true;
        let mut alt = event(B, KeyAction::Press, false);
        alt.modifiers.left_alt = true;
        let mut meta = event(J, KeyAction::Press, false);
        meta.modifiers.left_super = true;
        for chord in [ctrl, alt, meta] {
            shell.key(chord, d.0, d.1, d.2);
            assert_eq!(shell.page(), page);
            assert_eq!(shell.query(), "z", "{page:?} {chord:?}");
        }
        key(&mut shell, d, O);
        assert_eq!(shell.query(), "zo");
    }
}

#[test]
fn both_search_fields_keep_long_queries_editable_at_either_edge() {
    use PhysicalKey::*;
    let d = DISPLAYS[0];
    for page in [Page::Settings, Page::Search] {
        let mut shell = enter(d);
        if page == Page::Search {
            shell.open(page);
        }
        let before = *shell.settings();
        for _ in 0..64 {
            key(&mut shell, d, W);
        }
        assert_eq!(shell.query(), "w".repeat(64));
        let end = render(&shell, d);
        key(&mut shell, d, Home);
        assert!(render(&shell, d) != end);
        for k in [Left, Backspace, Delete, A, End, Right, Delete, Backspace, B] {
            key(&mut shell, d, k);
        }
        assert_eq!(shell.query(), format!("a{}b", "w".repeat(62)));
        assert_eq!(shell.page(), page);
        assert_eq!(shell.focus(), 0);
        assert_eq!(shell.settings().region, before.region);
    }
}

#[test]
fn both_search_fields_insert_at_the_clicked_caret_position() {
    use PhysicalKey::*;
    for d in [DISPLAYS[1], DISPLAYS[3]] {
        for page in [Page::Settings, Page::Search] {
            let mut shell = enter(d);
            if page == Page::Search {
                shell.open(page);
            }
            let region = shell.settings().region;
            for k in [Z, N, E, Left] {
                key(&mut shell, d, k);
            }
            let field = controls(&shell, d)[0].bounds;
            let after_n = render(&shell, d);
            key(&mut shell, d, Left);
            let after_z = render(&shell, d);
            let at = after_z
                .iter()
                .zip(&after_n)
                .enumerate()
                .filter_map(|(i, (a, b))| {
                    let (x, y) = (i as u32 % d.0, i as u32 / d.0);
                    (a != b && field.contains(x as i32, y as i32)).then_some((x, y))
                })
                .min()
                .expect("the caret must move inside the search field");
            key(&mut shell, d, End);
            for down in [true, false] {
                assert_eq!(
                    shell.mouse(at, down, down, d.0, d.1, d.2).command,
                    Command::None
                );
            }
            assert_eq!(key(&mut shell, d, O), Command::None);
            assert_eq!(shell.query(), "zone", "{page:?} {d:?}");
            assert_eq!(shell.page(), page);
            assert_eq!(shell.focus(), 0);
            assert_eq!(shell.settings().region, region);
        }
    }
}

#[test]
fn settings_search_edits_at_the_visible_caret_without_changing_the_zone() {
    use PhysicalKey::*;
    let d = (1280, 720, 1);
    let mut shell = enter(d);
    let region = shell.settings().region;
    for k in [Z, N, E] {
        key(&mut shell, d, k);
    }
    let field = controls(&shell, d)[0].bounds;
    let end = render(&shell, d);
    key(&mut shell, d, Left);
    assert_eq!(shell.focus(), 0);
    assert_eq!(shell.field(0), Some(Field::Text("zne")));
    let left = render(&shell, d);
    assert!(end != left, "Left must move the visible caret");
    for (i, (a, b)) in end.iter().zip(&left).enumerate() {
        if a != b {
            let (x, y) = (i as u32 % d.0, i as u32 / d.0);
            assert!(field.contains(x as i32, y as i32), "{x}, {y}");
        }
    }
    key(&mut shell, d, Right);
    assert!(render(&shell, d) == end, "Right must restore the caret");
    for k in [Left, Left, O] {
        key(&mut shell, d, k);
    }
    assert_eq!(shell.query(), "zone");
    key(&mut shell, d, Right);
    key(&mut shell, d, Backspace);
    assert_eq!(shell.query(), "zoe");
    key(&mut shell, d, N);
    assert_eq!(shell.query(), "zone");
    assert_eq!(shell.focus(), 0);
    key(&mut shell, d, Enter);
    assert_eq!(shell.page(), Page::Settings);
    assert!(shell.query().is_empty());
    let focused = controls(&shell, d)[shell.focus()];
    assert_eq!(focused.label, UI.zone_utc());
    assert_ne!(focused.bounds.width, 0);
    assert_eq!(shell.settings().region, region);
}

#[test]
fn opening_a_setting_by_name_focuses_the_visible_row_without_applying_it() {
    use PhysicalKey::*;
    for query in [
        "time and language",
        "tijd en taal",
        "language",
        "taal",
        "time zone",
        "tijdzone",
        "zone",
    ] {
        assert_eq!(category_rows(query), [7], "{query}");
    }
    for d in DISPLAYS {
        for global in [false, true] {
            for (query, label) in [
                (
                    &[M, O, T, I, O, N][..],
                    expected("Reduce motion · On", "Beweging verminderen · Aan"),
                ),
                (
                    &[A, A, N, W, I, J, Z, E, R],
                    expected("Pointer size · Standard", "Aanwijzergrootte · Standaard"),
                ),
                (
                    &[B, L, A, N, K],
                    expected("Blank screen · Never", "Zwart scherm · Nooit"),
                ),
                (&[L, A, N, G, U, A, G, E], UI.language()),
                (&[T, A, A, L], UI.language()),
                (&[T, I, M, E, Space, Z, O, N, E], UI.zone_utc()),
                (&[T, I, J, D, Z, O, N, E], UI.zone_utc()),
                (&[Z, O, N, E], UI.zone_utc()),
                (&[L, I, G, H, T], expected("Theme · Dark", "Thema · Donker")),
            ] {
                let mut shell = enter(d);
                let before = *shell.settings();
                if global {
                    shell.open(Page::Search);
                }
                for &k in query {
                    key(&mut shell, d, k);
                }
                key(&mut shell, d, Enter);
                assert_eq!(shell.page(), Page::Settings, "{query:?} {global}");
                assert_eq!(shell.settings().timers, before.timers);
                assert_eq!(shell.settings().input, before.input);
                assert_eq!(shell.settings().region, before.region);
                assert_eq!(shell.settings().theme(), before.theme());
                assert!(shell.query().is_empty());
                let focused = controls(&shell, d)[shell.focus()];
                assert_eq!(focused.label, label, "{query:?} {global}");
                assert_ne!(focused.bounds.width, 0);
            }
        }
    }
}

#[test]
fn quick_controls_use_real_settings_and_forget_the_selection_at_lock() {
    fn choose(shell: &mut Shell, d: Display, label: &str) {
        focus(shell, d, label);
        assert!(by_label(shell, d, label).bounds.width > 0);
        assert_eq!(key(shell, d, PhysicalKey::Enter), Command::None);
    }
    for d in DISPLAYS {
        let mut shell = enter(d);
        choose(&mut shell, d, UI.system());
        choose(&mut shell, d, UI.quick_controls());
        let usual = shell.settings().pins().to_vec();
        choose(&mut shell, d, UI.edit_pins());
        choose(&mut shell, d, UI.dark());
        choose(&mut shell, d, UI.keep_pointer());
        choose(&mut shell, d, UI.dark());
        assert_eq!(shell.settings().theme(), Theme::Dark);
        choose(&mut shell, d, UI.finish_pins());
        let entries = controls(&shell, d);
        let at = |label| entries.iter().position(|c| c.label == label).unwrap();
        assert_eq!(at(UI.keep_pointer()) + 1, at(UI.dark()));
        choose(&mut shell, d, UI.dark());
        assert_eq!(shell.settings().theme(), Theme::Light);
        choose(&mut shell, d, UI.display());
        choose(&mut shell, d, UI.light());
        choose(&mut shell, d, UI.system());
        choose(&mut shell, d, UI.quick_controls());
        choose(&mut shell, d, UI.edit_pins());
        choose(&mut shell, d, UI.keep_pointer());
        choose(&mut shell, d, UI.finish_pins());
        assert!(!controls(&shell, d)
            .iter()
            .any(|c| c.label == UI.keep_pointer()));
        shell.lock();
        assert_eq!(shell.page(), Page::Lock);
        assert_eq!(shell.settings().pins(), usual);
    }
}

#[test]
fn pin_buttons_report_selection_and_share_the_text_size_control_at_two_hundred_percent() {
    for d in DISPLAYS {
        let mut scene = Scene::new(d.0, d.1, d.2, [1, 2]).unwrap();
        scene.shell = enter(d);
        let activate = |shell: &mut Shell, label| {
            focus(shell, d, label);
            assert!(by_label(shell, d, label).bounds.width > 0);
            assert_eq!(click(shell, d, label), Command::None);
        };
        activate(&mut scene.shell, UI.system());
        activate(&mut scene.shell, UI.quick_controls());
        activate(&mut scene.shell, UI.edit_pins());
        let identity = |shell: &Shell, label: &str| {
            shell.control_id(
                controls(shell, d)
                    .iter()
                    .position(|c| c.label == label)
                    .unwrap(),
            )
        };
        let pin = identity(&scene.shell, UI.text_size_100());
        for on in [true, false, true] {
            let mut nodes = [Node::default(); MAX_SHELL_NODES];
            let count = scene.sem1_nodes(&mut nodes).unwrap();
            let pressed = nodes[..count].iter().find(|n| n.id == pin).unwrap();
            assert_eq!(pressed.states.contains(States::PRESSED), on);
            activate(&mut scene.shell, UI.text_size_100());
        }
        activate(&mut scene.shell, UI.text_size_100());
        activate(&mut scene.shell, UI.finish_pins());
        for label in [UI.text_size_100(), UI.text_size_125(), UI.text_size_150()] {
            assert_ne!(identity(&scene.shell, label), pin);
            activate(&mut scene.shell, label);
        }
        assert_eq!(scene.shell.text_percent(), 200);
        let size = by_label(&scene.shell, d, UI.text_size_200());
        assert!(size.bounds.width > 0);
        let id = identity(&scene.shell, UI.text_size_200());
        activate(&mut scene.shell, UI.quick_controls());
        activate(&mut scene.shell, UI.display());
        assert_eq!(identity(&scene.shell, UI.text_size_200()), id);
        activate(&mut scene.shell, UI.text_size_200());
        assert_eq!(scene.shell.text_percent(), 100);
        activate(&mut scene.shell, UI.system());
        activate(&mut scene.shell, UI.quick_controls());
        assert_eq!(identity(&scene.shell, UI.text_size_100()), id);
    }
}

#[test]
fn keyboard_pins_all_controls_and_appends_a_reinstated_pin_at_double_text_size() {
    fn reach(shell: &mut Shell, d: Display, label: &str) {
        focus(shell, d, label);
        let row = controls(shell, d)[shell.focus()];
        assert_eq!(row.label, label);
        let r = row.bounds;
        assert!(
            r.width > 0
                && r.height > 0
                && r.x >= 0
                && r.y >= 0
                && r.x as u32 + r.width <= d.0
                && r.y as u32 + r.height <= d.1,
            "{d:?} {label}: {r:?}"
        );
    }
    fn choose(shell: &mut Shell, d: Display, label: &str) {
        reach(shell, d, label);
        assert_eq!(key(shell, d, PhysicalKey::Enter), Command::None);
    }
    for d in DISPLAYS {
        let mut shell = enter(d);
        for label in [
            UI.display(),
            UI.text_size_100(),
            UI.text_size_125(),
            UI.text_size_150(),
        ] {
            choose(&mut shell, d, label);
        }
        assert_eq!(shell.text_percent(), 200);
        if by_label(&shell, d, UI.system()).bounds.width == 0 {
            choose(&mut shell, d, UI.display());
            // In the compact category list System immediately precedes Display.
            shell.key(
                event(PhysicalKey::Tab, KeyAction::Press, true),
                d.0,
                d.1,
                d.2,
            );
        }
        for label in [UI.system(), UI.quick_controls(), UI.edit_pins()] {
            choose(&mut shell, d, label);
        }
        let labels = [
            UI.dark(),
            UI.reduce_on(),
            UI.motion_stop(),
            UI.text_size_200(),
            UI.pointer_standard(),
            UI.keep_pointer(),
            UI.primary_left(),
            UI.sticky_keys(),
            UI.blank_never(),
            UI.lock_5(),
            UI.language(),
            UI.zone_utc(),
        ];
        let values = |s: &Shell| {
            let state = s.settings();
            (
                state.theme(),
                s.motion(),
                s.text_percent(),
                state.input,
                state.timers,
                state.region,
                UI.language_tag(),
            )
        };
        let initial = values(&shell);
        // Deliberately use a different order than the list in the editor.
        let mut order = labels.into_iter().rev().collect::<Vec<_>>();
        for usual in [
            UI.dark(),
            UI.text_size_200(),
            UI.reduce_on(),
            UI.blank_never(),
        ] {
            choose(&mut shell, d, usual);
        }
        assert!(shell.settings().pins().is_empty());
        for (i, &label) in order.iter().enumerate() {
            choose(&mut shell, d, label);
            assert_eq!(shell.settings().pins().len(), i + 1);
            assert_eq!(values(&shell), initial);
        }
        let check = |shell: &mut Shell, expected: &[&str]| {
            choose(shell, d, UI.finish_pins());
            assert_eq!(shell.settings().pins().len(), expected.len());
            reach(shell, d, UI.edit_pins());
            let first = shell.focus() + 1;
            for (i, &label) in expected.iter().enumerate() {
                reach(shell, d, label);
                assert_eq!(shell.focus(), first + i);
            }
            assert_eq!(values(shell), initial);
        };
        check(&mut shell, &order);
        let removed = order.remove(5);
        choose(&mut shell, d, UI.edit_pins());
        choose(&mut shell, d, removed);
        check(&mut shell, &order);
        choose(&mut shell, d, UI.edit_pins());
        choose(&mut shell, d, removed);
        order.push(removed);
        check(&mut shell, &order);
    }
}

#[test]
fn another_click_after_a_text_size_change_never_reaches_another_setting() {
    for d in DISPLAYS {
        let mut shell = enter(d);
        focus(&mut shell, d, UI.display());
        key(&mut shell, d, PhysicalKey::Enter);
        let r = by_label(&shell, d, UI.text_size_100()).bounds;
        let at = (r.x as u32 + 40, r.y as u32 + r.height - 2);
        let press = |shell: &mut Shell, at: (u32, u32)| {
            shell.mouse(at, true, true, d.0, d.1, d.2);
            shell.mouse(at, false, false, d.0, d.1, d.2);
        };
        let before = *shell.settings();
        for percent in [125, 150, 200, 100, 125] {
            press(&mut shell, at);
            assert_eq!(shell.text_percent(), percent, "{d:?}");
            assert_eq!(shell.settings().timers, before.timers, "{d:?}");
            assert_eq!(shell.settings().theme(), before.theme(), "{d:?}");
        }
        // After the pointer moved, a click is for what is under it.
        let theme = by_label(&shell, d, UI.dark()).bounds;
        let to = (theme.x as u32 + 9, theme.y as u32 + 9);
        shell.mouse(to, false, false, d.0, d.1, d.2);
        press(&mut shell, to);
        assert_eq!(shell.text_percent(), 125);
        assert_eq!(shell.settings().theme(), Theme::Light);
    }
}

#[test]
fn a_key_a_new_page_or_a_hidden_row_ends_the_repeated_text_size_click() {
    use PhysicalKey::*;
    for d in DISPLAYS {
        for step in ["key", "reopen", "scroll"] {
            let mut shell = enter(d);
            focus(&mut shell, d, UI.display());
            key(&mut shell, d, Enter);
            let r = by_label(&shell, d, UI.text_size_100()).bounds;
            let at = (r.x as u32 + 40, r.y as u32 + r.height / 2);
            let press = |shell: &mut Shell| {
                shell.mouse(at, true, true, d.0, d.1, d.2);
                shell.mouse(at, false, false, d.0, d.1, d.2);
            };
            press(&mut shell);
            assert_eq!(shell.text_percent(), 125);
            match step {
                "key" => {
                    key(&mut shell, d, Tab);
                }
                "reopen" => {
                    shell.open(Page::Desktop);
                    shell.open(Page::Settings);
                }
                _ => {
                    key(&mut shell, d, PageUp);
                }
            }
            let under = controls(&shell, d)
                .iter()
                .find(|c| c.bounds.contains(at.0 as i32, at.1 as i32))
                .map(|c| c.label.to_string());
            press(&mut shell);
            let same = under.as_deref() == Some(UI.text_size_125());
            assert_eq!(shell.text_percent() != 125, same, "{step} {d:?} {under:?}");
        }
    }
}

#[test]
fn search_names_the_setting_itself_and_enter_shows_it_unchanged() {
    use PhysicalKey::*;
    for d in DISPLAYS {
        for (query, labels) in [
            (&[F, O, N, T][..], &[UI.text_size_100()][..]),
            (&[T, H, E, M, E], &[UI.dark()]),
            (&[S, C, R, E, E, N, Space, L, O, C, K], &[UI.lock_5()]),
            (&[S, T, I, C, K, Y], &[UI.sticky_keys()]),
            // A page with this name comes before the setting.
            (
                &[L, A, N, G, U, A, G, E],
                &[UI.time_language(), UI.language()],
            ),
            (
                &[C, U, R, S, O, R],
                &[UI.pointer_standard(), UI.keep_pointer()],
            ),
            (
                &[A, N, I, M, A, T, I, O, N],
                &[UI.reduce_on(), UI.motion_stop()],
            ),
        ] {
            for (row, label) in labels.iter().enumerate() {
                let mut shell = enter(d);
                let before = *shell.settings();
                shell.open(Page::Search);
                for &k in query {
                    key(&mut shell, d, k);
                }
                let shown: Vec<_> = controls(&shell, d).iter().map(|c| c.label).collect();
                let first = shown.iter().position(|l| *l == labels[0]);
                assert_eq!(
                    first.map(|first| shown[first + row]),
                    Some(*label),
                    "{query:?} {shown:?}"
                );
                // Enter opens the first result, a click any of them.
                if shown.get(1) == Some(label) {
                    key(&mut shell, d, Enter);
                } else {
                    click(&mut shell, d, label);
                }
                assert_eq!(shell.page(), Page::Settings, "{query:?}");
                let focused = controls(&shell, d)[shell.focus()].label;
                // The page itself also leads to its setting with that name.
                if *label != UI.time_language() {
                    assert_eq!(focused, *label);
                }
                assert_eq!(shell.settings().theme(), before.theme());
                assert_eq!(shell.settings().timers, before.timers);
                assert_eq!(shell.settings().input, before.input);
                assert_eq!(shell.text_percent(), 100);
            }
        }
    }
}
