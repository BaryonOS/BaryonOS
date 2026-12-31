//! The shell's client of the resident settings service (#1198 part C), driven
//! through the real Settings controls. Host evidence only: the native link
//! (kernel window_settings.rs) has its own runs; nothing here demonstrates
//! persistence on the running OS.
use nieuw_os_graphics::text::labels::UI;
use nieuw_os_sdk_runtime::SYSTEM_REPLY_TICKS;
use nieuw_os_settings_core::{Contrast, PointerSize, Settings as Record, Theme as RecordTheme};
use nieuw_os_settings_volume_example::{
    encode,
    proto::{self, Request, COMMITTED, DEFAULTED, FAILED, REJECTED, UNAVAILABLE},
};
use nieuw_os_window_session::{
    boot::Bootstrap,
    settings::{self, Theme},
    shell::{Chrome, Command, Page, Shell},
};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

const D: (u32, u32, u32) = (1280, 720, 1);
const PID: u64 = 77;
const EPOCH: u64 = 9;
const TIMEOUT: u64 = 300;

fn key(shell: &mut Shell, key: PhysicalKey) {
    let event = KeyboardEvent {
        key,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers::default(),
    };
    shell.key(event, D.0, D.1, D.2);
}
fn enter() -> Shell {
    let mut shell = Shell::new(false);
    for k in [
        PhysicalKey::F3,
        PhysicalKey::I,
        PhysicalKey::N,
        PhysicalKey::S,
        PhysicalKey::Enter,
    ] {
        key(&mut shell, k);
    }
    assert_eq!(shell.page(), Page::Settings);
    // Accessibility holds both the theme and the motion control.
    click(&mut shell, UI.accessibility());
    shell
}
// At 125% longer labels can replace the sidebar with a page picker.
// Clicking the current heading then opens the list instead of the page.
fn select_category(shell: &mut Shell, label: &str) {
    let current = shell.settings().heading("");
    if label != current {
        if !shell
            .controls(D.0, D.1, D.2)
            .iter()
            .flatten()
            .any(|c| c.label == label && c.bounds.width != 0)
        {
            click(shell, current);
        }
        click(shell, label);
    }
    assert_eq!(shell.settings().heading(""), label);
}
fn click(shell: &mut Shell, label: &str) {
    let b = shell
        .controls(D.0, D.1, D.2)
        .into_iter()
        .flatten()
        .find(|c| c.label == label)
        .unwrap_or_else(|| panic!("missing {label}"))
        .bounds;
    assert!(b.width > 0 && b.height > 0, "hidden {label}");
    let p = (
        (b.x + b.width as i32 / 2) as u32,
        (b.y + b.height as i32 / 2) as u32,
    );
    shell.mouse(p, true, true, D.0, D.1, D.2);
    let effect = shell.mouse(p, false, false, D.0, D.1, D.2);
    assert_eq!(effect.command, Command::None);
}
/// Asks for the defaults and, when something would change, takes the whole proposal.
fn reset(shell: &mut Shell) {
    click(shell, UI.reset_settings());
    let open = |c: &nieuw_os_window_session::shell::Control| c.label == UI.editor_cancel();
    if shell.controls(D.0, D.1, D.2).iter().flatten().any(open) {
        click(shell, UI.reset_settings());
    }
}
fn theme_label(shell: &Shell) -> &'static str {
    match shell.settings().theme() {
        Theme::Dark => UI.dark(),
        Theme::Light => UI.light(),
        Theme::Contrast => UI.contrast(),
    }
}
fn motion_label(shell: &Shell) -> &'static str {
    use nieuw_os_settings_core::Motion;
    match shell.motion() {
        Motion::Normal => UI.reduce(),
        Motion::Reduced => UI.reduce_on(),
        Motion::None => UI.motion_normal(),
    }
}
fn click_theme(shell: &mut Shell) {
    let label = theme_label(shell);
    click(shell, label);
}
fn click_motion(shell: &mut Shell) {
    let label = motion_label(shell);
    click(shell, label);
}
fn record(theme: RecordTheme, scale: u16, motion: bool, contrast: Contrast) -> u64 {
    encode(
        Record::new(theme, scale, motion)
            .unwrap()
            .with_contrast(contrast),
    )
}
fn reply(frame: &[u8; proto::SIZE], status: u64, value: u64) -> [u8; proto::SIZE] {
    let mut out = *frame;
    let op = u16::from_le_bytes([out[6], out[7]]) | proto::REPLY;
    out[6..8].copy_from_slice(&op.to_le_bytes());
    out[24..32].copy_from_slice(&status.to_le_bytes());
    out[32..40].copy_from_slice(&value.to_le_bytes());
    out
}
fn deliver(shell: &mut Shell, frame: &[u8; proto::SIZE], status: u64, value: u64) -> bool {
    shell.settings_reply(PID, 0, proto::TAG, &reply(frame, status, value))
}
fn request(shell: &mut Shell) -> (Request, [u8; proto::SIZE]) {
    let frame = shell.take_settings_request().expect("a request is queued");
    (proto::parse_request(&frame).unwrap(), frame)
}
/// A settings page connected to a service that answered GET with `value`.
fn connected(status: u64, value: u64) -> Shell {
    let mut shell = enter();
    shell.connect_settings(PID, EPOCH, TIMEOUT, 0);
    let (get, frame) = request(&mut shell);
    assert_eq!((get.op, get.id, get.epoch), (proto::OP_GET, 1, EPOCH));
    assert!(deliver(&mut shell, &frame, status, value));
    shell
}
fn committed_light() -> u64 {
    record(RecordTheme::Light, 125, false, Contrast::Standard)
}

#[test]
fn get_committed_applies_theme_and_motion_without_a_notice() {
    let shell = connected(COMMITTED, committed_light());
    assert_eq!(shell.settings().theme(), Theme::Light);
    assert_eq!(
        shell.chrome().palette,
        nieuw_os_graphics::theme::ORBITAAL_LIGHT
    );
    assert!(!shell.reduced_motion);
    assert_eq!(shell.notice(), "");
}

/// Only a start that keeps choices shows that there is a drive that keeps them.
#[test]
fn devices_names_the_drive_only_where_choices_are_kept() {
    for (status, value, known) in [
        (COMMITTED, committed_light(), true),
        (UNAVAILABLE, 0, false),
    ] {
        let mut shell = connected(status, value);
        shell.open(Page::Settings);
        let controls = shell.controls(1280, 720, 1);
        let devices = controls.iter().flatten().find(|c| c.label == UI.devices());
        let b = devices.unwrap().bounds;
        let at = (b.x as u32 + 4, b.y as u32 + 4);
        shell.mouse(at, true, true, 1280, 720, 1);
        shell.mouse(at, false, false, 1280, 720, 1);
        assert_eq!(shell.detail(), UI.devices_input());
        assert_eq!(
            shell.lines().contains(&UI.devices_drive()),
            // A try-out keeps nothing, so it never names the drive.
            known && !cfg!(feature = "try-session"),
            "{status}"
        );
    }
}

#[test]
fn the_builtin_motion_default_matches_the_service_default() {
    assert!(proto::defaults().reduced_motion());
    assert_eq!(enter().reduced_motion, proto::defaults().reduced_motion());
}

#[test]
fn get_defaulted_applies_defaults_and_explains_it() {
    let shell = connected(DEFAULTED, encode(proto::defaults()));
    assert_eq!(shell.settings().theme(), Theme::Dark);
    assert!(shell.reduced_motion);
    assert_eq!(shell.notice(), UI.settings_defaulted());
}

#[test]
fn unavailable_with_a_record_cannot_consume_the_pending_get() {
    let mut shell = enter();
    shell.connect_settings(PID, EPOCH, TIMEOUT, 0);
    let (_, frame) = request(&mut shell);
    assert!(!deliver(&mut shell, &frame, UNAVAILABLE, committed_light()));
    assert_eq!(shell.settings_report(), 0);
    assert!(deliver(&mut shell, &frame, COMMITTED, committed_light()));
    assert_eq!(shell.settings().theme(), Theme::Light);
}

#[test]
fn get_unavailable_or_silent_keeps_builtin_defaults_and_shows_the_error() {
    let shell = connected(UNAVAILABLE, 0);
    assert_eq!(shell.settings().theme(), Theme::Dark);
    assert!(shell.reduced_motion);
    assert_eq!(shell.notice(), UI.no_settings());
    // Reported as unavailable: no record and no defaults are shown as saved.
    assert_eq!(shell.settings_report(), settings::UNAVAILABLE);

    let mut shell = enter();
    shell.connect_settings(PID, EPOCH, TIMEOUT, 10);
    assert!(shell.take_settings_request().is_some());
    assert!(!shell.settings_tick(10 + TIMEOUT - 1));
    assert_eq!(shell.notice(), "");
    assert!(shell.settings_tick(10 + TIMEOUT));
    assert_eq!(shell.notice(), UI.no_settings());
    assert!(shell.reduced_motion);
    // A silent service is not an answered UNAVAILABLE.
    assert_eq!(shell.settings_report(), 0);
}
#[test]
fn an_unavailable_boot_read_recovers_at_the_existing_read_interval() {
    let mut shell = connected(UNAVAILABLE, 0);
    assert!(!shell.settings_tick(TIMEOUT - 1));
    assert!(shell.take_settings_request().is_none());
    shell.settings_tick(TIMEOUT);
    let (get, frame) = request(&mut shell);
    assert_eq!((get.op, get.id, get.epoch), (proto::OP_GET, 2, EPOCH));
    assert_eq!(shell.settings_report(), settings::UNAVAILABLE);
    assert_eq!(shell.notice(), UI.no_settings());
    assert!(!deliver(&mut shell, &frame, UNAVAILABLE, 0));
    shell.settings_tick(TIMEOUT * 2 - 1);
    assert!(shell.take_settings_request().is_none());
    shell.settings_tick(TIMEOUT * 2);
    let (next, recovered) = request(&mut shell);
    assert_eq!((next.op, next.id), (proto::OP_GET, 3));
    assert!(!deliver(&mut shell, &frame, COMMITTED, committed_light()));
    assert!(deliver(
        &mut shell,
        &recovered,
        COMMITTED,
        committed_light()
    ));
    assert_eq!(shell.settings_report(), committed_light() | settings::SHOWN);
    assert_eq!(shell.settings().theme(), Theme::Light);
    assert_eq!(shell.notice(), "");
    shell.settings_tick(TIMEOUT * 20);
    assert!(shell.take_settings_request().is_none());
}
#[test]
fn a_refused_boot_read_retry_stays_unavailable_without_more_requests() {
    let mut shell = connected(UNAVAILABLE, 0);
    shell.settings_tick(TIMEOUT);
    let (retry, _) = request(&mut shell);
    assert_eq!(retry.op, proto::OP_GET);
    shell.settings_send_failed();
    for now in [TIMEOUT * 2, TIMEOUT * 20] {
        shell.settings_tick(now);
        assert!(shell.take_settings_request().is_none());
        assert_eq!(shell.settings_report(), settings::UNAVAILABLE);
    }
}
#[test]
fn repeated_unavailable_reads_do_not_request_repainting_the_same_view() {
    let mut shell = connected(UNAVAILABLE, 0);
    for now in [TIMEOUT, TIMEOUT * 2, TIMEOUT * 3] {
        assert!(
            !shell.settings_tick(now),
            "a background retry must leave the already shown failure unchanged"
        );
        let (get, frame) = request(&mut shell);
        assert_eq!(get.op, proto::OP_GET);
        assert!(
            !deliver(&mut shell, &frame, UNAVAILABLE, 0),
            "the same unavailable reply must not invalidate a completed frame"
        );
        assert_eq!(shell.notice(), UI.no_settings());
        assert_eq!(shell.settings_report(), settings::UNAVAILABLE);
    }
}

/// A disk may take 30 s for one flush, and a save needs three (issue 1855).
#[test]
fn a_slow_save_says_that_it_runs_until_the_service_answers() {
    let mut shell = connected(COMMITTED, committed_light());
    click_theme(&mut shell);
    let (set, frame) = request(&mut shell);
    assert!(!shell.settings_tick(99));
    assert_eq!(shell.notice(), "");
    assert!(shell.settings_tick(100));
    assert_eq!(shell.notice(), UI.fs_saving());
    assert!(!shell.settings_tick(SYSTEM_REPLY_TICKS - 1));
    assert_eq!(shell.notice(), UI.fs_saving());
    assert_eq!(shell.settings().theme(), Theme::Light, "not shown as saved");
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    assert_ne!(shell.settings().theme(), Theme::Light);
    assert_eq!(shell.notice(), "");

    click_theme(&mut shell);
    let _ = request(&mut shell);
    assert!(shell.settings_tick(2 * SYSTEM_REPLY_TICKS));
    assert_eq!(shell.notice(), UI.settings_not_saved());
}

