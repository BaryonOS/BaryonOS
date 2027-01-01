//! U04-K1: keyboard-only reachability and activation of the trusted shell
//! controls (host contracts over the real `Shell`/`Scene`; no VM is run).
//!
//! Scope: every control `Shell::controls()` exposes on every shell page, at
//! 1280x720 scale 1 and 1920x1080 scale 2. Each page is reached by keys from
//! `Shell::new`, except `Page::Capability` (a preview page with no route at
//! all), which is entered with `Shell::open`. Notifications are not a shell
//! page: the Veld Alt+N panel is the one notification centre (owner decision
//! of 25 November 2026), tested at the end of this file.
//!
//! Order rule: Tab/Shift+Tab follow reading order
//! (docs/implementation/QUIET-SESSION-SPEC.md, "Accessibility and visual
//! acceptance"); DESKTOP-SHELL.md defines no separate rule. Reading order is
//! taken as the control bounds sorted by (y, x), except Settings' two-column
//! navigation. Its column order and keyboard-only ring are covered by
//! settings_shell.rs; pointer and keyboard intentionally draw different rings.
//!
//! Observable effect: page, emitted commands, search query, hidden windows,
//! reduced motion and a hash of the full rendered shell frame. The frame
//! carries the private focus ring, caret and notice line, so notice-only
//! controls are not compared vacuously.
//!
//! Deviation by design: text fields (the search field, the sign-in password
//! and the onboarding name and password fields) take typed input. A click
//! focuses one; Enter launches the first search result, submits the password
//! or goes to the next onboarding step; Space types. Their contract is
//! asserted separately instead of pointer parity.
//!
//! Scene-owned controls: the title-bar minimise and window-menu buttons are
//! public (`Scene::minimize_button`, `Scene::window_menu_button`) and are
//! compared with Alt+F9 and Alt+Space here. Scene has no maximise or close
//! button. The window-menu rows (Minimaliseren, Vensters schikken, Focus) have private
//! bounds, so their pointer parity is out of scope; their keyboard routes and
//! repeat ownership are covered in window_states.rs and workspace_v2.rs, and
//! the Veld notification panel in notifications.rs.
use nieuw_os_graphics::{text::labels::UI, Canvas, Rect};
use nieuw_os_window_session::{
    clipboard::Notice,
    orbit::Orbit,
    scene::{Damage, Scene, WindowState, MAX_PIXELS},
    shell::{Command, Page, Shell},
};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

