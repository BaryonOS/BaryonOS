//! The clock shows the time of the chosen zone. Host evidence only.
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
use nieuw_os_graphics::{text::labels::UI, Canvas, Rect};
use nieuw_os_settings_core::{zones, Settings as Record, Theme, Zone};
use nieuw_os_settings_volume_example::{
    encode,
    proto::{self, COMMITTED, FAILED},
};
use nieuw_os_window_session::shell::{Page, Shell};
use ui_core::{KeyAction, KeyboardEvent, PhysicalKey};

const D: (u32, u32, u32) = (1280, 720, 1);
const PID: u64 = 77;
/// 23:30 UTC on 30 June 2026 and on 31 December 2026.
const SUMMER: i64 = 1_782_862_200;
const WINTER: i64 = 1_798_759_800;

/// A click of its own, long after the one before.
fn click(shell: &mut Shell, label: &str) {
    wait(shell);
    click_at_once(shell, label);
}
fn wait(shell: &mut Shell) {
    static CLOCK: AtomicU64 = AtomicU64::new(0);
    shell.advance_time(CLOCK.fetch_add(1_000, Relaxed));
}
fn click_at_once(shell: &mut Shell, label: &str) {
    let controls = shell.controls(D.0, D.1, D.2);
    let found = controls.iter().flatten().find(|c| c.label == label);
    let b = found.unwrap_or_else(|| panic!("missing {label}")).bounds;
    let p = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
    shell.mouse(p, true, true, D.0, D.1, D.2);
    shell.mouse(p, false, false, D.0, D.1, D.2);
}

/// The settings service answers the waiting request; `None` stores what was asked.
fn answer(shell: &mut Shell, status: u64, stored: Option<Record>) -> Record {
    let mut frame = shell.take_settings_request().expect("a request");
    let asked = proto::parse_request(&frame).unwrap().value;
    let op = u16::from_le_bytes([frame[6], frame[7]]) | proto::REPLY;
    frame[6..8].copy_from_slice(&op.to_le_bytes());
    frame[24..32].copy_from_slice(&status.to_le_bytes());
    frame[32..40].copy_from_slice(&stored.map_or(asked, encode).to_le_bytes());
    assert!(shell.settings_reply(PID, 0, proto::TAG, &frame));
    proto::decode(asked).unwrap_or(proto::defaults())
}

fn desktop(stored: Record) -> Shell {
    let mut shell = Shell::new(false);
    shell.open(Page::Desktop);
    shell.set_clock(Some(SUMMER));
    shell.connect_settings(PID, 9, 300, 0);
    answer(&mut shell, COMMITTED, Some(stored));
    shell
}

#[test]
fn the_desktop_names_utc_until_another_zone_is_chosen() {
    const WINTER: i64 = SUMMER - 181 * 86400;
    let plain = Record::new(Theme::Dark, 100, false).unwrap();
    assert_eq!(desktop(plain).named_clock(), "23:30 UTC");
    // In winter the time in Lisbon is the same, and only the name goes.
    let mut shell = desktop(plain.with_zone(Zone::Western));
    assert!(shell.set_clock(Some(WINTER)));
    assert_eq!((shell.clock(), shell.named_clock()), ("23:30", "23:30"));
    let mut shell = desktop(plain);
    shell.set_clock(None);
    assert_eq!(shell.named_clock(), "--:--");
}

/// The page Time and language, with the row that starts with `label`.
fn row(shell: &Shell, label: &str) -> Option<String> {
    let all = shell.controls(D.0, D.1, D.2);
    let mut rows = all.iter().flatten().map(|c| c.label);
    rows.find(|l| l.starts_with(label)).map(String::from)
}
fn focused(shell: &Shell) -> String {
    let all = shell.controls(D.0, D.1, D.2);
    all[shell.focus()].unwrap().label.to_owned()
}
fn press(shell: &mut Shell, keys: &[PhysicalKey]) {
    for &key in keys {
        for action in [KeyAction::Press, KeyAction::Release] {
            let modifiers = Default::default();
            let event = KeyboardEvent {
                key,
                action,
                modifiers,
            };
            shell.key(event, D.0, D.1, D.2);
        }
    }
}
const BRUSSELS: [PhysicalKey; 6] = {
    use PhysicalKey::*;
    [B, R, U, S, Enter, Enter]
};
fn brussels() -> Zone {
    let found = (1..=zones::COUNT as u16)
        .find(|number| zones::name(*number) == Some("Europe/Brussels"))
        .and_then(Zone::from_number);
    found.unwrap()
}