#[test]
fn an_expired_get_is_never_dispatched_after_a_delayed_turn() {
    let mut shell = enter();
    shell.connect_settings(PID, EPOCH, TIMEOUT, 0);
    // The first event-loop turn runs after the boot request expired.
    assert!(shell.settings_tick(TIMEOUT));
    let (get, frame) = request(&mut shell);
    assert_eq!((get.op, get.id), (proto::OP_GET, 2));
    assert!(deliver(&mut shell, &frame, COMMITTED, committed_light()));
    assert_eq!(shell.settings().theme(), Theme::Light);
    assert!(!shell.reduced_motion);

    // A resync after a lost SET also expires before dispatch. Keep the record.
    click_theme(&mut shell);
    let (lost, _) = request(&mut shell);
    assert!(shell.settings_tick(TIMEOUT + SYSTEM_REPLY_TICKS));
    assert!(!shell.settings_tick(TIMEOUT * 2 + SYSTEM_REPLY_TICKS));
    assert_eq!(shell.settings().theme(), Theme::Light);
    assert_eq!(shell.notice(), UI.settings_not_saved());

    // The save may still have landed: ask until the service answers.
    let (get, frame) = request(&mut shell);
    assert_eq!(get.op, proto::OP_GET);
    assert!(deliver(&mut shell, &frame, COMMITTED, lost.value));
    assert_ne!(shell.settings().theme(), Theme::Light);
    assert_eq!(shell.notice(), "");
}

#[test]
fn a_boot_get_that_outlasts_the_volume_mount_is_retried() {
    // The service answers only after the volume mounts: the first GET expires,
    // its late answer is ignored, and the retry loads the stored record.
    let mut shell = enter();
    shell.connect_settings(PID, EPOCH, TIMEOUT, 0);
    let first = shell.take_settings_request().unwrap();
    assert!(shell.settings_tick(TIMEOUT));
    assert_eq!(shell.notice(), UI.no_settings());
    let (get, frame) = request(&mut shell);
    assert_eq!((get.op, get.id), (proto::OP_GET, 2));
    assert!(!deliver(&mut shell, &first, COMMITTED, committed_light()));
    assert!(deliver(&mut shell, &frame, COMMITTED, committed_light()));
    assert_eq!(shell.settings().theme(), Theme::Light);
    assert!(!shell.reduced_motion);
    assert_eq!(shell.notice(), "");
    // Once a record is confirmed, a lost GET keeps it. It is repeated only after a
    // SET without an answer: a refused one settled that nothing was saved.
    click_theme(&mut shell);
    let (set, frame) = request(&mut shell);
    assert!(deliver(&mut shell, &frame, FAILED, set.value));
    let _ = request(&mut shell);
    assert!(!shell.settings_tick(2_000_000));
    assert!(shell.take_settings_request().is_none());

    // A refused send means the service is gone: no retry, defaults stay.
    let mut shell = enter();
    shell.connect_settings(PID, EPOCH, TIMEOUT, 0);
    assert!(shell.take_settings_request().is_some());
    assert!(shell.settings_send_failed());
    assert!(shell.take_settings_request().is_none());
    assert!(shell.reduced_motion);
}

#[test]
fn a_theme_change_keeps_the_stored_pointer_settings() {
    let stored = encode(
        Record::new(RecordTheme::Light, 125, false)
            .unwrap()
            .with_pointer(PointerSize::ExtraLarge, true),
    );
    let mut shell = connected(COMMITTED, stored);
    click_theme(&mut shell);
    let (set, _) = request(&mut shell);
    let wanted = proto::decode(set.value).unwrap();
    assert_eq!(wanted.pointer_size(), PointerSize::ExtraLarge);
    assert!(wanted.keep_pointer_visible());
}

#[test]
fn a_committed_value_only_changes_the_view_on_the_committed_reply() {
    let mut shell = connected(COMMITTED, committed_light());
    click_theme(&mut shell);
    let (set, frame) = request(&mut shell);
    assert_eq!((set.op, set.id), (proto::OP_SET, 2));
    // Light -> Contrast; the stored text scale (125) is carried over.
    let wanted = proto::decode(set.value).unwrap();
    assert_eq!(wanted.contrast(), Contrast::High);
    assert_eq!(wanted.text_scale_percent(), 125);
    assert_eq!(
        shell.settings().theme(),
        Theme::Light,
        "not before COMMITTED"
    );
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    assert_eq!(shell.settings().theme(), Theme::Contrast);
}

#[test]
fn the_reply_value_wins_over_the_requested_one() {
    let mut shell = connected(COMMITTED, committed_light());
    click_theme(&mut shell);
    let (_, frame) = request(&mut shell);
    let other = record(RecordTheme::Dark, 125, false, Contrast::Standard);
    assert!(deliver(&mut shell, &frame, COMMITTED, other));
    assert_eq!(shell.settings().theme(), Theme::Dark);
}

#[test]
fn failed_rejected_unavailable_or_silent_writes_are_never_shown_as_saved() {
    for status in [FAILED, REJECTED, UNAVAILABLE, DEFAULTED] {
        for motion in [false, true] {
            let mut shell = connected(COMMITTED, committed_light());
            if motion {
                click_motion(&mut shell);
            } else {
                click_theme(&mut shell);
            }
            let (set, frame) = request(&mut shell);
            assert_eq!(shell.notice(), "", "no confirmation before the reply");
            let value = if status == UNAVAILABLE {
                assert!(!deliver(&mut shell, &frame, status, set.value));
                0
            } else {
                set.value
            };
            assert!(deliver(&mut shell, &frame, status, value));
            assert_eq!(shell.settings().theme(), Theme::Light, "{status}");
            assert_eq!(shell.chrome(), Chrome::LIGHT, "{status}");
            assert!(!shell.reduced_motion, "{status}");
            assert_eq!(shell.notice(), UI.settings_not_saved());
        }
    }
    let mut shell = connected(COMMITTED, committed_light());
    click_theme(&mut shell);
    let (_, late) = request(&mut shell);
    assert!(shell.settings_tick(1_000_000));
    assert_eq!(shell.settings().theme(), Theme::Light);
    assert_eq!(shell.notice(), UI.settings_not_saved());
    // The answer to a timed-out request can no longer match anything.
    let value = committed_light();
    assert!(!deliver(&mut shell, &late, COMMITTED, value));
    assert_eq!(shell.settings().theme(), Theme::Light);
}

#[test]
fn a_failed_write_resyncs_from_the_service() {
    // The service committed the SET but its reply was lost: the resync GET shows it.
    let mut shell = connected(COMMITTED, committed_light());
    click_theme(&mut shell);
    let (set, _) = request(&mut shell);
    assert!(shell.settings_tick(1_000_000));
    assert_eq!(shell.notice(), UI.settings_not_saved());
    let (get, frame) = request(&mut shell);
    assert_eq!((get.op, get.id), (proto::OP_GET, 3));
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    assert_eq!(shell.settings().theme(), Theme::Contrast);
    assert_eq!(shell.notice(), "", "it was saved after all");

    // The write really failed: the resync confirms the old value and the notice stays.
    let mut shell = connected(COMMITTED, committed_light());
    click_motion(&mut shell);
    let (set, frame) = request(&mut shell);
    assert!(deliver(&mut shell, &frame, FAILED, set.value));
    let (_, frame) = request(&mut shell);
    assert!(deliver(&mut shell, &frame, COMMITTED, committed_light()));
    assert!(!shell.reduced_motion);
    assert_eq!(shell.notice(), UI.settings_not_saved());

    // The resync itself is lost: the write is still reported as not saved.
    let mut shell = connected(COMMITTED, committed_light());
    click_theme(&mut shell);
    let _ = request(&mut shell);
    assert!(shell.settings_tick(1_000_000));
    let _ = request(&mut shell);
    assert!(!shell.settings_tick(2_000_000));
    assert_eq!(shell.settings().theme(), Theme::Light);
    assert_eq!(shell.notice(), UI.settings_not_saved());
}

#[test]
fn a_corrupt_committed_value_is_not_applied() {
    let mut shell = connected(COMMITTED, committed_light());
    click_theme(&mut shell);
    let (_, frame) = request(&mut shell);
    assert!(deliver(&mut shell, &frame, COMMITTED, 0xff));
    assert_eq!(shell.settings().theme(), Theme::Light);
    assert_eq!(shell.notice(), UI.settings_not_saved());
}

#[test]
fn replies_that_are_not_the_awaited_one_are_ignored() {
    let mut shell = enter();
    shell.connect_settings(PID, EPOCH, TIMEOUT, 0);
    let (get, frame) = request(&mut shell);
    let good = reply(&frame, COMMITTED, committed_light());
    let mut wrong_id = good;
    wrong_id[8..16].copy_from_slice(&(get.id + 1).to_le_bytes());
    let mut wrong_epoch = good;
    wrong_epoch[16..24].copy_from_slice(&(EPOCH + 1).to_le_bytes());
    let mut wrong_op = good;
    wrong_op[6..8].copy_from_slice(&(proto::OP_SET | proto::REPLY).to_le_bytes());
    let mut dirty = good;
    dirty[90] = 1;
    let attempts: [(u64, usize, u64, &[u8]); 8] = [
        (PID + 1, 0, proto::TAG, &good),
        (PID, 1, proto::TAG, &good),
        (PID, 0, proto::TAG ^ 1, &good),
        (PID, 0, proto::TAG, &wrong_id),
        (PID, 0, proto::TAG, &wrong_epoch),
        (PID, 0, proto::TAG, &wrong_op),
        (PID, 0, proto::TAG, &dirty),
        (PID, 0, proto::TAG, &good[..95]),
    ];
    for (sender, caps, tag, payload) in attempts {
        assert!(!shell.settings_reply(sender, caps, tag, payload));
        assert_eq!(shell.settings().theme(), Theme::Dark);
        assert_eq!(shell.notice(), "");
    }
    // The ignored traffic did not consume the request.
    assert!(shell.settings_reply(PID, 0, proto::TAG, &good));
    assert_eq!(shell.settings().theme(), Theme::Light);
    // A replayed reply finds nothing pending.
    assert!(!shell.settings_reply(PID, 0, proto::TAG, &good));
}

#[test]
fn a_change_while_a_request_is_in_flight_is_ignored_without_visual_change() {
    let mut shell = connected(COMMITTED, committed_light());
    click_theme(&mut shell);
    let (set, frame) = request(&mut shell);
    click_motion(&mut shell);
    click_theme(&mut shell);
    assert!(shell.take_settings_request().is_none());
    assert_eq!(shell.settings().theme(), Theme::Light);
    assert!(!shell.reduced_motion);
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    assert_eq!(shell.settings().theme(), Theme::Contrast);
    // Idle again: the next change is served.
    click_motion(&mut shell);
    assert_eq!(request(&mut shell).0.op, proto::OP_SET);
}

#[test]
fn contrast_maps_to_the_contrast_theme_and_back() {
    use RecordTheme::{Dark, Light, System};
    for (theme, contrast, shown) in [
        (Dark, Contrast::Standard, Theme::Dark),
        (Light, Contrast::Standard, Theme::Light),
        (System, Contrast::Standard, Theme::Dark),
        (Dark, Contrast::High, Theme::Contrast),
        (Light, Contrast::High, Theme::Contrast),
        (System, Contrast::High, Theme::Contrast),
    ] {
        let shell = connected(COMMITTED, record(theme, 100, false, contrast));
        assert_eq!(shell.settings().theme(), shown, "{theme:?}/{contrast:?}");
    }
    // Writing each shell theme stores its documented record.
    let mut shell = connected(COMMITTED, record(Dark, 150, false, Contrast::Standard));
    for (expect_theme, expect_contrast) in [
        (Light, Contrast::Standard),
        (Dark, Contrast::High),
        (Dark, Contrast::Standard),
    ] {
        click_theme(&mut shell);
        let (set, frame) = request(&mut shell);
        let stored = proto::decode(set.value).unwrap();
        assert_eq!(
            (stored.theme(), stored.contrast()),
            (expect_theme, expect_contrast)
        );
        assert_eq!(stored.text_scale_percent(), 150);
        assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    }
    assert_eq!(shell.settings().theme(), Theme::Dark);
}

#[test]
fn theme_changes_preserve_disabled_motion_until_an_explicit_toggle() {
    use nieuw_os_settings_core::Motion;

    let initial = proto::defaults().with_motion(Motion::None);
    let mut shell = connected(COMMITTED, encode(initial));
    click_theme(&mut shell);
    let (set, frame) = request(&mut shell);
    assert_eq!(set.op, proto::OP_SET);
    assert_ne!(set.value, encode(initial));
    assert_eq!(proto::decode(set.value).unwrap().motion(), Motion::None);
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));

    click_motion(&mut shell);
    let (set, _) = request(&mut shell);
    assert_eq!(proto::decode(set.value).unwrap().motion(), Motion::Normal);
}