type Display = (u32, u32, u32);
const DISPLAYS: [Display; 2] = [(1280, 720, 1), (1920, 1080, 2)];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Start {
    Lock,
    Users,
    AuthGuest,
    AuthLocal,
    Search,
    Settings,
    Session,
    Capability,
    Welcome,
    Language,
    Place,
    Check,
    Keyboard,
    TryKeys,
    ProfileName,
    Password,
    Storage,
    Summary,
}
const STARTS: [Start; 18] = [
    Start::Lock,
    Start::Users,
    Start::AuthGuest,
    Start::AuthLocal,
    Start::Search,
    Start::Settings,
    Start::Session,
    Start::Capability,
    Start::Welcome,
    Start::Language,
    Start::Place,
    Start::Check,
    Start::Keyboard,
    Start::TryKeys,
    Start::ProfileName,
    Start::Password,
    Start::Storage,
    Start::Summary,
];
const ONBOARDING: [Start; 10] = [
    Start::Welcome,
    Start::Language,
    Start::Place,
    Start::Check,
    Start::Keyboard,
    Start::TryKeys,
    Start::ProfileName,
    Start::Password,
    Start::Storage,
    Start::Summary,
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

fn send(s: &mut Shell, (w, h, sc): Display, key: PhysicalKey, action: KeyAction) -> Command {
    s.key(event(key, action, false), w, h, sc).command
}

/// One physical press: Press, `repeats` auto-repeat events, Release.
fn press(s: &mut Shell, d: Display, key: PhysicalKey, repeats: usize) -> Vec<Command> {
    let mut out = vec![send(s, d, key, KeyAction::Press)];
    for _ in 0..repeats {
        out.push(send(s, d, key, KeyAction::Repeat));
    }
    out.push(send(s, d, key, KeyAction::Release));
    out
}

fn tabs(s: &mut Shell, (w, h, sc): Display, count: usize, shift: bool) {
    for _ in 0..count {
        for action in [KeyAction::Press, KeyAction::Release] {
            s.key(event(PhysicalKey::Tab, action, shift), w, h, sc);
        }
    }
}

fn keys(s: &mut Shell, d: Display, sequence: &[PhysicalKey]) {
    for &k in sequence {
        press(s, d, k, 0);
    }
}

/// First use up to the question about the place.
fn first_use(d: Display) -> Shell {
    use PhysicalKey::*;
    let mut s = Shell::new(true);
    s.set_clock(Some(1_798_723_800));
    keys(&mut s, d, &[Enter, Tab, Tab, Enter, Enter, Enter]);
    s
}
/// The first place that is found, and on to the check.
fn checked(d: Display) -> Shell {
    let mut s = first_use(d);
    keys(
        &mut s,
        d,
        &[PhysicalKey::B, PhysicalKey::Enter, PhysicalKey::Enter],
    );
    s
}
fn listed(d: Display) -> Shell {
    let mut s = checked(d);
    // The last three controls are Next, Back and Cancel.
    let next = controls(&s, d).len() - 3;
    tabs(&mut s, d, next, false);
    keys(&mut s, d, &[PhysicalKey::Enter]);
    s
}
/// The proposed keyboard layout, and past the field to try it.
fn named(d: Display) -> Shell {
    let mut s = listed(d);
    keys(&mut s, d, &[PhysicalKey::Enter, PhysicalKey::Enter]);
    s
}

/// Reach `start` with keys only, except the preview page without a route.
fn reach(start: Start, d: Display) -> Shell {
    use PhysicalKey::*;
    let (mut s, sequence): (_, &[PhysicalKey]) = match start {
        Start::Lock => (Shell::new(true), &[]),
        Start::Users => (Shell::new(true), &[Enter]),
        Start::AuthGuest => (Shell::new(true), &[Enter, Enter]),
        Start::AuthLocal => (Shell::new(true), &[Enter, Tab, Enter]),
        Start::Search => (Shell::new(false), &[F3]),
        Start::Settings => (Shell::new(false), &[F3, I, N, S, Enter]),
        Start::Session => (Shell::new(false), &[Menu]),
        Start::Capability => (Shell::new(false), &[]),
        // Users row 2 is "Nieuw profiel" while no local profile is listed.
        Start::Welcome => (Shell::new(true), &[Enter, Tab, Tab, Enter]),
        Start::Language => (Shell::new(true), &[Enter, Tab, Tab, Enter, Enter]),
        Start::Place => (first_use(d), &[]),
        Start::Check => (checked(d), &[]),
        Start::Keyboard => (listed(d), &[]),
        Start::TryKeys => (listed(d), &[Enter]),
        Start::ProfileName => (named(d), &[]),
        Start::Password => (named(d), &[A, Enter]),
        Start::Storage => (
            named(d),
            &[
                A, Enter, B, B, B, B, B, B, B, B, Tab, B, B, B, B, B, B, B, B, Enter,
            ],
        ),
        Start::Summary => (
            named(d),
            &[
                A, Enter, B, B, B, B, B, B, B, B, Tab, B, B, B, B, B, B, B, B, Enter, Enter,
            ],
        ),
    };
    keys(&mut s, d, sequence);
    if start == Start::Capability {
        s.open(Page::Capability);
    }
    let expected = match start {
        Start::Lock => Page::Lock,
        Start::Users => Page::Users,
        Start::AuthGuest | Start::AuthLocal => Page::Auth,
        Start::Search => Page::Search,
        Start::Settings => Page::Settings,
        Start::Session => Page::Session,
        Start::Capability => Page::Capability,
        Start::Welcome => Page::Welcome,
        Start::Language => Page::Language,
        Start::Place => Page::Place,
        Start::Check => Page::Check,
        Start::Keyboard => Page::Keyboard,
        Start::TryKeys => Page::TryKeys,
        Start::ProfileName => Page::ProfileName,
        Start::Password => Page::Password,
        Start::Storage => Page::Storage,
        Start::Summary => Page::Summary,
    };
    assert_eq!(s.page(), expected, "{start:?} route at {d:?}");
    if start == Start::TryKeys {
        // A click right after the press that opened it does not count.
        s.advance_time(1000);
    }
    s
}

/// Control bounds in reading order, and a check that `controls()` already
/// lists them in that order (Tab steps through `controls()` order).
fn controls(s: &Shell, (w, h, sc): Display) -> Vec<Rect> {
    let bounds: Vec<Rect> = s
        .controls(w, h, sc)
        .into_iter()
        .flatten()
        .map(|c| c.bounds)
        .collect();
    let mut reading = bounds.clone();
    reading.sort_by_key(|r| (r.y, r.x));
    if s.page() != Page::Settings {
        assert_eq!(bounds, reading, "controls() not in reading order");
    }
    assert!(!bounds.is_empty());
    bounds
}

fn click(s: &mut Shell, (w, h, sc): Display, r: Rect) -> Vec<Command> {
    let p = (
        (r.x + r.width as i32 / 2) as u32,
        (r.y + r.height as i32 / 2) as u32,
    );
    vec![
        s.mouse(p, true, true, w, h, sc).command,
        s.mouse(p, false, false, w, h, sc).command,
    ]
}

#[derive(Debug, PartialEq)]
struct Obs {
    page: Page,
    commands: Vec<Command>,
    query: String,
    hidden: [bool; nieuw_os_window_session::apps::MAX_APPS],
    notice: String,
    settings: Option<(nieuw_os_window_session::settings::Theme, usize, usize)>,
    reduced_motion: bool,
    frame: u64,
}

fn frame(s: &Shell, (w, h, sc): Display) -> u64 {
    let mut pixels = vec![0u32; (w * h) as usize];
    let Ok(mut canvas) = Canvas::new(Rect::new(0, 0, w, h), &mut pixels) else {
        panic!("canvas");
    };
    s.render(&mut canvas, w, h, sc, 0);
    // FNV-1a keeps failure output small; equality of frames is the contract.
    pixels.iter().fold(0xcbf2_9ce4_8422_2325, |hash, p| {
        (hash ^ u64::from(*p)).wrapping_mul(0x100_0000_01b3)
    })
}

fn observe(s: &Shell, d: Display, commands: Vec<Command>) -> Obs {
    Obs {
        page: s.page(),
        commands: commands
            .into_iter()
            .filter(|c| *c != Command::None)
            .collect(),
        query: s.query().into(),
        hidden: s.hidden,
        notice: s.notice().into(),
        settings: (s.page() == Page::Settings)
            .then(|| (s.settings().theme(), s.settings().category(), s.focus())),
        reduced_motion: s.reduced_motion,
        // Settings has :focus-visible: pointer and keyboard rings differ.
        // Compare its real state and notice here; settings_shell.rs checks
        // actual palette pixels and the intentional ring difference.
        frame: if s.page() == Page::Settings {
            0
        } else {
            frame(s, d)
        },
    }
}

/// Tab `k` times from the page's initial focus, then press `key`.
fn by_key(start: Start, d: Display, k: usize, key: PhysicalKey, repeats: usize) -> Obs {
    let mut s = reach(start, d);
    tabs(&mut s, d, k, false);
    let commands = press(&mut s, d, key, repeats);
    observe(&s, d, commands)
}

fn by_pointer(start: Start, d: Display, k: usize) -> Obs {
    let mut s = reach(start, d);
    let bounds = controls(&s, d)[k];
    let commands = click(&mut s, d, bounds);
    observe(&s, d, commands)
}

fn is_search_field(start: Start, k: usize) -> bool {
    matches!(start, Start::Search | Start::Settings) && k == 0
}

/// The language is one for the whole process, so the other tests here would see it.
/// `first_setup.rs` presses these buttons in a process of its own.
fn changes_language(start: Start, d: Display, k: usize) -> bool {
    use nieuw_os_graphics::text::labels::UI;
    // The first two controls of the check are the time and the place.
    let first = match start {
        Start::Language => 0,
        Start::Check => 2,
        _ => return false,
    };
    let s = reach(start, d);
    let all = s.controls(d.0, d.1, d.2);
    let labels: Vec<_> = all.iter().flatten().map(|c| c.label).collect();
    let present = UI.language_name().to_lowercase();
    (first..labels.len() - 3).contains(&k)
        && labels[k].to_lowercase() != present
        && labels[k] != UI.more_languages()
}

fn is_text_field(start: Start, k: usize) -> bool {
    matches!(
        (start, k),
        (
            Start::Search
                | Start::Settings
                | Start::AuthLocal
                | Start::Place
                | Start::TryKeys
                | Start::ProfileName
                | Start::Password,
            0
        ) | (Start::Password, 1)
    )
}

#[test]
fn tab_reaches_every_control_in_reading_order_and_shift_tab_reverses_without_trap() {
    for d in DISPLAYS {
        for start in STARTS {
            let mut s = reach(start, d);
            let n = controls(&s, d).len();
            let initial = frame(&s, d);
            let mut seen = vec![initial];
            for k in 1..=n {
                tabs(&mut s, d, 1, false);
                let now = frame(&s, d);
                if k < n {
                    // Focus is visible and moves to a new control each step.
                    assert!(!seen.contains(&now), "{start:?} tab {k} at {d:?}");
                    seen.push(now);
                } else {
                    // The cycle wraps to the first control: no focus trap.
                    assert_eq!(now, initial, "{start:?} wrap at {d:?}");
                }
            }
            assert_eq!(seen.len(), n);
            for (k, expected) in seen.iter().enumerate() {
                let mut forward = reach(start, d);
                tabs(&mut forward, d, k, false);
                let mut backward = reach(start, d);
                tabs(&mut backward, d, (n - k) % n, true);
                assert_eq!(frame(&backward, d), *expected, "{start:?} shift-tab {k}");
                assert_eq!(frame(&forward, d), *expected, "{start:?} tab {k}");
            }
            // Escape leaves every temporary page; Lock is the root cover.
            let mut s = reach(start, d);
            press(&mut s, d, PhysicalKey::Escape, 0);
            // Escape cancels onboarding back to the profile list.
            let expected = match start {
                Start::Lock | Start::Users | Start::AuthGuest | Start::AuthLocal => Page::Lock,
                start if ONBOARDING.contains(&start) => Page::Users,
                _ => Page::Desktop,
            };
            assert_eq!(s.page(), expected, "{start:?} escape at {d:?}");
        }
    }
}

#[test]
fn tab_click_ordering_matches_pointer_focus_on_each_control() {
    // A pointer press focuses the control under it without activating; the
    // same frame must result from Tab×k, proving Tab order equals k.
    for d in DISPLAYS {
        for start in STARTS {
            let n = controls(&reach(start, d), d).len();
            for k in 0..n {
                let mut pointer = reach(start, d);
                let r = controls(&pointer, d)[k];
                let (w, h, sc) = d;
                let p = ((r.x + 4) as u32, (r.y + 4) as u32);
                pointer.mouse(p, true, true, w, h, sc);
                pointer.cancel_pointer();
                let mut keyboard = reach(start, d);
                tabs(&mut keyboard, d, k, false);
                if start == Start::Settings {
                    assert_eq!(keyboard.focus(), pointer.focus());
                    assert!(keyboard.settings().focus_visible());
                    assert!(!pointer.settings().focus_visible());
                } else {
                    assert_eq!(
                        frame(&keyboard, d),
                        frame(&pointer, d),
                        "{start:?} control {k} at {d:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn enter_and_space_activate_each_control_like_a_pointer_click() {
    for d in DISPLAYS {
        for start in STARTS {
            let n = controls(&reach(start, d), d).len();
            for k in 0..n {
                // Text fields type Space; their contract is tested below.
                if is_text_field(start, k) || changes_language(start, d, k) {
                    continue;
                }
                let click = by_pointer(start, d, k);
                let enter = by_key(start, d, k, PhysicalKey::Enter, 0);
                assert_eq!(enter, click, "Enter {start:?} control {k} at {d:?}");
                let space = by_key(start, d, k, PhysicalKey::Space, 0);
                assert_eq!(space, click, "Space {start:?} control {k} at {d:?}");
            }
        }
    }
}

#[test]
fn search_field_is_a_text_field_whose_enter_launches_the_first_result() {
    for d in DISPLAYS {
        let click = by_pointer(Start::Search, d, 0);
        assert_eq!(click.page, Page::Search);
        assert!(click.commands.is_empty());
        let enter = by_key(Start::Search, d, 0, PhysicalKey::Enter, 0);
        assert_eq!(enter.commands, [Command::Activate(0)]);
        assert_eq!(enter.page, Page::Desktop);
        let space = by_key(Start::Search, d, 0, PhysicalKey::Space, 0);
        assert_eq!((space.page, space.query.as_str()), (Page::Search, " "));
    }
}

#[test]
fn localized_sign_in_and_setup() {
    // Expected literals per active locale; any other tag is a failure.
    let tag = nieuw_os_graphics::text::labels::UI.language_tag();
    let (heading, warning, language) = match tag {
        "en" => (
            "Sign in",
            "No account service yet. Do not enter a password.",
            "Language: English · keyboard and mouse",
        ),
        "nl" => (
            "Aanmelden",
            "Nog geen accountdienst. Voer geen wachtwoord in.",
            "Taal: Nederlands · toetsenbord en muis",
        ),
        other => panic!("unsupported language_tag {other:?}"),
    };
    for d in DISPLAYS {
        // Sign-in: password bytes are rejected, nothing is held.
        let mut s = reach(Start::AuthLocal, d);
        keys(&mut s, d, &[PhysicalKey::A, PhysicalKey::B]);
        assert_eq!(s.held_secret_bytes(), 0, "{d:?} {tag:?}");
        assert_eq!(s.heading(), heading, "{d:?} {tag:?}");
        assert_eq!(s.detail(), warning, "{d:?} {tag:?}");
        // Setup summary carries the localized language line.
        let s = reach(Start::Summary, d);
        assert_eq!(s.lines()[1], language, "{d:?} {tag:?}");
    }
}

#[test]
fn session_and_onboarding_text_fields_focus_on_click_and_advance_on_enter() {
    let dutch = match nieuw_os_graphics::text::labels::UI.language_tag() {
        "en" => false,
        "nl" => true,
        tag => panic!("Missing session assertions for {tag}"),
    };
    for d in DISPLAYS {
        for (start, k) in [
            (Start::AuthLocal, 0),
            (Start::ProfileName, 0),
            (Start::Password, 0),
            (Start::Password, 1),
        ] {
            // A click only focuses: same page, no command, same frame as Tab×k.
            let click = by_pointer(start, d, k);
            let mut tabbed = reach(start, d);
            tabs(&mut tabbed, d, k, false);
            assert_eq!(click, observe(&tabbed, d, vec![]), "{start:?} {k} at {d:?}");
            // Space types into the field instead of activating anything.
            let space = by_key(start, d, k, PhysicalKey::Space, 0);
            assert_eq!(space.page, click.page, "{start:?} {k} at {d:?}");
            assert!(space.commands.is_empty());
        }
        // Natively the password service is unavailable: Enter stays on the
        // page, says so, and the field collects no credential.
        let mut s = reach(Start::AuthLocal, d);
        keys(&mut s, d, &[PhysicalKey::A, PhysicalKey::B]);
        assert_eq!(s.held_secret_bytes(), 0);
        press(&mut s, d, PhysicalKey::Enter, 0);
        assert_eq!(s.page(), Page::Auth);
        assert_eq!(
            s.notice(),
            if dutch {
                "Aanmelden is nu niet beschikbaar."
            } else {
                "Sign-in is unavailable right now."
            }
        );
        // Enter with an empty name stays and asks for one; with a name it advances.
        let mut s = reach(Start::ProfileName, d);
        press(&mut s, d, PhysicalKey::Enter, 0);
        assert_eq!(
            (s.page(), s.notice()),
            (
                Page::ProfileName,
                if dutch {
                    "Voer een profielnaam in."
                } else {
                    "Enter a profile name."
                }
            )
        );
        keys(&mut s, d, &[PhysicalKey::A, PhysicalKey::Enter]);
        assert_eq!(s.page(), Page::Password);
        // Enter in the confirmation field advances only when both match.
        keys(
            &mut s,
            d,
            &[
                PhysicalKey::A,
                PhysicalKey::Tab,
                PhysicalKey::B,
                PhysicalKey::Enter,
            ],
        );
        assert_eq!(s.page(), Page::Password);
        assert_eq!(
            s.notice(),
            if dutch {
                "Wachtwoorden komen niet overeen"
            } else {
                "Passwords do not match"
            }
        );
        // Only the repeat goes: nobody can see which letter of it is wrong.
        assert_eq!((s.held_secret_bytes(), s.focus()), (1, 1));
        s.open(Page::ProfileName);
        assert_eq!(s.held_secret_bytes(), 0);
    }
}

#[test]
fn held_enter_or_space_activates_exactly_once() {
    let mut failures = Vec::new();
    for d in DISPLAYS {
        for start in STARTS {
            let n = controls(&reach(start, d), d).len();
            for k in 0..n {
                if changes_language(start, d, k) {
                    continue;
                }
                for key in [PhysicalKey::Enter, PhysicalKey::Space] {
                    let held = by_key(start, d, k, key, 3);
                    if is_search_field(start, k) && key == PhysicalKey::Space {
                        // The field is text input: a held Space keeps typing.
                        if held.query != "    " {
                            failures
                                .push(format!("held Space in field at {d:?}: {:?}", held.query));
                        }
                        continue;
                    }
                    if is_text_field(start, k) && key == PhysicalKey::Space {
                        // Typing repeats in every text field.
                        continue;
                    }
                    let once = by_key(start, d, k, key, 0);
                    if once != held {
                        failures.push(format!(
                            "{key:?} {start:?} control {k} at {d:?}: {:?} -> {:?}",
                            once.page, held.page
                        ));
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

fn alt(scene: &mut Scene, damage: &mut Damage, key: PhysicalKey) {
    for action in [KeyAction::Press, KeyAction::Release] {
        let event = KeyboardEvent {
            key,
            action,
            modifiers: KeyboardModifiers {
                left_alt: true,
                ..Default::default()
            },
        };
        assert!(scene.palette_key(event, damage).unwrap());
    }
}

fn scene_click(scene: &mut Scene, damage: &mut Damage, r: Rect) {
    let (x, y) = (
        (r.x + r.width as i32 / 2) as u32,
        (r.y + r.height as i32 / 2) as u32,
    );
    for (down, held) in [(true, true), (false, false)] {
        scene.mouse_with_damage(x, y, down, held, damage).unwrap();
    }
}

#[test]
fn scene_minimise_and_window_menu_buttons_match_their_shortcuts() {
    for (w, h, sc) in DISPLAYS {
        let state = |scene: &Scene| {
            (
                scene.window_state(0),
                scene.window_state(1),
                scene.focused,
                scene.window_menu_is_open(),
            )
        };
        let mut damage = Damage::new(w, h).unwrap();
        let mut pointer = Scene::new(w, h, sc, [1, 2]).unwrap();
        let mut keyboard = Scene::new(w, h, sc, [1, 2]).unwrap();
        pointer.select(0).unwrap();
        keyboard.select(0).unwrap();
        let button = pointer.minimize_button(0);
        scene_click(&mut pointer, &mut damage, button);
        alt(&mut keyboard, &mut damage, PhysicalKey::F9);
        assert_eq!(pointer.window_state(0), Some(WindowState::Minimized));
        assert_eq!(state(&keyboard), state(&pointer), "minimise at {w}x{h}");

        let mut pointer = Scene::new(w, h, sc, [1, 2]).unwrap();
        let mut keyboard = Scene::new(w, h, sc, [1, 2]).unwrap();
        pointer.select(0).unwrap();
        keyboard.select(0).unwrap();
        let button = pointer.window_menu_button(0);
        scene_click(&mut pointer, &mut damage, button);
        alt(&mut keyboard, &mut damage, PhysicalKey::Space);
        assert!(pointer.window_menu_is_open());
        assert_eq!(state(&keyboard), state(&pointer), "menu at {w}x{h}");
    }
}

fn scene_key(
    scene: &mut Scene,
    damage: &mut Damage,
    key: PhysicalKey,
    shift: bool,
    repeats: usize,
) {
    let mut send = |action| {
        let event = KeyboardEvent {
            key,
            action,
            modifiers: KeyboardModifiers {
                left_shift: shift,
                ..Default::default()
            },
        };
        assert!(
            scene.palette_key(event, damage).unwrap(),
            "{key:?} {action:?}"
        );
    };
    send(KeyAction::Press);
    for _ in 0..repeats {
        send(KeyAction::Repeat);
    }
    send(KeyAction::Release);
}

/// Panel state plus a hash of the full composited frame, which carries the
/// panel focus ring. The pointer is first parked on the same header pixel so
/// the drawn cursor does not tell pointer and keyboard runs apart.
fn panel(scene: &mut Scene) -> (bool, bool, usize, [Option<WindowState>; 2], u64) {
    let mut damage = Damage::new(scene.width, scene.height).unwrap();
    scene
        .mouse_with_damage(2, 2, false, false, &mut damage)
        .unwrap();
    let mut backing = vec![0xabcdef; MAX_PIXELS];
    backing[..scene.windows[1].offset].fill(0xc0ffee);
    let mut pixels = vec![0; (scene.width * scene.height) as usize];
    scene
        .render_reference(
            Rect::new(0, 0, scene.width, scene.height),
            &mut pixels,
            &backing,
        )
        .unwrap();
    let hash = pixels.iter().fold(0xcbf2_9ce4_8422_2325, |hash, p| {
        (hash ^ u64::from(*p)).wrapping_mul(0x100_0000_01b3)
    });
    (
        scene.notifications_are_open(),
        scene.notification_is_present(),
        scene.focused,
        [scene.window_state(0), scene.window_state(1)],
        hash,
    )
}

fn desktop((w, h, sc): Display, notice: bool) -> Scene {
    let mut scene = Scene::new(w, h, sc, [1, 2]).unwrap();
    scene.select(1).unwrap();
    if notice {
        assert!(scene.set_clipboard_notice(Notice::Copied));
    }
    scene
}

#[test]
fn notifications_panel_opens_alike_by_alt_n_status_band_clock_and_quick_controls() {
    for d in DISPLAYS {
        let mut damage = Damage::new(d.0, d.1).unwrap();
        for notice in [false, true] {
            let mut keyboard = desktop(d, notice);
            alt(&mut keyboard, &mut damage, PhysicalKey::N);
            assert!(keyboard.notifications_are_open(), "Alt+N at {d:?}");
            for target in [Scene::clipboard_notice_bounds, Scene::clock_bounds] {
                let mut pointer = desktop(d, notice);
                let bounds = target(&pointer);
                let (x, y) = ((bounds.x + 2) as u32, (bounds.y + 2) as u32);
                assert!(
                    pointer.veld_owns_pointer(x, y),
                    "shell must not take {bounds:?}"
                );
                scene_click(&mut pointer, &mut damage, bounds);
                assert_eq!(
                    panel(&mut pointer),
                    panel(&mut keyboard),
                    "{bounds:?} at {d:?}"
                );
            }

            // The Orbit button and Super+S show the same Quick controls, which lead there too.
            let quick = Orbit::new(d.0, d.1, d.2).quick;
            let at = ((quick.x + 2) as u32, (quick.y + 2) as u32);
            let mut by_click = desktop(d, notice);
            assert!(!by_click.veld_owns_pointer(at.0, at.1));
            for down in [true, false] {
                by_click.shell.mouse(at, down, down, d.0, d.1, d.2);
            }
            let mut by_key = desktop(d, notice);
            let modifiers = KeyboardModifiers {
                left_super: true,
                ..Default::default()
            };
            for action in [KeyAction::Press, KeyAction::Release] {
                let key = KeyboardEvent {
                    key: PhysicalKey::S,
                    action,
                    modifiers,
                };
                assert!(by_key.shell.key(key, d.0, d.1, d.2).consumed);
            }
            for scene in [&mut by_click, &mut by_key] {
                assert_eq!(scene.shell.page(), Page::Settings);
                assert_eq!(
                    scene.shell.settings().heading(""),
                    UI.quick_controls(),
                    "{d:?}"
                );
                assert_eq!(scene.shell.settings().pins().len(), 4);
                let row = scene
                    .shell
                    .controls(d.0, d.1, d.2)
                    .into_iter()
                    .flatten()
                    .find(|c| c.label == UI.notifications())
                    .unwrap()
                    .bounds;
                assert!(row.width > 0, "{d:?}");
                let at = ((row.x + 2) as u32, (row.y + 2) as u32);
                scene.shell.mouse(at, true, true, d.0, d.1, d.2);
                let effect = scene.shell.mouse(at, false, false, d.0, d.1, d.2);
                assert_eq!(effect.command, Command::Notifications);
                assert_eq!(scene.shell.page(), Page::Desktop);
                scene.open_notifications(&mut damage);
                assert_eq!(panel(scene), panel(&mut keyboard));
            }
        }
    }
}

#[test]
fn notifications_panel_has_wrapping_tab_order_and_enter_space_pointer_parity() {
    use PhysicalKey::*;
    for d in DISPLAYS {
        let mut damage = Damage::new(d.0, d.1).unwrap();
        let open = |damage: &mut Damage| {
            let mut scene = desktop(d, true);
            alt(&mut scene, damage, N);
            scene
        };
        // Initial focus is Verwijderen; Tab and Shift+Tab move to Sluiten and wrap.
        let initial = panel(&mut open(&mut damage));
        let mut once = open(&mut damage);
        scene_key(&mut once, &mut damage, Tab, false, 0);
        assert_ne!(panel(&mut once), initial, "Tab moves focus at {d:?}");
        let mut back = open(&mut damage);
        scene_key(&mut back, &mut damage, Tab, true, 0);
        assert_eq!(panel(&mut back), panel(&mut once), "Shift+Tab at {d:?}");
        scene_key(&mut once, &mut damage, Tab, false, 0);
        assert_eq!(panel(&mut once), initial, "Tab wraps at {d:?}");
        // Each control: Enter and Space equal a click on its public rect.
        for (tabs, rect) in [
            (0, Scene::notification_dismiss_button as fn(&Scene) -> Rect),
            (1, Scene::notification_close_button),
        ] {
            let mut pointer = open(&mut damage);
            let bounds = rect(&pointer);
            scene_click(&mut pointer, &mut damage, bounds);
            for key in [Enter, Space] {
                let mut keyboard = open(&mut damage);
                for _ in 0..tabs {
                    scene_key(&mut keyboard, &mut damage, Tab, false, 0);
                }
                scene_key(&mut keyboard, &mut damage, key, false, 0);
                assert_eq!(
                    panel(&mut keyboard),
                    panel(&mut pointer),
                    "{key:?} on control {tabs} at {d:?}"
                );
            }
        }
    }
}

#[test]
fn notifications_panel_escape_held_keys_and_delete_keep_state_coherent() {
    use PhysicalKey::*;
    for d in DISPLAYS {
        let mut damage = Damage::new(d.0, d.1).unwrap();
        // Escape closes and leaves the windows and their focus as they were.
        let before = panel(&mut desktop(d, true));
        let mut scene = desktop(d, true);
        alt(&mut scene, &mut damage, N);
        scene_key(&mut scene, &mut damage, Escape, false, 0);
        let after = panel(&mut scene);
        assert_eq!(
            (after.0, after.2, after.3),
            (false, before.2, before.3),
            "Escape at {d:?}"
        );
        // A held Enter on Verwijderen dismisses once and does not close the panel.
        for key in [Enter, Space] {
            let mut scene = desktop(d, true);
            alt(&mut scene, &mut damage, N);
            scene_key(&mut scene, &mut damage, key, false, 3);
            assert!(
                scene.notifications_are_open() && !scene.notification_is_present(),
                "held {key:?} at {d:?}"
            );
        }
        // Delete on an empty panel cannot hide a notice that arrives later.
        let mut scene = desktop(d, false);
        alt(&mut scene, &mut damage, N);
        scene_key(&mut scene, &mut damage, Delete, false, 0);
        assert!(scene.set_clipboard_notice(Notice::Copied));
        assert!(scene.notification_is_present(), "late notice at {d:?}");
    }
}
