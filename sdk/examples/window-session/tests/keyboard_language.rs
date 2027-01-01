//! The line that names the keyboard layout follows the language. The language belongs to
//! the whole process, so this file holds one test. Host evidence only.
use nieuw_os_graphics::text::labels::set_language;
use nieuw_os_settings_core::{Language, Settings, Theme};
use nieuw_os_settings_volume_example::{encode, proto};
use nieuw_os_window_session::{
    session::{AccountId, AuthBroker, AuthFailure, AuthMethod, AuthRequest, BrokerTicket},
    shell::{LocalProfile, Page, Shell, UnavailableEnrolment},
};
use ui_core::{KeyAction, KeyboardEvent, PhysicalKey};

struct Password;
impl AuthBroker for Password {
    fn lock(&mut self) {}
    fn method_available(&self, _: AccountId, method: AuthMethod) -> bool {
        method == AuthMethod::Password
    }
    fn begin(&mut self, _: AuthRequest, _: &[u8]) -> Result<(), AuthFailure> {
        Ok(())
    }
    fn activate(&mut self, _: AuthRequest, _: &BrokerTicket) -> Result<(), AuthFailure> {
        Ok(())
    }
}

#[test]
fn one_answer_brings_the_language_and_the_name_of_the_layout() {
    #[cfg(feature = "dutch-from-file")]
    nieuw_os_graphics::probe::in_every_language(|_| {});
    set_language(Some("en"));
    let id = AccountId::new(1).unwrap();
    let list = Box::leak(Box::new([LocalProfile { id, name: "Anna" }]));
    let mut shell = Shell::with_services(false, Password, UnavailableEnrolment, list);
    shell.lock();
    // The lock page, then the account on the page of the people.
    for key in [PhysicalKey::Enter, PhysicalKey::Tab, PhysicalKey::Enter] {
        for action in [KeyAction::Press, KeyAction::Release] {
            let event = KeyboardEvent {
                key,
                action,
                modifiers: Default::default(),
            };
            shell.key(event, 800, 500, 1);
        }
    }
    assert_eq!(shell.page(), Page::Auth);
    shell.connect_settings(31, 1, 100, 0);
    let mut reply = shell.take_settings_request().unwrap();
    let dutch = Language::from_code("nl").unwrap();
    let stored = Settings::new(Theme::Light, 100, false).unwrap();
    reply[6..8].copy_from_slice(&(proto::OP_GET | proto::REPLY).to_le_bytes());
    reply[24..32].copy_from_slice(&proto::COMMITTED.to_le_bytes());
    reply[32..40].copy_from_slice(&encode(stored.with_language(dutch)).to_le_bytes());
    reply[42] = 5;
    assert!(shell.settings_reply(31, 0, proto::TAG, &reply));
    assert_eq!(shell.lines()[2], "Toetsenbord: Français (AZERTY)");
}