#[test]
fn a_place_chosen_in_settings_moves_the_clock_and_can_go_back() {
    // The names of documents stay off the desktop through every step.
    let plain = Record::new(Theme::Dark, 100, false).unwrap();
    let plain = plain.with_hide_documents(true);
    let mut shell = desktop(plain);
    assert_eq!((shell.clock(), shell.date()), ("23:30", "2026-06-30"));
    shell.open(Page::Settings);
    click(&mut shell, UI.time_language());
    // In no place there is no time to compare with: the place comes first.
    for label in [UI.set_clock(), UI.zone_utc()] {
        click(&mut shell, label);
        assert_eq!(shell.page(), Page::Place);
        // The second half of a double click changes nothing.
        let before = shell.focus();
        click_at_once(&mut shell, UI.place_none());
        assert_eq!((shell.page(), shell.focus()), (Page::Place, before));
        press(&mut shell, &[PhysicalKey::Escape]);
        assert_eq!(shell.page(), Page::Settings);
    }
    press(&mut shell, &[PhysicalKey::Enter]);
    assert!(shell.shows_desktop());
    press(&mut shell, &BRUSSELS);
    // Back on the row, and nothing moves before the choice is stored.
    assert_eq!((shell.page(), shell.clock()), (Page::Settings, "23:30"));
    assert_eq!(focused(&shell), UI.zone_utc());
    assert_eq!(answer(&mut shell, FAILED, Some(plain)).zone(), brussels());
    answer(&mut shell, COMMITTED, Some(plain));
    assert_eq!(shell.clock(), "23:30");
    assert_eq!(shell.notice(), UI.settings_not_saved());

    press(&mut shell, &[PhysicalKey::Enter]);
    press(&mut shell, &BRUSSELS);
    assert_eq!(
        answer(&mut shell, COMMITTED, None),
        plain.with_zone(brussels())
    );
    assert_eq!((shell.clock(), shell.date()), ("01:30", "2026-07-01"));
    assert_eq!(focused(&shell), "Time zone · Brussels");
    shell.set_clock(Some(WINTER));
    assert_eq!((shell.clock(), shell.date()), ("00:30", "2027-01-01"));
    // A look at the page keeps the way back.
    press(&mut shell, &[PhysicalKey::Enter, PhysicalKey::Escape]);
    click(&mut shell, UI.undo_change());
    assert_eq!(answer(&mut shell, COMMITTED, None), plain);
    assert_eq!((shell.clock(), shell.date()), ("23:30", "2026-12-31"));
}

#[test]
fn showing_the_documents_keeps_the_place() {
    let stored = Record::new(Theme::Dark, 100, false).unwrap();
    let stored = stored.with_zone(brussels()).with_hide_documents(true);
    let mut shell = desktop(stored);
    shell.open(Page::Settings);
    click(&mut shell, UI.privacy());
    click(&mut shell, UI.desktop_documents());
    assert_eq!(
        answer(&mut shell, COMMITTED, None),
        stored.with_hide_documents(false)
    );
    assert_eq!(shell.clock(), "01:30");
}

#[test]
fn a_choice_during_a_save_is_never_dropped_in_silence() {
    let stored = (Record::new(Theme::Dark, 100, false).unwrap()).with_zone(brussels());
    let mut shell = desktop(stored);
    shell.open(Page::Settings);
    click(&mut shell, UI.time_language());
    click(&mut shell, "Time zone · Brussels");
    click(&mut shell, UI.place_none());
    // Brussels again, which is still what the clock shows.
    press(&mut shell, &[PhysicalKey::Enter]);
    press(&mut shell, &BRUSSELS);
    assert_eq!(shell.notice(), UI.settings_not_saved());
    answer(&mut shell, COMMITTED, None);
    assert_eq!(shell.named_clock(), "23:30 UTC");
    assert_eq!(shell.notice(), UI.settings_not_saved());
}

#[test]
fn leaving_the_place_page_changes_nothing_and_no_place_is_a_choice() {
    let stored = (Record::new(Theme::Dark, 100, false).unwrap()).with_zone(brussels());
    let mut shell = desktop(stored);
    let open = |shell: &mut Shell| {
        shell.open(Page::Settings);
        click(shell, UI.time_language());
        click(shell, "Time zone · Brussels");
        assert_eq!(shell.page(), Page::Place);
    };
    open(&mut shell);
    press(&mut shell, &[PhysicalKey::P, PhysicalKey::Escape]);
    assert_eq!(shell.page(), Page::Settings);
    assert_eq!(focused(&shell), "Time zone · Brussels");
    open(&mut shell);
    click(&mut shell, UI.editor_back());
    assert_eq!(shell.page(), Page::Settings);
    // A click beside the page leads to the desktop, as for Settings.
    open(&mut shell);
    wait(&mut shell);
    shell.mouse((5, D.1 - 60), true, true, D.0, D.1, D.2);
    shell.mouse((5, D.1 - 60), false, false, D.0, D.1, D.2);
    assert_eq!(shell.page(), Page::Desktop);
    // First use from the session page stays closed for a computer in use.
    shell.open(Page::Place);
    assert_eq!(shell.page(), Page::Users);
    assert_eq!(shell.take_settings_request(), None);

    let mut shell = desktop(stored);
    open(&mut shell);
    click(&mut shell, UI.place_none());
    assert_eq!(answer(&mut shell, COMMITTED, None).zone(), Zone::None);
    assert_eq!(shell.named_clock(), "23:30 UTC");
}

