//! What a person chose in first use is stored after the account, and only then.
//! The real settings service answers. The language is process-wide, so this is one test.
use nieuw_os_graphics::text::labels::UI;
use nieuw_os_settings_core::{zones, MediaError, SettingsMedia, SLOT_LEN};
use nieuw_os_settings_volume_example::proto::{self, Service};
use nieuw_os_window_session::{
    session::{AccountId, UnavailableBroker},
    settings::{Correction, Language},
    shell::{EnrolFailure, EnrolReply, Page, ProfileEnrolment, Shell},
};
use ui_core::{us_character, KeyAction, KeyboardEvent, PhysicalKey};

/// 31 December 2026, 13:30 UTC.
const NOW: i64 = 1_798_723_800;
const PID: u64 = 77;
const DESKTOP: u64 = 5;
const KEY: &str = "A1B0-1234-5678-9ABC-DEFG-HJKM-NPQR-STVW";

#[derive(Clone)]
struct Disk {
    slots: [[u8; SLOT_LEN]; 2],
    /// How many writes still succeed.
    full: Option<usize>,
}
const EMPTY: Disk = Disk {
    slots: [[0; SLOT_LEN]; 2],
    full: None,
};
impl SettingsMedia for Disk {
    fn read(&mut self, slot: usize, out: &mut [u8; SLOT_LEN]) -> Result<(), MediaError> {
        *out = self.slots[slot];
        Ok(())
    }
    fn write(&mut self, slot: usize, bytes: &[u8; SLOT_LEN]) -> Result<(), MediaError> {
        if let Some(left) = &mut self.full {
            *left = left.checked_sub(1).ok_or(MediaError::Io)?;
        }
        self.slots[slot] = *bytes;
        Ok(())
    }
    fn flush(&mut self) -> Result<(), MediaError> {
        Ok(())
    }
}
struct Accounts;
impl ProfileEnrolment for Accounts {
    fn available(&self) -> bool {
        true
    }
    fn begin(&mut self, _: &str, _: &[u8]) -> Result<(), EnrolFailure> {
        Ok(())
    }
    fn confirm(&mut self, _: &[u8]) -> Result<(), EnrolFailure> {
        Ok(())
    }
    fn abandon(&mut self) {}
}
type Desktop = Shell<UnavailableBroker, Accounts>;

#[rustfmt::skip]
const KEYS: [PhysicalKey; 37] = {
    use PhysicalKey::*;
    [
        A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z, Semicolon,
        Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9,
    ]
};
fn type_text(shell: &mut Desktop, text: &str) {
    for byte in text.bytes() {
        let shift = byte.is_ascii_uppercase() || byte == b':';
        let types = |key: &&PhysicalKey| us_character(**key, shift, false) == Some(byte);
        press(shell, *KEYS.iter().find(types).unwrap(), shift);
    }
}
fn press(shell: &mut Desktop, key: PhysicalKey, shift: bool) {
    for action in [KeyAction::Press, KeyAction::Release] {
        let mut event = KeyboardEvent {
            key,
            action,
            modifiers: Default::default(),
        };
        event.modifiers.left_shift = shift;
        shell.key(event, 1280, 720, 1);
    }
}
fn enter(shell: &mut Desktop) {
    press(shell, PhysicalKey::Enter, false);
}
fn click(shell: &mut Desktop, label: &str) {
    let all = shell.controls(1280, 720, 1);
    let b = all
        .iter()
        .flatten()
        .find(|c| c.label == label)
        .expect("a control")
        .bounds;
    let at = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
    shell.mouse(at, true, true, 1280, 720, 1);
    shell.mouse(at, false, false, 1280, 720, 1);
}
/// The service answers until nothing is asked any more.
fn settle(shell: &mut Desktop, service: &mut Service<Disk>) -> usize {
    let mut asked = 0;
    while let Some(frame) = shell.take_settings_request() {
        let reply = service.handle(DESKTOP, 0, proto::TAG, &frame).unwrap();
        shell.settings_reply(PID, 0, proto::TAG, &reply);
        asked += 1;
        assert!(asked < 9);
    }
    asked
}
fn start(disk: Disk) -> (Desktop, Service<Disk>) {
    let mut shell = Shell::with_services(false, UnavailableBroker, Accounts, &[]);
    let mut service = Service::new(disk, DESKTOP);
    shell.connect_settings(PID, 1, 100, 0);
    shell.set_clock(Some(NOW));
    settle(&mut shell, &mut service);
    (shell, service)
}
/// Dutch, Brussels, and a clock that is an hour ahead.
fn choose(shell: &mut Desktop) {
    shell.open(Page::Welcome);
    enter(shell);
    click(shell, "Nederlands");
    assert_eq!((shell.page(), UI.language_tag()), (Page::Language, "nl"));
    click(shell, UI.setup_next());
    assert_eq!(shell.page(), Page::Place);
    type_text(shell, "gent");
    enter(shell);
    assert_eq!((shell.page(), shell.focus()), (Page::Place, 2));
    enter(shell);
    assert_eq!((shell.page(), shell.clock()), (Page::Check, "14:30"));
    enter(shell);
    assert_eq!(shell.page(), Page::Time);
    type_text(shell, "13:25");
    enter(shell);
    enter(shell);
    // Steps of a quarter hour keep the minutes of the computer.
    assert_eq!((shell.page(), shell.clock()), (Page::Check, "13:30"));
}
fn make_account(shell: &mut Desktop) {
    click(shell, UI.setup_next());
    assert_eq!(shell.page(), Page::ProfileName);
    type_text(shell, "Ann");
    enter(shell);
    let secret = "abcdefgh";
    type_text(shell, secret);
    press(shell, PhysicalKey::Tab, false);
    type_text(shell, secret);
    enter(shell);
    enter(shell);
    enter(shell);
    assert!(shell.enrolment_reply(EnrolReply::Key(KEY)));
    enter(shell);
    type_text(shell, &KEY.replace('-', ""));
    enter(shell);
    assert_eq!(
        shell.take_settings_request(),
        None,
        "nothing before the account"
    );
    assert!(shell.enrolment_reply(EnrolReply::Created(AccountId::new(1).unwrap())));
}

