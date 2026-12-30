//! #1198: a change refused by a corrupt settings store (U05 recovery path).
//! The service never reformats a corrupt store: SET answers FAILED and the
//! resync GET answers DEFAULTED. Host evidence only; the native leg is
//! tools/run_window_session_net.py --case settings-corrupt.
use nieuw_os_graphics::text::labels::UI;
use nieuw_os_settings_volume_example::{
    encode,
    proto::{self, DEFAULTED, FAILED},
};
use nieuw_os_window_session::{settings, shell::Shell};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

const PID: u64 = 77;

fn reply(frame: &[u8; proto::SIZE], status: u64, value: u64) -> [u8; proto::SIZE] {
    let mut out = *frame;
    let op = u16::from_le_bytes([out[6], out[7]]) | proto::REPLY;
    out[6..8].copy_from_slice(&op.to_le_bytes());
    out[24..32].copy_from_slice(&status.to_le_bytes());
    out[32..40].copy_from_slice(&value.to_le_bytes());
    out
}

fn answer(shell: &mut Shell, op: u16, status: u64) {
    let frame = shell.take_settings_request().expect("a request is queued");
    assert_eq!(proto::parse_request(&frame).unwrap().op, op);
    let value = encode(proto::defaults());
    assert!(shell.settings_reply(PID, 0, proto::TAG, &reply(&frame, status, value)));
}

#[test]
fn a_refused_change_on_a_corrupt_store_stays_reported_as_not_saved() {
    let mut shell = Shell::new(false);
    shell.connect_settings(PID, 9, 300, 0);
    answer(&mut shell, proto::OP_GET, DEFAULTED);
    let defaulted = encode(proto::defaults()) | settings::SHOWN | settings::SHOWN_DEFAULTED;
    assert_eq!(shell.settings_report(), defaulted);
    assert_eq!(shell.notice(), UI.settings_defaulted());
    // The same keys as the native leg: F3 "ins", Accessibility, Motion.
    let keys = [
        PhysicalKey::F3,
        PhysicalKey::I,
        PhysicalKey::N,
        PhysicalKey::S,
        PhysicalKey::Enter,
    ]
    .into_iter()
    .chain(core::iter::repeat_n(PhysicalKey::Tab, 9))
    .chain([PhysicalKey::Enter])
    .chain(core::iter::repeat_n(PhysicalKey::Tab, 5))
    .chain([PhysicalKey::Enter]);
    for key in keys {
        let event = KeyboardEvent {
            key,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers::default(),
        };
        shell.key(event, 1280, 720, 1);
    }
    answer(&mut shell, proto::OP_SET, FAILED);
    assert!(
        shell.reduced_motion,
        "the previous reduced-motion setting remains enabled"
    );
    assert_eq!(shell.notice(), UI.settings_not_saved());
    assert_eq!(shell.settings_report(), defaulted | settings::NOT_SAVED);
    // The resync GET finds the store still corrupt; the failure stays visible.
    answer(&mut shell, proto::OP_GET, DEFAULTED);
    assert!(shell.reduced_motion);
    assert_eq!(shell.notice(), UI.settings_not_saved());
    assert_eq!(shell.settings_report(), defaulted | settings::NOT_SAVED);
    assert!(shell.take_settings_request().is_none());
}

#[test]
fn the_report_flags_never_overlap_a_settings_value() {
    use nieuw_os_settings_core::{Contrast, PointerSize, Settings, Theme};
    let widest = Settings::new(Theme::Dark, 200, true)
        .unwrap()
        .with_contrast(Contrast::High)
        .with_pointer(PointerSize::ExtraLarge, true);
    let flags = settings::SHOWN | settings::SHOWN_DEFAULTED | settings::NOT_SAVED;
    assert_eq!(encode(widest) >> 56, 0, "byte 7 stays free for the flags");
    assert_eq!(encode(widest) & flags, 0);
}