#[test]
fn accessibility_changes_preserve_the_stored_base_theme() {
    for (base, contrast) in [
        (RecordTheme::Light, Contrast::High),
        (RecordTheme::System, Contrast::High),
        (RecordTheme::System, Contrast::Standard),
    ] {
        let mut shell = connected(COMMITTED, record(base, 125, true, contrast));
        click_motion(&mut shell);
        let (set, frame) = request(&mut shell);
        assert_eq!(set.value, record(base, 125, false, contrast));
        assert!(deliver(&mut shell, &frame, COMMITTED, set.value));

        click(&mut shell, UI.pointer_standard());
        let (set, _) = request(&mut shell);
        let expected = Record::new(base, 125, false)
            .unwrap()
            .with_contrast(contrast)
            .with_pointer(PointerSize::Large, false);
        assert_eq!(set.value, encode(expected));
    }
}

#[test]
fn orbit_keyboard_finds_settings_but_only_an_explicit_change_can_write() {
    use nieuw_os_window_session::{keyboard::Key, orbit::Orbit};
    let (w, h, s) = D;
    for term in ["motion", "beweging"] {
        let mut shell = Shell::new(false);
        shell.connect_settings(PID, EPOCH, TIMEOUT, 0);
        let (_, get) = request(&mut shell);
        assert!(deliver(&mut shell, &get, COMMITTED, committed_light()));
        let tap = |shell: &mut Shell, b: nieuw_os_graphics::Rect| {
            let at = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
            shell.mouse(at, true, true, w, h, s);
            let e = shell.mouse(at, false, false, w, h, s);
            assert!(e.consumed);
            assert_eq!(e.command, Command::None);
        };
        tap(&mut shell, Orbit::new(w, h, s).keyboard);
        for k in term.chars().map(Key::Text).chain([Key::Search]) {
            let board = shell.keyboard(w, h, s).unwrap();
            let b = board.keys().find(|&(key, _)| key == k).unwrap().1;
            tap(&mut shell, b);
        }
        assert_eq!(shell.page(), Page::Settings);
        assert_eq!(shell.settings().category(), 8);
        assert!(!shell.reduced_motion);
        assert_eq!(
            shell.controls(w, h, s)[shell.focus()].unwrap().label,
            UI.reduce()
        );
        assert!(shell.query().is_empty() && shell.keyboard(w, h, s).is_none());
        assert!(shell.take_settings_request().is_none());
        click_motion(&mut shell);
        let (set, frame) = request(&mut shell);
        assert_eq!(set.op, proto::OP_SET);
        assert!(!shell.reduced_motion);
        assert!(deliver(&mut shell, &frame, FAILED, set.value));
        let (_, get) = request(&mut shell);
        assert!(deliver(&mut shell, &get, COMMITTED, committed_light()));
        assert_eq!(shell.notice(), UI.settings_not_saved());
        assert!(!shell.reduced_motion);
        click_motion(&mut shell);
        let (set, frame) = request(&mut shell);
        assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
        assert!(shell.reduced_motion);
    }
}

#[test]
fn reduced_motion_toggles_on_and_off_through_the_service() {
    let mut shell = connected(COMMITTED, committed_light());
    for expected in [true, false, true] {
        click_motion(&mut shell);
        let (set, frame) = request(&mut shell);
        assert_eq!(proto::decode(set.value).unwrap().reduced_motion(), expected);
        assert_ne!(shell.reduced_motion, expected, "not before COMMITTED");
        assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
        assert_eq!(shell.reduced_motion, expected);
    }
}

/// The exact keys tools/run_materiaal_cold.py sends (QMP qcodes f3, i, n, s,
/// ret, tab x9, ret, tab x5, ret) after the boot GET found no saved record:
/// language-independent Tab/Enter navigation to Accessibility, then Motion.
#[test]
fn the_cold_run_keys_save_motion_off_and_report_what_is_shown() {
    let mut shell = Shell::new(false);
    assert_eq!(shell.settings_report(), 0);
    shell.connect_settings(PID, EPOCH, TIMEOUT, 0);
    assert_eq!(
        shell.settings_report(),
        0,
        "nothing is shown before a reply"
    );
    let (_, frame) = request(&mut shell);
    assert!(deliver(
        &mut shell,
        &frame,
        DEFAULTED,
        encode(proto::defaults())
    ));
    assert_eq!(
        shell.settings_report(),
        encode(proto::defaults()) | settings::SHOWN | settings::SHOWN_DEFAULTED
    );
    let tab = |n| core::iter::repeat_n(PhysicalKey::Tab, n);
    let keys = [
        PhysicalKey::F3,
        PhysicalKey::I,
        PhysicalKey::N,
        PhysicalKey::S,
    ]
    .into_iter()
    .chain([PhysicalKey::Enter])
    .chain(tab(9))
    .chain([PhysicalKey::Enter])
    .chain(tab(5))
    .chain([PhysicalKey::Enter]);
    for k in keys {
        key(&mut shell, k);
    }
    let (set, frame) = request(&mut shell);
    // The shell has no System theme: the default record is written as Dark.
    let off = record(RecordTheme::Dark, 100, false, Contrast::Standard);
    assert_eq!((set.op, set.value), (proto::OP_SET, off));
    assert!(shell.reduced_motion, "not before COMMITTED");
    assert!(deliver(&mut shell, &frame, COMMITTED, off));
    assert!(!shell.reduced_motion);
    assert_eq!(shell.settings_report(), off | settings::SHOWN);
    // Move down from Motion to size and then keep-visible. Each Enter
    // must finish its SET before the next change.
    for keep in [false, true] {
        let before = shell.pointer;
        key(&mut shell, PhysicalKey::Down);
        key(&mut shell, PhysicalKey::Enter);
        let want = encode(
            Record::new(RecordTheme::Dark, 100, false)
                .unwrap()
                .with_pointer(PointerSize::Large, keep),
        );
        let (set, frame) = request(&mut shell);
        assert_eq!((set.op, set.value), (proto::OP_SET, want));
        assert_eq!(shell.pointer, before, "not before COMMITTED");
        assert!(deliver(&mut shell, &frame, COMMITTED, want));
        assert_eq!(shell.pointer, (PointerSize::Large, keep));
        assert_eq!(shell.settings_report(), want | settings::SHOWN);
    }
    // Back to Theme. Both writes must preserve both pointer settings.
    for _ in 0..3 {
        key(&mut shell, PhysicalKey::Up);
    }
    for (base, contrast, theme) in [
        (RecordTheme::Light, Contrast::Standard, Theme::Light),
        (RecordTheme::Dark, Contrast::High, Theme::Contrast),
    ] {
        let before = shell.settings().theme();
        key(&mut shell, PhysicalKey::Enter);
        let want = encode(
            Record::new(base, 100, false)
                .unwrap()
                .with_contrast(contrast)
                .with_pointer(PointerSize::Large, true),
        );
        let (set, frame) = request(&mut shell);
        assert_eq!((set.op, set.value), (proto::OP_SET, want));
        assert_eq!(shell.settings().theme(), before, "not before COMMITTED");
        assert!(deliver(&mut shell, &frame, COMMITTED, want));
        assert_eq!(shell.settings().theme(), theme);
        assert_eq!(shell.pointer, (PointerSize::Large, true));
        assert_eq!(shell.settings_report(), want | settings::SHOWN);
    }
    // The shortest ordinary-UI Restart from here (QMP qcodes esc, menu, up,
    // ret): Escape leaves Settings, Menu opens the session menu and Up wraps
    // to its last row, Restart. Only the final Enter issues a command; init
    // turns it into a machine reset, not a group reconstruction.
    let restart = [
        PhysicalKey::Escape,
        PhysicalKey::Menu,
        PhysicalKey::Up,
        PhysicalKey::Enter,
    ];
    let commands = restart.map(|k| {
        let event = KeyboardEvent {
            key: k,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers::default(),
        };
        shell.key(event, D.0, D.1, D.2).command
    });
    assert_eq!(
        commands,
        [
            Command::None,
            Command::None,
            Command::None,
            Command::Restart
        ]
    );
    assert_eq!(shell.page(), Page::Session);
    assert!(
        shell.take_settings_request().is_none(),
        "restart writes nothing"
    );
}

/// Boot 2 of the cold run: the read-back contrast record is shown before any
/// input, and reopening Accessibility with the same navigation keys (f3, i,
/// n, s, ret, tab x9, ret) only looks: it writes nothing.
#[test]
fn the_cold_run_reopen_keys_show_the_saved_contrast_without_writing() {
    let contrast = encode(
        Record::new(RecordTheme::Dark, 100, false)
            .unwrap()
            .with_contrast(Contrast::High)
            .with_pointer(PointerSize::Large, true),
    );
    let mut shell = Shell::new(false);
    shell.connect_settings(PID, EPOCH, TIMEOUT, 0);
    let (_, frame) = request(&mut shell);
    assert!(deliver(&mut shell, &frame, COMMITTED, contrast));
    assert_eq!(shell.settings_report(), contrast | settings::SHOWN);
    assert_eq!(shell.settings().theme(), Theme::Contrast);
    assert_eq!(shell.pointer, (PointerSize::Large, true));
    let keys = [
        PhysicalKey::F3,
        PhysicalKey::I,
        PhysicalKey::N,
        PhysicalKey::S,
        PhysicalKey::Enter,
    ]
    .into_iter()
    .chain(core::iter::repeat_n(PhysicalKey::Tab, 9))
    .chain([PhysicalKey::Enter]);
    for k in keys {
        key(&mut shell, k);
        assert!(shell.take_settings_request().is_none(), "{k:?} wrote");
    }
    assert_eq!(shell.page(), Page::Settings);
    assert_eq!(theme_label(&shell), UI.contrast());
    assert!(
        shell
            .controls(D.0, D.1, D.2)
            .into_iter()
            .flatten()
            .any(|c| c.label == UI.reduce()),
        "Accessibility is open with reduced motion off"
    );
    assert_eq!(shell.settings_report(), contrast | settings::SHOWN);
}

#[test]
fn failed_replies_keep_the_record_and_flag_it_not_saved() {
    let mut shell = connected(COMMITTED, committed_light());
    let shown = committed_light() | settings::SHOWN;
    assert_eq!(shell.settings_report(), shown);
    for status in [FAILED, REJECTED, UNAVAILABLE] {
        click_motion(&mut shell);
        let (_, frame) = request(&mut shell);
        assert!(!shell.settings_reply(PID + 1, 0, proto::TAG, &reply(&frame, COMMITTED, 0)));
        let value = if status == UNAVAILABLE {
            0
        } else {
            committed_light()
        };
        assert!(deliver(&mut shell, &frame, status, value));
        // The record stays; only the not-saved flag reports the failure.
        assert_eq!(
            shell.settings_report(),
            shown | settings::NOT_SAVED,
            "{status}"
        );
        if let Some(frame) = shell.take_settings_request() {
            assert!(deliver(&mut shell, &frame, COMMITTED, committed_light()));
        }
    }
    assert_eq!(shell.settings_report(), shown | settings::NOT_SAVED);
    select_category(&mut shell, settings::categories(&UI)[0].0);
    assert_eq!(shell.notice(), UI.settings_not_saved());
    shell.open(Page::Desktop);
    assert_eq!(shell.notice(), "");
    shell.open(Page::Settings);
    assert_eq!(shell.notice(), UI.settings_not_saved());
    select_category(&mut shell, UI.accessibility());
    // A confirmed change clears both the flag and the visible warning.
    click_theme(&mut shell);
    let (set, frame) = request(&mut shell);
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    assert_eq!(shell.settings_report(), set.value | settings::SHOWN);
    assert_eq!(shell.notice(), "");
}

#[test]
fn without_a_confirmed_record_a_change_refreshes_instead_of_overwriting() {
    let mut shell = connected(UNAVAILABLE, 0);
    click_theme(&mut shell);
    let (get, frame) = request(&mut shell);
    assert_eq!(get.op, proto::OP_GET);
    assert_eq!(shell.settings().theme(), Theme::Dark);
    assert_eq!(shell.notice(), UI.settings_not_saved());
    assert!(deliver(&mut shell, &frame, COMMITTED, committed_light()));
    assert_eq!(shell.settings().theme(), Theme::Light);
}

#[test]
fn an_undeliverable_request_fails_like_a_timeout() {
    let mut shell = connected(COMMITTED, committed_light());
    click_theme(&mut shell);
    let (_, frame) = request(&mut shell);
    assert!(shell.settings_send_failed());
    assert_eq!(shell.settings().theme(), Theme::Light);
    assert_eq!(shell.notice(), UI.settings_not_saved());
    assert!(!deliver(&mut shell, &frame, COMMITTED, committed_light()));
}