#[test]
fn the_clock_is_put_right_in_settings() {
    let stored = (Record::new(Theme::Dark, 100, false).unwrap()).with_zone(brussels());
    let mut shell = desktop(stored);
    assert_eq!(shell.clock(), "01:30");
    let choose = |shell: &mut Shell| {
        use PhysicalKey::*;
        press(shell, &[Digit2, Digit3, Digit3, Digit0, Enter, Enter]);
        assert_eq!(shell.page(), Page::Settings);
        assert_eq!(focused(shell), UI.set_clock());
        let asked = shell.take_settings_request().expect("a request");
        assert_eq!(proto::parse_request(&asked).unwrap().op, proto::OP_CORRECT);
        asked
    };
    shell.open(Page::Settings);
    click(&mut shell, UI.time_language());
    click(&mut shell, UI.set_clock());
    assert_eq!(shell.page(), Page::Time);
    let reply = |shell: &mut Shell, mut frame: [u8; proto::SIZE], status: u64| {
        let quarters = proto::parse_request(&frame).unwrap().value as u8 as i8;
        let op = u16::from_le_bytes([frame[6], frame[7]]) | proto::REPLY;
        frame[6..8].copy_from_slice(&op.to_le_bytes());
        frame[24..32].copy_from_slice(&status.to_le_bytes());
        frame[32..40].copy_from_slice(&encode(stored).to_le_bytes());
        frame[41] = quarters as u8;
        assert!(shell.settings_reply(PID, 0, proto::TAG, &frame));
        quarters
    };
    // Not stored: the clock stays, and the notice stays after the record is read again.
    let asked = choose(&mut shell);
    assert_eq!(reply(&mut shell, asked, FAILED), -8);
    answer(&mut shell, COMMITTED, Some(stored));
    assert_eq!(shell.clock(), "01:30");
    assert_eq!(shell.notice(), UI.settings_not_saved());

    // Undo would now bring back the place, and not the clock.
    click(&mut shell, "Time zone · Brussels");
    use PhysicalKey::*;
    press(&mut shell, &[B, E, R, L, I, N, Enter, Enter]);
    answer(&mut shell, COMMITTED, None);
    assert!(row(&shell, UI.undo_change()).is_some());
    // A correction that is refused takes nothing back.
    click(&mut shell, UI.set_clock());
    let asked = choose(&mut shell);
    reply(&mut shell, asked, FAILED);
    answer(
        &mut shell,
        COMMITTED,
        Some(stored.with_zone(Zone::from_number(4).unwrap())),
    );
    assert!(row(&shell, UI.undo_change()).is_some());
    click(&mut shell, UI.set_clock());
    let asked = choose(&mut shell);
    assert_eq!(reply(&mut shell, asked, COMMITTED), -8);
    assert_eq!((shell.clock(), shell.date()), ("23:30", "2026-06-30"));
    assert_eq!(shell.notice(), "");
    // It describes the computer: there is nothing to undo.
    assert_eq!(row(&shell, UI.undo_change()), None);
    // Without a clock the page has nothing to compare with.
    shell.set_clock(None);
    click(&mut shell, UI.set_clock());
    assert_eq!(shell.page(), Page::Settings);
    assert_eq!(shell.notice(), UI.clock_unset());
}

#[test]
fn a_reset_and_the_ends_of_the_calendar_keep_a_true_clock() {
    let stored = Record::new(Theme::Light, 100, true)
        .unwrap()
        .with_zone(Zone::Azores);
    let mut shell = desktop(stored);
    shell.open(Page::Settings);
    click(&mut shell, UI.accessibility());
    // First what would change, then the change.
    click(&mut shell, UI.reset_settings());
    click(&mut shell, UI.reset_settings());
    let reset = answer(&mut shell, COMMITTED, None);
    assert_eq!(reset, proto::defaults().with_zone(Zone::Azores));
    // An hour before the first or after the last day there is no time to show.
    shell.set_clock(Some(0));
    assert_eq!((shell.clock(), shell.clock_valid()), ("--:--", false));
    let mut east = desktop(stored.with_zone(Zone::Eastern));
    east.set_clock(Some(253_402_300_799));
    assert_eq!((east.clock(), east.clock_valid()), ("--:--", false));
}

#[test]
fn the_lock_page_says_utc_only_for_universal_time() {
    let plain = Record::new(Theme::Dark, 100, false).unwrap();
    let lock = |zone, unix| {
        let mut shell = desktop(plain.with_zone(zone));
        shell.set_clock(Some(unix));
        shell.open(Page::Lock);
        let mut pixels = vec![0; (D.0 * D.1) as usize];
        let mut canvas = Canvas::new(Rect::new(0, 0, D.0, D.1), &mut pixels).unwrap();
        shell.render(&mut canvas, D.0, D.1, D.2, 0);
        (String::from(shell.clock()), pixels)
    };
    let (utc, lisbon) = (lock(Zone::Utc, WINTER), lock(Zone::Western, WINTER));
    assert_eq!(utc.0, lisbon.0);
    assert!(utc.1 != lisbon.1, "one of them says UTC");
    assert!(lisbon == lock(Zone::Central, WINTER - 3600));
}
