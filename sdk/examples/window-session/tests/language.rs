//! Changing the language while the desktop runs. The language belongs to the
//! whole process, so this file holds one test. Host evidence only.
use nieuw_os_graphics::{
    text::labels::{next_language, UI},
    Canvas, Rect,
};
use nieuw_os_settings_core::{Language, Settings as Record, Theme as RecordTheme};
use nieuw_os_settings_volume_example::{
    encode,
    proto::{self, COMMITTED, FAILED},
};
use nieuw_os_window_session::{
    network::{NetworkStatus, State},
    quantum::AVAILABLE,
    scene::{Damage, Scene},
    settings::Theme,
    shell::{Command, Page, Shell},
};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

const D: (u32, u32, u32) = (1280, 720, 1);
const PID: u64 = 77;

#[track_caller]
fn click(shell: &mut Shell, label: &str) {
    // With larger letters the name of the page opens the list of pages.
    let closed =
        |c: &nieuw_os_window_session::shell::Control| c.label == label && c.bounds.width == 0;
    if shell.controls(D.0, D.1, D.2).iter().flatten().any(closed) {
        let page = shell.heading().to_owned();
        assert_ne!(page, label);
        click(shell, &page);
    }
    let control = shell
        .controls(D.0, D.1, D.2)
        .into_iter()
        .flatten()
        .find(|c| c.label == label);
    let Some(control) = control else {
        // The place of the call tells which label. The text stays out: a label can be the
        // name of the account.
        panic!("no such control on page {}", shell.page() as u64)
    };
    let b = control.bounds;
    let p = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
    shell.mouse(p, true, true, D.0, D.1, D.2);
    let effect = shell.mouse(p, false, false, D.0, D.1, D.2);
    assert_eq!(effect.command, Command::None);
}
/// Answers the waiting request and returns the value it asked to store.
fn answer(shell: &mut Shell, status: u64, value: Option<u64>) -> u64 {
    let mut frame = shell.take_settings_request().expect("a request is queued");
    let asked = proto::parse_request(&frame).unwrap().value;
    let op = u16::from_le_bytes([frame[6], frame[7]]) | proto::REPLY;
    frame[6..8].copy_from_slice(&op.to_le_bytes());
    frame[24..32].copy_from_slice(&status.to_le_bytes());
    frame[32..40].copy_from_slice(&value.unwrap_or(asked).to_le_bytes());
    assert!(shell.settings_reply(PID, 0, proto::TAG, &frame));
    asked
}

/// What the shell hears from outside, once.
fn news(shell: &mut Shell) {
    assert!(shell.set_clock(Some(1_800_000_000)));
    assert!(shell.set_network_status(NetworkStatus {
        state: State::Connected,
        ipv4: 0x0a00_020f,
        gateway: 0x0a00_0202,
        prefix: 24,
        ..NetworkStatus::default()
    }));
    assert!(shell.quantum_update(&[AVAILABLE]));
}
/// The pages with lines that are put together before they are drawn.
fn pages(shell: &mut Shell) -> Vec<(Vec<u32>, String)> {
    [Page::Desktop, Page::Lock, Page::Launcher]
        .map(|page| {
            shell.open(page);
            let mut pixels = vec![0; (D.0 * D.1) as usize];
            let mut canvas = Canvas::new(Rect::new(0, 0, D.0, D.1), &mut pixels).unwrap();
            shell.render(&mut canvas, D.0, D.1, D.2, 0);
            (pixels, shell.detail().into())
        })
        .into()
}

fn network_line(shell: &mut Shell) -> String {
    shell.open(Page::Settings);
    click(shell, UI.internet());
    shell.detail().into()
}