#[test]
fn without_a_service_changes_apply_locally_and_motion_toggles() {
    let mut shell = enter();
    assert!(shell.take_settings_request().is_none());
    assert!(!shell.settings_tick(1_000_000));
    click_theme(&mut shell);
    assert_eq!(shell.settings().theme(), Theme::Light);
    assert_eq!(shell.notice(), UI.theme_changed());
    assert!(shell.reduced_motion);
    click_motion(&mut shell);
    assert!(!shell.reduced_motion);
    click_motion(&mut shell);
    assert!(shell.reduced_motion);
    assert_eq!(shell.notice(), UI.reduce_on());
    click(&mut shell, UI.motion_stop());
    assert_eq!(shell.motion(), nieuw_os_settings_core::Motion::None);
    assert_eq!(shell.notice(), UI.animations_off());
    assert!(shell.take_settings_request().is_none());
}

fn startup(settings: [u64; 4]) -> [u64; 128] {
    let mut words = [0; 128];
    for (offset, value) in [
        (32, u64::from_le_bytes(*b"WINCOMP1")),
        (40, 1),
        (80, 1),
        (88, 1),
        (120, 2),
        (128, 3),
        (136, 1),
    ] {
        words[offset / 8] = value;
    }
    for (index, offset) in [48, 56, 64, 72, 96, 104, 112].into_iter().enumerate() {
        words[offset / 8] = (1 << 32) | (index as u64 + 1);
    }
    for index in 0..2 {
        let at = (160 + index * 64) / 8;
        words[at..at + 6].copy_from_slice(&[
            index as u64 + 10,
            (1 << 32) | (index as u64 * 2 + 8),
            (1 << 32) | (index as u64 * 2 + 9),
            index as u64 + 100,
            index as u64 + 200,
            index as u64 + 1,
        ]);
    }
    words[672 / 8..704 / 8].copy_from_slice(&settings);
    words
}

#[test]
fn the_settings_link_boot_words_are_all_or_nothing() {
    let none = Bootstrap::decode(&startup([0; 4])).unwrap();
    assert!(none.settings.is_none());
    let link = Bootstrap::decode(&startup([(1 << 32) | 40, (1 << 32) | 41, 55, 6]))
        .unwrap()
        .settings
        .unwrap();
    assert_eq!((link.pid, link.epoch), (55, 6));
    for bad in [
        [(1 << 32) | 40, (1 << 32) | 41, 55, 0],
        [(1 << 32) | 40, (1 << 32) | 41, 0, 6],
        [0, (1 << 32) | 41, 55, 6],
        [(1 << 32) | 40, 0, 55, 6],
        [(1 << 32) | 40, (1 << 32) | 41, 2, 6],  // PID of init
        [(1 << 32) | 1, (1 << 32) | 41, 55, 6],  // handle of display
        [(1 << 32) | 40, (1 << 32) | 40, 55, 6], // send == reply
        [1, (1 << 32) | 41, 55, 6],              // not a handle
    ] {
        assert!(Bootstrap::decode(&startup(bad)).is_err(), "{bad:?}");
    }
    let mut stray = startup([0; 4]);
    stray[704 / 8] = 1;
    assert!(Bootstrap::decode(&stray).is_err());
    let mut stray = startup([0; 4]);
    stray[(160 + 2 * 64) / 8] = 1;
    assert!(Bootstrap::decode(&stray).is_err());
}

#[test]
fn a_start_installs_only_with_the_word_of_the_kernel_and_a_service() {
    let h = |n: u64| (1 << 32) | n;
    let with = |link: [u64; 3], installs| {
        let mut words = startup([0; 4]);
        words[720 / 8..744 / 8].copy_from_slice(&link);
        words[744 / 8] = installs;
        words
    };
    let link = [h(42), h(43), 56];
    // Without the word of the kernel these words name no service at all.
    assert!(Bootstrap::decode(&with(link, 0)).is_err());
    let installs = Bootstrap::decode(&with(link, 1)).unwrap();
    assert!(installs.projects.is_none());
    assert_eq!(installs.installer.unwrap().pid, 56);
    assert!(Bootstrap::decode(&with([0; 3], 1)).is_err());
    assert!(Bootstrap::decode(&with(link, 2)).is_err());
    assert!(Bootstrap::decode(&with([h(42), h(42), 56], 1)).is_err()); // one handle twice
    assert!(Bootstrap::decode(&with([h(42), h(43), 2], 1)).is_err()); // PID of init
    let mut both = with(link, 1); // a project service beside the installer
    both[1000 / 8..].copy_from_slice(&[2, 57, h(44)]);
    assert!(Bootstrap::decode(&both).is_err());
}

#[test]
fn the_place_of_the_project_service_is_complete_or_empty() {
    let h = |n: u64| (1 << 32) | n;
    let with = |settings, [send, reply, pid]: [u64; 3]| {
        let mut words = startup(settings);
        words[728 / 8] = reply;
        if (send, pid) != (0, 0) {
            words[1000 / 8..].copy_from_slice(&[2, pid, send]);
        }
        Bootstrap::decode(&words)
    };
    let settings = [h(40), h(41), 55, 6];
    assert!(with(settings, [0; 3]).unwrap().projects.is_none());
    // With and without a settings service.
    for settings in [settings, [0; 4]] {
        let b = with(settings, [h(42), h(43), 56]).unwrap();
        assert_eq!(b.settings.is_some(), settings[0] != 0);
        assert_eq!(b.projects.unwrap().service.pid(), 56);
    }
    for bad in [
        [h(42), 0, 56],     // no such place
        [h(42), h(43), 2],  // PID of init
        [h(42), h(43), 55], // PID of the settings service
        [h(42), h(43), 11], // PID of the last app
        [h(42), h(42), 56], // send == reply
        [h(42), h(41), 56], // reply handle of the settings service
        [h(42), h(11), 56], // the last app's input reply
    ] {
        assert!(with(settings, bad).is_err(), "{bad:?}");
    }
    // The place without a service, or with half of its words.
    for half in [
        [0, h(43), 0],
        [h(42), h(43), 0],
        [0, h(43), 56],
        [42, h(43), 56],
    ] {
        let nobody = with(settings, half).unwrap().projects.unwrap();
        assert_eq!((nobody.service.pid(), nobody.service.send()), (0, None));
    }
    for at in [712, 720, 736, 744, 976] {
        let mut stray = startup(settings);
        stray[at / 8] = 1;
        assert!(Bootstrap::decode(&stray).is_err(), "word {at}");
    }
    // Word 992 is the length of the language file.
    let mut language = startup(settings);
    language[992 / 8] = 4096;
    assert!(Bootstrap::decode(&language).is_ok());
    // Word 984 is what the firmware is set to; an unknown language never stops the start.
    for (code, known) in [
        (&b"nl\0\0\0\0\0\0"[..], Some("nl")),
        (b"en\0\0\0\0\0\0", Some("en")),
        (b"\0\0\0\0\0\0\0\0", None),
        (b"ja\0\0\0\0\0\0", None),
        (b"fil\0\0\0\0\0", None),
        (b"\0nl\0\0\0\0\0", None),
        (b"nl\0x\0\0\0\0", None),
        (b"\xff\xff\xff\xff\xff\xff\xff\xff", None),
    ] {
        let mut firmware = startup(settings);
        firmware[984 / 8] = u64::from_le_bytes(code.try_into().unwrap());
        let boot = Bootstrap::decode(&firmware).unwrap();
        assert_eq!(boot.firmware_language.and_then(|l| l.code()), known);
    }
}

#[test]
fn accessibility_checks_follow_confirmed_flags_only() {
    let mut shell = connected(COMMITTED, committed_light());
    let checked = |shell: &Shell, label| {
        shell
            .controls(D.0, D.1, D.2)
            .into_iter()
            .flatten()
            .find(|c| c.label == label)
            .expect("accessibility control")
            .icon
            == nieuw_os_graphics::Icon::Check
    };
    for (off, on) in [
        (UI.reduce(), UI.reduce_on()),
        (UI.keep_pointer(), UI.keep_pointer_on()),
        (UI.sticky_keys(), UI.sticky_keys_on()),
    ] {
        assert!(!checked(&shell, off), "{off}");
        click(&mut shell, off);
        let (set, frame) = request(&mut shell);
        assert!(!checked(&shell, off), "still awaiting confirmation");
        assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
        assert!(checked(&shell, on), "{on}");
    }
    let mut shell = connected(COMMITTED, committed_light());
    click(&mut shell, UI.keep_pointer());
    let (_, frame) = request(&mut shell);
    assert!(deliver(&mut shell, &frame, UNAVAILABLE, 0));
    assert!(!checked(&shell, UI.keep_pointer()));
    assert_eq!(shell.notice(), UI.settings_not_saved());
}

/// STICKY_KEYS of tools/run_settings.py.
#[test]
fn the_keys_of_the_native_test_turn_on_one_key_at_a_time() {
    // The native shortcut starts from the desktop, before any category is open.
    let mut shell = Shell::new(false);
    shell.connect_settings(PID, EPOCH, TIMEOUT, 0);
    let (get, frame) = request(&mut shell);
    assert_eq!((get.op, get.id, get.epoch), (proto::OP_GET, 1, EPOCH));
    let normal = record(RecordTheme::Light, 100, false, Contrast::Standard);
    assert!(deliver(&mut shell, &frame, COMMITTED, normal));
    let tabs = |n| core::iter::repeat_n(PhysicalKey::Tab, n);
    let find = [
        PhysicalKey::F3,
        PhysicalKey::I,
        PhysicalKey::N,
        PhysicalKey::S,
        PhysicalKey::Enter,
    ];
    for k in find
        .into_iter()
        .chain(tabs(9))
        .chain([PhysicalKey::Enter])
        .chain(tabs(9))
        .chain([PhysicalKey::Enter])
    {
        key(&mut shell, k);
    }
    confirm_sticky_keys(shell, normal);
}

#[test]
fn sticky_keys_from_accessibility_keep_enlarged_text() {
    // At 125% the category list may be collapsed. Navigate from the
    // Accessibility heading instead of assuming a permanent sidebar.
    let mut shell = connected(COMMITTED, committed_light());
    assert_eq!(shell.settings().heading(""), UI.accessibility());
    let sidebar = shell
        .controls(D.0, D.1, D.2)
        .iter()
        .flatten()
        .any(|c| c.label == UI.display() && c.bounds.width != 0);
    for _ in 0..if sidebar { 9 } else { 6 } {
        key(&mut shell, PhysicalKey::Tab);
    }
    assert_eq!(
        shell.controls(D.0, D.1, D.2)[shell.focus()].unwrap().label,
        UI.sticky_keys()
    );
    key(&mut shell, PhysicalKey::Enter);
    confirm_sticky_keys(shell, committed_light());
}
fn confirm_sticky_keys(mut shell: Shell, before: u64) {
    let (set, frame) = request(&mut shell);
    assert_eq!(
        proto::decode(set.value),
        proto::decode(before).map(|record| record.with_sticky_keys(true))
    );
    assert!(!shell.settings().input.sticky_keys, "not before COMMITTED");
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    assert!(shell.settings().input.sticky_keys);
    // The flags of the report use the same byte.
    assert_eq!(shell.settings_report(), before | settings::SHOWN);
}

#[test]
fn the_pointer_controls_store_the_size_and_keep_visible_setting() {
    let mut shell = connected(COMMITTED, committed_light());
    click(&mut shell, UI.pointer_standard());
    let (set, frame) = request(&mut shell);
    let wanted = proto::decode(set.value).unwrap();
    assert_eq!(wanted.pointer_size(), PointerSize::Large);
    assert!(!wanted.keep_pointer_visible());
    assert_eq!(wanted.text_scale_percent(), 125);
    assert_eq!(
        shell.pointer.0,
        PointerSize::Standard,
        "not before COMMITTED"
    );
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    assert_eq!(shell.pointer, (PointerSize::Large, false));
    // The label follows the committed size; keep-visible keeps the size.
    click(&mut shell, UI.keep_pointer());
    let (set, frame) = request(&mut shell);
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    assert_eq!(shell.pointer, (PointerSize::Large, true));
    assert_eq!(shell.settings_report(), set.value | settings::SHOWN);
    assert_eq!(shell.settings_report() & settings::SHOWN_DEFAULTED, 0);
    click(&mut shell, UI.keep_pointer_on());
    let (set, _) = request(&mut shell);
    let wanted = proto::decode(set.value).unwrap();
    assert_eq!(wanted.pointer_size(), PointerSize::Large);
    assert!(!wanted.keep_pointer_visible());
}

#[test]
fn a_resync_with_the_old_pointer_size_cannot_confirm_a_refused_change() {
    let mut shell = connected(COMMITTED, committed_light());
    click(&mut shell, UI.pointer_standard());
    let (_, frame) = request(&mut shell);
    assert!(deliver(&mut shell, &frame, UNAVAILABLE, 0));
    let (get, frame) = request(&mut shell);
    assert_eq!(get.op, proto::OP_GET);
    assert!(deliver(&mut shell, &frame, COMMITTED, committed_light()));
    assert_eq!(shell.pointer, (PointerSize::Standard, false));
    assert_eq!(
        shell.settings_report(),
        committed_light() | settings::SHOWN | settings::NOT_SAVED
    );
}

