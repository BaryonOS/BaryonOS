//! The clock shows the time of the chosen zone. Host evidence only.
use nieuw_os_graphics::{text::labels::UI, Canvas, Rect};
use nieuw_os_settings_core::{zones, Settings as Record, Theme, Zone};
use nieuw_os_settings_volume_example::{
    encode,
    proto::{self, COMMITTED, FAILED},
};
use nieuw_os_window_session::shell::{Page, Shell};

const D: (u32, u32, u32) = (1280, 720, 1);
const PID: u64 = 77;
/// 23:30 UTC on 30 June 2026 and on 31 December 2026.
const SUMMER: i64 = 1_782_862_200;
const WINTER: i64 = 1_798_759_800;

fn click(shell: &mut Shell, label: &str) {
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

#[test]
fn a_stored_zone_moves_the_clock_and_the_date() {
    let plain = Record::new(Theme::Dark, 100, false).unwrap();
    let mut shell = desktop(plain);
    assert_eq!((shell.clock(), shell.date()), ("23:30", "2026-06-30"));
    shell.open(Page::Settings);
    click(&mut shell, UI.time_language());
    click(&mut shell, UI.zone_utc());
    // Nothing moves before the choice is stored.
    assert_eq!(answer(&mut shell, FAILED, Some(plain)).zone(), Zone::Azores);
    answer(&mut shell, COMMITTED, Some(plain));
    assert_eq!(shell.clock(), "23:30");

    let mut wanted = plain;
    for (label, clock, date) in [
        (UI.zone_utc(), "23:30", "2026-06-30"),
        (UI.zone_azores(), "00:30", "2026-07-01"),
        (UI.zone_western(), "01:30", "2026-07-01"),
        (UI.zone_central(), "02:30", "2026-07-01"),
    ] {
        click(&mut shell, label);
        wanted = answer(&mut shell, COMMITTED, None);
        assert_eq!(
            (shell.clock(), shell.date()),
            (clock, date),
            "after {label}"
        );
    }
    assert_eq!(wanted, plain.with_zone(Zone::Eastern));
    shell.set_clock(Some(WINTER));
    assert_eq!((shell.clock(), shell.date()), ("01:30", "2027-01-01"));
    click(&mut shell, UI.zone_eastern());
    assert_eq!(answer(&mut shell, COMMITTED, None).zone(), Zone::Utc);
    assert_eq!((shell.clock(), shell.date()), ("23:30", "2026-12-31"));
}

/// The row steps through five zones; a place of first use is not one of them.
#[test]
fn a_press_in_settings_never_takes_a_chosen_place_away() {
    let brussels = (1..=zones::COUNT as u16)
        .find(|number| zones::name(*number) == Some("Europe/Brussels"))
        .and_then(Zone::from_number)
        .unwrap();
    let record = Record::new(Theme::Dark, 100, false).unwrap();
    let mut shell = desktop(record.with_zone(brussels));
    shell.open(Page::Settings);
    click(&mut shell, UI.time_language());
    let row = |shell: &Shell| {
        let all = shell.controls(D.0, D.1, D.2);
        let at = all.iter().flatten().position(|c| c.label == "Brussels");
        at.expect("the row names the place")
    };
    assert!(!shell.enabled(row(&shell)));
    click(&mut shell, "Brussels");
    assert_eq!(shell.take_settings_request(), None);
    assert!(!shell.enabled(row(&shell)));
    assert_eq!(shell.clock(), "01:30");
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