#[test]
fn a_confirmed_language_reaches_the_desktop_and_the_apps_without_a_restart() {
    #[cfg(feature = "dutch-from-file")]
    {
        use nieuw_os_graphics::text::labels::set_language;
        assert!(!set_language(Some("fi")));
        assert_eq!(UI.language_tag(), "en");
        text_size_in_every_language();
        set_language(None);
    }
    let (own, other) = (UI.language_tag(), next_language());
    assert_ne!(own, other);
    let plain = Record::new(RecordTheme::Light, 125, false).unwrap();
    let stored = encode(plain);
    let mut scene = Scene::with_apps(D.0, D.1, D.2, &[1, 2, 3, 4, 5]).unwrap();
    news(&mut scene.shell);
    let before = pages(&mut scene.shell);
    scene.shell.open(Page::Desktop);
    scene.shell.connect_settings(PID, 9, 300, 0);
    answer(&mut scene.shell, COMMITTED, Some(stored));
    let mut damage = Damage::new(D.0, D.1).unwrap();
    let shown = scene.look_change(None, &mut damage);
    assert_eq!(
        shown.map(|s| (s.theme, s.language)),
        Some((Theme::Light, own))
    );
    assert_eq!(shown.map(|s| s.text_percent), Some(125));
    while damage.next_tile().is_some() {}

    // Nothing changes before the choice is stored, or when storing it fails.
    let page = UI.time_language();
    use PhysicalKey::{Enter, Tab, F3, I, N, S};
    let press = |shell: &mut Shell, key| {
        let event = KeyboardEvent {
            key,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers::default(),
        };
        shell.key(event, D.0, D.1, D.2);
    };
    let focused = |shell: &Shell| {
        let row = shell.controls(D.0, D.1, D.2)[shell.focus()].unwrap();
        assert_ne!(row.bounds.width, 0);
        row.label.to_owned()
    };
    // LANGUAGE_KEYS of tools/run_settings.py in the wide layout. Longer
    // labels at 125% can collapse the list behind the current page title.
    for key in [F3, I, N, S, Enter, Tab] {
        press(&mut scene.shell, key);
    }
    let compact = focused(&scene.shell) == scene.shell.heading();
    if compact {
        press(&mut scene.shell, Enter);
    }
    for _ in 0..if compact { 2 } else { 9 } {
        press(&mut scene.shell, Tab);
    }
    assert_eq!(focused(&scene.shell), page);
    press(&mut scene.shell, Enter);
    for _ in 0..if compact { 1 } else { 3 } {
        press(&mut scene.shell, Tab);
    }
    assert_eq!(focused(&scene.shell), UI.language());
    press(&mut scene.shell, Enter);
    assert_eq!(scene.shell.heading(), page);
    let wanted = answer(&mut scene.shell, FAILED, Some(stored));
    let choice = proto::decode(wanted).unwrap();
    assert_eq!(choice.language(), Language::from_code(other).unwrap());
    assert_eq!(choice.with_language(Language::NONE), plain);
    answer(&mut scene.shell, COMMITTED, Some(stored));
    assert_eq!(UI.language_tag(), own);
    assert_eq!(scene.shell.notice(), UI.settings_not_saved());
    assert_eq!(scene.look_change(shown, &mut damage), None);

    // Once stored, the same page has the other words and every app is told.
    click(&mut scene.shell, UI.language());
    let old = UI.language();
    answer(&mut scene.shell, COMMITTED, None);
    assert_eq!(UI.language_tag(), other);
    assert_eq!(scene.shell.page(), Page::Settings);
    assert_eq!(scene.shell.heading(), UI.time_language());
    // Nobody chose a time zone, so the clock shows UTC in every language.
    assert_eq!(scene.shell.clock(), "08:00");
    assert_ne!(scene.shell.heading(), page);
    let shows = |shell: &Shell, label: &str| {
        let controls = shell.controls(D.0, D.1, D.2);
        controls.iter().flatten().any(|c| c.label == label)
    };
    assert!(shows(&scene.shell, UI.language()));
    assert!(!shows(&scene.shell, old));
    let shown = scene.look_change(shown, &mut damage);
    assert_eq!(
        shown.map(|s| (s.theme, s.language)),
        Some((Theme::Light, other))
    );
    assert!(damage.has_pending());

    // Nothing is left of the words that were there before: the desktop equals
    // one that never had another language.
    let mut fresh = Shell::new(false);
    assert!(fresh.configure_apps(5));
    fresh.connect_settings(PID, 9, 300, 0);
    answer(&mut fresh, COMMITTED, Some(wanted));
    news(&mut fresh);
    let network = network_line(&mut scene.shell);
    assert_eq!(network, network_line(&mut fresh));
    assert!(network.contains(UI.internet_unverified()));
    let after = pages(&mut scene.shell);
    assert!(after == pages(&mut fresh));
    assert!(before.iter().zip(&after).all(|(old, new)| old != new));
    scene.shell.open(Page::Settings);

    // Resetting the appearance keeps the language someone can read.
    click(&mut scene.shell, UI.accessibility());
    click(&mut scene.shell, UI.reset_settings());
    // What would change is shown first; the same words take it.
    click(&mut scene.shell, UI.reset_settings());
    let reset = proto::decode(answer(&mut scene.shell, COMMITTED, None)).unwrap();
    assert_eq!(reset, proto::defaults().with_language(choice.language()));
    assert_eq!(scene.shell.notice(), UI.settings_reset());
    assert_eq!(UI.language_tag(), other);

    // Finnish needs the file. The lost connection line must follow the actual language.
    let lost = NetworkStatus::default();
    assert!(scene.shell.set_network_status(lost));
    let old = lost.label();
    let finnish = plain.with_language(Language::from_code("fi").unwrap());
    click(&mut scene.shell, UI.reduce_on());
    answer(&mut scene.shell, COMMITTED, Some(encode(finnish)));
    #[cfg(not(feature = "dutch-from-file"))]
    assert_eq!(UI.language_tag(), own);
    #[cfg(feature = "dutch-from-file")]
    assert_eq!(UI.language_tag(), "fi");
    let network = network_line(&mut scene.shell);
    assert!(network.contains(lost.label()) && !network.contains(old));

    #[cfg(not(feature = "dutch-from-file"))]
    text_size_in_every_language();
}