/// #1327 review: a timeout or an unrelated read never clears a change the
/// service did not store; only a stored record equal to the choice does.
#[test]
fn an_unconfirmed_change_stays_not_saved_until_a_stored_record_matches_it() {
    type Row = (&'static str, fn() -> Shell);
    let rows: [Row; 4] = [
        ("no record: the deferred GET and its retry time out", || {
            let mut shell = connected(UNAVAILABLE, 0);
            click_theme(&mut shell);
            let (get, first) = request(&mut shell);
            assert_eq!(get.op, proto::OP_GET);
            assert_eq!(
                shell.settings_report(),
                settings::UNAVAILABLE | settings::NOT_SAVED
            );
            assert_eq!(shell.notice(), UI.settings_not_saved());
            assert!(!shell.settings_tick(1_000_000));
            let (retry, late) = request(&mut shell);
            assert_eq!(retry.op, proto::OP_GET);
            assert_ne!(retry.id, get.id);
            assert!(!shell.settings_tick(2_000_000));
            let desired = record(RecordTheme::Light, 100, true, Contrast::Standard);
            for stale in [first, late] {
                assert!(!deliver(&mut shell, &stale, COMMITTED, desired));
                assert_eq!(
                    shell.settings_report(),
                    settings::UNAVAILABLE | settings::NOT_SAVED
                );
                assert_eq!(shell.notice(), UI.settings_not_saved());
            }
            shell
        }),
        ("no record: the deferred GET returns another record", || {
            let mut shell = connected(UNAVAILABLE, 0);
            click_theme(&mut shell);
            let (get, frame) = request(&mut shell);
            assert_eq!(get.op, proto::OP_GET);
            let other = record(RecordTheme::Dark, 125, true, Contrast::High);
            assert!(deliver(&mut shell, &frame, COMMITTED, other));
            assert_eq!(
                shell.settings().theme(),
                Theme::Contrast,
                "Light was dropped"
            );
            assert_eq!(
                shell.settings_report(),
                other | settings::SHOWN | settings::NOT_SAVED
            );
            shell
        }),
        ("busy: a change dropped while another SET commits", || {
            let mut shell = connected(COMMITTED, committed_light());
            click_theme(&mut shell);
            let (set, frame) = request(&mut shell);
            click_theme(&mut shell);
            assert_eq!(shell.notice(), "", "a repeat of the change in flight");
            click_motion(&mut shell);
            assert!(shell.take_settings_request().is_none(), "one in flight");
            assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
            assert_eq!(
                shell.settings_report(),
                set.value | settings::SHOWN | settings::NOT_SAVED
            );
            shell
        }),
        ("a refused SET, then its resync GET times out", || {
            let mut shell = connected(COMMITTED, committed_light());
            click_motion(&mut shell);
            let (set, frame) = request(&mut shell);
            assert!(deliver(&mut shell, &frame, FAILED, set.value));
            assert_eq!(request(&mut shell).0.op, proto::OP_GET);
            assert!(!shell.settings_tick(1_000_000));
            shell
        }),
    ];
    for (name, run) in rows {
        let mut shell = run();
        assert_eq!(shell.notice(), UI.settings_not_saved(), "{name}");
        if shell.settings_report() & settings::SHOWN == 0 {
            // An unavailable medium has no confirmed record to update.
            assert_eq!(
                shell.settings_report(),
                settings::UNAVAILABLE | settings::NOT_SAVED
            );
            let (get, frame) = request(&mut shell);
            assert_eq!(get.op, proto::OP_GET);
            let stored = record(RecordTheme::Dark, 125, true, Contrast::Standard);
            assert!(deliver(&mut shell, &frame, COMMITTED, stored));
            assert_eq!(
                shell.settings_report(),
                stored | settings::SHOWN | settings::NOT_SAVED
            );
            shell.open(Page::Desktop);
            shell.open(Page::Settings);
            select_category(&mut shell, UI.accessibility());
            assert_eq!(shell.notice(), UI.settings_not_saved());
        }
        click_theme(&mut shell);
        let (set, frame) = request(&mut shell);
        assert_eq!(set.op, proto::OP_SET, "{name}");
        assert_ne!(shell.settings_report() & settings::NOT_SAVED, 0, "{name}");
        assert!(deliver(&mut shell, &frame, COMMITTED, set.value), "{name}");
        assert_eq!(shell.settings_report(), set.value | settings::SHOWN);
        assert_eq!(shell.notice(), "", "{name}");
    }
}

#[test]
fn the_restart_label_follows_the_settings_service() {
    let shell = enter();
    assert_eq!(shell.detail(), UI.temporary());
    let shell = connected(COMMITTED, committed_light());
    assert_eq!(shell.detail(), UI.saved());
    // A service without a confirmed record keeps nothing yet.
    for status in [UNAVAILABLE, FAILED, REJECTED] {
        assert_eq!(connected(status, 0).detail(), UI.temporary(), "{status}");
    }
    // An empty store and a damaged one both answer with defaults. Only the
    // empty one takes a choice, so the page promises nothing before a SET.
    let mut shell = connected(DEFAULTED, encode(proto::defaults()));
    assert_eq!(shell.detail(), UI.none_saved());
    click_theme(&mut shell);
    let (set, frame) = request(&mut shell);
    assert_eq!(set.op, proto::OP_SET);
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    assert_eq!(shell.detail(), UI.saved());
}

#[test]
fn the_choices_of_a_newer_version_count_and_take_no_change() {
    use nieuw_os_settings_core::Motion;
    let stored = Record::new(RecordTheme::Light, 125, true).unwrap();
    let stored = encode(stored.with_motion(Motion::None));
    let mut shell = enter();
    shell.connect_settings(PID, EPOCH, TIMEOUT, 0);
    let answer = |shell: &mut Shell, status, value| {
        let (asked, frame) = request(shell);
        let mut out = reply(&frame, status, value);
        out[43] = if status == DEFAULTED { 2 } else { 0 };
        assert!(shell.settings_reply(PID, 0, proto::TAG, &out));
        asked
    };
    answer(&mut shell, DEFAULTED, stored);
    let seen = |shell: &Shell| {
        (
            shell.settings().theme(),
            shell.settings().text_percent,
            shell.motion(),
        )
    };
    let chosen = seen(&connected(COMMITTED, stored));
    assert_eq!(chosen, (Theme::Light, 125, Motion::None));
    assert_eq!(seen(&shell), chosen);
    assert_eq!(shell.notice(), UI.settings_newer());
    assert_eq!(shell.detail(), UI.settings_newer());
    // A change is refused and the choice that counts comes back.
    click_theme(&mut shell);
    assert_eq!(answer(&mut shell, FAILED, stored).op, proto::OP_SET);
    assert_eq!(answer(&mut shell, DEFAULTED, stored).op, proto::OP_GET);
    assert_eq!(seen(&shell), chosen);
    assert_eq!(shell.notice(), UI.settings_not_saved());
    assert_eq!(shell.detail(), UI.settings_newer());
}

#[test]
fn apps_receive_only_a_confirmed_system_contrast() {
    // Before the service answers, the default is not delivered: it would
    // replace a local override that a stored Contrast keeps.
    let mut shell = enter();
    shell.connect_settings(PID, EPOCH, TIMEOUT, 0);
    let (_, frame) = request(&mut shell);
    assert_eq!(shell.confirmed_high_contrast(), None);
    assert!(deliver(
        &mut shell,
        &frame,
        DEFAULTED,
        encode(proto::defaults())
    ));
    assert_eq!(shell.confirmed_high_contrast(), Some(false));
    let stored = record(RecordTheme::Dark, 125, true, Contrast::High);
    assert_eq!(
        connected(COMMITTED, stored).confirmed_high_contrast(),
        Some(true)
    );
}

#[test]
fn system_chrome_tracks_the_shown_theme_only_after_confirmation() {
    let shell = connected(COMMITTED, committed_light());
    assert!(!shell.high_contrast());
    assert_eq!(shell.chrome(), Chrome::LIGHT);
    let contrast = record(RecordTheme::Dark, 125, false, Contrast::High);
    let mut shell = connected(COMMITTED, contrast);
    assert!(shell.high_contrast());
    assert_eq!(shell.chrome(), Chrome::CONTRAST);
    // A change in flight is not shown: the chrome stays until the service applies it.
    click_theme(&mut shell);
    let (_, frame) = request(&mut shell);
    assert!(shell.high_contrast());
    assert!(deliver(&mut shell, &frame, COMMITTED, committed_light()));
    assert_eq!(shell.chrome(), Chrome::LIGHT);
}

#[test]
fn contrast_only_clients_keep_their_contract_across_base_theme_changes() {
    use nieuw_os_window_session::scene::{Damage, Scene};
    let mut scene = Scene::new(D.0, D.1, D.2, [1, 2]).unwrap();
    let mut legacy = Damage::new(D.0, D.1).unwrap();
    let mut modern = Damage::new(D.0, D.1).unwrap();
    let mut bit: Option<bool> = None;
    let mut theme = None;
    scene.shell = enter();
    scene.shell.connect_settings(PID, EPOCH, TIMEOUT, 0);
    assert_eq!(scene.appearance_change(bit, &mut legacy), None);
    assert!(!legacy.has_pending());

    use Contrast::{High, Standard};
    use RecordTheme::{Dark, Light};
    for (base, contrast, expected, notification) in [
        (Dark, Standard, Theme::Dark, Some(false)),
        (Light, Standard, Theme::Light, None),
        (Light, High, Theme::Contrast, Some(true)),
        (Light, Standard, Theme::Light, Some(false)),
    ] {
        scene.shell = connected(COMMITTED, record(base, 100, false, contrast));
        let change = scene.appearance_change(bit, &mut legacy);
        assert_eq!(change, notification);
        bit = change.or(bit);
        theme = scene.look_change(theme, &mut modern);
        assert_eq!(
            theme.map(|shown| (shown.theme, shown.language)),
            Some((expected, UI.language_tag()))
        );
        assert!(legacy.has_pending() && modern.has_pending());
        while legacy.next_tile().is_some() {}
        while modern.next_tile().is_some() {}
        assert_eq!(scene.appearance_change(bit, &mut legacy), None);
        assert_eq!(scene.look_change(theme, &mut modern), None);
        assert!(!legacy.has_pending() && !modern.has_pending());
    }
}

#[test]
fn the_confirmed_size_and_motion_change_even_when_the_colour_stays_the_same() {
    use nieuw_os_window_session::scene::{Damage, Scene};
    let mut scene = Scene::new(D.0, D.1, D.2, [1, 2]).unwrap();
    let mut damage = Damage::new(D.0, D.1).unwrap();
    let mut shown = None;
    for (stored, step, motion) in [
        (100, 100, false),
        (125, 125, false),
        (175, 150, false),
        (175, 150, true),
        (200, 200, true),
    ] {
        scene.shell = connected(
            COMMITTED,
            record(RecordTheme::Dark, stored, motion, Contrast::Standard),
        );
        shown = scene.look_change(shown, &mut damage);
        assert_eq!(
            shown.map(|s| (s.text_percent, s.reduced_motion)),
            Some((step, motion))
        );
        assert_eq!(scene.look_change(shown, &mut damage), None);
    }
}

#[test]
fn light_reset_and_undo_repaint_and_notify_only_after_confirmation() {
    use nieuw_os_window_session::scene::{Damage, Scene};
    let mut scene = Scene::new(D.0, D.1, D.2, [1, 2]).unwrap();
    scene.shell = enter();
    scene.shell.connect_settings(PID, EPOCH, TIMEOUT, 0);
    let (_, frame) = request(&mut scene.shell);
    let mut damage = Damage::new(D.0, D.1).unwrap();
    assert_eq!(scene.look_change(None, &mut damage), None);
    assert_eq!(scene.shell.chrome(), Chrome::DARK);
    assert!(deliver(
        &mut scene.shell,
        &frame,
        COMMITTED,
        committed_light()
    ));
    let mut delivered = scene.look_change(None, &mut damage);
    assert_eq!(
        delivered.map(|shown| (shown.theme, shown.language)),
        Some((Theme::Light, UI.language_tag()))
    );
    for (action, before, after, theme) in [
        (
            UI.reset_settings(),
            Chrome::LIGHT,
            Chrome::DARK,
            Theme::Dark,
        ),
        (UI.undo_reset(), Chrome::DARK, Chrome::LIGHT, Theme::Light),
    ] {
        while damage.next_tile().is_some() {}
        if action == UI.reset_settings() {
            reset(&mut scene.shell);
        } else {
            click(&mut scene.shell, action);
        }
        let (set, frame) = request(&mut scene.shell);
        assert_eq!(scene.shell.chrome(), before);
        assert_eq!(scene.look_change(delivered, &mut damage), None);
        assert!(!damage.has_pending());
        assert!(deliver(&mut scene.shell, &frame, COMMITTED, set.value));
        assert_eq!(scene.shell.chrome(), after);
        delivered = scene.look_change(delivered, &mut damage);
        assert_eq!(
            delivered.map(|shown| (shown.theme, shown.language)),
            Some((theme, UI.language_tag()))
        );
        assert_eq!(scene.look_change(delivered, &mut damage), None);
        assert!(damage.has_pending());
    }
}

#[test]
fn matching_factory_defaults_do_not_confirm_a_refused_write() {
    let mut shell = connected(
        COMMITTED,
        record(RecordTheme::Dark, 100, false, Contrast::Standard),
    );
    click_motion(&mut shell);
    let (set, frame) = request(&mut shell);
    assert_eq!(set.op, proto::OP_SET);
    assert!(deliver(&mut shell, &frame, FAILED, set.value));
    let (get, frame) = request(&mut shell);
    assert_eq!(get.op, proto::OP_GET);
    let defaults = encode(proto::defaults());
    assert!(deliver(&mut shell, &frame, DEFAULTED, defaults));
    assert!(shell.reduced_motion);
    assert_eq!(shell.notice(), UI.settings_not_saved());
    assert_eq!(
        shell.settings_report(),
        defaults | settings::SHOWN | settings::SHOWN_DEFAULTED | settings::NOT_SAVED
    );
}

#[test]
fn reset_then_keyboard_undo_restores_the_entire_confirmed_record() {
    let before = encode(
        Record::new(RecordTheme::Light, 150, false)
            .unwrap()
            .with_contrast(Contrast::High)
            .with_pointer(PointerSize::ExtraLarge, true)
            .with_right_primary(true),
    );
    let defaults = encode(proto::defaults());
    let mut shell = connected(COMMITTED, before);
    reset(&mut shell);
    let (set, frame) = request(&mut shell);
    assert_eq!((set.op, set.value), (proto::OP_SET, defaults));
    assert_eq!(shell.settings_report(), before | settings::SHOWN);
    assert!(deliver(&mut shell, &frame, COMMITTED, defaults));
    assert_eq!(shell.settings_report(), defaults | settings::SHOWN);
    assert_eq!(shell.notice(), UI.settings_reset());
    assert!(!shell.settings().input.right_primary);
    key(&mut shell, PhysicalKey::Enter);
    let (undo, frame) = request(&mut shell);
    assert_eq!((undo.op, undo.value), (proto::OP_SET, before));
    assert!(deliver(&mut shell, &frame, COMMITTED, before));
    assert_eq!(shell.notice(), UI.settings_restored());
    assert!(shell.settings().input.right_primary);
    assert_eq!(shell.settings_report(), before | settings::SHOWN);
    reset(&mut shell);
    assert_eq!(request(&mut shell).0.value, defaults);
}

#[test]
fn the_last_change_goes_back_and_comes_again_with_the_same_row() {
    let has_row = |shell: &Shell| {
        shell
            .controls(D.0, D.1, D.2)
            .iter()
            .flatten()
            .any(|c| c.label == UI.undo_change())
    };
    let before = committed_light();
    let mut shell = connected(COMMITTED, before);
    let places = |shell: &Shell| -> Vec<_> {
        // The smallest screen, where the rows share the height.
        let controls = shell.controls(800, 500, 1);
        let rows = controls.iter().flatten();
        rows.map(|c| c.bounds).collect()
    };
    select_category(&mut shell, UI.accessibility());
    assert!(!has_row(&shell), "nothing changed yet");
    let mut rows = places(&shell);
    let close = rows.pop();
    click_theme(&mut shell);
    let (set, frame) = request(&mut shell);
    let after = set.value;
    assert_ne!(after, before);
    assert!(!has_row(&shell), "not stored yet");
    assert!(deliver(&mut shell, &frame, COMMITTED, after));
    assert!(has_row(&shell));
    let now = places(&shell);
    assert_eq!(&now[..rows.len()], &rows, "no row moved");
    assert_eq!(now.last().copied(), close);

    // Back, and again. The row stays, so that focus keeps its place.
    for (wanted, other) in [(before, after), (after, before)] {
        click(&mut shell, UI.undo_change());
        let (undo, frame) = request(&mut shell);
        assert_eq!((undo.op, undo.value), (proto::OP_SET, wanted));
        assert_eq!(shell.settings_report(), other | settings::SHOWN);
        assert!(deliver(&mut shell, &frame, COMMITTED, wanted));
        assert_eq!(shell.settings_report(), wanted | settings::SHOWN);
        assert_eq!(shell.notice(), UI.settings_restored());
        assert!(has_row(&shell));
    }

    // A refused undo changes nothing and can be tried again.
    click(&mut shell, UI.undo_change());
    let (_, frame) = request(&mut shell);
    assert!(deliver(&mut shell, &frame, FAILED, 0));
    let (get, frame) = request(&mut shell);
    assert_eq!(get.op, proto::OP_GET);
    assert!(deliver(&mut shell, &frame, COMMITTED, after));
    // The person still sees that the undo was not stored.
    assert_eq!(
        shell.settings_report(),
        after | settings::SHOWN | settings::NOT_SAVED
    );
    assert!(has_row(&shell));

    // A reset has its own undo, and leaving Settings ends both.
    reset(&mut shell);
    let (reset, frame) = request(&mut shell);
    assert!(deliver(&mut shell, &frame, COMMITTED, reset.value));
    assert!(!has_row(&shell));
    click_theme(&mut shell);
    let (set, frame) = request(&mut shell);
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    assert!(has_row(&shell));
    shell.open(Page::Desktop);
    shell.open(Page::Settings);
    select_category(&mut shell, UI.accessibility());
    assert!(!has_row(&shell));
}

#[test]
fn an_edit_that_was_refused_does_not_hide_the_undo_of_the_stored_one() {
    let first = committed_light();
    let mut shell = connected(COMMITTED, first);
    select_category(&mut shell, UI.accessibility());
    click_theme(&mut shell);
    let (set, frame) = request(&mut shell);
    let second = set.value;
    // Before the answer: another change, which the client refuses.
    click_motion(&mut shell);
    assert!(deliver(&mut shell, &frame, COMMITTED, second));
    assert_ne!(shell.settings_report() & settings::NOT_SAVED, 0);
    // The next change goes back alone.
    click_motion(&mut shell);
    let (set, frame) = request(&mut shell);
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    click(&mut shell, UI.undo_change());
    assert_eq!(request(&mut shell).0.value, second);

    let mut shell = connected(COMMITTED, first);
    select_category(&mut shell, UI.accessibility());
    click_theme(&mut shell);
    let (_, frame) = request(&mut shell);
    click_motion(&mut shell);
    assert!(deliver(&mut shell, &frame, COMMITTED, second));
    click(&mut shell, UI.undo_change());
    assert_eq!(request(&mut shell).0.value, first);
}

#[test]
fn focus_never_slides_from_undo_to_close() {
    let mut shell = connected(COMMITTED, committed_light());
    select_category(&mut shell, UI.accessibility());
    click_theme(&mut shell);
    let (set, frame) = request(&mut shell);
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    reset(&mut shell);
    let (reset, frame) = request(&mut shell);
    key(&mut shell, PhysicalKey::Tab);
    let focused = |shell: &Shell| {
        let controls = shell.controls(D.0, D.1, D.2);
        controls[shell.focus()].unwrap().label.to_string()
    };
    assert_eq!(focused(&shell), UI.undo_change());
    assert!(deliver(&mut shell, &frame, COMMITTED, reset.value));
    assert_eq!(focused(&shell), UI.undo_reset());
}

#[test]
fn a_defaulted_or_lookalike_reply_cannot_confirm_reset() {
    for (status, value) in [
        (DEFAULTED, encode(proto::defaults())),
        (
            COMMITTED,
            record(RecordTheme::Dark, 100, true, Contrast::Standard),
        ),
        (
            COMMITTED,
            record(RecordTheme::System, 150, true, Contrast::Standard),
        ),
    ] {
        let mut shell = connected(COMMITTED, committed_light());
        reset(&mut shell);
        let (_, frame) = request(&mut shell);
        assert!(deliver(&mut shell, &frame, FAILED, 0));
        let (get, frame) = request(&mut shell);
        assert_eq!(get.op, proto::OP_GET);
        assert!(deliver(&mut shell, &frame, status, value));
        assert_eq!(shell.notice(), UI.settings_not_saved());
        assert_ne!(shell.settings_report() & settings::NOT_SAVED, 0);
        assert!(!shell
            .controls(D.0, D.1, D.2)
            .iter()
            .flatten()
            .any(|c| c.label == UI.undo_reset()));
    }
}

#[test]
fn reset_tracks_a_lost_reply_but_never_carries_undo_through_lock() {
    let before = committed_light();
    let mut shell = connected(COMMITTED, before);
    reset(&mut shell);
    let (set, original) = request(&mut shell);
    reset(&mut shell);
    assert!(shell.take_settings_request().is_none());
    assert!(shell.settings_tick(1_000_000));
    let (get, frame) = request(&mut shell);
    assert_eq!(get.op, proto::OP_GET);
    assert!(!deliver(&mut shell, &original, COMMITTED, set.value));
    assert_ne!(shell.notice(), UI.settings_reset());
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    assert_eq!(shell.notice(), UI.settings_reset());
    shell.lock();
    shell.open(Page::Settings);
    select_category(&mut shell, UI.accessibility());
    reset(&mut shell);
    assert!(shell.take_settings_request().is_none());
    assert_eq!(shell.notice(), UI.settings_already_default());
}

#[test]
fn refused_undo_retains_the_original_until_an_acknowledged_retry() {
    let before = committed_light();
    let mut shell = connected(COMMITTED, before);
    reset(&mut shell);
    let (set, frame) = request(&mut shell);
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    click(&mut shell, UI.undo_reset());
    let (undo, frame) = request(&mut shell);
    assert_eq!(undo.value, before);
    assert!(deliver(&mut shell, &frame, FAILED, 0));
    let (get, frame) = request(&mut shell);
    assert_eq!(get.op, proto::OP_GET);
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    assert_eq!(shell.notice(), UI.settings_not_saved());
    click(&mut shell, UI.undo_reset());
    let (retry, frame) = request(&mut shell);
    assert_eq!(retry.value, before);
    assert!(deliver(&mut shell, &frame, COMMITTED, before));
    assert_eq!(shell.notice(), UI.settings_restored());
}

#[test]
fn reset_in_flight_cannot_confirm_a_dropped_edit_or_lose_undo() {
    let before = record(RecordTheme::Dark, 150, false, Contrast::Standard);
    let mut shell = connected(COMMITTED, before);
    reset(&mut shell);
    let (set, frame) = request(&mut shell);
    click_motion(&mut shell);
    assert!(shell.take_settings_request().is_none());
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    assert_ne!(shell.settings_report() & settings::NOT_SAVED, 0);
    click(&mut shell, UI.undo_reset());
    assert_eq!(request(&mut shell).0.value, before);
}

#[test]
fn reset_during_an_edit_is_refused_and_cannot_create_a_noop_undo() {
    let defaults = encode(proto::defaults());
    let mut shell = connected(COMMITTED, defaults);
    click_motion(&mut shell);
    let (_, frame) = request(&mut shell);
    reset(&mut shell);
    assert_eq!(shell.notice(), UI.settings_not_saved());
    assert!(deliver(&mut shell, &frame, FAILED, 0));
    let (_, frame) = request(&mut shell);
    assert!(deliver(&mut shell, &frame, COMMITTED, defaults));
    reset(&mut shell);
    // A refused edit still needs a confirmed write, even at the stored defaults.
    let (set, frame) = request(&mut shell);
    assert_eq!((set.op, set.value), (proto::OP_SET, defaults));
    assert!(deliver(&mut shell, &frame, COMMITTED, defaults));
    assert_eq!(shell.settings_report(), defaults | settings::SHOWN);
    assert!(!shell
        .controls(D.0, D.1, D.2)
        .iter()
        .flatten()
        .any(|c| c.label == UI.undo_reset()));
}

#[test]
fn closing_settings_does_not_confirm_a_refused_reset() {
    let mut shell = connected(COMMITTED, committed_light());
    reset(&mut shell);
    let (_, frame) = request(&mut shell);
    assert!(deliver(&mut shell, &frame, FAILED, 0));
    key(&mut shell, PhysicalKey::Escape);
    let (_, frame) = request(&mut shell);
    assert!(deliver(&mut shell, &frame, COMMITTED, committed_light()));
    assert_ne!(shell.settings_report() & settings::NOT_SAVED, 0);
}

#[test]
fn delayed_initial_get_never_moves_close_focus_to_reset() {
    let mut shell = enter();
    shell.connect_settings(PID, EPOCH, TIMEOUT, 0);
    let (_, frame) = request(&mut shell);
    for _ in 0..32 {
        if shell.controls(D.0, D.1, D.2)[shell.focus()].unwrap().label == UI.close() {
            break;
        }
        key(&mut shell, PhysicalKey::Tab);
    }
    assert_eq!(
        shell.controls(D.0, D.1, D.2)[shell.focus()].unwrap().label,
        UI.close()
    );
    assert!(deliver(&mut shell, &frame, COMMITTED, committed_light()));
    key(&mut shell, PhysicalKey::Enter);
    assert_eq!(shell.page(), Page::Desktop);
    assert!(shell.take_settings_request().is_none());
}

#[test]
fn right_primary_requires_confirmation_and_survives_other_edits() {
    let light = committed_light();
    let right = light | (1 << 49);
    let mut shell = connected(COMMITTED, light);
    click(&mut shell, UI.primary_left());
    let (set, frame) = request(&mut shell);
    assert_eq!((set.op, set.value), (proto::OP_SET, right));
    assert!(!shell.settings().input.right_primary);
    assert!(deliver(&mut shell, &frame, FAILED, light));
    assert!(!shell.settings().input.right_primary);
    let (_, frame) = request(&mut shell);
    assert!(deliver(&mut shell, &frame, COMMITTED, light));
    assert_eq!(shell.notice(), UI.settings_not_saved());
    click(&mut shell, UI.primary_left());
    let (_, frame) = request(&mut shell);
    assert!(deliver(&mut shell, &frame, COMMITTED, right));
    assert!(shell.settings().input.right_primary);
    click_motion(&mut shell);
    let (set, frame) = request(&mut shell);
    assert_eq!(set.value, right | (1 << 8));
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    click(&mut shell, UI.primary_right());
    let (set, frame) = request(&mut shell);
    assert_eq!(set.value, light | (1 << 8));
    assert!(shell.settings().input.right_primary);
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    assert!(!shell.settings().input.right_primary);
}

#[test]
fn binary_settings_calls_keep_disabled_motion() {
    use nieuw_os_settings_core::Motion;

    let mut client = settings::Client::new(PID, EPOCH, TIMEOUT);
    let get = client.get(0).unwrap();
    let value = encode(proto::defaults().with_motion(Motion::None));
    let frame = reply(&get, COMMITTED, value);
    let Some(settings::Outcome::Applied { theme, pointer, .. }) =
        client.accept(PID, 0, proto::TAG, &frame)
    else {
        panic!("expected a confirmed record");
    };
    let (_, frame) = client.set(1, theme, true, (pointer.0, !pointer.1)).unwrap();
    let desired = proto::decode(proto::parse_request(&frame).unwrap().value).unwrap();
    assert_eq!(desired.motion(), Motion::None);
    assert_ne!(desired.keep_pointer_visible(), pointer.1);
}

#[test]
fn existing_settings_calls_keep_the_confirmed_primary_button() {
    let mut client = settings::Client::new(PID, EPOCH, TIMEOUT);
    let get = client.get(0).unwrap();
    let right = committed_light() | (1 << 49);
    let frame = reply(&get, COMMITTED, right);
    let Some(settings::Outcome::Applied {
        theme,
        reduced_motion,
        pointer,
        defaulted,
    }) = client.accept(PID, 0, proto::TAG, &frame)
    else {
        panic!("expected a confirmed record");
    };
    assert!(!defaulted);
    assert_eq!(
        settings::Target::Motion.label(theme, reduced_motion, pointer),
        UI.reduce()
    );
    let (kind, frame) = client.set(1, theme, true, pointer).unwrap();
    assert_eq!(kind, settings::Kind::Set);
    let desired = proto::decode(proto::parse_request(&frame).unwrap().value).unwrap();
    assert!(desired.right_primary());
    assert!(desired.reduced_motion());
    assert_eq!(desired.text_scale_percent(), 125);
}

fn search_blank(shell: &mut Shell, minutes: PhysicalKey) {
    use PhysicalKey::*;
    shell.open(Page::Search);
    for k in [
        S, C, R, E, E, N, Space, O, F, F, Space, A, F, T, E, R, Space, minutes, Space, M, I, N,
    ] {
        key(shell, k);
    }
}

#[test]
fn search_timer_needs_a_complete_sentence_then_explicit_confirmation() {
    use PhysicalKey::{Backspace, Digit5, Digit7, Enter};
    let light = committed_light();
    let mut shell = connected(COMMITTED, light);
    search_blank(&mut shell, Digit7);
    key(&mut shell, Enter);
    assert_eq!(shell.heading(), UI.search_actions());
    assert!(shell.take_settings_request().is_none());
    search_blank(&mut shell, Digit5);
    click(&mut shell, UI.review_blank());
    assert_eq!(shell.heading(), UI.blank_proposal());
    assert_eq!(
        shell.controls(D.0, D.1, D.2)[shell.focus()].unwrap().label,
        UI.keep_blank_never()
    );
    assert!(shell.take_settings_request().is_none());
    key(&mut shell, Enter);
    assert_eq!(shell.heading(), UI.search_actions());
    assert!(shell.take_settings_request().is_none());
    key(&mut shell, Enter);
    key(&mut shell, Backspace);
    assert_eq!(shell.heading(), UI.search_actions());
    assert!(shell.take_settings_request().is_none());
    search_blank(&mut shell, Digit5);
    key(&mut shell, Enter);
    click(&mut shell, UI.apply_blank_5());
    assert_eq!(shell.page(), Page::Settings);
    let (set, frame) = request(&mut shell);
    assert_eq!((set.op, set.value), (proto::OP_SET, light | 2 << 50));
    assert_eq!(shell.settings().timers.blank_minutes(), 0);
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    assert_eq!(shell.settings().timers.blank_minutes(), 5);
    assert_eq!(
        shell.controls(D.0, D.1, D.2)[shell.focus()].unwrap().label,
        UI.blank_5()
    );
    assert!(shell.take_settings_request().is_none());
    click(&mut shell, UI.undo_change());
    let (undo, _) = request(&mut shell);
    assert_eq!(undo.value, light);
}

#[test]
fn returning_to_the_query_disarms_the_selected_timer_change() {
    use PhysicalKey::{Delete, Digit5, End, Enter, Home, Tab};
    for navigation in [Some(Home), Some(End), Some(Delete), None] {
        let mut shell = connected(COMMITTED, committed_light());
        search_blank(&mut shell, Digit5);
        let query = shell.query().to_owned();
        key(&mut shell, Enter);
        key(&mut shell, Tab);
        assert_eq!(
            shell.controls(D.0, D.1, D.2)[shell.focus()].unwrap().label,
            UI.apply_blank_5()
        );
        if let Some(keycode) = navigation {
            key(&mut shell, keycode);
        } else {
            let b = shell.controls(D.0, D.1, D.2)[0].unwrap().bounds;
            let at = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
            shell.mouse(at, true, true, D.0, D.1, D.2);
            shell.mouse(at, false, false, D.0, D.1, D.2);
        }
        assert_eq!(shell.focus(), 0, "{navigation:?}");
        assert_eq!(shell.query(), query);
        assert_eq!(shell.heading(), UI.search_actions());
        key(&mut shell, Enter);
        assert!(shell.take_settings_request().is_none());
        assert_eq!(shell.heading(), UI.blank_proposal());
        assert_eq!(
            shell.controls(D.0, D.1, D.2)[shell.focus()].unwrap().label,
            UI.keep_blank_never()
        );
    }
}

#[test]
fn timer_proposals_reject_extra_input_and_stale_reviews() {
    use PhysicalKey::{Digit5, Enter, Escape, Period, Tab};
    let mut shell = connected(COMMITTED, committed_light());
    search_blank(&mut shell, Digit5);
    key(&mut shell, Period);
    key(&mut shell, Enter);
    assert_eq!(shell.heading(), UI.search_actions());
    assert!(shell.take_settings_request().is_none());
    search_blank(&mut shell, Digit5);
    key(&mut shell, Enter);
    key(&mut shell, Escape);
    assert_eq!(shell.heading(), UI.search_actions());
    key(&mut shell, Enter);
    key(&mut shell, Tab);
    assert_eq!(
        shell.controls(D.0, D.1, D.2)[shell.focus()].unwrap().label,
        UI.apply_blank_5()
    );
    shell.connect_settings(PID, EPOCH + 1, TIMEOUT, 1);
    let (get, _) = request(&mut shell);
    assert_eq!(get.op, proto::OP_GET);
    key(&mut shell, Enter);
    assert!(shell.take_settings_request().is_none());
    assert_eq!(shell.settings().timers.blank_minutes(), 0);
}

#[test]
fn timers_require_confirmation_and_survive_other_edits() {
    let light = committed_light();
    let mut shell = connected(COMMITTED, light);
    select_category(&mut shell, UI.display());
    click(&mut shell, UI.blank_never());
    let (set, frame) = request(&mut shell);
    assert_eq!((set.op, set.value), (proto::OP_SET, light | 1 << 50));
    assert_eq!(shell.settings().timers.blank_minutes(), 0);
    assert!(deliver(&mut shell, &frame, FAILED, light));
    assert_eq!(shell.settings().timers.blank_minutes(), 0);
    let (_, frame) = request(&mut shell);
    assert!(deliver(&mut shell, &frame, COMMITTED, light));
    assert_eq!(shell.notice(), UI.settings_not_saved());

    click(&mut shell, UI.blank_never());
    let (set, frame) = request(&mut shell);
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    assert_eq!(shell.notice(), "");
    click(&mut shell, UI.lock_5());
    let (set, frame) = request(&mut shell);
    assert_eq!(set.value, light | 1 << 50 | 1 << 53);
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    let timers = shell.settings().timers;
    assert_eq!((timers.blank_minutes(), timers.lock_minutes()), (1, 15));

    // An unrelated edit writes the full record and keeps both timers.
    select_category(&mut shell, UI.accessibility());
    click(&mut shell, UI.primary_left());
    let (set, _) = request(&mut shell);
    assert_eq!(set.value, light | 1 << 49 | 1 << 50 | 1 << 53);
}

#[test]
fn large_settings_report_only_visible_controls_and_follow_keyboard_focus() {
    use nieuw_os_window_session::scene::{sem1::MAX_SHELL_NODES, Scene};
    use ui_core::semantics::{Node, States};
    let mut scene = Scene::new(D.0, D.1, D.2, [1, 2]).unwrap();
    scene.shell = connected(
        COMMITTED,
        record(RecordTheme::Dark, 200, false, Contrast::Standard),
    );
    let mut hidden = false;
    for _ in 0..24 {
        key(&mut scene.shell, PhysicalKey::Tab);
        let mut nodes = [Node::default(); MAX_SHELL_NODES];
        let count = scene.sem1_nodes(&mut nodes).unwrap();
        for (index, c) in scene
            .shell
            .controls(D.0, D.1, D.2)
            .iter()
            .flatten()
            .enumerate()
        {
            let item = nodes[..count]
                .iter()
                .find(|n| n.id == scene.shell.control_id(index));
            if c.bounds.width == 0 {
                hidden = true;
                assert_ne!(index, scene.shell.focus(), "{}", c.label);
                assert!(item.is_none(), "{}", c.label);
            } else {
                let item = item.unwrap();
                assert_eq!(item.bounds.width, c.bounds.width);
                assert_eq!(
                    item.states.contains(States::FOCUSED),
                    index == scene.shell.focus()
                );
            }
        }
    }
    assert!(hidden);
}

#[test]
fn text_size_waits_for_confirmation_preserves_other_choices_and_supports_undo() {
    let value = |percent| {
        encode(
            Record::new(RecordTheme::Light, percent, false)
                .unwrap()
                .with_contrast(Contrast::High)
                .with_pointer(PointerSize::Large, true)
                .with_sticky_keys(true),
        )
    };
    let mut shell = connected(COMMITTED, value(100));
    click(&mut shell, UI.text_size_100());
    for (before, after) in [(100, 125), (125, 150), (150, 200), (200, 100)] {
        if before != 100 {
            key(&mut shell, PhysicalKey::Enter);
        }
        let (set, frame) = request(&mut shell);
        assert_eq!((set.op, set.value), (proto::OP_SET, value(after)));
        assert_eq!(shell.text_percent(), before);
        assert!(deliver(&mut shell, &frame, COMMITTED, value(after)));
        assert_eq!(shell.text_percent(), after);
        assert_ne!(shell.notice(), UI.settings_not_saved());
    }
    click(&mut shell, UI.undo_change());
    let (undo, frame) = request(&mut shell);
    assert_eq!(undo.value, value(200));
    assert!(deliver(&mut shell, &frame, COMMITTED, undo.value));
    assert_eq!(shell.text_percent(), 200);
}

#[test]
fn rejected_text_size_keeps_the_confirmed_scale_after_resync() {
    let saved = encode(Record::new(RecordTheme::Dark, 125, false).unwrap());
    let mut shell = connected(COMMITTED, saved);
    click(&mut shell, UI.text_size_125());
    let (set, frame) = request(&mut shell);
    assert!(deliver(&mut shell, &frame, REJECTED, set.value));
    assert_eq!(shell.text_percent(), 125);
    let (get, frame) = request(&mut shell);
    assert_eq!(get.op, proto::OP_GET);
    assert!(deliver(&mut shell, &frame, COMMITTED, saved));
    assert_eq!(shell.text_percent(), 125);
    assert_eq!(shell.notice(), UI.settings_not_saved());
}

#[test]
fn compact_search_reaches_each_result_in_order() {
    let mut shell = connected(
        COMMITTED,
        record(RecordTheme::Dark, 200, false, Contrast::Standard),
    );
    click(&mut shell, UI.find_settings());
    assert_eq!(shell.focus(), 0);
    key(&mut shell, PhysicalKey::S);
    let count = shell.controls(D.0, D.1, D.2).iter().flatten().count() - 2;
    assert!(count > 1);
    for expected in 1..=count {
        key(&mut shell, PhysicalKey::Tab);
        assert_eq!(shell.focus(), expected);
        assert!(
            shell.controls(D.0, D.1, D.2)[expected]
                .unwrap()
                .bounds
                .width
                > 0
        );
    }
}

#[test]
fn compact_page_down_exposes_reset() {
    let mut shell = connected(
        COMMITTED,
        record(RecordTheme::Dark, 200, false, Contrast::Standard),
    );
    let visible = |s: &Shell| {
        s.controls(D.0, D.1, D.2)
            .iter()
            .flatten()
            .any(|c| c.label == UI.reset_settings() && c.bounds.width > 0)
    };
    assert!(!visible(&shell));
    key(&mut shell, PhysicalKey::PageDown);
    assert!(visible(&shell));
    key(&mut shell, PhysicalKey::PageUp);
    assert!(!visible(&shell));
}

#[test]
fn wide_accessibility_keeps_preferences_in_place_when_undo_appears() {
    let mut shell = connected(
        COMMITTED,
        record(RecordTheme::Dark, 100, false, Contrast::Standard),
    );
    let bounds = |s: &Shell, label: &str| {
        s.controls(D.0, D.1, D.2)
            .iter()
            .flatten()
            .find(|c| c.label == label)
            .unwrap()
            .bounds
    };
    let size = bounds(&shell, UI.text_size_100());
    let stop = bounds(&shell, UI.motion_stop());
    assert_eq!(size.y, stop.y);
    assert!(size.width > 0 && size.x + (size.width as i32) < stop.x);
    let reset = bounds(&shell, UI.reset_settings());
    let motion = bounds(&shell, motion_label(&shell));
    click_theme(&mut shell);
    let (set, frame) = request(&mut shell);
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    assert_eq!(bounds(&shell, UI.reset_settings()), reset);
    assert_eq!(bounds(&shell, motion_label(&shell)), motion);
    let undo = bounds(&shell, UI.undo_change());
    assert_eq!(undo.y, reset.y);
    assert!(reset.width > 0 && reset.x + (reset.width as i32) < undo.x);
    click(&mut shell, UI.undo_change());
    assert_eq!(
        request(&mut shell).0.value,
        record(RecordTheme::Dark, 100, false, Contrast::Standard)
    );
}

#[test]
fn stopped_motion_offers_normal_without_showing_two_active_profiles() {
    use nieuw_os_settings_core::Motion;
    let off = encode(proto::defaults().with_motion(Motion::None));
    let mut shell = connected(COMMITTED, off);
    fn checked(shell: &Shell) -> Vec<&str> {
        shell
            .controls(D.0, D.1, D.2)
            .into_iter()
            .flatten()
            .filter(|c| c.icon == nieuw_os_graphics::Icon::Check)
            .map(|c| c.label)
            .collect()
    }
    assert_eq!(checked(&shell), [UI.motion_stopped()]);
    click(&mut shell, UI.motion_normal());
    let (set, frame) = request(&mut shell);
    assert_eq!(set.op, proto::OP_SET);
    assert_eq!(proto::decode(set.value).unwrap().motion(), Motion::Normal);
    assert_eq!(checked(&shell), [UI.motion_stopped()]);
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    assert_eq!(shell.motion(), Motion::Normal);
    assert!(checked(&shell).is_empty());
}

#[test]
fn stopping_motion_waits_for_confirmation_and_survives_a_theme_change() {
    use nieuw_os_settings_core::Motion;
    let mut shell = connected(COMMITTED, encode(proto::defaults()));
    click(&mut shell, UI.motion_stop());
    let (set, frame) = request(&mut shell);
    assert_eq!(set.op, proto::OP_SET);
    assert_eq!(proto::decode(set.value).unwrap().motion(), Motion::None);
    assert_eq!(shell.motion(), Motion::Reduced);
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    assert_eq!(shell.motion(), Motion::None);
    assert!(shell.reduced_motion);
    click_theme(&mut shell);
    let (set, frame) = request(&mut shell);
    assert_eq!(proto::decode(set.value).unwrap().motion(), Motion::None);
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    let mut restored = connected(COMMITTED, set.value);
    assert_eq!(restored.motion(), Motion::None);
    click(&mut restored, UI.motion_stopped());
    let (set, frame) = request(&mut restored);
    assert_eq!(proto::decode(set.value).unwrap().motion(), Motion::Reduced);
    assert!(deliver(&mut restored, &frame, COMMITTED, set.value));
    assert_eq!(restored.motion(), Motion::Reduced);
}

#[test]
fn a_new_message_is_immediately_visible_with_motion_off() {
    use nieuw_os_settings_core::Motion;
    use nieuw_os_window_session::{
        clipboard::Notice,
        scene::{Damage, Scene},
    };
    let mut scene = Scene::new(D.0, D.1, D.2, [17, 29]).unwrap();
    let mut damage = Damage::new(D.0, D.1).unwrap();
    scene.shell.connect_settings(PID, EPOCH, TIMEOUT, 0);
    let (_, frame) = request(&mut scene.shell);
    let still = encode(proto::defaults().with_motion(Motion::None));
    assert!(deliver(&mut scene.shell, &frame, COMMITTED, still));
    assert!(scene.set_clipboard_notice(Notice::Copied));
    scene.appear(100, &mut damage);
    assert!(!scene.is_appearing());
    assert_eq!(scene.appearing_frames(), 0);
}

fn labels(shell: &Shell) -> Vec<String> {
    let controls = shell.controls(D.0, D.1, D.2);
    controls
        .iter()
        .flatten()
        .map(|c| c.label.to_owned())
        .collect()
}
fn becomes(now: &str, usual: &str) -> String {
    let value = usual.rsplit_once(" · ").expect("a name and a value").1;
    UI.reset_becomes()
        .replace("{now}", now)
        .replace("{new}", value)
}

#[test]
fn reset_first_shows_what_changes_and_a_setting_can_be_left_out() {
    let before = Record::new(RecordTheme::Light, 150, true)
        .unwrap()
        .with_right_primary(true);
    let mut shell = connected(COMMITTED, encode(before));
    click(&mut shell, UI.reset_settings());
    assert!(
        shell.take_settings_request().is_none(),
        "nothing changed yet"
    );
    assert_eq!(shell.settings().heading(""), UI.reset_settings());
    let theme = becomes(UI.light(), UI.dark());
    let text = becomes(UI.text_size_150(), UI.text_size_100());
    let button = becomes(UI.primary_right(), UI.primary_left());
    let end = |apply: &str| {
        [
            apply.to_owned(),
            UI.editor_cancel().into(),
            UI.close().into(),
        ]
    };
    let shown = labels(&shell);
    let rows = &shown[shown.len() - 6..];
    assert_eq!(rows[..3], [theme.clone(), text.clone(), button.clone()]);
    assert_eq!(rows[3..], end(UI.reset_settings()));
    assert_eq!(
        shell.controls(D.0, D.1, D.2)[shell.focus()].unwrap().label,
        theme
    );

    // Leave the text size out, with the keyboard. The focus stays on its row.
    key(&mut shell, PhysicalKey::Down);
    key(&mut shell, PhysicalKey::Space);
    let stays = UI.reset_stays().replace("{now}", UI.text_size_150());
    assert_eq!(
        shell.controls(D.0, D.1, D.2)[shell.focus()].unwrap().label,
        stays
    );
    let some = UI
        .reset_some()
        .replace("{chosen}", "2")
        .replace("{all}", "3");
    assert_eq!(labels(&shell)[shown.len() - 3..], end(&some));
    click(&mut shell, &some);
    let (set, frame) = request(&mut shell);
    let wanted = Record::new(RecordTheme::System, 150, true).unwrap();
    assert_eq!((set.op, set.value), (proto::OP_SET, encode(wanted)));
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    assert_eq!(shell.notice(), UI.settings_reset());
    // One step back brings the whole record.
    click(&mut shell, UI.undo_reset());
    assert_eq!(request(&mut shell).0.value, encode(before));
}

#[test]
fn a_reset_that_is_cancelled_or_empty_changes_nothing() {
    let before = record(RecordTheme::Light, 100, true, Contrast::Standard);
    let page = |shell: &Shell| shell.settings().heading("").to_owned();
    for cancel in [0, 1, 2] {
        let mut shell = connected(COMMITTED, before);
        click(&mut shell, UI.reset_settings());
        match cancel {
            0 => click(&mut shell, UI.editor_cancel()),
            1 => key(&mut shell, PhysicalKey::Escape),
            _ => click(&mut shell, UI.display()),
        }
        assert_eq!(shell.page(), Page::Settings);
        assert_eq!(
            page(&shell),
            if cancel == 2 {
                UI.display()
            } else {
                UI.accessibility()
            }
        );
        if cancel != 2 {
            let focus = shell.controls(D.0, D.1, D.2)[shell.focus()].unwrap();
            assert_eq!(focus.label, UI.reset_settings());
        }
        assert!(shell.take_settings_request().is_none());
        shell.open(Page::Desktop);
        shell.open(Page::Settings);
        assert_ne!(page(&shell), UI.reset_settings());
    }
    let mut shell = connected(COMMITTED, before);
    click(&mut shell, UI.reset_settings());
    key(&mut shell, PhysicalKey::Space);
    let none = UI
        .reset_some()
        .replace("{chosen}", "0")
        .replace("{all}", "1");
    click(&mut shell, &none);
    assert!(shell.take_settings_request().is_none());
    assert_eq!(shell.notice(), UI.reset_none());
    assert_eq!(page(&shell), UI.reset_settings());

    // A dark theme and the default look the same: nothing to choose.
    let same = record(RecordTheme::Dark, 100, true, Contrast::Standard);
    let mut shell = connected(COMMITTED, same);
    click(&mut shell, UI.reset_settings());
    assert_eq!(page(&shell), UI.accessibility());
}

#[test]
fn a_reset_that_lands_after_the_page_was_left_is_still_called_a_reset() {
    let before = record(RecordTheme::Light, 150, true, Contrast::Standard);
    let mut shell = connected(COMMITTED, before);
    click(&mut shell, UI.reset_settings());
    click(&mut shell, &becomes(UI.light(), UI.dark()));
    click(
        &mut shell,
        &UI.reset_some()
            .replace("{chosen}", "1")
            .replace("{all}", "2"),
    );
    let (set, frame) = request(&mut shell);
    shell.open(Page::Desktop);
    shell.open(Page::Settings);
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    assert_eq!(shell.notice(), UI.settings_reset());
}

#[test]
fn a_size_between_two_steps_is_in_the_reset_as_the_step_on_the_screen() {
    let before = record(RecordTheme::Dark, 175, true, Contrast::Standard);
    let mut shell = connected(COMMITTED, before);
    click(&mut shell, UI.reset_settings());
    assert!(labels(&shell).contains(&becomes(UI.text_size_150(), UI.text_size_100())));
    assert!(shell.take_settings_request().is_none());
}

#[test]
fn a_change_that_lands_while_the_proposal_is_open_is_shown_in_it() {
    let before = record(RecordTheme::Light, 100, true, Contrast::Standard);
    let mut shell = connected(COMMITTED, before);
    let steps = (UI.text_size_100(), UI.text_size_125());
    click(&mut shell, steps.0);
    let (set, frame) = request(&mut shell);
    click(&mut shell, UI.reset_settings());
    let late = becomes(steps.1, steps.0);
    assert!(!labels(&shell).contains(&late));
    // While it is saved, the proposal cannot be taken.
    click(&mut shell, UI.reset_settings());
    assert!(shell.take_settings_request().is_none());
    assert_eq!(shell.notice(), UI.fs_saving());
    assert!(deliver(&mut shell, &frame, COMMITTED, set.value));
    assert!(labels(&shell).contains(&late));
    let focus = shell.controls(D.0, D.1, D.2)[shell.focus()].unwrap();
    assert_eq!(
        focus.label,
        UI.reset_settings(),
        "the focus stays on the button"
    );
}