#[test]
fn the_first_choices_are_stored_after_the_account() {
    // Who stops keeps nothing, on the screen or on the disk.
    let (mut shell, mut service) = start(EMPTY);
    choose(&mut shell);
    press(&mut shell, PhysicalKey::Escape, false);
    assert_eq!(
        (UI.language_tag(), shell.named_clock()),
        ("en", "13:30 UTC")
    );
    assert_eq!(settle(&mut shell, &mut service), 0);

    // The service answers late, during the choices: they stay on the screen.
    let mut service = Service::new(EMPTY, DESKTOP);
    shell.connect_settings(PID, 1, 100, 0);
    choose(&mut shell);
    assert_eq!(settle(&mut shell, &mut service), 1);
    assert_eq!((UI.language_tag(), shell.clock()), ("nl", "13:30"));
    make_account(&mut shell);
    assert_eq!(shell.page(), Page::Auth);
    // The settings and the correction are two requests.
    assert_eq!(settle(&mut shell, &mut service), 2);
    assert_eq!(shell.notice(), UI.profile_created());
    assert_eq!((UI.language_tag(), shell.clock()), ("nl", "13:30"));

    // The next start shows the same, and asks for nothing.
    let disk = service.media_mut().clone();
    let (mut shell, _) = start(disk);
    assert_eq!((UI.language_tag(), shell.clock()), ("nl", "13:30"));
    let region = shell.settings().region;
    assert_eq!(region.language, Language::from_code("nl").unwrap());
    assert_eq!(zones::name(region.zone.number()), Some("Europe/Brussels"));
    assert_eq!(
        shell.settings().correction,
        Correction::from_quarters(-4).unwrap()
    );

    // The language of the firmware is only a proposal: a language that was chosen stays.
    shell.propose_language(Language::from_code("en"));
    shell.open(Page::Welcome);
    assert_eq!(UI.language_tag(), "nl");
    let (mut shell, mut service) = start(EMPTY);
    // This image has no German: that would be a page without words.
    for (firmware, shown) in [("de", "en"), ("nl", "nl")] {
        shell.propose_language(Language::from_code(firmware));
        shell.open(Page::Users);
        assert_eq!(UI.language_tag(), "en");
        shell.open(Page::Welcome);
        assert_eq!(UI.language_tag(), shown);
    }
    enter(&mut shell);
    let first = shell.controls(1280, 720, 1)[0].unwrap().label;
    assert_eq!((shell.page(), first), (Page::Language, "Nederlands"));
    press(&mut shell, PhysicalKey::Escape, false);
    assert_eq!(UI.language_tag(), "en");
    assert_eq!(settle(&mut shell, &mut service), 0);

    // A disk that refuses: the account stays, and the screen says what is not saved.
    for full in [0, 1] {
        let (mut shell, mut service) = start(EMPTY);
        choose(&mut shell);
        make_account(&mut shell);
        service.media_mut().full = Some(full);
        settle(&mut shell, &mut service);
        assert_eq!(shell.page(), Page::Auth);
        assert_eq!(shell.notice(), UI.settings_not_saved());
        let stored = service.media_mut().clone();
        let (after, _) = start(Disk {
            full: None,
            ..stored
        });
        assert_eq!(
            shell.clock(),
            after.clock(),
            "the screen shows what is stored"
        );
    }

    // Without a place the clock shows UTC as it is, whatever was put right before.
    let (mut shell, _) = start(EMPTY);
    choose(&mut shell);
    press(&mut shell, PhysicalKey::Tab, false);
    enter(&mut shell);
    click(&mut shell, UI.place_later());
    assert_eq!(shell.page(), Page::Check);
    assert_eq!(shell.named_clock(), "13:30 UTC");
    assert_eq!(shell.focus(), 1, "the time cannot be put right");

    // Each answer to a change is lost once, but the changes are stored: nothing is said.
    let (mut shell, mut service) = start(EMPTY);
    choose(&mut shell);
    make_account(&mut shell);
    for step in 1..=2 {
        let frame = shell.take_settings_request().expect("a change");
        service.handle(DESKTOP, 0, proto::TAG, &frame).unwrap();
        shell.settings_tick(step * 100_000);
        let read = shell.take_settings_request().expect("a read");
        let reply = service.handle(DESKTOP, 0, proto::TAG, &read).unwrap();
        shell.settings_reply(PID, 0, proto::TAG, &reply);
    }
    assert_eq!(settle(&mut shell, &mut service), 0);
    assert_ne!(shell.notice(), UI.settings_not_saved());
    assert_eq!((UI.language_tag(), shell.clock()), ("nl", "13:30"));
    // A service that never answers ends in the notice and in what is stored.
    let (mut shell, _) = start(EMPTY);
    choose(&mut shell);
    make_account(&mut shell);
    shell.settings_tick(100_000);
    shell.settings_tick(200_000);
    assert_eq!(shell.notice(), UI.settings_not_saved());
    assert_eq!(shell.named_clock(), "13:30 UTC");
}