fn text_size_in_every_language() {
    use nieuw_os_graphics::probe;
    use nieuw_os_window_session::settings::{PointerSize, Settings, Target, View};

    let area = Rect::new(0, 0, 800, 456);
    let mut pixels = vec![0; (area.width * area.height) as usize];
    let mut next = "en";
    probe::in_every_language(|tag| {
        assert_eq!(tag, next);
        next = next_language();
        assert_eq!(UI.language_tag(), tag);
        for category in [3, 8] {
            for percent in nieuw_os_input_core::wire::TEXT_STEPS {
                let mut state = Settings::new();
                state.text_percent = percent;
                state.select(category);
                let mut view = View {
                    query: "",
                    focus: 0,
                    reduced_motion: false,
                    pointer: (PointerSize::Standard, false),
                    app_count: 5,
                    network_detail: "",
                    persistent: true,
                    kept: UI.saved(),
                };
                view.focus = state
                    .controls(area, 1, view)
                    .iter()
                    .flatten()
                    .position(|c| c.target == Target::TextSize)
                    .unwrap();
                state.settle(area, 1, view);
                let entry = state.controls(area, 1, view)[view.focus].unwrap();
                assert!(
                    entry.bounds.width > 0 && entry.label.contains(&percent.to_string()),
                    "{tag} {percent}"
                );
                let mut canvas = Canvas::new(area, &mut pixels).unwrap();
                let texts = probe::record(|| state.draw(&mut canvas, area, 1, view));
                let mut faults = probe::faults(&texts);
                faults.extend(probe::overlaps(&texts));
                assert!(faults.is_empty(), "{tag} {category} {percent}: {faults:?}");
            }
        }
    });
    assert_eq!(next, "en");
}
