use super::*;
use crate::session::{BrokerTicket, RetryPolicy, AUTH_TIMEOUT_MS};
use std::{string::String, vec::Vec};
use ui_core::KeyboardModifiers;

#[derive(Default)]
struct PendingBroker {
    attempts: usize,
    translated: bool,
    /// Refuses the request at once instead of leaving it pending.
    refuse: Option<AuthFailure>,
    /// Refuses a granted ticket; without it no test may reach activation.
    refuse_ticket: Option<AuthFailure>,
    /// Activation only sends, so a ticket is never refused at once.
    waits: bool,
    activations: usize,
    locks: usize,
    /// What asking for the accounts returns; `None` for no list.
    list: Option<Result<(), AuthFailure>>,
    update_trial: bool,
    recovery_copy: bool,
    recovery_start: bool,
    older_chip: bool,
    offers_recovery: bool,
    /// How often the page asked for a recovery start, and whether the desk was busy.
    recovery_asks: usize,
    busy: bool,
}

impl AuthBroker for PendingBroker {
    fn offers_recovery(&self) -> bool {
        self.offers_recovery
    }
    fn ask_recovery(&mut self) -> Result<(), AuthFailure> {
        self.recovery_asks += 1;
        match self.busy {
            true => Err(AuthFailure::Unavailable),
            false => Ok(()),
        }
    }
    fn older_chip(&self) -> bool {
        self.older_chip
    }
    fn recovery_start(&self) -> bool {
        self.recovery_start
    }
    fn update_trial(&self) -> bool {
        self.update_trial
    }
    fn recovery_copy(&self) -> bool {
        self.recovery_copy
    }
    fn list_accounts(&mut self) -> Result<(), AuthFailure> {
        self.list.unwrap_or(Err(AuthFailure::Unavailable))
    }
    fn method_available(&self, _: AccountId, method: AuthMethod) -> bool {
        method == AuthMethod::Password
    }

    fn begin(&mut self, _: AuthRequest, input: &[u8]) -> Result<(), AuthFailure> {
        self.attempts += 1;
        self.translated = input == b"Aa!?.";
        self.refuse.map_or(Ok(()), Err)
    }

    fn activate(&mut self, _: AuthRequest, _: &BrokerTicket) -> Result<(), AuthFailure> {
        self.activations += 1;
        if self.waits {
            return Ok(());
        }
        Err(self
            .refuse_ticket
            .expect("a pending request cannot grant access"))
    }

    fn activate_waits(&self) -> bool {
        self.waits
    }

    fn lock(&mut self) {
        self.locks += 1;
    }
}

fn entry() -> Shell<PendingBroker> {
    let mut shell = Shell::with_services(true, PendingBroker::default(), UnavailableEnrolment, &[]);
    shell
        .flow
        .select_account(Account::LocalUser(AccountId::new(1).unwrap()))
        .unwrap();
    shell.open(Page::Auth);
    shell
}

fn type_key(shell: &mut Shell<PendingBroker>, key: PhysicalKey, modifiers: KeyboardModifiers) {
    shell.key(
        KeyboardEvent {
            key,
            action: KeyAction::Press,
            modifiers,
        },
        1280,
        720,
        1,
    );
}

#[test]
fn local_feedback_respects_an_active_retry_notice() {
    let modifiers = KeyboardModifiers::default();
    for locked in [false, true] {
        for (page, tabs, feedback) in [
            (Page::Capability, 1, UI.service_missing()),
            (Page::Search, 0, UI.search_empty()),
        ] {
            let mut shell = entry();
            if locked {
                type_key(&mut shell, PhysicalKey::A, modifiers);
                shell.submit();
            }
            if page != Page::Auth {
                shell.open(page);
            }
            if locked {
                let request = shell.auth_request().unwrap();
                assert!(shell.broker_reply(BrokerReply::denied(
                    request,
                    AuthFailure::TemporarilyLocked(crate::session::RetryPolicy::new(10_000)),
                )));
                assert!(shell.notice().starts_with(UI.retry_prefix()));
            }
            if page == Page::Search {
                for _ in 0..4 {
                    type_key(&mut shell, PhysicalKey::A, modifiers);
                }
                assert!(shell.results()[0].is_none());
            } else {
                for _ in 0..tabs {
                    type_key(&mut shell, PhysicalKey::Tab, modifiers);
                }
                type_key(&mut shell, PhysicalKey::Enter, modifiers);
            }
            if locked {
                assert!(shell.notice().starts_with(UI.retry_prefix()));
            } else {
                assert_eq!(shell.notice(), feedback);
            }
        }
    }
}

#[test]
fn late_lockout_notice_survives_local_and_deferred_settings_changes() {
    for connected in [false, true] {
        let mut shell = entry();
        type_key(&mut shell, PhysicalKey::A, KeyboardModifiers::default());
        shell.submit();
        let request = shell.auth_request().unwrap();
        shell.open(Page::Settings);
        if connected {
            shell.connect_settings(42, 1, 100, 0);
        }
        assert!(shell.broker_reply(BrokerReply::denied(
            request,
            AuthFailure::TemporarilyLocked(crate::session::RetryPolicy::new(10_000)),
        )));
        assert!(shell.notice().starts_with(UI.retry_prefix()));
        // Reach Motion, Pointer size and Keep visible through Settings.
        for tabs in [9, 5, 1, 1] {
            for _ in 0..tabs {
                type_key(&mut shell, PhysicalKey::Tab, KeyboardModifiers::default());
            }
            type_key(&mut shell, PhysicalKey::Enter, KeyboardModifiers::default());
            assert!(shell.notice().starts_with(UI.retry_prefix()));
        }
        assert_eq!(shell.unsaved, connected);
        assert_eq!(shell.reduced_motion, connected);
        let expected = if connected {
            (settings::PointerSize::Standard, false)
        } else {
            (settings::PointerSize::Large, true)
        };
        assert_eq!(shell.pointer, expected);
        assert!(shell.flow.identity().is_none());
    }
}

#[test]
fn immediate_retry_after_timeout_uses_the_accepted_monotonic_time() {
    let mut shell = entry();
    shell.advance_time(15);
    type_key(&mut shell, PhysicalKey::A, KeyboardModifiers::default());
    shell.submit();
    let deadline = shell.flow.pending_request().unwrap().deadline_ms();
    assert!(shell.advance_time(deadline));
    assert_eq!(shell.held_secret_bytes(), 0);
    type_key(&mut shell, PhysicalKey::B, KeyboardModifiers::default());
    shell.submit();
    assert_eq!(shell.broker.attempts, 2);
    assert_eq!(
        shell.flow.pending_request().unwrap().deadline_ms(),
        deadline + AUTH_TIMEOUT_MS
    );
    assert!(shell.advance_time(deadline - 1));
    assert_eq!(shell.now_ms, deadline);
    assert!(shell.flow.pending_request().is_none());
    assert!(shell.flow.identity().is_none());
}

#[test]
fn profile_input_uses_shift_caps_and_punctuation_without_typing_shortcuts() {
    use PhysicalKey::*;
    let mut shell = entry();
    let caps = KeyboardModifiers {
        caps_lock: true,
        ..Default::default()
    };
    let shift = KeyboardModifiers {
        left_shift: true,
        ..Default::default()
    };
    type_key(&mut shell, A, caps);
    type_key(
        &mut shell,
        A,
        KeyboardModifiers {
            right_shift: true,
            ..caps
        },
    );
    type_key(&mut shell, Digit1, shift);
    type_key(&mut shell, Slash, shift);
    type_key(&mut shell, Period, caps);
    type_key(
        &mut shell,
        C,
        KeyboardModifiers {
            left_control: true,
            ..shift
        },
    );
    shell.submit();
    assert!(shell.broker.translated);
    assert_eq!(shell.held_secret_bytes(), 0);
    assert!(shell.flow.identity().is_none());
}

/// Unlock follows the field and the eye.
const SUBMIT: usize = 2;

/// Types one byte, moves to the button and presses it.
fn submit_with_button(shell: &mut Shell<PendingBroker>) -> AuthRequest {
    type_key(shell, PhysicalKey::A, KeyboardModifiers::default());
    for key in [PhysicalKey::Tab, PhysicalKey::Tab, PhysicalKey::Enter] {
        type_key(shell, key, KeyboardModifiers::default());
    }
    assert_eq!((shell.focus(), shell.notice()), (SUBMIT, UI.checking()));
    shell.auth_request().unwrap()
}

#[test]
fn each_failure_has_its_own_text_and_keeps_the_screen_locked() {
    // The last column is the focus after the reply.
    for (failure, text, focus) in [
        (AuthFailure::Denied, UI.wrong_password(), 0),
        (AuthFailure::TimedOut, UI.sign_in_timeout(), 0),
        (AuthFailure::Cancelled, "", SUBMIT),
        (AuthFailure::Unavailable, UI.sign_in_unavailable(), SUBMIT),
        (AuthFailure::HardwareUnavailable, UI.sign_in_no_chip(), 0),
        (AuthFailure::ChipLocked(None), UI.sign_in_chip_locked(), 0),
        (
            AuthFailure::ChipLocked(NonZeroU16::new(17)),
            &std::format!("{}17", UI.sign_in_chip_wait()),
            0,
        ),
        (AuthFailure::DriveUnavailable, UI.drive_silent(), 0),
        (AuthFailure::RandomUnavailable, UI.no_random(), 0),
        // Another account may still be whole.
        (AuthFailure::RecordsDamaged, UI.sign_in_damaged(), SUBMIT),
        (AuthFailure::RecordsNewer, UI.sign_in_newer(), SUBMIT),
        (
            AuthFailure::HardwareRemoved,
            UI.sign_in_chip_removed(),
            SUBMIT,
        ),
        (
            AuthFailure::StartChanged,
            UI.sign_in_start_changed(),
            SUBMIT,
        ),
        (AuthFailure::ServiceFailure, UI.sign_in_failed(), SUBMIT),
        (AuthFailure::InvalidReply, UI.sign_in_failed(), SUBMIT),
    ] {
        for at_once in [false, true] {
            let mut shell = entry();
            if at_once {
                shell.broker.refuse = Some(failure);
                use PhysicalKey::*;
                for key in [A, Tab, Tab, Enter] {
                    type_key(&mut shell, key, KeyboardModifiers::default());
                }
            } else {
                let request = submit_with_button(&mut shell);
                assert!(shell.broker_reply(BrokerReply::denied(request, failure)));
            }
            assert_eq!(shell.broker.attempts, 1);
            assert_eq!(shell.page(), Page::Auth, "{failure:?}");
            assert_eq!(shell.notice(), text, "{failure:?}");
            let ends = match failure {
                AuthFailure::Unavailable => !at_once,
                AuthFailure::HardwareRemoved | AuthFailure::StartChanged => true,
                _ => false,
            };
            assert_eq!(shell.flow.phase() == Phase::Unavailable, ends);
            // Then the page offers only a restart and to shut down.
            let actions = shell
                .controls(1280, 720, 1)
                .map(|c| c.map_or(0, |c| c.action));
            assert_eq!(actions[..3] == [13, 12, 0], ends, "{failure:?}");
            assert_eq!(shell.focus(), if ends { 3 } else { focus }, "{failure:?}");
            assert_eq!(shell.flow.password_len(), 0, "{failure:?}");
            assert!(shell.auth_request().is_none() && shell.flow.identity().is_none());
        }
    }
}

#[test]
fn a_missed_deadline_returns_to_the_password_field() {
    let mut shell = entry();
    let deadline = submit_with_button(&mut shell).deadline_ms();
    assert!(shell.advance_time(deadline));
    assert_eq!(shell.page(), Page::Auth);
    assert_eq!(shell.notice(), UI.sign_in_timeout());
    assert_eq!(shell.focus(), 0);
    assert!((0..=SUBMIT).all(|index| shell.enabled(index)));
    assert_eq!(shell.flow.password_len(), 0);
}

#[test]
fn a_service_failure_is_retried_only_by_the_person() {
    let mut shell = entry();
    let request = submit_with_button(&mut shell);
    shell.broker_reply(BrokerReply::denied(request, AuthFailure::ServiceFailure));
    for now in [1, 1_000, AUTH_TIMEOUT_MS, 10 * AUTH_TIMEOUT_MS] {
        assert!(!shell.advance_time(now));
    }
    assert_eq!(shell.broker.attempts, 1);
    assert!(shell.auth_request().is_none());
    assert_eq!(shell.notice(), UI.sign_in_failed());
    // The person can start a new attempt.
    shell.focus = 0;
    submit_with_button(&mut shell);
    assert_eq!(shell.broker.attempts, 2);
}

#[test]
fn a_repeated_refusal_is_a_new_change() {
    for (failure, text) in [
        (AuthFailure::Denied, UI.wrong_password()),
        (AuthFailure::ServiceFailure, UI.sign_in_failed()),
    ] {
        let mut shell = entry();
        shell.broker.refuse = Some(failure);
        for _ in 0..2 {
            shell.focus = 0;
            type_key(&mut shell, PhysicalKey::A, KeyboardModifiers::default());
            assert_eq!(shell.notice(), "", "{failure:?}");
            type_key(&mut shell, PhysicalKey::Enter, KeyboardModifiers::default());
            assert_eq!(shell.notice(), text);
        }
        assert_eq!(shell.broker.attempts, 2);
    }
    // Typing does not hide the state of a request that is still running.
    let mut shell = entry();
    type_key(&mut shell, PhysicalKey::A, KeyboardModifiers::default());
    type_key(&mut shell, PhysicalKey::Enter, KeyboardModifiers::default());
    type_key(&mut shell, PhysicalKey::A, KeyboardModifiers::default());
    assert_eq!(shell.notice(), UI.checking());

    // Nor does a key that the field did not take.
    let mut shell = Shell::new(true);
    shell.activate(3);
    for key in [PhysicalKey::Enter, PhysicalKey::A] {
        type_first_use(&mut shell, key);
        assert_eq!(shell.notice(), UI.sign_in_unavailable());
    }

    for (confirm, text) in [
        (PhysicalKey::A, UI.password_length()),
        (PhysicalKey::B, UI.password_mismatch()),
    ] {
        let mut shell = Shell::new(true);
        shell.open(Page::Password);
        for key in [PhysicalKey::A, PhysicalKey::Tab, confirm] {
            type_first_use(&mut shell, key);
            assert_eq!(shell.notice(), "");
        }
        type_first_use(&mut shell, PhysicalKey::Enter);
        assert_eq!(shell.notice(), text);
        // Only a repeat that differs leaves the first field, and typing takes the notice away.
        let kept = usize::from(text == UI.password_mismatch());
        assert_eq!((shell.secret.len, shell.confirm.len), (kept, 0));
        type_first_use(&mut shell, PhysicalKey::A);
        assert_eq!(shell.notice(), "");
    }
}

fn ticket() -> BrokerTicket {
    BrokerTicket::from_broker([1; 32]).unwrap()
}

/// A shell whose activation was sent and waits for its outcome.
fn opening() -> (Shell<PendingBroker>, AuthRequest) {
    let mut shell = entry();
    shell.broker.waits = true;
    let request = submit_with_button(&mut shell);
    assert!((0..=SUBMIT).all(|index| !shell.enabled(index)));
    assert!(shell.broker_reply(BrokerReply::granted(request, ticket())));
    // The ticket is used in the turn it arrives, before any frame.
    assert_eq!(shell.broker.activations, 1);
    assert_eq!(shell.page(), Page::Unlocking);
    (shell, request)
}

#[test]
fn late_pins_never_turn_close_into_a_preference_or_drop_a_stable_press() {
    let (mut shell, request) = opening();
    assert!(shell.broker_reply(BrokerReply::opened(request)));
    assert!(shell.finish_unlock());
    shell.open(Page::Settings);
    shell.settings.select(0);
    shell.settings.quick_action(SettingTarget::Quick);
    shell.settings.reset_personal(settings::PinState::Loading);
    let row = |s: &Shell<PendingBroker>, target: SettingTarget| {
        s.controls(1280, 720, 1)
            .into_iter()
            .flatten()
            .position(|c| c.action == target.action())
            .unwrap()
    };
    shell.focus = row(&shell, SettingTarget::Back);
    let before = shell.settings;
    shell.settings.pins[0] = SettingTarget::Theme.action();
    shell.settings.pin_state = settings::PinState::Ready;
    shell.reconcile_pin_focus(before);
    assert_eq!(shell.focus, row(&shell, SettingTarget::Back));

    shell.settings.quick_action(SettingTarget::EditPins);
    shell.settings.quick_action(SettingTarget::Pin(1));
    let target = SettingTarget::Pin(0);
    let b = shell.controls(1280, 720, 1)[row(&shell, target)]
        .unwrap()
        .bounds;
    let at = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
    shell.mouse(at, true, true, 1280, 720, 1);
    assert_eq!(shell.pressed, Some(target.action()));
    let before = shell.settings;
    shell.settings.pin_state = settings::PinState::Ready;
    shell.reconcile_pin_focus(before);
    shell.mouse(at, false, false, 1280, 720, 1);
    assert_eq!(shell.settings.pins(), &[SettingTarget::Motion.action()]);

    let edit = SettingTarget::EditPins;
    for state in [settings::PinState::Ready, settings::PinState::Failed] {
        let b = shell.controls(1280, 720, 1)[row(&shell, edit)]
            .unwrap()
            .bounds;
        let at = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
        shell.mouse(at, true, true, 1280, 720, 1);
        assert_eq!(shell.pressed, Some(edit.action()));
        let before = shell.settings;
        if state == settings::PinState::Failed {
            shell.settings.reset_personal(state);
        } else {
            shell.settings.pin_state = state;
        }
        shell.reconcile_pin_focus(before);
        assert_eq!(shell.pressed.is_some(), state == settings::PinState::Ready);
        shell.mouse(at, false, false, 1280, 720, 1);
        assert_eq!(shell.settings.pin_state, state);
    }
}

#[test]
fn compact_pins_keep_the_last_row_reachable_until_binding_loss() {
    let (mut shell, request) = opening();
    assert!(shell.broker_reply(BrokerReply::opened(request)));
    assert!(shell.finish_unlock());
    shell.open(Page::Settings);
    shell.settings.text_percent = 200;
    shell.settings.select(0);
    shell.settings.quick_action(SettingTarget::Quick);
    shell.settings.pins = settings::PINNABLE.map(|target| target.action());
    shell.settings.pin_state = settings::PinState::Saving;
    shell.focus = shell
        .settings
        .control_focus(SettingTarget::TimeZone, shell.settings_view())
        .unwrap();
    let press = |s: &mut Shell<PendingBroker>, target: SettingTarget| {
        let c = s.controls(800, 500, 1)[s.focus].unwrap();
        assert_eq!(c.action, target.action());
        let b = c.bounds;
        assert!(b.width > 0 && b.height > 0);
        let at = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
        assert!(at.0 < 800 && at.1 < 500);
        s.mouse(at, true, true, 800, 500, 1);
        assert_eq!(s.pressed, Some(target.action()));
        at
    };
    let before = shell.settings;
    shell.settings.pin_state = settings::PinState::Ready;
    shell.reconcile_pin_focus(before);
    let at = press(&mut shell, SettingTarget::TimeZone);
    let before = shell.settings;
    shell.settings.reset_personal(settings::PinState::Local);
    shell.reconcile_pin_focus(before);
    assert!(shell.pressed.is_none());
    shell.mouse(at, false, false, 800, 500, 1);
    assert_eq!(shell.settings.pins(), Settings::new().pins());
    press(&mut shell, SettingTarget::EditPins);
}

#[test]
fn pin_action_announces_availability_under_one_stable_id() {
    use crate::scene::{sem1, Scene};
    use ui_core::semantics::{Node, States};

    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    scene.shell.open(Page::Settings);
    scene.shell.settings.select(0);
    scene.shell.settings.quick_action(SettingTarget::Quick);
    let edit = scene
        .shell
        .settings
        .control_focus(SettingTarget::EditPins, scene.shell.settings_view())
        .unwrap();
    let id = scene.shell.control_id(edit);
    scene.shell.focus = edit;
    for (state, label, enabled) in [
        (settings::PinState::Loading, UI.pins_loading(), false),
        (settings::PinState::Failed, UI.pins_reload(), true),
        (settings::PinState::Ready, UI.edit_pins(), true),
    ] {
        scene.shell.settings.pin_state = state;
        let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
        let count = scene.sem1_nodes(&mut nodes).unwrap();
        let node = nodes[..count].iter().find(|node| node.id == id).unwrap();
        assert_eq!(node.label, label);
        assert!(node.states.contains(States::FOCUSED));
        assert_eq!(node.states.contains(States::ENABLED), enabled);
    }
}

#[test]
fn loading_pins_skip_edit_until_edit_or_reload_is_available() {
    let (mut shell, request) = opening();
    assert!(shell.broker_reply(BrokerReply::opened(request)));
    assert!(shell.finish_unlock());
    shell.open(Page::Settings);
    shell.settings.select(0);
    shell.settings.quick_action(SettingTarget::Quick);
    shell.settings.reset_personal(settings::PinState::Loading);
    let row = |target| {
        shell
            .settings
            .control_focus(target, shell.settings_view())
            .unwrap()
    };
    let edit = row(SettingTarget::EditPins);
    let next = row(SettingTarget::Notifications);
    assert!(!shell.enabled(edit));
    let modifiers = KeyboardModifiers::default();
    shell.focus = edit - 1;
    type_key(&mut shell, PhysicalKey::Tab, modifiers);
    assert_eq!(shell.focus, next);
    let b = shell.controls(1280, 720, 1)[edit].unwrap().bounds;
    assert!(b.width > 0 && b.height > 0);
    let at = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
    for down in [true, false] {
        shell.mouse(at, down, down, 1280, 720, 1);
        assert!(shell.pressed.is_none());
        assert_eq!(shell.focus, next);
        assert_eq!(shell.settings.pin_state, settings::PinState::Loading);
    }
    for state in [settings::PinState::Ready, settings::PinState::Failed] {
        let before = shell.settings;
        shell.settings.pin_state = state;
        shell.reconcile_pin_focus(before);
        assert!(shell.enabled(edit));
        shell.focus = edit - 1;
        type_key(&mut shell, PhysicalKey::Tab, modifiers);
        assert_eq!(shell.focus, edit);
    }
    type_key(&mut shell, PhysicalKey::Enter, modifiers);
    assert_eq!(shell.settings.pin_state, settings::PinState::Loading);
    assert!(!shell.enabled(edit));
}

#[test]
fn personal_pins_require_the_open_authenticated_account() {
    let (mut shell, request) = opening();
    assert!(!shell.accepts_pin_user(1));
    assert!(shell.broker_reply(BrokerReply::opened(request)));
    assert!(!shell.accepts_pin_user(1));
    assert!(shell.finish_unlock());
    assert!(shell.accepts_pin_user(1));
    assert!(!shell.accepts_pin_user(2));
    shell.open(Page::Settings);
    assert!(shell.accepts_pin_user(1));
    shell.lock();
    assert!(!shell.accepts_pin_user(1));
}

#[test]
fn a_granted_ticket_that_fails_returns_to_entry() {
    for scenario in 0..3 {
        let (mut shell, text) = if scenario == 0 {
            let mut shell = entry();
            shell.broker.refuse_ticket = Some(AuthFailure::ServiceFailure);
            let request = submit_with_button(&mut shell);
            assert!(shell.broker_reply(BrokerReply::granted(request, ticket())));
            (shell, UI.sign_in_failed())
        } else {
            let (mut shell, request) = opening();
            assert!(!shell.finish_unlock());
            if scenario == 1 {
                let reply = BrokerReply::denied(request, AuthFailure::ServiceFailure);
                assert!(shell.broker_reply(reply));
                (shell, UI.sign_in_failed())
            } else {
                assert!(!shell.advance_time(AUTH_TIMEOUT_MS - 1));
                assert!(shell.advance_time(AUTH_TIMEOUT_MS));
                assert!(!shell.broker_reply(BrokerReply::opened(request)));
                (shell, UI.sign_in_timeout())
            }
        };
        assert_eq!((shell.page(), shell.notice()), (Page::Auth, text));
        // An immediate refusal never left the page, so Sign in keeps focus.
        assert_eq!(shell.focus(), if scenario == 0 { SUBMIT } else { 0 });
        assert_eq!(shell.flow.password_len(), 0);
        assert!((0..=SUBMIT).all(|index| shell.enabled(index)));
        assert!(shell.flow.identity().is_none() && !shell.finish_unlock());
        assert_eq!(shell.broker.attempts, 1);
    }
}

#[test]
fn the_desktop_waits_for_the_opened_reply_and_for_the_frames() {
    let (mut shell, request) = opening();
    for _ in 0..3 {
        assert!(!shell.finish_unlock());
        assert_eq!(shell.page(), Page::Unlocking);
    }
    assert!(shell.flow.identity().is_none());
    assert!(shell.broker_reply(BrokerReply::opened(request)));
    assert_eq!(shell.page(), Page::Unlocking);
    assert!(shell.finish_unlock());
    assert_eq!(shell.page(), Page::Desktop);
    assert!(!shell.broker_reply(BrokerReply::opened(request)));

    // A second ticket, and a session that opens without one, stay locked.
    let (mut shell, request) = opening();
    assert!(shell.broker_reply(BrokerReply::granted(request, ticket())));
    assert_eq!(
        (shell.page(), shell.notice()),
        (Page::Auth, UI.sign_in_failed())
    );
    let mut shell = entry();
    let request = submit_with_button(&mut shell);
    assert!(shell.broker_reply(BrokerReply::opened(request)));
    assert_eq!(
        (shell.page(), shell.notice()),
        (Page::Auth, UI.sign_in_failed())
    );
    assert!(!shell.finish_unlock());
}

#[test]
fn a_new_display_needs_both_the_sign_in_and_init() {
    let mut shell = entry();
    shell.hold();
    assert!(shell.release());
    assert_eq!(shell.page(), Page::Lock);
    // A service that has not given an account yet is no permission either.
    let mut shell =
        Shell::with_services(false, PendingBroker::default(), UnavailableEnrolment, &[]);
    shell.hold();
    assert!(shell.release());
    assert_eq!(shell.page(), Page::Lock);
    shell.open(Page::Users);
    assert_eq!(shell.page(), Page::Users);

    let (mut shell, request) = opening();
    shell.hold();
    assert!(shell.broker_reply(BrokerReply::opened(request)));
    assert_eq!(shell.page(), Page::Unlocking);
    assert!(!shell.finish_unlock());
    assert!(shell.release());
    assert_eq!(shell.page(), Page::Unlocking);
    assert!(shell.finish_unlock());
    assert_eq!(shell.page(), Page::Desktop);
}

#[test]
fn leaving_a_running_request_locks_the_service_and_ignores_its_reply() {
    let escape = |shell: &mut Shell<PendingBroker>| {
        type_key(shell, PhysicalKey::Escape, KeyboardModifiers::default())
    };
    for activating in [false, true] {
        for action in 0..3 {
            let (mut shell, request) = if activating {
                opening()
            } else {
                let mut shell = entry();
                let request = submit_with_button(&mut shell);
                (shell, request)
            };
            assert_eq!(shell.broker.locks, 0);
            match action {
                0 => shell.lock(),
                1 => escape(&mut shell),
                _ => {
                    shell.activate(1);
                }
            }
            // This desktop has no page to go back to: ENTRY asks for the password.
            if cfg!(feature = "console") && activating && action == 1 {
                assert_eq!((shell.page(), shell.broker.locks), (Page::Unlocking, 0));
                continue;
            }
            assert!(shell.broker.locks > 0, "{activating} {action}");
            let page = shell.page();
            assert!(matches!(page, Page::Lock | Page::Users));
            for reply in [
                BrokerReply::opened(request),
                BrokerReply::granted(request, ticket()),
            ] {
                assert!(!shell.broker_reply(reply));
            }
            assert_eq!(shell.page(), page);
            assert!(shell.flow.identity().is_none() && !shell.finish_unlock());
        }
    }
    // Nothing runs, so there is nothing to withdraw.
    let mut shell = entry();
    shell.activate(1);
    assert_eq!(shell.broker.locks, 0);
}

// The desktop to try has its own line there.
#[cfg(not(any(feature = "try-session", feature = "trial-installation")))]
#[test]
fn account_and_guest_lock_labels_follow_the_open_session() {
    use nieuw_os_graphics::probe;
    let (mut account, request) = opening();
    assert!(account.broker_reply(BrokerReply::opened(request)));
    assert!(account.finish_unlock());
    let mut guest = Shell::new(false);
    guest.open(Page::Users);
    guest.activate(2);
    guest.activate(5);
    assert!(guest.finish_unlock());

    fn check<B: AuthBroker>(shell: &mut Shell<B>, page: Page, expected: &str, warning: bool) {
        shell.open(page);
        let controls = shell.controls(1280, 720, 1);
        let action = controls.iter().flatten().find(|c| c.action == 4).unwrap();
        assert_eq!(action.label, expected);
        let mut pixels = std::vec![0; 1280*720];
        let texts = probe::record(|| {
            let mut canvas = Canvas::new(Rect::new(0, 0, 1280, 720), &mut pixels).unwrap();
            shell.render(&mut canvas, 1280, 720, 1, 0);
        });
        assert_eq!(texts.iter().any(|t| t.text == UI.guest_warning()), warning);
        if page == Page::Session {
            let detail = if warning {
                UI.public_session()
            } else {
                shell.account_name()
            };
            assert_eq!(shell.detail(), detail);
            assert!(texts.iter().any(|t| t.text == detail));
        }
    }
    for page in [Page::Session, Page::Search] {
        check(&mut account, page, UI.lock(), false);
        check(
            &mut guest,
            page,
            if page == Page::Session {
                UI.cover_preview()
            } else {
                UI.cover_screen()
            },
            true,
        );
    }
    // From Search the first press only opens Session; the account stays signed in.
    account.activate(4);
    assert_eq!(account.page(), Page::Session);
    assert!(account.flow.identity().is_some());
    account.activate(4);
    assert_eq!(account.page(), Page::Lock);
    assert!(account.flow.identity().is_none());
}

#[test]
fn first_sign_in_keeps_files_restorable_and_respects_later_window_choices() {
    let (mut shell, request) = opening();
    assert!(shell.broker_reply(BrokerReply::opened(request)));
    assert!(shell.finish_unlock());
    assert!(shell.desktop_is_bare());
    assert!(!shell.minimized(0));
    assert!(shell.minimized(1) && !shell.closed[1]);
    assert_eq!(shell.unopened(), 1);

    shell.reveal(1);
    assert_eq!(shell.unopened(), 0);
    shell.lock();
    type_key(&mut shell, PhysicalKey::Enter, KeyboardModifiers::default());
    let request = submit_with_button(&mut shell);
    assert!(shell.broker_reply(BrokerReply::granted(request, ticket())));
    assert!(shell.broker_reply(BrokerReply::opened(request)));
    assert!(shell.finish_unlock());
    assert!(!shell.minimized(1));
    assert!(!shell.hidden[1]);

    let (mut shell, request) = opening();
    shell.run[0] = Run::Ended;
    assert!(shell.broker_reply(BrokerReply::opened(request)));
    assert!(shell.finish_unlock());
    assert!(!shell.minimized(1));
}

#[test]
fn windows_counts_only_what_a_person_opened_or_can_see() {
    let (mut shell, request) = opening();
    assert!(shell.configure_apps(5));
    shell.run[..5].fill(Run::Running);
    assert!(shell.broker_reply(BrokerReply::opened(request)));
    assert!(shell.finish_unlock());
    let count = |shell: &Shell<_, _>| {
        Orbit::with_apps(1920, 1080, 1, 100, &shell.closed[..5])
            .with_unopened(shell.unopened())
            .window_count()
    };
    assert_eq!(count(&shell), "1");
    assert!((1..5).all(|i| shell.minimized(i) && !shell.closed[i]));
    assert_eq!(shell.window_status(3), UI.closed());
    type_key(
        &mut shell,
        PhysicalKey::E,
        KeyboardModifiers {
            left_super: true,
            ..Default::default()
        },
    );
    assert!(!shell.hidden[0]);
    shell.reveal(3);
    assert_eq!(count(&shell), "2");
    assert_eq!(shell.window_status(3), UI.switch_open());
    // A minimized window stays open, and an app that ended was never one.
    shell.hidden[3] = true;
    assert_eq!(count(&shell), "2");
    shell.closed[4] = true;
    assert_eq!(count(&shell), "2");
    // Showing the desktop closes nothing.
    assert!(shell.toggle_desktop());
    assert_eq!(count(&shell), "2");
    assert!((0..5).all(|i| shell.is_window(i) == [0, 3].contains(&i)));
}

/// The desktop from a USB drive has no account and shows Calculator beside Files.
#[test]
fn a_session_without_an_account_counts_the_same_only_where_people_try_it() {
    fn enter(shell: &mut Shell) {
        shell.open(Page::Users);
        shell.activate(2);
        shell.activate(5);
        assert!(shell.finish_unlock());
    }
    let mut shell = Shell::new(false);
    assert!(shell.configure_apps(5));
    let windows = |shell: &Shell<_, _>| (0..5).filter(|&i| shell.is_window(i)).count();
    // The USB drive starts on the desktop, without a sign-in page before it.
    assert_eq!(shell.page(), Page::Desktop);
    assert_eq!(windows(&shell), if TRY { 2 } else { 5 });
    shell.reveal(3);
    shell.lock();
    enter(&mut shell);
    assert!(shell.is_window(3) && !shell.minimized(3), "a lock keeps it");
    assert_eq!(windows(&shell), if TRY { 3 } else { 5 });
}

#[test]
fn the_overview_and_alt_tab_show_the_windows_that_are_counted() {
    let mut scene = crate::scene::Scene::with_apps(1920, 1080, 1, &[1, 2, 3, 4, 5]).unwrap();
    scene.shell.open(Page::Desktop);
    let shown = |scene: &crate::scene::Scene| {
        (0..5)
            .filter(|&i| scene.switcher_card(i).width != 0)
            .collect::<std::vec::Vec<_>>()
    };
    let first: &[usize] = if TRY { &[0, 1] } else { &[0, 1, 2, 3, 4] };
    assert_eq!(shown(&scene), first);
    for index in 1..5 {
        scene.shell.hidden[index] = true;
        scene.shell.unopened[index] = true;
    }
    assert_eq!(shown(&scene), [0]);
    assert!(scene.switcher_preview(2).is_err());
    // The button in Orbit still reaches the app, and then it is a window.
    assert_ne!(scene.task_button(2).width, 0);
    scene.shell.reveal(2);
    assert_eq!(shown(&scene), [0, 2]);
    scene.cycle().unwrap();
    assert_eq!(scene.focused, 2);
    scene.cycle().unwrap();
    assert_eq!(scene.focused, 0);
}

#[test]
fn a_locked_session_returns_to_its_own_entry() {
    let (mut shell, request) = opening();
    shell.broker_reply(BrokerReply::opened(request));
    assert!(shell.finish_unlock());
    shell.lock();
    assert_eq!(shell.broker.locks, 1);
    let none = KeyboardModifiers::default();
    for _ in 0..2 {
        type_key(&mut shell, PhysicalKey::Enter, none);
        assert_eq!(shell.page(), Page::Auth);
        assert_eq!(shell.held_secret_bytes(), 0);
        assert_eq!(shell.flow.context().purpose(), AuthPurpose::Unlock);
        type_key(&mut shell, PhysicalKey::Escape, none);
        assert_eq!(shell.page(), Page::Lock);
    }
    // An open session that is left for another account is locked too.
    let (mut shell, request) = opening();
    shell.broker_reply(BrokerReply::opened(request));
    assert!(shell.finish_unlock());
    shell.activate(1);
    assert_eq!((shell.page(), shell.broker.locks), (Page::Users, 1));
    assert_eq!(shell.flow.context().purpose(), AuthPurpose::Login);
}

#[test]
fn a_reply_that_ends_the_flow_does_not_offer_another_attempt() {
    let mut shell = entry();
    shell.advance_time(10);
    let request = submit_with_button(&mut shell);
    shell.broker_reply(BrokerReply::denied(
        request,
        AuthFailure::TemporarilyLocked(RetryPolicy::new(10)),
    ));
    assert_eq!(shell.flow.phase(), Phase::Unavailable);
    assert_eq!(shell.notice(), UI.sign_in_unavailable());
    assert_eq!(shell.flow.password_len(), 0);
    assert_eq!(shell.field(0), None);
    // What was meant for the form does not restart: not a key, and not a
    // press at the place of a control of the form.
    let none = KeyboardModifiers::default();
    for key in [PhysicalKey::A, PhysicalKey::Space, PhysicalKey::Enter] {
        let event = KeyboardEvent {
            key,
            action: KeyAction::Press,
            modifiers: none,
        };
        assert_eq!(shell.key(event, 1280, 720, 1).command, Command::None);
    }
    let form = entry();
    for (w, h, scale) in [(1280, 720, 1), (800, 500, 1), (2560, 1440, 2)] {
        for old in form.controls(w, h, scale).into_iter().flatten() {
            for new in shell.controls(w, h, scale).into_iter().flatten() {
                let (a, b) = (old.bounds, new.bounds);
                let apart = a.y + a.height as i32 <= b.y || b.y + b.height as i32 <= a.y;
                assert!(apart, "{} {}", old.label, new.label);
            }
        }
    }
    assert_eq!(shell.notice(), UI.sign_in_unavailable());
    type_key(&mut shell, PhysicalKey::Tab, none);
    assert_eq!(shell.focus(), 0);
    let restart = KeyboardEvent {
        key: PhysicalKey::Enter,
        action: KeyAction::Press,
        modifiers: none,
    };
    assert_eq!(shell.key(restart, 1280, 720, 1).command, Command::Restart);
    // Neither Escape, a lock nor another user can help, so the page stays
    // and nothing on it has the focus.
    for leave in 0..3 {
        match leave {
            0 => type_key(&mut shell, PhysicalKey::Escape, none),
            1 => shell.lock(),
            _ => {
                shell.activate(1);
            }
        }
        assert_eq!((shell.page(), shell.focus()), (Page::Auth, 3), "{leave}");
        assert_eq!(shell.notice(), UI.sign_in_unavailable());
    }
}

#[test]
fn the_final_page_can_stop_the_computer_but_never_uncovers_the_desktop() {
    use crate::{
        clipboard::Broker,
        scene::{Damage, Scene},
    };
    let mut ended = entry();
    ended.advance_time(10);
    let request = submit_with_button(&mut ended);
    ended.broker_reply(BrokerReply::denied(request, AuthFailure::HardwareRemoved));
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    let mut damage = Damage::new(1280, 720).unwrap();
    scene.shell.flow = ended.flow;
    scene.shell.open(Page::Lock);
    // Files is open and may have unsaved work behind the page.
    assert!(!scene.shell.closed[0]);
    assert!(!scene.prepare_session_stop(0).unwrap());
    assert_eq!(scene.shell.page(), Page::Auth);
    assert_eq!(scene.shell.notice(), UI.storage_busy());
    assert!(scene.prepare_session_stop(1).unwrap());
    assert_eq!(scene.shell.page(), Page::Auth);
    // The disk refused a write: the warning comes here too, and a second request goes on.
    assert!(!scene.prepare_session_stop(2).unwrap());
    assert_eq!(scene.shell.page(), Page::Auth);
    assert_eq!(scene.shell.notice(), UI.storage_unconfirmed());
    scene.question_painted(1_000);
    scene.shell.set_time(1_100);
    assert!(scene.prepare_session_stop(2).unwrap());
    assert_eq!(scene.shell.page(), Page::Auth);
    let (mut capture, mut hover) = (None, None);
    let mut clipboard = Broker::new();
    assert!(scene
        .stop_refused(
            false,
            &mut damage,
            [&mut capture, &mut hover],
            &mut [],
            &mut clipboard
        )
        .unwrap());
    assert_eq!(scene.shell.page(), Page::Auth);
    assert_eq!(scene.shell.notice(), UI.app_stop_timeout());
    // The idle lock has nothing left to cover and must not run every turn.
    for now in [0, 1_000_000, 1_000_001] {
        assert!(!scene
            .lock_if_idle(
                now,
                &mut damage,
                [&mut capture, &mut hover],
                &mut [],
                &mut clipboard
            )
            .unwrap());
    }
    assert_eq!(scene.shell.notice(), UI.app_stop_timeout());
}

#[test]
fn the_pointer_shows_where_text_goes_and_when_the_page_waits() {
    use cursor::Role;
    for (w, h, s) in [(800, 500, 1), (1280, 720, 1), (1600, 1000, 2)] {
        let role = |shell: &Shell<PendingBroker>, r: Rect| {
            let at = (r.x as u32 + r.width / 2, r.y as u32 + r.height / 2);
            shell.pointer_role(at, w, h, s)
        };
        let mut shell = entry();
        let [field, button] = [0, SUBMIT].map(|i| shell.controls(w, h, s)[i].unwrap().bounds);
        assert_eq!(role(&shell, field), Role::Text);
        assert_eq!(role(&shell, button), Role::Default);
        // The keys of the board never change the pointer.
        shell.activate(34);
        for (_, key) in shell.keyboard(w, h, s).unwrap().keys() {
            assert_eq!(role(&shell, key), Role::Default);
        }
        // Restart and Shut down still work while the service checks.
        let request = submit_with_button(&mut shell);
        assert_eq!(role(&shell, field), Role::BackgroundProgress);
        assert!(shell.broker_reply(BrokerReply::denied(request, AuthFailure::Denied)));
        assert_eq!(role(&shell, field), Role::Text);
        shell.page = Page::Unlocking;
        assert_eq!(role(&shell, field), Role::Busy);
    }
}

#[test]
fn the_answer_to_a_stop_can_be_read_during_a_lockout() {
    let mut shell = locked_out(60_000);
    shell.set_time(1_000);
    shell.advance_time(20_000);
    assert!(shell.counting_down());
    // The disk refused a write: the second request counts after a second.
    assert!(!shell.storage_allows_stop(2));
    shell.warning_painted(1_000, true);
    shell.set_time(1_000 + MONOTONIC_HZ);
    shell.advance_time(21_000);
    assert_eq!(shell.notice(), UI.storage_unconfirmed());
    assert!(!shell.counting_down());
    assert!(!shell.set_settings_notice(UI.no_settings()));
    // Under the lock that choice does not reach the apps of the person who is away.
    assert!(!shell.stops_anyway());
    assert!(shell.storage_allows_stop(2));
    shell.app_stop_refused();
    assert!(!shell.set_settings_notice(UI.no_settings()));
    assert!(!shell.advance_time(30_999));
    assert_eq!(shell.notice(), UI.app_stop_locked());
    // Then the wait shows again, and its end is never late.
    assert!(shell.advance_time(31_000));
    assert!(shell.notice().starts_with(UI.retry_prefix()));
    assert!(!shell.storage_allows_stop(0));
    shell.advance_time(60_000);
    assert_eq!(shell.notice(), UI.sign_in_ready());
}

#[test]
fn a_tap_for_the_board_does_not_stop_the_computer_when_the_board_goes_away() {
    let size = (800, 500, 1);
    let mut shell = entry();
    let power = shell.power_controls(800, 500, 1);
    shell.activate(34);
    shell.advance_time(5_000);
    let board = shell.keyboard(800, 500, 1).unwrap().bounds();
    assert!(power.iter().flatten().all(|c| board.intersects(c.bounds)));
    type_key(&mut shell, PhysicalKey::A, KeyboardModifiers::default());
    assert!(shell.keyboard(800, 500, 1).is_none());
    for (now, stops) in [(5_000, false), (5_999, false), (6_000, true)] {
        shell.advance_time(now);
        for control in power.iter().flatten() {
            let at = (control.bounds.x as u32 + 5, control.bounds.y as u32 + 5);
            shell.mouse(at, true, true, size.0, size.1, size.2);
            let effect = shell.mouse(at, false, false, size.0, size.1, size.2);
            assert_eq!(effect.command != Command::None, stops, "{now}");
        }
    }
}

#[test]
fn every_page_before_the_desktop_can_stop_the_computer_and_uncovers_nothing() {
    use crate::{clipboard::Broker, scene::Damage, scene::Scene};
    for (w, h, s) in [(800, 500, 1), (1280, 720, 1), (1600, 1000, 2)] {
        for (page, form) in [
            (Page::Lock, false),
            (Page::Users, false),
            (Page::Auth, false),
            (Page::Auth, true),
        ] {
            let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
            if form {
                scene.shell.flow = entry().flow;
                scene.shell.form_in_test = true;
            }
            // A new display is held; init may never open the session.
            scene.shell.hold();
            scene.shell.open(page);
            let controls: Vec<_> = (scene.shell.controls(w, h, s).iter().flatten())
                .map(|c| (c.action, c.bounds))
                .collect();
            let at = |action| {
                (controls.iter().find(|c| c.0 == action))
                    .unwrap_or_else(|| panic!("{page:?} {form} lacks {action}"))
                    .1
            };
            let area = power_area(w, h, s);
            let warning = Font::new(Size::Small, Weight::Regular, s == 2);
            for (action, command) in [(12, Command::Shutdown), (13, Command::Restart)] {
                let b = at(action);
                assert!(b.x - 5 * s as i32 >= area.x && b.y - 5 * s as i32 >= area.y);
                assert!(b.x as u32 > 52 * s + warning.measure(scene.shell.footer_text()));
                assert!(controls.iter().all(|c| c.0 == action || !c.1.intersects(b)));
                let hit = (b.x as u32 + 5, b.y as u32 + 5);
                scene.shell.mouse(hit, true, true, w, h, s);
                let effect = scene.shell.mouse(hit, false, false, w, h, s);
                assert_eq!(effect.command, command);
            }
            // Files is open and may have unsaved work behind the page.
            assert!(!scene.shell.closed[0]);
            assert!(!scene.prepare_session_stop(0).unwrap());
            assert_eq!(scene.shell.notice(), UI.storage_busy());
            assert!(scene.prepare_session_stop(1).unwrap());
            assert_eq!(scene.shell.notice(), "");
            assert!(!scene.prepare_session_stop(2).unwrap());
            assert_eq!(scene.shell.notice(), UI.storage_unconfirmed());
            assert!(scene
                .stop_refused(
                    false,
                    &mut Damage::new(w, h).unwrap(),
                    [&mut None, &mut None],
                    &mut [],
                    &mut Broker::new()
                )
                .unwrap());
            assert_eq!(scene.shell.notice(), UI.app_stop_locked());
            assert_eq!(scene.shell.page(), page);
            assert!(scene.shell.blocks_apps());
        }
    }
}

#[test]
fn a_start_that_tries_an_update_says_so_until_somebody_signed_in() {
    use nieuw_os_graphics::probe;
    for (w, h, s) in [
        (800, 500, 1),
        (1024, 768, 1),
        (1280, 720, 1),
        (1920, 1080, 1),
        (1920, 1080, 2),
    ] {
        let mut shell = entry();
        assert!(shell.update_card(w, h, s).is_none());
        assert_eq!(shell.detail(), UI.device_started());
        shell.broker.update_trial = true;
        assert_eq!(shell.detail(), UI.after_update());
        for theme in [
            settings::Theme::Dark,
            settings::Theme::Light,
            settings::Theme::Contrast,
        ] {
            shell.settings.set_theme(theme);
            let card = shell.update_card(w, h, s).expect("there is room");
            let b = card.bounds;
            let (right, bottom) = (b.x + b.width as i32, b.y + b.height as i32);
            assert!(right <= w as i32 && b.y >= 44 * s as i32);
            assert!(bottom <= power_area(w, h, s).y);
            for control in shell.controls(w, h, s).iter().flatten() {
                assert!(!control.bounds.intersects(b), "{}", control.label);
            }
            let mut pixels = std::vec![0; (w * h) as usize];
            let texts = probe::record(|| {
                let mut canvas = Canvas::new(Rect::new(0, 0, w, h), &mut pixels).unwrap();
                shell.render(&mut canvas, w, h, s, 0);
            });
            let all: std::string::String = texts.iter().map(|t| t.text.clone() + " ").collect();
            for (text, ..) in update_texts() {
                assert!(all.contains(text), "{text}: {all}");
            }
        }
        shell.last_open = shell.local_account();
        assert!(shell.update_card(w, h, s).is_none());
        assert_eq!(shell.detail(), UI.signed_out());
    }
}

#[test]
fn the_card_about_an_update_never_covers_a_reason_or_a_warning() {
    let mut shown = [0; 2];
    for (w, h, s) in [
        (800, 600, 1),
        (1280, 720, 1),
        (1920, 1080, 1),
        (1920, 1080, 2),
    ] {
        for percent in [100, 125, 150, 175, 200] {
            let mut shell = entry();
            shell.broker.update_trial = true;
            shell.settings.text_percent = percent;
            shell.notice.set("");
            let alone = shell.update_card(w, h, s);
            shown[0] += usize::from(alone.is_some());
            for text in [
                UI.storage_unconfirmed(),
                UI.sign_in_chip_locked(),
                UI.sign_in_no_chip(),
                UI.sign_in_damaged(),
            ] {
                shell.notice.set(text);
                let notice = shell.notice_bounds(shell.panel(w, h, s), s);
                let card = shell.update_card(w, h, s);
                shown[1] += usize::from(card.is_some());
                if let Some(card) = card {
                    assert!(!card.bounds.intersects(notice), "{w} {percent} {text}");
                } else if let Some(card) = &alone {
                    assert!(card.bounds.intersects(notice), "{w} {percent} {text}");
                }
            }
        }
    }
    assert!(shown.iter().all(|&n| n > 0), "{shown:?}");
}

#[test]
fn the_card_about_an_update_is_a_group_with_its_texts() {
    use crate::scene::{sem1, Scene};
    use ui_core::semantics::{Node, Role};
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    scene.shell.flow = entry().flow;
    scene.shell.form_in_test = true;
    scene.shell.open(Page::Auth);
    for update in [false, true] {
        scene.shell.update_in_test = update;
        let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
        let count = scene.sem1_nodes(&mut nodes).unwrap();
        let nodes = &nodes[..count];
        let group = nodes.iter().find(|node| node.id == sem1::UPDATE);
        assert_eq!(
            group.map(|node| node.label),
            update.then_some(UI.after_update_group())
        );
        let texts = nodes
            .iter()
            .filter(|node| node.parent == sem1::UPDATE && node.role == Role::Text);
        let expected = update_texts().map(|(text, ..)| text);
        assert!(texts
            .map(|n| n.label)
            .eq(expected.into_iter().filter(|_| update)));
    }
}

#[test]
fn the_recovery_copy_shows_one_page_that_only_restarts_or_shuts_down() {
    use nieuw_os_graphics::probe;
    for (w, h, s) in [
        (800, 500, 1),
        (1024, 768, 1),
        (1280, 720, 1),
        (1920, 1080, 2),
    ] {
        for percent in [100, 150, 200] {
            let mut shell = entry();
            shell.settings.text_percent = percent;
            shell.broker.recovery_copy = true;
            // The person was typing when the answer came.
            shell.broker.recovery_copy = false;
            type_key(&mut shell, PhysicalKey::A, KeyboardModifiers::default());
            assert_eq!(shell.flow.password_len(), 1);
            shell.broker.recovery_copy = true;
            let form = shell.controls(w, h, s);
            assert!(form.iter().flatten().all(|c| matches!(c.action, 12 | 13)));
            assert!((0..8).all(|index| shell.field(index).is_none()));
            assert!(shell.show_recovery_copy());
            assert_eq!((shell.flow.password_len(), shell.focus), (0, 3));
            assert!(shell.local_account().is_none());
            assert!(!shell.show_recovery_copy());
            for page in [Page::Lock, Page::Users, Page::Welcome, Page::Desktop] {
                shell.open(page);
                assert!(shell.ended(), "{page:?}");
            }
            type_key(
                &mut shell,
                PhysicalKey::Escape,
                KeyboardModifiers::default(),
            );
            assert!(shell.ended());
            assert_eq!(shell.heading(), UI.system_damaged());
            assert_eq!(shell.detail(), UI.system_damaged_why());
            assert_eq!(shell.notice(), "");
            // Nothing to type in, and no control that a stray key presses.
            assert!((0..8).all(|index| shell.field(index).is_none()));
            let controls = shell.controls(w, h, s);
            let actions = controls.iter().flatten().map(|c| c.action);
            assert!(actions.eq([13, 12]));
            assert!(controls[shell.focus].is_none());
            let p = shell.panel(w, h, s);
            let mut pixels = std::vec![0; (w * h) as usize];
            let texts = probe::record(|| {
                let mut canvas = Canvas::new(Rect::new(0, 0, w, h), &mut pixels).unwrap();
                shell.render(&mut canvas, w, h, s, 0);
            });
            let all: std::string::String = texts.iter().map(|t| t.text.clone() + " ").collect();
            assert!(all.contains(UI.system_damaged()), "{all}");
            let words = |text: &str| {
                text.split_whitespace()
                    .collect::<std::vec::Vec<_>>()
                    .join(" ")
            };
            assert!(words(&all).contains(UI.system_damaged_why()), "{all}");
            // The bar of the start that tries the desktop says the same, and only the bar.
            let said = all.matches(shell.footer_text()).count();
            assert!(said <= usize::from(TRY || TRIAL), "{all}");
            // The text ends above the first button, and both are on the screen.
            let rows = shell.wrapped(shell.detail(), p.width - 24 * s, s).count() as u32;
            let font = shell.font(Size::Body, Weight::Regular, s);
            let top = p.y + (shell.text_rows(p.width, s).0 * s) as i32;
            let end = top + (rows * settings::line_height(font, s) * s) as i32;
            let [restart, stop] = [0, 1].map(|i| controls[i].unwrap().bounds);
            assert!(end <= restart.y, "{w} {percent}: {end} {}", restart.y);
            assert!(p.y >= 0, "{w} {percent}: {}", p.y);
            for text in [UI.storage_busy(), UI.storage_unconfirmed()] {
                shell.notice.set(text);
                let at = shell.notice_bounds(shell.panel(w, h, s), s);
                assert!(at.y >= stop.y + stop.height as i32, "{w} {percent}");
                assert!(at.y + at.height as i32 <= h as i32, "{w} {percent}: {at:?}");
            }
        }
    }
}

#[test]
fn a_start_that_installs_keeps_its_own_page() {
    let mut shell = entry();
    shell.connect_installer(1280, 720, 1);
    shell.broker.recovery_copy = true;
    assert!(!shell.show_recovery_copy());
    assert_eq!(shell.page(), Page::Installer);
}

#[test]
fn a_blank_screen_hides_the_password_before_the_person_returns() {
    use crate::{
        clipboard::Broker,
        scene::{Damage, Scene},
    };
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    scene.shell.flow = entry().flow;
    scene.shell.form_in_test = true;
    scene.shell.open(Page::Auth);
    scene.shell.revealed = true;
    let mut damage = Damage::new(1280, 720).unwrap();
    let timers = scene.shell.settings.timers.next_blank();
    scene.shell.settings.timers = timers;
    let seconds = u64::from(timers.blank_minutes()) * 60;
    let blank = seconds * nieuw_os_sdk_runtime::clock::MONOTONIC_HZ;
    for (now, shown) in [(0, true), (blank - 1, true), (blank, false)] {
        scene
            .lock_if_idle(
                now,
                &mut damage,
                [&mut None, &mut None],
                &mut [],
                &mut Broker::new(),
            )
            .unwrap();
        assert_eq!(scene.shell.revealed, shown, "{now}");
    }
}

/// Only account `id` exists; `up`: the service answers now.
struct OneAccount {
    id: AccountId,
    up: bool,
}

impl AuthBroker for OneAccount {
    fn lock(&mut self) {}
    fn method_available(&self, id: AccountId, method: AuthMethod) -> bool {
        self.up && id == self.id && method == AuthMethod::Password
    }
    fn begin(&mut self, _: AuthRequest, _: &[u8]) -> Result<(), AuthFailure> {
        Ok(())
    }
    fn activate(&mut self, _: AuthRequest, _: &BrokerTicket) -> Result<(), AuthFailure> {
        Ok(())
    }
}

// The desktop to try has its own line there.
#[cfg(not(any(feature = "try-session", feature = "trial-installation")))]
#[test]
fn the_line_below_a_sign_in_promises_nothing_about_files() {
    let id = AccountId::new(1).unwrap();
    for up in [true, false] {
        let shell = Shell::with_services(true, OneAccount { id, up }, UnavailableEnrolment, &[]);
        assert_eq!(shell.footer_text(), UI.sign_in_warning());
    }
    assert_eq!(Shell::new(true).footer_text(), UI.guest_warning());
}

#[test]
fn the_guest_is_no_way_past_a_password() {
    for (id, up) in [(1, true), (7, true), (1, false), (7, false)] {
        let id = AccountId::new(id).unwrap();
        let broker = OneAccount { id, up: true };
        let mut shell = Shell::with_services(true, broker, UnavailableEnrolment, &[]);
        shell.flow.select_account(Account::LocalUser(id)).unwrap();
        shell.open(Page::Auth);
        type_first_use(&mut shell, PhysicalKey::A);
        shell.activate(22);
        let request = shell.flow.pending_request().unwrap();
        shell.broker_reply(BrokerReply::granted(request, ticket()));
        assert!(shell.finish_unlock());
        shell.lock();
        shell.broker.up = up;
        // Back to the account, another user, the guest.
        for action in [1, 1, 2] {
            shell.activate(action);
        }
        assert_eq!(shell.page(), Page::Users, "{id:?} {up}");
        assert_eq!(shell.notice(), UI.method_unavailable());
        // Nor does a later step open the desktop by itself.
        shell.flow.select_account(Account::VmGuest).unwrap();
        shell.open(Page::Auth);
        shell.activate(5);
        assert_eq!(shell.page(), Page::Auth);
        shell.flow.begin_guest().unwrap();
        shell.open(Page::Unlocking);
        assert!(!shell.finish_unlock());
        assert_eq!(shell.page(), Page::Lock);
    }
    // Without an authentication service the guest route is as it was.
    let mut shell = Shell::new(false);
    shell.open(Page::Users);
    shell.activate(2);
    shell.activate(5);
    assert!(shell.finish_unlock());
    assert_eq!(shell.page(), Page::Desktop);
}

#[test]
fn a_flow_that_ends_withdraws_its_request() {
    let mut shell = entry();
    shell.advance_time(1_000);
    submit_with_button(&mut shell);
    shell.advance_time(999);
    assert!(shell.ended());
    assert_eq!(shell.broker.locks, 1);
}

#[test]
fn only_a_locked_session_goes_straight_back_to_its_account() {
    for opened in [false, true] {
        let mut shell = entry();
        if opened {
            shell.broker.waits = true;
            let request = submit_with_button(&mut shell);
            let ticket = ticket();
            shell.broker_reply(BrokerReply::granted(request, ticket));
            shell.broker_reply(BrokerReply::opened(request));
            assert!(shell.finish_unlock());
        }
        shell.lock();
        type_key(&mut shell, PhysicalKey::Enter, KeyboardModifiers::default());
        let page = if opened { Page::Auth } else { Page::Users };
        assert_eq!(shell.page(), page);
    }
}

#[test]
fn a_request_the_screen_gave_up_is_withdrawn_at_the_service() {
    let mut shell = entry();
    submit_with_button(&mut shell);
    shell.advance_time(crate::session::AUTH_TIMEOUT_MS);
    assert_eq!(shell.notice(), UI.sign_in_timeout());
    assert_eq!(shell.broker.locks, 1);
}

fn locked_out(retry_at_ms: u64) -> Shell<PendingBroker> {
    let mut shell = entry();
    let request = submit_with_button(&mut shell);
    assert!(shell.broker_reply(BrokerReply::denied(
        request,
        AuthFailure::TemporarilyLocked(RetryPolicy::new(retry_at_ms)),
    )));
    shell
}

#[test]
fn a_wait_closes_only_the_button_and_the_password_can_be_typed() {
    let none = KeyboardModifiers::default();
    let mut shell = locked_out(10_000);
    assert_eq!(shell.focus(), 0);
    assert!(!shell.advance_time(0), "nothing to draw again");
    for (typed, (now, seconds)) in [(0, 10), (1, 10), (1_000, 9), (9_999, 1)]
        .into_iter()
        .enumerate()
    {
        shell.advance_time(now);
        assert!((0..4).all(|index| shell.enabled(index) == (index != SUBMIT)));
        let left = std::format!("{}{seconds}{}", UI.retry_prefix(), UI.retry_suffix());
        assert_eq!(shell.notice(), left);
        type_key(&mut shell, PhysicalKey::A, none);
        assert_eq!(shell.flow.password_len(), typed + 1);
        // Enter in the field and the button itself: neither asks the service.
        type_key(&mut shell, PhysicalKey::Enter, none);
        shell.activate(22);
        assert_eq!(shell.broker.attempts, 1);
        assert_eq!(shell.notice(), left);
    }
    assert!(shell.advance_time(10_000));
    assert_eq!(shell.notice(), UI.sign_in_ready());
    assert!((0..=SUBMIT).all(|index| shell.enabled(index)));
    assert!(!shell.advance_time(10_001));
    assert_eq!(shell.flow.password_len(), 4);
    type_key(&mut shell, PhysicalKey::Enter, none);
    assert_eq!(shell.broker.attempts, 2);
}

#[test]
fn a_wait_the_service_returns_at_once_closes_the_button() {
    let mut shell = entry();
    shell.broker.refuse = Some(AuthFailure::TemporarilyLocked(RetryPolicy::new(10_000)));
    for key in [PhysicalKey::A, PhysicalKey::Enter] {
        type_key(&mut shell, key, KeyboardModifiers::default());
    }
    assert!(shell.notice().starts_with(UI.retry_prefix()));
    assert!(shell.enabled(0) && !shell.enabled(SUBMIT));
    assert_eq!((shell.focus(), shell.flow.password_len()), (0, 0));
}

#[test]
fn returning_to_a_locked_out_account_shows_the_time_that_is_left() {
    let mut shell = locked_out(10_000);
    shell.lock();
    assert_eq!(shell.notice(), "");
    shell.advance_time(4_000);
    for key in [PhysicalKey::Enter, PhysicalKey::Tab, PhysicalKey::Enter] {
        type_key(&mut shell, key, KeyboardModifiers::default());
    }
    assert_eq!(shell.page(), Page::Auth);
    assert!(shell.enabled(0) && !shell.enabled(SUBMIT));
    assert_eq!(
        shell.notice(),
        std::format!("{}6{}", UI.retry_prefix(), UI.retry_suffix())
    );
    shell.advance_time(5_000);
    assert!(shell.notice().contains('5'));
}

#[test]
fn a_wait_is_announced_once_and_exposes_the_closed_button() {
    use crate::scene::{sem1, Scene};
    use ui_core::semantics::{Live, Node, Role, States};
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    // The native scene has no broker, so it borrows a flow in lockout.
    scene.shell.flow = locked_out(3_000).flow;
    scene.shell.form_in_test = true;
    scene.shell.open(Page::Auth);
    let mut spoken = std::vec::Vec::new();
    for now in [0, 500, 1_000, 2_000, 2_999, 3_000] {
        scene.shell.advance_time(now);
        let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
        let count = scene.sem1_nodes(&mut nodes).unwrap();
        let nodes = &nodes[..count];
        let find = |id| nodes.iter().find(|node| node.id == id);
        let locked = now < 3_000;
        for index in 0..4 {
            let node = find(sem1::CONTROL + index).unwrap();
            let field = index == 0;
            assert_eq!(node.role == Role::SecureTextField, field);
            assert_eq!(node.role == Role::Button, !field);
            let open = index != SUBMIT as u32 || !locked;
            assert_eq!(node.states.contains(States::ENABLED), open);
        }
        let field = find(sem1::CONTROL).unwrap();
        assert!(field.states.contains(States::FOCUSED));
        assert!(!field.states.contains(States::HAS_CONTENT));
        let timer = find(sem1::COUNTDOWN);
        assert_eq!(timer.is_some(), locked);
        if let Some(timer) = timer {
            assert_eq!((timer.role, timer.live), (Role::Timer, Live::Off));
            assert_eq!(timer.label, scene.shell.notice());
        }
        let live = nodes.iter().filter(|node| node.live != Live::Off);
        for node in live {
            assert_eq!(node.id, sem1::NOTICE);
            if spoken.last() != Some(&node.label) {
                spoken.push(if locked {
                    UI.sign_in_paused()
                } else {
                    UI.sign_in_ready()
                });
                assert_eq!(spoken.last(), Some(&node.label));
            }
        }
    }
    assert_eq!(spoken, [UI.sign_in_paused(), UI.sign_in_ready()]);
}

fn press(shell: &mut Shell<PendingBroker>, b: Rect, (w, h, s): (u32, u32, u32)) {
    let at = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
    shell.mouse(at, true, true, w, h, s);
    shell.mouse(at, false, false, w, h, s);
}

fn press_key(shell: &mut Shell<PendingBroker>, key: Key, (w, h, s): (u32, u32, u32)) {
    let board = shell.keyboard(w, h, s).expect("the board is open");
    let (_, bounds) = board.keys().find(|(k, _)| *k == key).expect("a key");
    press(shell, bounds, (w, h, s));
}

#[test]
fn a_password_can_be_typed_with_the_pointer_alone() {
    for size in [
        (800, 500, 1),
        (1280, 720, 1),
        (1920, 1080, 1),
        (1600, 1000, 2),
    ] {
        let (w, h, s) = size;
        let mut shell = entry();
        let open = shell.controls(w, h, s)[4].unwrap();
        assert_eq!(open.label, UI.on_screen_keyboard());
        let open = open.bounds;
        press(&mut shell, open, size);
        // Letters, a capital that ends Shift, a digit and signs.
        for key in [Key::Text('a'), Key::Shift, Key::Text('B'), Key::Text('c')] {
            press_key(&mut shell, key, size);
        }
        press_key(&mut shell, Key::Numbers, size);
        press_key(&mut shell, Key::Text('7'), size);
        press_key(&mut shell, Key::Symbols, size);
        for key in [Key::Text('~'), Key::Text(' '), Key::Text('#')] {
            press_key(&mut shell, key, size);
        }
        press_key(&mut shell, Key::Backspace, size);
        press_key(&mut shell, Key::Device, size);
        assert_eq!(shell.flow.password_to_show(), "aBc7~ ");
        // The search field shares the board and must stay empty.
        assert_eq!(shell.query(), "");
        press_key(&mut shell, Key::Search, size);
        assert_eq!(shell.broker.attempts, 1);
        assert_eq!(shell.notice(), UI.checking());
        // The answer is awaited: no key counts.
        press_key(&mut shell, Key::Text('?'), size);
        press_key(&mut shell, Key::Search, size);
        assert_eq!(shell.broker.attempts, 1);
    }
}

#[cfg(feature = "trial-installation")]
#[test]
fn the_installer_of_a_trial_says_so() {
    use nieuw_os_graphics::probe;
    for (w, h, s) in [(800, 500, 1), (1280, 720, 1), (1600, 1000, 2)] {
        let mut shell = Shell::new(true);
        shell.connect_installer(w, h, s);
        let mut pixels = std::vec![0; (w * h) as usize];
        let texts = probe::record(|| {
            let mut canvas = Canvas::new(Rect::new(0, 0, w, h), &mut pixels).unwrap();
            shell.render(&mut canvas, w, h, s, 0);
        });
        let said = |text: &str| super::notice().unwrap().contains(&text);
        assert!(texts.iter().any(|t| said(&t.text) && t.lost == 0));
        assert!(probe::overlaps(&texts).is_empty(), "{w} {h}: {texts:?}");
    }
}

#[cfg(any(feature = "try-session", feature = "trial-installation"))]
#[test]
fn the_notice_of_this_system_is_on_every_page() {
    use nieuw_os_graphics::probe;
    for s in [1, 2] {
        for percent in [100, 125, 150, 200] {
            for page in [Page::Lock, Page::Session, Page::Search, Page::Desktop] {
                let mut shell = Shell::new(true);
                shell.settings.text_percent = percent;
                shell.open(page);
                let (w, h) = (800 * s, 500 * s);
                let mut pixels = std::vec![0; (w*h) as usize];
                let texts = probe::record(|| {
                    let mut canvas = Canvas::new(Rect::new(0, 0, w, h), &mut pixels).unwrap();
                    shell.render(&mut canvas, w, h, s, 0);
                });
                let said = texts.iter().find(|t| {
                    super::notice().unwrap().contains(&t.text.as_str()) && t.ink.y < 44 * s as i32
                });
                let said = said.unwrap_or_else(|| panic!("{s} {percent} {page:?}: {texts:?}"));
                assert_eq!(said.lost, 0);
                assert!(said.ink.x + said.ink.width as i32 <= 300 * s as i32);
                // Over the desktop the bar is enough: a line at the bottom would cover the taskbar.
                assert!(
                    !shell.shows_desktop()
                        || !texts.iter().any(|t| {
                            super::notice().unwrap().contains(&t.text.as_str())
                                && t.ink.y >= (h - 44 * s) as i32
                        }),
                    "{s} {percent} {page:?}"
                );
                assert!(probe::overlaps(&texts).is_empty(), "{s} {percent} {page:?}");
            }
        }
    }
}

#[test]
fn enlarged_sign_in_actions_are_visible_and_separate() {
    for s in [1, 2] {
        for percent in [125, 150, 200] {
            let mut shell = entry();
            shell.settings.text_percent = percent;
            let rows = shell.controls(800 * s, 500 * s, s);
            assert!(rows[..7].iter().all(Option::is_some));
            for (i, control) in rows.iter().enumerate() {
                let Some(c) = control else { continue };
                let r = c.bounds;
                assert!(
                    r.y >= 44 * s as i32 && r.y + r.height as i32 <= 500 * s as i32,
                    "{percent} {i} {r:?}"
                );
                assert!(
                    r.x >= 0 && r.x + r.width as i32 <= 800 * s as i32,
                    "{percent} {i} {r:?}"
                );
                for other in rows[..i].iter().flatten() {
                    assert!(
                        !other.bounds.intersects(r),
                        "{percent} {i} {r:?} {:?}",
                        other.bounds
                    );
                }
            }
            shell.caps_lock = true;
            shell.notice.set(UI.sign_in_chip_removed());
            for board in [false, true] {
                if board {
                    shell.activate(34);
                    let board = shell.keyboard(800 * s, 500 * s, s).unwrap().bounds();
                    for row in shell.controls(800 * s, 500 * s, s).iter().flatten() {
                        let r = row.bounds;
                        assert!(
                            r.y >= 44 * s as i32 && r.y + r.height as i32 <= board.y,
                            "{percent} {r:?} {board:?}"
                        );
                    }
                }
                use nieuw_os_graphics::probe;
                let (w, h) = (800 * s, 500 * s);
                let mut pixels = std::vec![0; (w*h) as usize];
                let texts = probe::record(|| {
                    let mut canvas = Canvas::new(Rect::new(0, 0, w, h), &mut pixels).unwrap();
                    shell.render(&mut canvas, w, h, s, 0);
                });
                // The notice of a trial takes the place of the label in a full bar.
                assert!(TRIAL || texts.iter().any(|t| t.text == UI.password()));
                assert!(board || texts.iter().any(|t| t.text == shell.footer_text()));
                let faults = probe::overlaps(&texts);
                assert!(faults.is_empty(), "{percent} {board}: {faults:?}");
                for t in texts {
                    assert_eq!(t.lost, 0, "{percent} {board}: {:?}", t.text);
                }
            }
        }
    }
}

#[test]
fn the_board_never_covers_the_form_and_closes_with_it() {
    let none = KeyboardModifiers::default();
    for s in [1, 2] {
        for (w, h) in [(800, 500), (800, 520), (800, 521), (1024, 600), (1280, 720)] {
            let (w, h) = (w * s, h * s);
            let mut shell = entry();
            shell.activate(34);
            let board = shell.keyboard(w, h, s).unwrap().bounds();
            let panel = shell.panel(w, h, s);
            let rows = shell.controls(w, h, s);
            assert_eq!(rows.iter().flatten().count(), SUBMIT + 1);
            for row in rows.into_iter().flatten() {
                let r = row.bounds;
                assert!(r.y >= 44 * s as i32, "{w}x{h}");
                assert!(r.y + (r.height + 4 * s) as i32 <= board.y, "{w}x{h}");
            }
            assert!(shell.notice_bounds(panel, s).y >= 44 * s as i32);
            assert!(shell.visible_panel(panel).y >= 0);
        }
    }
    let size = (1280, 720, 1);
    for close in 0..4 {
        let mut shell = entry();
        shell.activate(34);
        press_key(&mut shell, Key::Text('a'), size);
        match close {
            0 => press_key(&mut shell, Key::Hide, size),
            // Escape closes only the board; the form and its text stay.
            1 => type_key(&mut shell, PhysicalKey::Escape, none),
            2 => type_key(&mut shell, PhysicalKey::B, none),
            _ => shell.lock(),
        }
        assert!(shell.keyboard(1280, 720, 1).is_none(), "{close}");
        let left = [1, 1, 2, 0][close];
        assert_eq!(shell.flow.password_len(), left, "{close}");
    }
    // A press that began on the board does not count on the next page.
    let mut shell = entry();
    shell.activate(34);
    let key = shell.keyboard(1280, 720, 1).unwrap().keys().last().unwrap();
    let at = (key.1.x as u32 + 5, key.1.y as u32 + 5);
    shell.mouse(at, true, true, 1280, 720, 1);
    assert!(shell.pressed_key.is_some());
    shell.lock();
    shell.mouse(at, false, false, 1280, 720, 1);
    assert_eq!((shell.page(), shell.broker.attempts), (Page::Lock, 0));
}

#[test]
fn the_private_board_offers_only_what_a_physical_keyboard_types() {
    let mut offered = std::collections::BTreeSet::new();
    for (layout, upper) in [
        (Layout::Abc, false),
        (Layout::Abc, true),
        (Layout::Numbers, false),
        (Layout::Symbols, false),
    ] {
        for (w, h) in [(800, 500), (1280, 720)] {
            let board = Keyboard::new(w, h, 1, layout, upper).private(true);
            let mut keys = std::vec::Vec::new();
            for (key, bounds) in board.keys() {
                assert!(!keys.contains(&key), "{key:?} twice");
                assert!(!matches!(key, Key::Left | Key::Right));
                assert_eq!(board.key_at(bounds.x, bounds.y), Some(key));
                if let Key::Text(ch) = key {
                    assert!(ch == ' ' || ch.is_ascii_graphic(), "{ch}");
                    assert!(key.character().is_some());
                    offered.insert(ch);
                }
                keys.push(key);
            }
        }
    }
    assert_eq!(offered.len(), 95);
}

#[test]
fn holding_backspace_erases_the_password_and_nothing_else() {
    let mut shell = entry();
    shell.activate(34);
    for _ in 0..3 {
        press_key(&mut shell, Key::Text('a'), (1280, 720, 1));
    }
    let board = shell.keyboard(1280, 720, 1).unwrap();
    let (_, b) = board.keys().find(|(k, _)| *k == Key::Backspace).unwrap();
    shell.mouse((b.x as u32 + 5, b.y as u32 + 5), true, true, 1280, 720, 1);
    assert!(!shell.repeat_backspace(0));
    for left in (0..3).rev() {
        assert!(shell.repeat_backspace((5 - left as u64) * MONOTONIC_HZ));
        assert_eq!(shell.flow.password_len(), left);
    }
    assert!(!shell.repeat_backspace(9 * MONOTONIC_HZ));

    // The release after a repeat erases nothing more.
    shell.cancel_pointer();
    for _ in 0..3 {
        press_key(&mut shell, Key::Text('a'), (1280, 720, 1));
    }
    let at = (b.x as u32 + 5, b.y as u32 + 5);
    shell.mouse(at, true, true, 1280, 720, 1);
    shell.repeat_backspace(0);
    assert!(shell.repeat_backspace(MONOTONIC_HZ));
    shell.mouse(at, false, false, 1280, 720, 1);
    assert_eq!(shell.flow.password_len(), 2);

    // Shift does not survive the board.
    press_key(&mut shell, Key::Shift, (1280, 720, 1));
    press_key(&mut shell, Key::Hide, (1280, 720, 1));
    shell.activate(34);
    press_key(&mut shell, Key::Text('a'), (1280, 720, 1));
    assert_eq!(shell.flow.password_to_show(), "aaa");
}

#[test]
fn a_press_on_the_private_board_shows_no_character() {
    let mut shell = entry();
    shell.activate(34);
    let drawn = |shell: &Shell<PendingBroker>| {
        let mut pixels = std::vec![0; 1280 * 720];
        let mut canvas = Canvas::new(Rect::new(0, 0, 1280, 720), &mut pixels).unwrap();
        shell.render(&mut canvas, 1280, 720, 1, 0);
        pixels
    };
    let rest = drawn(&shell);
    shell.pressed_key = Some(Key::Text('a'));
    assert!(drawn(&shell) == rest);
    shell.pressed_key = Some(Key::Shift);
    assert!(drawn(&shell) != rest);
}

#[test]
fn after_a_password_the_pointer_works_again_when_the_person_points_elsewhere() {
    use crate::clipboard::Broker;
    use crate::scene::{AckDecision, Damage, Scene};
    use nieuw_os_input_core::Event;
    use ui_core::{MouseButtons, MouseEvent};
    let (w, h) = (1280, 720);
    let [none, left, right] = [0, 1, 2].map(|bits| MouseButtons::checked(bits).unwrap());
    // Where the pointer goes, what changes there, and whether that is heard.
    let (stays, beside, above, clock) = (0, 1, 2, 3);
    for (place, buttons, heard) in [
        (stays, none, false),
        (stays, right, false),
        (stays, left, false),
        (beside, none, false),
        (beside, left, true),
        (above, none, true),
        (clock, left, true),
    ] {
        let mut scene = Scene::new(w, h, 1, [1, 2]).unwrap();
        scene.shell.flow = entry().flow;
        scene.shell.form_in_test = true;
        scene.shell.open(Page::Auth);
        scene.shell.activate(34);
        let board = scene.shell.keyboard(w, h, 1).unwrap();
        let (_, b) = (board.keys())
            .find(|(key, _)| *key == Key::Text('a'))
            .unwrap();
        let letter = (b.x as u32 + 5, b.y as u32 + 5);
        scene.shell.mouse(letter, true, true, w, h, 1);
        // No cap lights up, so no size of the damage tells the letter.
        assert_eq!(
            scene.shell.pressed_key_bounds(w, h, 1),
            Some(Rect::new(0, 0, 0, 0))
        );
        scene.shell.mouse(letter, false, false, w, h, 1);
        scene.pointer = letter;
        scene.shell.keyboard = None;
        scene.shell.open(Page::Desktop);
        scene.windows[scene.focused].body = Rect::new(0, 0, w, h);
        assert!(scene.shell.tells_a_letter());
        let (x, y) = [
            letter,
            (letter.0 + b.width, letter.1),
            (letter.0, board.bounds().y as u32 - 1),
            (w - 8, 8),
        ][place];
        let input = MouseEvent {
            dx: (x as i32 - letter.0 as i32).clamp(-127, 127) as i16,
            dy: 9,
            x_overflow: false,
            y_overflow: false,
            buttons,
            changed: buttons,
        };
        let decision = scene.accept_acknowledged_input(
            1,
            Some(Event::Mouse { input, x, y }),
            &mut Damage::new(w, h).unwrap(),
            [&mut None, &mut None],
            &mut [],
            &mut Broker::new(),
        );
        let Ok(AckDecision::Forward(Event::Mouse { input, .. })) = decision else {
            panic!("no mouse event");
        };
        // Back from the place that an app hears it could count to the letter.
        assert_eq!((input.dx, input.dy) == (0, 0), heard);
        assert_eq!(!scene.shell.tells_a_letter(), heard);
        assert_eq!(scene.pointer_recipient().is_some(), heard);
        // The same route as the event loop: the shell first, then the windows.
        for down in [buttons == left, false] {
            let shell = scene.shell.mouse((x, y), down, down, w, h, 1);
            let app = scene.mouse(x, y, down, down).unwrap();
            assert_eq!(app.is_some() && !shell.consumed, heard && place != clock);
        }
    }
}

#[test]
fn the_semantics_of_the_board_name_keys_and_never_the_password() {
    use crate::scene::{sem1, Scene};
    use ui_core::semantics::Node;
    for (w, h) in [(800, 500), (1280, 720)] {
        let mut scene = Scene::new(w, h, 1, [1, 2]).unwrap();
        scene.shell.flow = entry().flow;
        scene.shell.form_in_test = true;
        scene.shell.open(Page::Auth);
        scene.pointer = (300, 400);
        assert_eq!(scene.reported_pointer(1), [300, 400, 1]);
        scene.shell.activate(34);
        assert_eq!(scene.reported_pointer(1), [0; 3]);
        // A physical key closes the board; the pointer still stands on the letter.
        let board = scene.shell.keyboard(w, h, 1).unwrap();
        let (_, b) = (board.keys())
            .find(|(key, _)| *key == Key::Text('a'))
            .unwrap();
        let at = (b.x as u32 + 5, b.y as u32 + 5);
        scene.shell.mouse(at, true, true, w, h, 1);
        scene.shell.mouse(at, false, false, w, h, 1);
        scene.pointer = at;
        scene.shell.keyboard = None;
        scene.shell.open(Page::Lock);
        assert_eq!(scene.reported_pointer(0), [0; 3]);
        // Neither does an app behind it hear where the pointer is.
        scene.shell.open(Page::Desktop);
        scene.windows[scene.focused].body = Rect::new(0, 0, w, h);
        assert_eq!(scene.pointer_recipient(), None);
        assert_eq!(scene.mouse(at.0, at.1, false, false).unwrap(), None);
        scene.shell.pointed(w / 2, h / 2, true);
        scene.shell.mouse((w / 2, h / 2), true, true, w, h, 1);
        assert_eq!(scene.reported_pointer(0), [at.0.into(), at.1.into(), 0]);
        assert!(scene.pointer_recipient().is_some());
        scene.shell.flow = entry().flow;
        scene.shell.open(Page::Auth);
        scene.shell.activate(34);
        let tree = |scene: &Scene| {
            let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
            let count = scene.sem1_nodes(&mut nodes).unwrap();
            std::format!("{:?}", &nodes[..count])
        };
        let mut before = tree(&scene);
        assert!(before.contains(UI.private_typing()) && before.contains(UI.unlock()));
        type_first_use(&mut scene.shell, PhysicalKey::A);
        // One letter says only that the field is no longer empty.
        before = {
            let one = tree(&scene);
            assert!(one != before);
            one
        };
        scene.shell.type_key(Key::Text('q'));
        assert!(tree(&scene) == before);
    }
}

#[test]
fn the_eye_shows_the_password_of_this_attempt_only() {
    let none = KeyboardModifiers::default();
    let drawn = |shell: &Shell<PendingBroker>| {
        let mut pixels = std::vec![0; 1280 * 720];
        let mut canvas = Canvas::new(Rect::new(0, 0, 1280, 720), &mut pixels).unwrap();
        shell.render(&mut canvas, 1280, 720, 1, 0);
        pixels
    };
    for leave in 0..6 {
        let mut shell = entry();
        type_key(&mut shell, PhysicalKey::A, none);
        let hidden = drawn(&shell);
        type_key(&mut shell, PhysicalKey::Tab, none);
        type_key(&mut shell, PhysicalKey::Enter, none);
        assert_eq!(shell.reveals(1), Some(true));
        shell.focus = 0;
        assert!(drawn(&shell) != hidden);
        // The semantics never carry the text.
        assert_eq!(shell.field(0), Some(Field::Secure { filled: true }));
        match leave {
            0 => {
                shell.activate(33);
                assert!(drawn(&shell) == hidden);
            }
            1 => type_key(&mut shell, PhysicalKey::Enter, none),
            // The focus leaves the field and the eye, by key or by pointer.
            2 => {
                type_key(&mut shell, PhysicalKey::Tab, none);
                assert_eq!(shell.reveals(1), Some(true));
                type_key(&mut shell, PhysicalKey::Tab, none);
            }
            3 => {
                let b = shell.controls(1280, 720, 1)[SUBMIT].unwrap().bounds;
                let at = (b.x as u32 + 4, b.y as u32 + 4);
                shell.mouse(at, true, true, 1280, 720, 1);
            }
            4 => shell.open(Page::Users),
            _ => {
                shell.lock();
                type_key(&mut shell, PhysicalKey::Enter, none);
                assert_eq!(shell.held_secret_bytes(), 0);
            }
        }
        assert!(!shell.revealed, "{leave}");
    }
    // The longest password stays inside the field.
    let mut shell = entry();
    for _ in 0..MAX_PASSWORD_BYTES {
        type_key(&mut shell, PhysicalKey::M, none);
    }
    shell.focus = SUBMIT;
    let empty = drawn(&{
        let mut shell = entry();
        shell.focus = SUBMIT;
        shell
    });
    for revealed in [false, true] {
        shell.revealed = revealed;
        let full = drawn(&shell);
        let field = shell.controls(1280, 720, 1)[0].unwrap().bounds;
        for (at, _) in full
            .iter()
            .zip(&empty)
            .enumerate()
            .filter(|(_, (a, b))| a != b)
        {
            let (x, y) = ((at % 1280) as i32, (at / 1280) as i32);
            let eye = shell.controls(1280, 720, 1)[1].unwrap().bounds;
            assert!(field.contains(x, y) || revealed && eye.contains(x, y));
        }
    }
}

/// `tests/screen_matrix.rs` has no account service, so it never sees the form.
#[test]
fn every_text_of_the_form_is_whole_and_readable() {
    use nieuw_os_graphics::probe;
    for (w, h, s) in [(800, 500, 1), (1280, 720, 1), (1920, 1080, 2)] {
        for theme in [
            settings::Theme::Dark,
            settings::Theme::Light,
            settings::Theme::Contrast,
        ] {
            let mut shell = entry();
            shell.settings.set_theme(theme);
            assert!(shell.sign_in_form());
            for notice in [
                "",
                UI.wrong_password(),
                UI.sign_in_chip_removed(),
                UI.caps_lock_on(),
            ] {
                shell.notice.set(notice);
                let all = Rect::new(0, 0, w, h);
                let mut pixels = std::vec![0; (w * h) as usize];
                let texts = probe::record(|| {
                    let mut canvas = Canvas::new(all, &mut pixels).unwrap();
                    shell.render(&mut canvas, w, h, s, 0);
                });
                assert!(texts.iter().any(|t| t.text == UI.password()));
                for t in texts {
                    assert!(
                        t.lost == 0 && t.contrast >= 450,
                        "{w}x{h}@{s} {theme:?} {:?}: lost {} contrast {}",
                        t.text,
                        t.lost,
                        t.contrast
                    );
                }
            }
        }
    }
}

#[test]
fn every_line_of_the_form_fits_beside_its_symbol() {
    let shell = entry();
    for scale in [1, 2] {
        let font = Font::new(Size::Body, Weight::Regular, scale == 2);
        let panel = shell.panel(800 * scale, 500 * scale, scale);
        let room = shell.notice_bounds(panel, scale).width;
        assert_eq!(room, shell.line_bounds(0, panel, scale).width);
        let title = Font::new(Size::Title, Weight::Semibold, scale == 2);
        assert!(title.measure(UI.local_profile()) <= 312 * scale);
        for (n, text) in [
            UI.wrong_password(),
            UI.enter_password(),
            UI.checking(),
            UI.sign_in_timeout(),
            UI.sign_in_failed(),
            UI.sign_in_ready(),
            UI.caps_lock_on(),
        ]
        .into_iter()
        .enumerate()
        {
            assert!(font.measure(text) <= room, "line {n}");
        }
    }
}

#[test]
fn caps_lock_is_said_once_and_only_in_the_form() {
    let caps = KeyboardModifiers {
        caps_lock: true,
        ..Default::default()
    };
    let press = |shell: &mut Shell<PendingBroker>, modifiers| {
        let key = PhysicalKey::LeftShift;
        let action = KeyAction::Press;
        let event = KeyboardEvent {
            key,
            action,
            modifiers,
        };
        shell.key(event, 1280, 720, 1).changed
    };
    let mut shell = entry();
    assert_eq!(shell.lines()[0], "");
    assert!(press(&mut shell, caps));
    assert_eq!(shell.lines()[0], UI.caps_lock_on());
    assert!(press(&mut shell, KeyboardModifiers::default()));
    assert_eq!(shell.lines()[0], "");
    press(&mut shell, caps);
    shell.open(Page::Users);
    assert_eq!(shell.lines(), [""; 4]);
}

#[test]
fn the_line_above_the_name_says_why_the_password_is_asked() {
    let mut shell = entry();
    assert_eq!(shell.detail(), UI.device_started());
    // No PIN exists yet, so the form does not promise one.
    assert_eq!(shell.lines(), ["", "", UI.keyboard_layout(), ""]);
    shell.broker.waits = true;
    let request = submit_with_button(&mut shell);
    shell.broker_reply(BrokerReply::granted(request, ticket()));
    shell.broker_reply(BrokerReply::opened(request));
    assert!(shell.finish_unlock());
    shell.lock();
    shell.activate(1);
    assert_eq!((shell.page(), shell.detail()), (Page::Auth, UI.locked()));
    shell.activate(1);
    for (id, reason) in [(1, UI.signed_out()), (2, UI.not_signed_in())] {
        let account = Account::LocalUser(AccountId::new(id).unwrap());
        shell.flow.select_account(account).unwrap();
        shell.open(Page::Auth);
        assert_eq!(shell.detail(), reason);
    }
}

#[test]
fn a_wait_is_drawn_without_the_filled_button() {
    let (w, h) = (1280, 720);
    let frame = |shell: &Shell<PendingBroker>| {
        let mut pixels = std::vec![0; (w * h) as usize];
        let mut canvas = Canvas::new(Rect::new(0, 0, w, h), &mut pixels).unwrap();
        shell.render(&mut canvas, w, h, 1, 0);
        pixels
    };
    // Both frames have the focus on the field, inside the 8 px row insets.
    let mut ready = entry();
    ready.focus = 0;
    let mut locked = locked_out(10_000);
    locked.focus = 0;
    let (before, after) = (frame(&ready), frame(&locked));
    for (index, control) in ready.controls(w, h, 1).into_iter().flatten().enumerate() {
        let b = control.bounds;
        let at = (b.y as u32 + 22) * w + b.x as u32 + b.width - 6;
        let changed = before[at as usize] != after[at as usize];
        assert_eq!(changed, index == SUBMIT, "{}", control.label);
    }
}

fn chord(shell: &mut Shell, key: PhysicalKey) {
    shell.key(
        KeyboardEvent {
            key,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers {
                left_super: true,
                ..Default::default()
            },
        },
        1280,
        720,
        1,
    );
}

#[test]
fn super_l_locks_every_session_page_and_nothing_before_sign_in() {
    for page in [
        Page::Desktop,
        Page::Search,
        Page::Settings,
        Page::Session,
        Page::Capability,
        Page::Launcher,
    ] {
        let mut shell = Shell::new(true);
        shell.activate(2);
        shell.activate(5);
        assert!(shell.finish_unlock() && shell.flow.identity().is_some());
        shell.open(page);
        chord(&mut shell, PhysicalKey::L);
        assert_eq!(shell.page(), Page::Lock, "{page:?}");
        assert_eq!(shell.flow.phase(), Phase::Locked);
        assert!(shell.flow.identity().is_none());
        assert_eq!(shell.query(), "");
    }
    for page in [
        Page::Lock,
        Page::Users,
        Page::Auth,
        Page::Unlocking,
        Page::Welcome,
        Page::Language,
        Page::ProfileName,
        Page::Password,
        Page::Storage,
        Page::Summary,
    ] {
        let mut shell = Shell::new(true);
        shell.open(page);
        let typed = usize::from(matches!(page, Page::ProfileName | Page::Password));
        if typed == 1 {
            type_first_use(&mut shell, PhysicalKey::A);
        }
        let phase = shell.flow.phase();
        chord(&mut shell, PhysicalKey::L);
        assert_eq!(shell.page(), page);
        assert_eq!(shell.flow.phase(), phase);
        // The chord neither types nor erases.
        assert_eq!(shell.held_secret_bytes() + shell.name.len, typed);
    }
}

#[test]
fn an_older_chip_asks_for_a_long_password() {
    for older_chip in [false, true] {
        let broker = PendingBroker {
            older_chip,
            ..PendingBroker::default()
        };
        let mut shell = Shell::with_services(false, broker, Enrolment::default(), &[]);
        shell.open(Page::Password);
        assert_eq!(shell.detail() == UI.older_chip(), older_chip);
        assert_eq!(shell.detail() == UI.choose_password(), !older_chip);
    }
}

#[test]
fn first_use_accepts_a_password_of_8_to_128_bytes() {
    for (typed, page, notice) in [
        (0, Page::Password, UI.set_password()),
        (7, Page::Password, UI.password_length()),
        (8, Page::Storage, ""),
        (128, Page::Storage, ""),
        (129, Page::Password, UI.password_length()),
        (140, Page::Password, UI.password_length()),
    ] {
        let mut shell = Shell::new(true);
        shell.open(Page::Password);
        for _ in 0..typed {
            type_first_use(&mut shell, PhysicalKey::A);
        }
        type_first_use(&mut shell, PhysicalKey::Tab);
        for _ in 0..typed {
            type_first_use(&mut shell, PhysicalKey::A);
        }
        type_first_use(&mut shell, PhysicalKey::Enter);
        assert_eq!((shell.page(), shell.notice()), (page, notice), "{typed}");
        if notice == UI.password_length() {
            // The person corrects it from the first field.
            assert_eq!((shell.focus(), shell.held_secret_bytes()), (0, 0));
        }
    }
}

fn listed(id: u64, name: &str) -> ListedAccount<'_> {
    ListedAccount {
        id: AccountId::new(id).unwrap(),
        name,
        retry: None,
    }
}
fn list_shell() -> FirstUse {
    let broker = PendingBroker {
        list: Some(Ok(())),
        ..PendingBroker::default()
    };
    let mut shell = Shell::with_services(false, broker, Enrolment::default(), &[]);
    shell.lock();
    type_first_use(&mut shell, PhysicalKey::Enter);
    assert_eq!(shell.page(), Page::Users);
    shell
}
fn rows(shell: &FirstUse) -> Vec<(u8, String)> {
    let controls = shell.controls(1280, 720, 1);
    (controls.iter().flatten())
        .filter(|c| !matches!(c.action, 12 | 13))
        .map(|c| (c.action, c.label.into()))
        .collect()
}

#[test]
fn the_service_names_the_accounts_and_first_use_follows_only_none() {
    let back = (4, String::from(UI.back_to_lock()));
    // While the list is read, nobody is offered; no guest either.
    let mut shell = list_shell();
    assert_eq!(rows(&shell), std::slice::from_ref(&back));
    assert_eq!(shell.notice(), UI.checking());
    let paused = ListedAccount {
        retry: Some(RetryPolicy::new(60_000)),
        ..listed(9, "Anna")
    };
    assert!(shell.accounts_reply(Some(&[paused, listed(4, "Bo")])));
    assert_eq!(
        rows(&shell),
        [(30, "Anna".into()), (31, "Bo".into()), back.clone()]
    );
    assert!(shell.notice().is_empty());
    // A second answer belongs to no question.
    assert!(!shell.accounts_reply(Some(&[])));
    // The wait of the service shows without an attempt here.
    type_first_use(&mut shell, PhysicalKey::Enter);
    assert_eq!((shell.page(), shell.heading()), (Page::Auth, "Anna"));
    assert!(shell.flow.retry_policy().is_some());

    let mut shell = list_shell();
    assert!(shell.accounts_reply(Some(&[])));
    assert_eq!(shell.page(), Page::Welcome);
    // Who leaves first use can come back, and is not led there again.
    type_first_use(&mut shell, PhysicalKey::Escape);
    assert!(shell.accounts_reply(Some(&[])));
    assert_eq!(shell.page(), Page::Users);
    assert_eq!(rows(&shell), [(15, UI.new_profile().into()), back.clone()]);

    // Not read is not none: no first use, a new attempt and no guest.
    for silent in [false, true] {
        let mut shell = list_shell();
        assert!(if silent {
            shell.advance_time(LIST_MS)
        } else {
            shell.accounts_reply(None)
        });
        assert_eq!(rows(&shell), [(35, UI.read_again().into()), back.clone()]);
        assert_eq!(shell.notice(), UI.accounts_unread());
        assert!(!shell.accounts_reply(Some(&[])));
        type_first_use(&mut shell, PhysicalKey::Enter);
        assert_eq!(shell.notice(), UI.checking());
        assert!(shell.accounts_reply(Some(&[listed(9, "Anna")])));
        assert_eq!(rows(&shell)[0], (30, "Anna".into()));
    }
    for (why, text) in [
        (Unread::Unknown, UI.accounts_unread()),
        (Unread::Drive, UI.drive_silent()),
        (Unread::Damaged, UI.sign_in_damaged()),
        (Unread::Newer, UI.sign_in_newer()),
        (Unread::LittleMemory, UI.little_memory()),
    ] {
        let mut shell = list_shell();
        assert!(shell.accounts_unknown(why));
        assert_eq!((shell.notice(), rows(&shell)[0].0), (text, 35));
        assert!(!shell.accounts_unknown(why), "nobody asked");
        for settings in [UI.no_settings(), UI.settings_defaulted(), ""] {
            assert!(!shell.set_settings_notice(settings));
        }
    }
    // A service that cannot even take the question.
    let mut shell = list_shell();
    shell.broker.list = Some(Err(AuthFailure::ServiceFailure));
    shell.open(Page::Users);
    assert_eq!(rows(&shell)[0].0, 35);
}

#[test]
fn enlarged_controls_leave_room_for_power_and_recovery_errors() {
    for scale in [1, 2] {
        let (w, h) = (800 * scale, 500 * scale);
        let mut users = list_shell();
        users.settings.text_percent = 200;
        assert!(users.accounts_reply(Some(&[listed(1, "A"), listed(2, "B"), listed(3, "C")])));
        let mut copy = Shell::new(true);
        copy.settings.text_percent = 200;
        copy.recovery = Recovery::Shown;
        copy.open(Page::RecoveryCopy);
        copy.wrong_group(0);
        let notice = copy.notice_bounds(copy.panel(w, h, scale), scale);
        for c in copy.controls(w, h, scale).iter().flatten() {
            assert!(
                c.bounds.y + c.bounds.height as i32 <= notice.y,
                "{:?} {notice:?}",
                c.bounds
            );
        }
        let controls = users.controls(w, h, scale);
        for power in users.power_controls(w, h, scale).iter().flatten() {
            for c in controls
                .iter()
                .flatten()
                .filter(|c| !matches!(c.action, 12 | 13))
            {
                assert!(
                    !c.bounds.intersects(power.bounds),
                    "{:?} {:?}",
                    c.bounds,
                    power.bounds
                );
            }
        }
    }
}

#[test]
fn the_notice_of_settings_is_whole_and_clear_of_every_row() {
    let backing = std::vec![0; crate::scene::MAX_PIXELS];
    for (w, h, scale) in [(800, 500, 1), (1280, 720, 1), (1920, 1080, 2)] {
        for percent in [100, 125, 150, 200] {
            let mut scene = crate::scene::Scene::new(w, h, scale, [1, 2]).unwrap();
            scene.shell.settings.text_percent = percent;
            scene.shell.open(Page::Settings);
            for category in 0..7 {
                scene.shell.settings.select(category);
                scene.shell.notice.set(UI.settings_restored());
                let mut frame = std::vec![0; (w * h) as usize];
                let texts = nieuw_os_graphics::probe::record(|| {
                    let all = Rect::new(0, 0, w, h);
                    scene.render(all, &mut frame, &backing).unwrap();
                });
                let what = std::format!("{w}x{h}@{scale} {percent}% {category}");
                let notice = texts.iter().find(|t| t.text == UI.settings_restored());
                let notice = notice.expect(&what);
                assert_eq!(notice.lost, 0, "{what}");
                for c in scene.shell.controls(w, h, scale).iter().flatten() {
                    assert!(!c.bounds.intersects(notice.ink), "{what}: {}", c.label);
                }
            }
        }
    }
}

#[test]
fn the_recovery_pages_are_whole_and_readable_at_every_size() {
    use crate::settings::Theme;
    use nieuw_os_graphics::probe;
    use std::vec;
    let backing = vec![0; crate::scene::MAX_PIXELS];
    for (w, h, scale) in [
        (800, 500, 1),
        (1280, 720, 1),
        (1920, 1080, 1),
        (1600, 1000, 2),
        (1920, 1080, 2),
    ] {
        let mut scene = crate::scene::Scene::new(w, h, scale, [1, 2]).unwrap();
        for theme in [Theme::Dark, Theme::Light, Theme::Contrast] {
            scene.shell.settings.set_theme(theme);
            scene.shell.setup_preview = true;
            for (page, reset) in [
                (Page::Password, Reset::Off),
                (Page::RecoveryKey, Reset::Off),
                (Page::RecoveryCopy, Reset::Off),
                (Page::RecoveryCopy, Reset::Key),
                (Page::Password, Reset::Password),
                (Page::Auth, Reset::Done),
            ] {
                scene.shell.reset = reset;
                scene.shell.recovery = Recovery::Shown;
                scene.shell.recovery_key.set(TEST_KEY);
                scene.shell.open(page);
                if page == Page::RecoveryCopy {
                    for group in &mut scene.shell.recovery_copy {
                        group.set("WWWW");
                    }
                    scene.shell.wrong_group(7);
                }
                if reset == Reset::Key {
                    scene.shell.notice.set(UI.reset_typo());
                }
                assert_eq!(scene.shell.page(), page);
                let mut frame = vec![0; (w * h) as usize];
                let texts = probe::record(|| {
                    let all = Rect::new(0, 0, w, h);
                    scene.render(all, &mut frame, &backing).unwrap();
                });
                for text in texts {
                    assert!(
                        text.lost == 0 && text.contrast >= 450,
                        "{page:?} {w}x{h}@{scale} {theme:?}: {:?}",
                        text.text
                    );
                }
                let panel = scene.shell.panel(w, h, scale);
                let notice = scene.shell.notice_bounds(panel, scale);
                for c in scene.shell.controls(w, h, scale).iter().flatten() {
                    assert!(
                        !c.bounds.intersects(notice) && c.bounds.y < notice.y,
                        "{page:?} {w}x{h}@{scale}: {}",
                        c.label
                    );
                }
                if let Ok(folder) = std::env::var("RECOVERY_IMAGES") {
                    let mut out = std::format!("P6 {w} {h} 255\n").into_bytes();
                    out.extend(frame.iter().flat_map(|p| p.to_be_bytes()[1..].to_vec()));
                    let name =
                        std::format!("{folder}/{page:?}-{reset:?}-{w}-{scale}-{theme:?}.ppm");
                    std::fs::write(name, out).unwrap();
                }
            }
        }
    }
}

/// The letters of the language file are on pages that every app has, so an app can measure
/// which ones the desktop reads. With another secret those are the same.
#[test]
fn no_look_at_a_shared_letter_depends_on_a_secret_on_the_screen() {
    use nieuw_os_graphics::probe;
    let backing = std::vec![0; crate::scene::MAX_PIXELS];
    let key = "Z9Y8-WVUT-SRQP-NMKJ-HGFE-DCBA-7654-3210";
    for (w, h, scale) in [(800, 500, 1), (1280, 720, 1), (1920, 1080, 2)] {
        for (percent, page) in [100, 125, 150, 200]
            .into_iter()
            .flat_map(|n| [Page::Auth, Page::RecoveryKey, Page::RecoveryCopy].map(|p| (n, p)))
        {
            let draw = |password: &[u8], key: &str| {
                let mut scene = crate::scene::Scene::new(w, h, scale, [1, 2]).unwrap();
                scene.shell.settings.text_percent = percent;
                scene.shell.setup_preview = true;
                scene.shell.recovery = Recovery::Shown;
                scene.shell.recovery_key.set(key);
                if page == Page::Auth {
                    scene.shell.flow = entry().flow;
                    scene.shell.form_in_test = true;
                }
                scene.shell.open(page);
                for &byte in password {
                    if page == Page::Auth {
                        scene.shell.flow.push_password_byte(byte).unwrap();
                    }
                }
                scene.shell.revealed = page == Page::Auth;
                if page == Page::RecoveryCopy {
                    for (group, part) in scene.shell.recovery_copy.iter_mut().zip(key.split('-')) {
                        group.set(part);
                    }
                }
                let mut frame = std::vec![0; (w * h) as usize];
                let mut texts = Vec::new();
                let reads = probe::letter_reads(|| {
                    texts = probe::record(|| {
                        let all = Rect::new(0, 0, w, h);
                        scene.render(all, &mut frame, &backing).unwrap();
                    });
                });
                // Each text with a part of the secret, a password that is cut to its field too.
                let secret = |text: &str| {
                    text.len() > 3
                        && (password.ends_with(text.as_bytes())
                            || key.contains(text.trim_end_matches('-')))
                };
                let shown: Vec<_> = texts.iter().filter(|t| secret(&t.text)).collect();
                assert!(!shown.is_empty(), "{page:?} {w} {percent}: not drawn");
                assert!(
                    shown.iter().all(|t| t.font.is_private()),
                    "{page:?} {w} {percent}: a secret in shared letters"
                );
                reads
            };
            let one = draw(b"wWmM#@%& 0123", TEST_KEY);
            assert!(
                !one.is_empty(),
                "the other texts come from the language file"
            );
            assert!(
                one == draw(b"iIl1.,;: jtfr", key),
                "{page:?} {w} {percent}: the reads depend on the secret"
            );
        }
    }
}

#[test]
fn the_page_with_the_key_warns_not_to_share_it_at_every_size() {
    use nieuw_os_graphics::probe;
    use std::vec;
    let backing = vec![0; crate::scene::MAX_PIXELS];
    for (w, h, scale) in [
        (800, 500, 1),
        (1280, 720, 1),
        (1920, 1080, 1),
        (1600, 1000, 2),
    ] {
        for percent in [100, 125, 150, 200] {
            let mut scene = crate::scene::Scene::new(w, h, scale, [1, 2]).unwrap();
            scene.shell.settings.text_percent = percent;
            scene.shell.setup_preview = true;
            scene.shell.recovery = Recovery::Shown;
            scene.shell.recovery_key.set(TEST_KEY);
            scene.shell.open(Page::RecoveryKey);
            let what = std::format!("{w}x{h}@{scale} {percent}%");
            let mut frame = vec![0; (w * h) as usize];
            let texts = probe::record(|| {
                let all = Rect::new(0, 0, w, h);
                scene.render(all, &mut frame, &backing).unwrap();
            });
            if let Ok(folder) = std::env::var("RECOVERY_IMAGES") {
                let mut out = std::format!("P6 {w} {h} 255\n").into_bytes();
                out.extend(frame.iter().flat_map(|p| p.to_be_bytes()[1..].to_vec()));
                let name = std::format!("{folder}/Key-{w}-{scale}-{percent}.ppm");
                std::fs::write(name, out).unwrap();
            }
            let shell = &scene.shell;
            let panel = shell.panel(w, h, scale);
            let notice = shell.notice_bounds(panel, scale);
            let warning = shell.line_bounds(3, panel, scale);
            let font = shell.font(Size::Body, Weight::Regular, scale);
            for part in shell.wrapped(UI.recovery_key_private(), warning.width, scale) {
                assert!(font.measure(part) <= warning.width, "{what}: {part}");
                assert!(texts.iter().any(|t| t.text == part), "{what}: {part}");
            }
            for text in &texts {
                assert!(
                    text.lost == 0 && text.contrast >= 450,
                    "{what}: {:?}",
                    text.text
                );
            }
            for (n, one) in texts.iter().enumerate() {
                for other in &texts[n + 1..] {
                    assert!(
                        !one.ink.intersects(other.ink),
                        "{what}: {:?} {:?}",
                        one.text,
                        other.text
                    );
                }
            }
            let controls = shell.controls(w, h, scale);
            let [next, cancel] = [0, 1].map(|n| controls[n].unwrap().bounds);
            assert!(!next.intersects(cancel), "{what}");
            for button in [next, cancel] {
                assert!(warning.y + warning.height as i32 <= button.y, "{what}");
                assert!(button.y + button.height as i32 <= notice.y, "{what}");
            }
        }
    }
}

#[test]
fn the_way_out_for_a_forgotten_password_is_whole_and_readable_at_every_size() {
    use crate::settings::Theme;
    use nieuw_os_graphics::probe;
    use std::vec;
    let backing = vec![0; crate::scene::MAX_PIXELS];
    for (w, h, scale) in [
        (800, 500, 1),
        (1280, 720, 1),
        (1920, 1080, 1),
        (1600, 1000, 2),
    ] {
        for percent in [100, 125, 150, 200] {
            for forgot in [
                Forgot::No,
                Forgot::Explained,
                Forgot::Failed,
                Forgot::Asking,
                Forgot::Asked,
            ] {
                let mut scene = crate::scene::Scene::new(w, h, scale, [1, 2]).unwrap();
                scene.shell.settings.text_percent = percent;
                scene.shell.settings.set_theme(Theme::Dark);
                scene.shell.flow = entry().flow;
                scene.shell.form_in_test = true;
                scene.shell.recovery_in_test = true;
                scene.shell.hold();
                scene.shell.open(Page::Auth);
                scene.shell.forgot = forgot;
                let what = std::format!("{forgot:?} {w}x{h}@{scale} {percent}%");
                let mut frame = vec![0; (w * h) as usize];
                let texts = probe::record(|| {
                    let all = Rect::new(0, 0, w, h);
                    scene.render(all, &mut frame, &backing).unwrap();
                });
                if let Ok(folder) = std::env::var("RECOVERY_IMAGES") {
                    let mut out = std::format!("P6 {w} {h} 255\n").into_bytes();
                    out.extend(frame.iter().flat_map(|p| p.to_be_bytes()[1..].to_vec()));
                    let name = std::format!("{folder}/Forgot-{forgot:?}-{w}-{scale}-{percent}.ppm");
                    std::fs::write(name, out).unwrap();
                }
                for text in texts {
                    assert!(
                        text.lost == 0 && text.contrast >= 450,
                        "{what}: {:?}",
                        text.text
                    );
                }
                if forgot != Forgot::No {
                    // From another page only the panel is painted.
                    let p = scene.shell.panel(w, h, scale);
                    let shell = &scene.shell;
                    let room = p.width - 24 * scale;
                    let font = shell.font(Size::Body, Weight::Regular, scale);
                    for line in shell.wrapped(shell.detail(), room, scale) {
                        assert!(font.measure(line) <= room, "{what}: {line}");
                    }
                }
                let controls = scene.shell.controls(w, h, scale);
                let screen = Rect::new(0, 0, w, h);
                for (at, c) in controls.iter().flatten().enumerate() {
                    let b = c.bounds;
                    assert!(
                        screen.contains(b.x, b.y)
                            && b.y + b.height as i32 <= h as i32
                            && b.x + b.width as i32 <= w as i32,
                        "{what}: {}",
                        c.label
                    );
                    for other in controls.iter().flatten().skip(at + 1) {
                        assert!(
                            !b.intersects(other.bounds),
                            "{what}: {} {}",
                            c.label,
                            other.label
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn a_person_who_forgot_the_password_asks_once_and_the_computer_restarts() {
    let size = (1280, 720, 1);
    let offered = || {
        let mut shell = entry();
        shell.broker.offers_recovery = true;
        shell
    };
    // Without the offer of the service the form is as before.
    let shell = entry();
    let actions = |shell: &Shell<PendingBroker>| {
        let controls = shell.controls(size.0, size.1, size.2);
        (controls.iter().flatten())
            .map(|c| c.action)
            .collect::<std::vec::Vec<_>>()
    };
    assert!(!actions(&shell).contains(&FORGOT));

    let mut shell = offered();
    assert!(actions(&shell).contains(&FORGOT));
    type_key(&mut shell, PhysicalKey::A, KeyboardModifiers::default());
    assert_eq!(shell.held_secret_bytes(), 1);
    shell.activate(FORGOT);
    assert_eq!(shell.held_secret_bytes(), 0);
    assert_eq!(shell.heading(), UI.forgot_password());
    assert_eq!(shell.detail(), UI.forgot_why());
    assert_eq!(actions(&shell)[..2], [START_RECOVERY, 1]);
    assert_eq!(shell.broker.recovery_asks, 0);
    // No letter goes into a password that is not on the screen.
    type_key(&mut shell, PhysicalKey::A, KeyboardModifiers::default());
    assert_eq!(shell.held_secret_bytes(), 0);
    // Cancel and Escape lead back to the form of the same account.
    shell.activate(1);
    assert!(shell.sign_in_form() && shell.broker.recovery_asks == 0);
    shell.activate(FORGOT);
    type_key(
        &mut shell,
        PhysicalKey::Escape,
        KeyboardModifiers::default(),
    );
    assert!(shell.sign_in_form() && shell.local_account().is_some());

    // The service is busy: nothing was asked, and the person can try again.
    shell.activate(FORGOT);
    shell.broker.busy = true;
    shell.activate(START_RECOVERY);
    assert_eq!(shell.detail(), UI.forgot_failed());
    shell.broker.busy = false;
    shell.activate(START_RECOVERY);
    assert_eq!(shell.detail(), UI.forgot_asking());
    assert_eq!(shell.broker.recovery_asks, 2);
    // Until the answer the page stays, and a second press asks nothing.
    shell.activate(START_RECOVERY);
    shell.activate(1);
    type_key(
        &mut shell,
        PhysicalKey::Escape,
        KeyboardModifiers::default(),
    );
    assert_eq!(shell.forgot, Forgot::Asking);
    assert_eq!(shell.broker.recovery_asks, 2);
    assert!(!shell.take_recovery_restart());
    // A refusal is no restart.
    assert!(shell.recovery_reply(false));
    assert_eq!(shell.detail(), UI.forgot_failed());
    assert!(!shell.take_recovery_restart());
    shell.activate(START_RECOVERY);
    assert!(shell.recovery_reply(true));
    assert_eq!(shell.heading(), UI.forgot_asked());
    assert!(shell.take_recovery_restart() && !shell.take_recovery_restart());
    assert_eq!(actions(&shell), [13, 12]);
    assert!(!shell.recovery_reply(true));

    // A lock ends the wait. Its answer restarts nothing.
    let mut shell = offered();
    shell.activate(FORGOT);
    shell.activate(START_RECOVERY);
    shell.lock();
    assert!(!shell.recovery_reply(true) && !shell.take_recovery_restart());
    assert_eq!((shell.page(), shell.forgot), (Page::Lock, Forgot::No));

    // While a password is checked, its answer comes first.
    let mut shell = offered();
    submit_with_button(&mut shell);
    assert_eq!(shell.flow.phase(), Phase::Authenticating);
    assert!(!shell.enabled(FORGOT_ROW));
    shell.activate(FORGOT);
    assert_eq!(shell.forgot, Forgot::No);
}

#[test]
fn a_held_screen_offers_first_use_only_without_an_account() {
    let pages = [
        Page::Welcome,
        Page::Password,
        Page::RecoveryKey,
        Page::RecoveryCopy,
    ];
    // A broker without a list says nothing about accounts.
    let mut fixed = first_use();
    fixed.lock();
    fixed.hold();
    fixed.open(Page::Welcome);
    assert_eq!(fixed.page(), Page::Users);
    for list in [None, Some(&[][..]), Some(&[listed(9, "Anna")][..])] {
        for reply in [false, true] {
            let mut shell = list_shell();
            shell.hold();
            if reply {
                assert!(shell.accounts_reply(list));
            }
            for page in pages {
                shell.recovery = Recovery::Shown;
                shell.recovery_key.set(TEST_KEY);
                shell.open(page);
                let none = reply && list.is_some_and(<[_]>::is_empty);
                assert_eq!(shell.page() == page, none, "{page:?}");
                if !none {
                    assert!(shell.recovery_key.as_str().is_empty());
                }
                if let (true, Some([_, ..])) = (reply, list) {
                    // A new look at the list would start here.
                    shell.accounts_reply(list);
                }
            }
        }
    }
}

#[test]
fn a_failed_first_use_reads_the_list_again_and_keeps_the_reason() {
    let mut shell = list_shell();
    shell.accounts_reply(Some(&[]));
    shell.recovery = Recovery::Making;
    shell.open(Page::RecoveryKey);
    assert!(shell.enrolment_reply(EnrolReply::Failed(EnrolFailure::Rejected)));
    assert_eq!(
        (shell.page(), shell.notice()),
        (Page::Users, UI.setup_failed())
    );
    // The service made the account after all, but its answer was lost.
    assert!(shell.accounts_reply(Some(&[listed(9, "Anna")])));
    assert_eq!(rows(&shell)[0], (30, "Anna".into()));
    assert_eq!(shell.notice(), UI.setup_failed());
}

/// A slow disk (issue 1855): the account can still be saved after the last step ran out
/// of time, so only the list says whether it exists.
#[test]
fn an_account_is_only_failed_when_the_list_was_read_and_is_empty() {
    let anna = [listed(9, "Anna")];
    let rows: [(Option<&[ListedAccount<'_>]>, &str); 3] = [
        (Some(&anna), ""),
        (Some(&[]), UI.setup_failed()),
        (None, UI.accounts_unread()),
    ];
    for silent in [true, false] {
        for (list, notice) in rows {
            let mut shell = list_shell();
            shell.accounts_reply(Some(&[]));
            shell.recovery = Recovery::Checking;
            shell.recovery_until = shell.now_ms + SAVE_MS;
            shell.page = Page::RecoveryCopy;
            // The place that this person chose waits for the same answer.
            shell.setup.stage = setup::Stage::Choosing;
            shell.settings.region.zone = settings::Zone::Central;
            let start = shell.now_ms;
            shell.say_saving();
            assert_eq!(shell.notice(), UI.checking());
            assert!(shell.advance_time(start + 1_000));
            assert_eq!(shell.notice(), UI.fs_saving());
            assert!(shell.advance_time(start + SLOW_SAVE_MS));
            assert_eq!(shell.notice(), UI.setup_slow());
            // A slow preflight read, save and read-back can each use the full budget.
            shell.advance_time(start + 315_000);
            assert_eq!(shell.page(), Page::RecoveryCopy);
            assert_eq!(shell.notice(), UI.setup_slow());
            assert!(!shell.advance_time(start + SAVE_MS - 1));
            assert!(if silent {
                shell.advance_time(start + SAVE_MS)
            } else {
                shell.enrolment_reply(EnrolReply::Failed(EnrolFailure::Rejected))
            });
            assert_eq!(
                (shell.page(), shell.notice()),
                (Page::Users, UI.setup_unknown())
            );
            assert_eq!(shell.settings.region.zone, settings::Zone::Central);
            assert!(shell.accounts_reply(list));
            assert_eq!(shell.notice(), notice, "{silent}");
            assert_eq!(
                shell.settings.region.zone == settings::Zone::Central,
                list.is_none_or(|list| !list.is_empty()),
            );
            shell.advance_time(start + SAVE_MS + 1);
            assert_eq!(shell.notice(), notice, "{silent}");
        }
    }
}

/// Who leaves while the account is saved can still have one, so its choices wait too.
#[test]
fn the_first_choices_wait_for_the_list_after_leaving_during_the_save() {
    let anna = [listed(9, "Anna")];
    for locked in [false, true] {
        for list in [&anna[..], &[]] {
            let mut shell = list_shell();
            shell.accounts_reply(Some(&[]));
            shell.recovery = Recovery::Checking;
            shell.page = Page::RecoveryCopy;
            shell.setup.stage = setup::Stage::Choosing;
            shell.settings.region.zone = settings::Zone::Central;
            if locked {
                shell.lock();
                assert_eq!(shell.page(), Page::Lock);
            }
            shell.open(Page::Users);
            assert_eq!(shell.settings.region.zone, settings::Zone::Central);
            assert!(shell.accounts_reply(Some(list)));
            assert_eq!(
                shell.settings.region.zone == settings::Zone::Central,
                !list.is_empty(),
            );
        }
    }
}

/// The list says that the account exists, and the settings could never be read.
#[test]
fn choices_that_cannot_be_saved_after_an_uncertain_account_are_named() {
    for notice in [UI.setup_unknown(), UI.checking()] {
        let mut shell = list_shell();
        shell.accounts_reply(Some(&[]));
        shell.connect_settings(1, 1, 100, 0);
        shell.settings_send_failed();
        shell.setup.stage = setup::Stage::Unknown;
        shell.settings.region.zone = settings::Zone::Central;
        shell.open(Page::Users);
        shell.notice.set(notice);
        shell.accounts_reply(Some(&[listed(9, "Anna")]));
        assert_ne!(shell.settings.region.zone, settings::Zone::Central);
        assert_eq!(shell.notice(), UI.settings_not_saved());
    }
}

/// Keeps what the screen sent, as the service would.
#[derive(Default)]
struct Enrolment {
    begun: Vec<(String, Vec<u8>)>,
    copies: Vec<Vec<u8>>,
    abandoned: usize,
    refused: Option<EnrolFailure>,
    keys: Vec<(Option<u64>, Vec<u8>)>,
    renewed: Vec<Vec<u8>>,
}
impl ProfileEnrolment for Enrolment {
    fn available(&self) -> bool {
        true
    }
    fn begin(&mut self, name: &str, secret: &[u8]) -> Result<(), EnrolFailure> {
        self.begun.push((name.into(), secret.to_vec()));
        self.refused.map_or(Ok(()), Err)
    }
    fn extend(&mut self) -> Result<(), EnrolFailure> {
        Ok(())
    }
    fn confirm(&mut self, copy: &[u8]) -> Result<(), EnrolFailure> {
        self.copies.push(copy.to_vec());
        Ok(())
    }
    fn check_key(&mut self, id: Option<AccountId>, key: &[u8]) -> Result<(), EnrolFailure> {
        self.keys.push((id.map(AccountId::get), key.to_vec()));
        self.refused.map_or(Ok(()), Err)
    }
    fn renew(&mut self, secret: &[u8]) -> Result<(), EnrolFailure> {
        self.renewed.push(secret.to_vec());
        Ok(())
    }
    fn abandon(&mut self) {
        self.abandoned += 1;
    }
}
type FirstUse = Shell<PendingBroker, Enrolment>;
// Synthetic, with every symbol that a person can misread.
const TEST_KEY: &str = "A1B0-1234-5678-9ABC-DEFG-HJKM-NPQR-STVW";

/// A shell on which the person has just asked for the profile.
fn first_use() -> FirstUse {
    ask_for_profile(Enrolment::default())
}
fn ask_for_profile(enrolment: Enrolment) -> FirstUse {
    let mut shell = Shell::with_services(false, PendingBroker::default(), enrolment, &[]);
    shell.open(Page::ProfileName);
    type_first_use(&mut shell, PhysicalKey::A);
    type_first_use(&mut shell, PhysicalKey::Enter);
    for next in [PhysicalKey::Tab, PhysicalKey::Enter] {
        for _ in 0..8 {
            type_first_use(&mut shell, PhysicalKey::A);
        }
        type_first_use(&mut shell, next);
    }
    type_first_use(&mut shell, PhysicalKey::Enter);
    assert_eq!(shell.page(), Page::Summary);
    type_first_use(&mut shell, PhysicalKey::Enter);
    shell
}
fn type_copy(shell: &mut FirstUse, text: &str) {
    for byte in text.bytes() {
        let focus = shell.focus;
        let action = shell.field_action(focus).unwrap();
        shell.edit_field(action, false, Some(byte));
    }
}
fn erased(shell: &FirstUse) -> bool {
    shell.recovery == Recovery::None
        && shell.recovery_key.bytes == [0; KEY_BYTES]
        && shell
            .recovery_copy
            .iter()
            .all(|group| group.bytes == [0; 4])
        && shell.held_secret_bytes() == 0
}

/// The first page of a recovery start, before the accounts are read.
fn recovery_start() -> FirstUse {
    let broker = PendingBroker {
        list: Some(Ok(())),
        recovery_start: true,
        ..PendingBroker::default()
    };
    let mut shell = Shell::with_services(false, broker, Enrolment::default(), &[]);
    shell.lock();
    assert!(shell.show_recovery_copy() && !shell.show_recovery_copy());
    assert_eq!((shell.page(), shell.notice()), (Page::RecoveryCopy, ""));
    shell
}
/// The same with the key of account 9 sent.
fn key_sent() -> FirstUse {
    let mut shell = recovery_start();
    shell.accounts_reply(Some(&[listed(9, "Anna")]));
    type_copy(&mut shell, &TEST_KEY.replace('-', ""));
    type_first_use(&mut shell, PhysicalKey::Enter);
    assert_eq!(shell.enrolment.keys.len(), 1);
    assert_eq!(
        (shell.reset, shell.notice()),
        (Reset::Checking, UI.checking())
    );
    shell
}
fn type_passwords(shell: &mut FirstUse) {
    for next in [PhysicalKey::Tab, PhysicalKey::Enter] {
        for _ in 0..8 {
            type_first_use(shell, PhysicalKey::A);
        }
        type_first_use(shell, next);
    }
}
fn no_secret(shell: &FirstUse) -> bool {
    let mut groups = shell.recovery_copy.iter();
    groups.all(|group| group.bytes == [0; 4]) && shell.held_secret_bytes() == 0
}

#[test]
fn a_recovery_start_leads_from_the_key_to_a_new_password() {
    let mut shell = key_sent();
    let key = TEST_KEY.replace('-', "").into_bytes();
    assert_eq!(shell.enrolment.keys, [(Some(9), key)]);
    // Nothing else opens, and an answer of first use means nothing here.
    for page in [Page::Users, Page::Desktop, Page::Lock, Page::Welcome] {
        let mut other = recovery_start();
        other.open(page);
        assert_eq!(other.page(), Page::RecoveryCopy);
        assert!(!other.enrolment_reply(EnrolReply::KeyRight));
        assert!(!other.enrolment_reply(EnrolReply::Renewed));
    }
    assert!(shell.enrolment_reply(EnrolReply::KeyRight));
    assert_eq!(
        (shell.page(), shell.heading()),
        (Page::Password, UI.reset_password())
    );
    assert!(no_secret(&shell));
    type_passwords(&mut shell);
    assert_eq!(shell.enrolment.renewed, [b"aaaaaaaa".to_vec()]);
    assert_eq!(
        (shell.reset, shell.page()),
        (Reset::Storing, Page::Password)
    );
    assert!(no_secret(&shell));
    // No end but the answer; a lock, Escape and a clock that runs back do not hide it.
    let locks = shell.broker.locks;
    shell.advance_time(3 * COPY_MS);
    assert_eq!(shell.notice(), UI.setup_slow());
    shell.lock();
    shell.advance_time(1);
    assert_eq!(shell.broker.locks, locks);
    type_first_use(&mut shell, PhysicalKey::Escape);
    type_first_use(&mut shell, PhysicalKey::A);
    type_first_use(&mut shell, PhysicalKey::Enter);
    assert_eq!(
        (shell.reset, shell.enrolment.renewed.len()),
        (Reset::Storing, 1)
    );
    assert!(no_secret(&shell));
    assert!(shell.enrolment_reply(EnrolReply::Renewed));
    assert_eq!(
        (shell.page(), shell.heading()),
        (Page::Auth, UI.reset_done())
    );
    assert_eq!(shell.detail(), UI.reset_done_why());
    let actions: Vec<_> = (shell.controls(1280, 720, 1).iter().flatten())
        .map(|control| control.action)
        .collect();
    assert_eq!(actions, [13, 12]);
    shell.lock();
    assert_eq!(shell.heading(), UI.reset_done());
}

#[test]
fn a_refused_recovery_key_can_be_corrected_after_its_wait() {
    let mut shell = key_sent();
    let wrong = |until| EnrolReply::Refused(EnrolFailure::WrongKey, until);
    assert!(shell.enrolment_reply(wrong(Some(RetryPolicy::new(30_000)))));
    assert_eq!(
        (shell.reset, shell.notice()),
        (Reset::Key, UI.reset_wrong())
    );
    assert_eq!(
        shell.recovery_copy[7].as_str(),
        "STVW",
        "it can be corrected"
    );
    assert!(!shell.enabled(GROUPS) && shell.enabled(0));
    shell.advance_time(4_000);
    assert_eq!(shell.notice(), UI.reset_wrong());
    // Who tries too early reads how long it takes.
    type_first_use(&mut shell, PhysicalKey::Enter);
    assert_eq!(shell.enrolment.keys.len(), 1);
    assert!(shell.notice().contains("26"), "{}", shell.notice());
    shell.advance_time(30_000);
    assert_eq!(shell.notice(), UI.sign_in_ready());
    type_first_use(&mut shell, PhysicalKey::Enter);
    assert_eq!(shell.enrolment.keys.len(), 2);

    // A typing error is found here and costs no wait.
    let mut shell = recovery_start();
    shell.accounts_reply(Some(&[]));
    shell.enrolment.refused = Some(EnrolFailure::Typo);
    type_copy(&mut shell, &TEST_KEY.replace('-', ""));
    type_first_use(&mut shell, PhysicalKey::Enter);
    assert_eq!((shell.reset, shell.notice()), (Reset::Key, UI.reset_typo()));
    assert!(shell.enabled(GROUPS));
    // Without an account the service gives its usual answer.
    assert_eq!(shell.enrolment.keys[0].0, None);
}

#[test]
fn a_recovery_key_waits_for_the_list_of_accounts() {
    for list in [Some(&[listed(9, "Anna")][..]), None] {
        let mut shell = recovery_start();
        type_copy(&mut shell, &TEST_KEY.replace('-', ""));
        type_first_use(&mut shell, PhysicalKey::Enter);
        assert_eq!(
            (shell.reset, shell.enrolment.keys.len()),
            (Reset::Listing, 0)
        );
        if list.is_some() {
            assert!(shell.accounts_reply(list));
            assert_eq!(shell.enrolment.keys[0].0, Some(9));
        } else {
            assert!(shell.accounts_unknown(Unread::Drive));
            assert_eq!(
                (shell.reset, shell.notice()),
                (Reset::Key, UI.drive_silent())
            );
            type_first_use(&mut shell, PhysicalKey::Enter);
            assert!(matches!(shell.listing, Listing::Reading { .. }));
        }
    }
}

/// Leaving, a lock, the end of the time and a fault: the key is asked again.
#[test]
fn a_new_password_that_is_not_set_leaves_no_secret() {
    for way in 0..5 {
        let mut shell = key_sent();
        assert!(shell.enrolment_reply(EnrolReply::KeyRight));
        type_first_use(&mut shell, PhysicalKey::A);
        assert_eq!(shell.held_secret_bytes(), 1);
        let (abandoned, locks) = (shell.enrolment.abandoned, shell.broker.locks);
        let notice = match way {
            0 => {
                shell.back();
                ""
            }
            1 => {
                shell.lock();
                ""
            }
            2 => {
                assert!(shell.advance_time(COPY_MS));
                UI.sign_in_timeout()
            }
            3 => {
                shell.enrolment_reply(EnrolReply::Failed(EnrolFailure::Rejected));
                UI.reset_failed()
            }
            _ => {
                shell.reset = Reset::Storing;
                let reply = EnrolReply::Refused(EnrolFailure::Unknown, None);
                shell.enrolment_reply(reply);
                let told = shell.enrolment.abandoned + shell.broker.locks;
                assert_eq!(told, abandoned + locks);
                // No lock, no typing and no other notice hides it.
                shell.lock();
                type_copy(&mut shell, "A");
                assert_eq!(shell.detail(), UI.reset_unknown());
                shell.lock();
                ""
            }
        };
        assert_eq!((shell.page(), shell.notice()), (Page::RecoveryCopy, notice));
        assert!(no_secret(&shell) && shell.reset == Reset::Key);
        // The service erases what the key opened, unless it said itself that it ended.
        let told = shell.enrolment.abandoned + shell.broker.locks - abandoned - locks;
        assert_eq!(told > 0, way != 3);
    }
}

#[test]
fn the_pages_of_a_recovery_start_stop_the_computer_and_stay_usable() {
    use crate::{
        clipboard::Broker,
        scene::{Damage, Scene},
    };
    for (reset, action) in [
        (Reset::Key, 13),
        (Reset::Key, 12),
        (Reset::Password, 13),
        (Reset::Storing, 13),
    ] {
        let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
        let mut damage = Damage::new(1280, 720).unwrap();
        scene.shell.reset = reset;
        let page = reset.page().unwrap();
        scene.shell.open(page);
        let b = (scene.shell.controls(1280, 720, 1).iter().flatten())
            .find(|control| control.action == action)
            .unwrap()
            .bounds;
        let hit = (b.x as u32 + 5, b.y as u32 + 5);
        scene.shell.mouse(hit, true, true, 1280, 720, 1);
        let command = scene.shell.mouse(hit, false, false, 1280, 720, 1).command;
        assert!(matches!(command, Command::Restart | Command::Shutdown));
        // As on the sign-in page: a write that runs, all written, and a refused write.
        assert!(!scene.prepare_session_stop(0).unwrap());
        assert_eq!(scene.shell.notice(), UI.storage_busy());
        assert!(scene.prepare_session_stop(1).unwrap());
        assert!(!scene.prepare_session_stop(2).unwrap());
        assert_eq!(scene.shell.notice(), UI.storage_unconfirmed());
        scene.question_painted(1_000);
        scene.shell.set_time(1_100);
        assert!(scene.prepare_session_stop(2).unwrap());
        assert_eq!((scene.shell.page(), scene.shell.reset), (page, reset));
        // Time without input erases a typed key, once, and the page works on. The
        // other pages end by their own time.
        if reset == Reset::Key {
            scene.shell.recovery_copy[0].set("A1B0");
        }
        let mut locks = [1_100, 1_000_000, 1_000_001].map(|now| {
            scene
                .lock_if_idle(
                    now,
                    &mut damage,
                    [&mut None, &mut None],
                    &mut [],
                    &mut Broker::new(),
                )
                .unwrap()
        });
        assert_eq!(
            core::mem::take(&mut locks[1]),
            reset == Reset::Key,
            "{reset:?}"
        );
        assert_eq!(locks, [false; 3], "{reset:?}");
        assert!(scene.shell.recovery_copy[0].as_str().is_empty());
        assert_eq!(scene.shell.held_secret_bytes(), 0);
    }
}

#[test]
fn a_profile_exists_only_after_the_typed_recovery_key() {
    let mut shell = first_use();
    assert_eq!(shell.enrolment.begun, [("a".into(), b"aaaaaaaa".to_vec())]);
    assert_eq!(shell.page(), Page::RecoveryKey);
    assert_eq!(shell.notice(), UI.recovery_making());
    // The password is with the service now, and there is no key to copy yet.
    assert_eq!(shell.held_secret_bytes(), 0);
    type_first_use(&mut shell, PhysicalKey::Enter);
    assert_eq!(shell.page(), Page::RecoveryKey);

    assert!(shell.enrolment_reply(EnrolReply::Key(TEST_KEY)));
    assert_eq!(
        shell.lines()[..2],
        ["A1B0-1234-5678-9ABC", "DEFG-HJKM-NPQR-STVW"]
    );
    // A second key, or a profile nobody confirmed, changes nothing.
    assert!(!shell.enrolment_reply(EnrolReply::Key(TEST_KEY)));
    let id = AccountId::new(7).unwrap();
    assert!(!shell.enrolment_reply(EnrolReply::Created(id)));
    type_first_use(&mut shell, PhysicalKey::Enter);
    assert_eq!(shell.page(), Page::RecoveryCopy);

    // An incomplete copy stays here and says where.
    type_copy(&mut shell, "a1b0");
    type_first_use(&mut shell, PhysicalKey::Enter);
    assert!(shell.enrolment.copies.is_empty());
    assert_eq!(shell.focus(), 1);
    // I and L read as 1 and O as 0; spaces and hyphens do not count.
    type_copy(&mut shell, "i234 5678-9abd defg hjkm npqr stvwx");
    type_first_use(&mut shell, PhysicalKey::Enter);
    assert_eq!(
        shell.enrolment.copies,
        [b"A1B0123456789ABDDEFGHJKMNPQRSTVW".to_vec()]
    );
    // No edit and no second request while the service compares.
    type_first_use(&mut shell, PhysicalKey::Backspace);
    type_first_use(&mut shell, PhysicalKey::Enter);
    assert_eq!(shell.enrolment.copies.len(), 1);

    assert!(shell.enrolment_reply(EnrolReply::Failed(EnrolFailure::Group(4))));
    assert_eq!((shell.page(), shell.focus()), (Page::RecoveryCopy, 3));
    assert!(shell.notice().contains('4'));
    type_first_use(&mut shell, PhysicalKey::Backspace);
    type_copy(&mut shell, "c");
    assert!(shell.notice().is_empty());
    type_first_use(&mut shell, PhysicalKey::Enter);
    assert_eq!(
        shell.enrolment.copies[1],
        TEST_KEY.replace('-', "").as_bytes()
    );
    assert!(shell.enrolment_reply(EnrolReply::Created(id)));
    assert_eq!(shell.page(), Page::Auth);
    assert_eq!(shell.notice(), UI.profile_created());
    // The profile is not a sign-in.
    assert!(shell.flow.identity().is_none());
    assert!(erased(&shell));
    assert_eq!(shell.enrolment.abandoned, 0);
}

#[test]
fn the_letter_u_is_refused_and_backspace_crosses_groups() {
    let mut shell = first_use();
    shell.enrolment_reply(EnrolReply::Key(TEST_KEY));
    type_first_use(&mut shell, PhysicalKey::Enter);
    type_copy(&mut shell, "a1b01");
    assert_eq!(shell.focus(), 1);
    type_copy(&mut shell, "u");
    assert_eq!(shell.notice(), UI.recovery_no_u());
    assert_eq!(shell.recovery_copy[1].as_str(), "1");
    for _ in 0..2 {
        type_first_use(&mut shell, PhysicalKey::Backspace);
    }
    assert_eq!((shell.focus(), shell.recovery_copy[0].as_str()), (0, "A1B"));
}

#[test]
fn first_use_needs_no_physical_keyboard() {
    for percent in [100, 125, 150, 200] {
        for size in [
            (800, 500, 1),
            (800, 521, 1),
            (800, 604, 1),
            (1280, 720, 1),
            (1600, 1000, 2),
        ] {
            let (w, h, s) = size;
            let tap = |shell: &mut FirstUse, action: u8| {
                let control = shell.controls(w, h, s).into_iter().flatten();
                let bounds = control.into_iter().find(|c| c.action == action);
                let b = bounds.expect("a control").bounds;
                let at = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
                shell.mouse(at, true, true, w, h, s);
                shell.mouse(at, false, false, w, h, s);
            };
            let keys = |shell: &mut FirstUse, text: &str| {
                for ch in text.chars() {
                    let board = shell.keyboard(w, h, s).expect("the board is open");
                    let key = if ch == '\n' {
                        Key::Search
                    } else {
                        Key::Text(ch)
                    };
                    let (_, b) = board.keys().find(|(k, _)| *k == key).expect("a key");
                    let at = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
                    shell.mouse(at, true, true, w, h, s);
                    shell.mouse(at, false, false, w, h, s);
                }
            };
            let clear = |shell: &FirstUse| {
                let keyboard = shell.keyboard(w, h, s).expect("the board is open");
                assert!(keyboard.is_step() && keyboard.is_private() && keyboard.is_quiet());
                let board = keyboard.bounds();
                let panel = shell.panel(w, h, s);
                assert!(panel.y >= 44 * s as i32, "{size:?}");
                assert!(panel.y + panel.height as i32 <= board.y, "{size:?}");
                let notice = shell.notice_bounds(panel, s);
                for control in shell.controls(w, h, s).into_iter().flatten() {
                    let b = control.bounds;
                    assert!(b.y + b.height as i32 <= notice.y, "{size:?}");
                }
            };
            let mut shell =
                Shell::with_services(false, PendingBroker::default(), Enrolment::default(), &[]);
            shell.setup_preview = false;
            shell.settings.text_percent = percent;
            shell.open(Page::ProfileName);
            tap(&mut shell, 34);
            clear(&shell);
            keys(&mut shell, "sam\n");
            assert_eq!(shell.page(), Page::Password);
            clear(&shell);
            // The last key goes to the second field first, and a refusal is readable.
            keys(&mut shell, "aaaaaaaa\nbbbbbbbb\n");
            assert_eq!(shell.notice(), UI.password_mismatch());
            assert_eq!(
                (shell.secret.len, shell.confirm.len, shell.focus),
                (8, 0, 1)
            );
            keys(&mut shell, "aaaaaaab");
            shell.repeat_backspace(0);
            tap(&mut shell, 26);
            assert_eq!(shell.confirm.len, 8);
            assert!(shell.keyboard(w, h, s).is_some());
            let board = shell.keyboard(w, h, s).unwrap();
            let (_, b) = board.keys().find(|(k, _)| *k == Key::Backspace).unwrap();
            let at = (b.x as u32 + 8, b.y as u32 + 8);
            shell.mouse(at, true, true, w, h, s);
            shell.mouse(at, false, false, w, h, s);
            keys(&mut shell, "a\n");
            assert_eq!(shell.page(), Page::Storage);
            assert!(shell.keyboard(w, h, s).is_none());
            tap(&mut shell, 16);
            tap(&mut shell, 19);
            shell.enrolment_reply(EnrolReply::Key(TEST_KEY));
            tap(&mut shell, 16);
            assert_eq!(shell.page(), Page::RecoveryCopy);
            tap(&mut shell, 34);
            clear(&shell);
            keys(&mut shell, "abcde");
            assert_eq!(shell.recovery_copy[1].as_str(), "E");
            assert_eq!(shell.field(0), Some(Field::Secure { filled: true }));
            assert_eq!(shell.field(2), Some(Field::Secure { filled: false }));
            assert!(shell.keyboard(w, h, s).unwrap().is_quiet());
            keys(&mut shell, "fghjkmnpqrstvwxyzabcdefghjk\n");
            assert_eq!(shell.enrolment.copies.len(), 1);
            assert!(shell.keyboard(w, h, s).is_none());
            assert!(!shell.enabled(GROUPS + 1));
        }
    }
}

#[test]
fn every_way_out_of_first_use_erases_the_key() {
    type Leave = fn(&mut FirstUse);
    let ways: [(Leave, Page); 8] = [
        (|s| type_first_use(s, PhysicalKey::Escape), Page::Users),
        (
            |s| {
                // The copy page asks the service, which has not answered.
                if s.page() == Page::RecoveryCopy {
                    type_copy(s, &TEST_KEY[5..]);
                    type_first_use(s, PhysicalKey::Enter);
                    assert_eq!(s.recovery, Recovery::Checking);
                }
                type_first_use(s, PhysicalKey::Escape);
            },
            Page::Users,
        ),
        (
            |s| assert!(s.enrolment_reply(EnrolReply::Failed(EnrolFailure::Unavailable))),
            Page::Users,
        ),
        (
            // A clock that steps back ends the flow; only a restart helps.
            |s| {
                let now = s.now_ms;
                s.advance_time(now + 1);
                assert!(s.advance_time(now));
            },
            Page::Auth,
        ),
        (|s| s.lock(), Page::Lock),
        (|s| s.hold(), Page::Lock),
        (|s| s.open(Page::Users), Page::Users),
        (
            |s| {
                assert!(s.advance_time(COPY_MS - 1));
                assert!(s.advance_time(COPY_MS));
                assert_eq!(s.notice(), UI.setup_failed());
            },
            Page::Users,
        ),
    ];
    for (leave, page) in ways {
        for copying in [false, true] {
            let mut shell = first_use();
            shell.enrolment_reply(EnrolReply::Key(TEST_KEY));
            if copying {
                type_first_use(&mut shell, PhysicalKey::Enter);
                type_copy(&mut shell, "a1b01");
            }
            leave(&mut shell);
            assert_eq!(shell.page(), page);
            assert!(erased(&shell));
            assert_eq!(shell.enrolment.abandoned, 1);
            // The answer to a request that was left.
            assert!(!shell.enrolment_reply(EnrolReply::Key(TEST_KEY)));
            // Nothing leads back without a new request.
            shell.open(Page::RecoveryCopy);
            let ended = page == Page::Auth;
            assert_eq!(shell.page(), if ended { page } else { Page::Users });
        }
    }
}

#[test]
fn a_request_that_the_adapter_refuses_keeps_no_password() {
    for (failure, notice) in [
        (EnrolFailure::Rejected, UI.setup_failed()),
        (EnrolFailure::Unavailable, UI.setup_unavailable()),
        (EnrolFailure::TrialStart, UI.setup_after_restart()),
        (EnrolFailure::RestartFirst, UI.setup_restart_first()),
        (EnrolFailure::NoChip, UI.sign_in_chip_removed()),
        (EnrolFailure::ChipSilent, UI.sign_in_no_chip()),
        (EnrolFailure::StartChanged, UI.sign_in_start_changed()),
        (EnrolFailure::ChipLocked(None), UI.sign_in_chip_locked()),
        (
            EnrolFailure::ChipLocked(NonZeroU16::new(17)),
            &std::format!("{}17", UI.sign_in_chip_wait()),
        ),
        (EnrolFailure::DriveUnavailable, UI.drive_silent()),
        (EnrolFailure::RandomUnavailable, UI.no_random()),
        (EnrolFailure::Newer, UI.sign_in_newer()),
    ] {
        let mut shell = ask_for_profile(Enrolment {
            refused: Some(failure),
            ..Enrolment::default()
        });
        assert_eq!((shell.page(), shell.notice()), (Page::Users, notice));
        assert_eq!(shell.held_secret_bytes(), 0);
        assert!(erased(&shell));
        type_first_use(&mut shell, PhysicalKey::Tab);
        assert_eq!(shell.enrolment.begun.len(), 1);
    }
}

#[test]
fn a_clock_that_steps_back_ends_every_page_of_first_use() {
    for page in [Page::Password, Page::Storage, Page::Summary] {
        let mut shell = first_use();
        shell.open(Page::Users);
        shell.open(page);
        for text in [&mut shell.secret, &mut shell.confirm] {
            text.write_str("Synthetic").unwrap();
        }
        shell.advance_time(2);
        assert_eq!((shell.page(), shell.held_secret_bytes()), (page, 18));
        assert!(shell.advance_time(1));
        assert_eq!((shell.page(), shell.held_secret_bytes()), (Page::Auth, 0));
    }
}

#[test]
fn a_chosen_account_keeps_first_use_closed() {
    let mut shell = list_shell();
    assert!(shell.accounts_reply(Some(&[listed(9, "Anna")])));
    type_first_use(&mut shell, PhysicalKey::Enter);
    assert!(shell.local_account().is_some());
    shell.lock();
    shell.accounts = [const { None }; MAX_LISTED_PROFILES];
    shell.open(Page::Welcome);
    assert_eq!(shell.page(), Page::Users);
}

#[test]
fn a_list_service_that_stops_leaves_no_older_answer() {
    let mut shell = list_shell();
    assert!(shell.accounts_reply(Some(&[listed(9, "Anna")])));
    shell.broker.list = Some(Err(AuthFailure::Unavailable));
    shell.open(Page::Lock);
    shell.open(Page::Users);
    assert_eq!(shell.listing, Listing::Unread);
    assert_eq!(shell.profiles().count(), 0);
    assert_eq!(shell.notice(), UI.accounts_unread());
}

#[test]
fn only_a_matching_answer_extends_the_copy_deadline() {
    let mut shell = first_use();
    shell.advance_time(500);
    shell.enrolment_reply(EnrolReply::Key(TEST_KEY));
    assert_eq!(shell.copy_until, COPY_MS);
    for count in 1..=10 {
        let old = shell.copy_until;
        shell.advance_time(old - 60_001);
        type_first_use(&mut shell, PhysicalKey::F3);
        assert_eq!(shell.recovery, Recovery::Shown);
        assert!(shell.advance_time(old - 60_000));
        type_first_use(&mut shell, PhysicalKey::F3);
        assert_eq!(shell.recovery, Recovery::Extending);
        assert_eq!(shell.recovery_until, old);
        let until = old + COPY_MS + if count == 1 { 100 } else { 0 };
        assert!(shell.extension_reply(Some((count, until))));
        assert_eq!(shell.recovery_until, until);
        assert!(!shell.extension_reply(Some((count, until))));
    }
    let end = shell.copy_until;
    shell.advance_time(end - 1);
    assert!(!shell.offers_more_time());
    shell.advance_time(end);
    assert!(erased(&shell));
}

#[test]
fn a_refusal_keeps_the_original_expiry_and_allows_an_explicit_retry() {
    let mut shell = first_use();
    shell.enrolment_reply(EnrolReply::Key(TEST_KEY));
    shell.advance_time(COPY_MS - 60_000);
    type_first_use(&mut shell, PhysicalKey::Tab);
    type_first_use(&mut shell, PhysicalKey::Tab);
    type_first_use(&mut shell, PhysicalKey::Enter);
    assert_eq!(shell.recovery, Recovery::Extending);
    assert_eq!(shell.focus(), 0);
    shell.extension_reply(None);
    assert_eq!(shell.notice(), UI.recovery_retry());
    assert_eq!(shell.copy_until, COPY_MS);
    type_first_use(&mut shell, PhysicalKey::F3);
    shell.extension_reply(Some((1, 2 * COPY_MS)));
    assert_eq!(shell.notice(), UI.recovery_extended());
}

#[test]
fn pending_time_never_survives_lock_expiry_or_a_wrong_count() {
    for case in 0..3 {
        let mut shell = first_use();
        shell.enrolment_reply(EnrolReply::Key(TEST_KEY));
        shell.advance_time(COPY_MS - 1);
        type_first_use(&mut shell, PhysicalKey::F3);
        match case {
            0 => shell.lock(),
            1 => {
                shell.advance_time(COPY_MS);
            }
            _ => {
                shell.extension_reply(Some((2, COPY_MS * 2)));
            }
        }
        assert!(erased(&shell));
        assert!(!shell.extension_reply(Some((1, COPY_MS * 2))));
    }
}

#[test]
fn the_warning_is_visible_and_live_without_announcing_the_key() {
    use crate::scene::{sem1, Scene, MAX_PIXELS};
    use std::vec;
    use ui_core::semantics::{Live, Node, Role};
    let backing = vec![0; MAX_PIXELS];
    for (w, h, s) in [(800, 500, 1), (1600, 1000, 2)] {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        let mut frame = vec![0; (w * h) as usize];
        scene.shell.setup_preview = true;
        for page in [Page::RecoveryKey, Page::RecoveryCopy] {
            scene.shell.recovery = Recovery::Shown;
            scene.shell.copy_until = 60_000;
            scene.shell.recovery_key.set(TEST_KEY);
            scene.shell.open(page);
            for percent in [100, 125, 150, 200] {
                scene.shell.settings.text_percent = percent;
                let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
                let count = scene.sem1_nodes(&mut nodes).unwrap();
                let n = nodes[..count]
                    .iter()
                    .find(|n| n.label == UI.recovery_extend())
                    .unwrap();
                assert_eq!((n.role, n.live), (Role::Button, Live::Polite));
                assert!(nodes[..count]
                    .iter()
                    .all(|n| n.live == Live::Off || !n.label.contains("A1B0")));
                let texts = nieuw_os_graphics::probe::record(|| {
                    scene
                        .render(Rect::new(0, 0, w, h), &mut frame, &backing)
                        .unwrap();
                });
                let warning = texts
                    .iter()
                    .find(|t| t.text == UI.recovery_extend())
                    .unwrap();
                assert!(warning.lost == 0 && warning.contrast >= 450);
                assert!(!texts
                    .iter()
                    .any(|t| t.text != warning.text && t.ink.intersects(warning.ink)));
            }
        }
    }
}

#[test]
fn the_time_button_keeps_the_private_keyboard_and_typed_group() {
    for (w, h, s) in [(800, 500, 1), (1600, 1000, 2)] {
        for percent in [100, 125, 150, 200] {
            let mut shell = first_use();
            shell.settings.text_percent = percent;
            shell.enrolment_reply(EnrolReply::Key(TEST_KEY));
            type_first_use(&mut shell, PhysicalKey::Enter);
            shell.activate(34);
            type_copy(&mut shell, "A1");
            shell.advance_time(COPY_MS - 30_000);
            let controls = shell.controls(w, h, s);
            let button = controls
                .iter()
                .flatten()
                .find(|c| c.action == EXTEND)
                .unwrap();
            let b = button.bounds;
            assert!(
                shell
                    .font(Size::Body, Weight::Regular, s)
                    .measure(button.label)
                    + 52 * s
                    + shell.wide(20) * s
                    <= b.width
            );
            for c in controls.iter().flatten().filter(|c| c.action != EXTEND) {
                assert!(!b.intersects(c.bounds));
            }
            let at = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
            shell.mouse(at, true, true, w, h, s);
            shell.mouse(at, false, false, w, h, s);
            assert_eq!(shell.recovery, Recovery::Extending);
            shell.extension_reply(Some((1, COPY_MS * 2)));
            assert_eq!(shell.recovery_copy[0].as_str(), "A1");
            assert!(shell.keyboard(w, h, s).is_some());
        }
    }
}

#[test]
fn a_wrong_copy_does_not_lengthen_the_ten_minutes() {
    let mut shell = first_use();
    shell.enrolment_reply(EnrolReply::Key(TEST_KEY));
    type_first_use(&mut shell, PhysicalKey::Enter);
    type_copy(&mut shell, &TEST_KEY.replace('9', "8"));
    shell.advance_time(COPY_MS - 1);
    type_first_use(&mut shell, PhysicalKey::Enter);
    let wrong = || EnrolReply::Failed(EnrolFailure::Group(4));
    assert!(shell.enrolment_reply(wrong()));
    // A second copy of the answer changes nothing.
    assert!(!shell.enrolment_reply(wrong()));
    // Typing replaces the wrong group and leaves the next one alone.
    type_copy(&mut shell, "2");
    assert_eq!(shell.recovery_copy[3].as_str(), "2");
    assert_eq!(shell.recovery_copy[4].len, 4);
    assert!(shell.advance_time(COPY_MS));
    assert_eq!(shell.page(), Page::Users);
    assert!(erased(&shell));
}

#[test]
fn a_service_that_fails_or_stays_silent_ends_first_use() {
    for (reply, notice) in [
        (
            Some(EnrolReply::Failed(EnrolFailure::Rejected)),
            UI.setup_failed(),
        ),
        (
            Some(EnrolReply::Failed(EnrolFailure::Unavailable)),
            UI.setup_unavailable(),
        ),
        (Some(EnrolReply::Key("A1B0")), UI.setup_failed()),
        (
            Some(EnrolReply::Key(&TEST_KEY.replace('A', "U"))),
            UI.setup_failed(),
        ),
        (
            Some(EnrolReply::Key(&TEST_KEY.replace('-', " "))),
            UI.setup_failed(),
        ),
        (None, UI.setup_failed()),
    ] {
        let mut shell = first_use();
        assert!(match reply {
            Some(reply) => shell.enrolment_reply(reply),
            None => shell.advance_time(ENROL_MS),
        });
        assert_eq!((shell.page(), shell.notice()), (Page::Users, notice));
        assert!(erased(&shell));
    }
}

fn type_first_use<B: AuthBroker, E: ProfileEnrolment>(shell: &mut Shell<B, E>, key: PhysicalKey) {
    shell.key(
        KeyboardEvent {
            key,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers::default(),
        },
        1280,
        720,
        1,
    );
}

/// Answers the settings request that is under way.
fn settings_answer(shell: &mut Shell<PendingBroker>, status: u64, keyboard: u8) {
    settings_answer_with(shell, status, keyboard, proto::defaults());
}
fn settings_answer_with(
    shell: &mut Shell<PendingBroker>,
    status: u64,
    keyboard: u8,
    stored: nieuw_os_settings_core::Settings,
) {
    let request = shell.take_settings_request().unwrap();
    settings_reply_to(shell, request, status, keyboard, stored);
}
fn settings_reply_to(
    shell: &mut Shell<PendingBroker>,
    mut reply: [u8; proto::SIZE],
    status: u64,
    keyboard: u8,
    stored: nieuw_os_settings_core::Settings,
) {
    let op = u16::from_le_bytes([reply[6], reply[7]]) | proto::REPLY;
    reply[6..8].copy_from_slice(&op.to_le_bytes());
    reply[24..32].copy_from_slice(&status.to_le_bytes());
    let value = if status == proto::UNAVAILABLE {
        0
    } else {
        nieuw_os_settings_volume_example::encode(stored)
    };
    reply[32..40].copy_from_slice(&value.to_le_bytes());
    reply[42] = keyboard;
    shell.settings_reply(31, 0, proto::TAG, &reply);
}

/// The sign-in page on a computer with this stored keyboard layout.
fn entry_on(keyboard: u8) -> Shell<PendingBroker> {
    let mut shell = entry();
    shell.connect_settings(31, 1, 100, 0);
    settings_answer(&mut shell, proto::COMMITTED, keyboard);
    shell
}

const PLAIN: KeyboardModifiers = KeyboardModifiers {
    left_shift: false,
    right_shift: false,
    left_control: false,
    right_control: false,
    left_alt: false,
    right_alt: false,
    left_super: false,
    right_super: false,
    caps_lock: false,
    num_lock: false,
    scroll_lock: false,
};
const SHIFT: KeyboardModifiers = KeyboardModifiers {
    left_shift: true,
    ..PLAIN
};
const ALTGR: KeyboardModifiers = KeyboardModifiers {
    right_alt: true,
    ..PLAIN
};
const FRENCH: u8 = 5;
const GERMAN: u8 = 8;
const GREEK: u8 = 29;

#[test]
fn settings_that_cannot_be_read_leave_the_layout_unknown() {
    let mut shell = entry();
    shell.connect_settings(31, 1, 100, 0);
    let known = |shell: &Shell<PendingBroker>| shell.service.as_ref().unwrap().keyboard();
    settings_answer(&mut shell, proto::UNAVAILABLE, 0);
    // Not layout 0: the page has to tell which one it uses.
    assert_eq!(known(&shell), None);
    assert_eq!(shell.key_layout(true).name, "English (US)");
    assert_eq!(known(&entry_on(0)), Some(0));
    // A layout of a later version is known, and types as English (US).
    let shell = entry_on(200);
    assert_eq!(known(&shell), Some(200));
    assert_eq!(shell.key_layout(true).name, "English (US)");
    assert_eq!(shell.lines()[2], UI.keyboard_layout());
    // The page names the layout that a password is really typed with.
    assert_eq!(entry_on(GREEK).lines()[2], UI.keyboard_layout());
    assert_eq!(entry_on(FRENCH).lines()[2], "Keyboard: Français (AZERTY)");
    // The name comes back with the page.
    let mut shell = entry_on(FRENCH);
    shell.open(Page::Lock);
    shell.open(Page::Auth);
    assert_eq!(shell.lines()[2], "Keyboard: Français (AZERTY)");
    // The longest name and the longest word for it, in Greek, fit together.
    let layouts = (0..=u8::MAX).map(ui_core::Layout::numbered);
    let names = layouts
        .filter(|layout| layout.latin)
        .map(|layout| layout.name.len());
    let room = entry_on(0).summary.room();
    assert!("Πληκτρολόγιο: ".len() + names.max().unwrap() <= room);
}

#[test]
fn a_password_is_typed_on_the_stored_layout() {
    use PhysicalKey::*;
    let mut shell = entry_on(FRENCH);
    // é has no place in a password, so nothing of it may arrive.
    for (key, modifiers) in [
        (Q, PLAIN),
        (Digit2, PLAIN),
        (Digit2, SHIFT),
        (Digit0, ALTGR),
        (Digit3, ALTGR),
        (W, SHIFT),
    ] {
        type_key(&mut shell, key, modifiers);
    }
    assert_eq!(shell.flow.password_to_show(), "a2@#Z");
    // A shortcut is no text, also not with the other Alt key.
    let alt = KeyboardModifiers {
        left_alt: true,
        ..PLAIN
    };
    type_key(&mut shell, Q, alt);
    assert_eq!(shell.flow.password_len(), 5);
}

#[test]
fn an_accent_is_never_lost_and_never_leaves_its_field() {
    use PhysicalKey::*;
    let start = || {
        let mut shell = entry_on(FRENCH);
        type_key(&mut shell, LeftBracket, PLAIN);
        assert!(shell.accent.is_some());
        assert_eq!(shell.flow.password_len(), 0);
        shell
    };
    // Shift alone is not the next key.
    let mut shell = start();
    type_key(&mut shell, LeftShift, SHIFT);
    type_key(&mut shell, Space, PLAIN);
    assert_eq!(shell.flow.password_to_show(), "^");
    // The sign comes before the letter that cannot carry it, or not at all.
    let mut shell = start();
    type_key(&mut shell, T, PLAIN);
    assert_eq!(shell.flow.password_to_show(), "^t");
    for _ in 2..MAX_PASSWORD_BYTES - 1 {
        type_key(&mut shell, T, PLAIN);
    }
    type_key(&mut shell, LeftBracket, PLAIN);
    type_key(&mut shell, T, PLAIN);
    assert_eq!(shell.flow.password_len(), MAX_PASSWORD_BYTES - 1);
    // Tab and a click finish it first.
    let mut shell = start();
    type_key(&mut shell, Tab, PLAIN);
    assert_eq!(shell.flow.password_to_show(), "^");
    assert_ne!(shell.focus, 0);
    let mut shell = start();
    shell.mouse((0, 0), true, true, 1280, 720, 1);
    assert_eq!(shell.flow.password_to_show(), "^");
    // Backspace takes only the accent.
    let mut shell = entry_on(FRENCH);
    for key in [T, LeftBracket, Backspace] {
        type_key(&mut shell, key, PLAIN);
    }
    assert!(shell.accent.is_none());
    assert_eq!(shell.flow.password_to_show(), "t");
    // It goes with the page.
    let mut shell = start();
    shell.lock();
    assert!(shell.accent.is_none());
}

#[test]
fn enter_sends_the_sign_of_a_waiting_accent_too() {
    let mut shell = entry_on(FRENCH);
    type_key(&mut shell, PhysicalKey::LeftBracket, PLAIN);
    type_key(&mut shell, PhysicalKey::Enter, PLAIN);
    // An empty password is not sent.
    assert_eq!(shell.broker.attempts, 1);
    assert!(shell.accent.is_none());
}

#[test]
fn an_accent_during_a_check_is_not_part_of_the_next_attempt() {
    let mut shell = entry_on(FRENCH);
    shell.broker.waits = true;
    type_key(&mut shell, PhysicalKey::T, PLAIN);
    type_key(&mut shell, PhysicalKey::Enter, PLAIN);
    let request = shell.auth_request().unwrap();
    type_key(&mut shell, PhysicalKey::LeftBracket, PLAIN);
    assert_eq!(shell.held_secret_bytes(), 0);
    shell.broker_reply(BrokerReply::denied(request, AuthFailure::Denied));
    type_key(&mut shell, PhysicalKey::E, PLAIN);
    assert_eq!(shell.flow.password_to_show(), "e");
}

#[test]
fn an_accent_in_a_search_never_chooses_a_result() {
    let mut shell = entry_on(FRENCH);
    shell.open(Page::Launcher);
    type_key(&mut shell, PhysicalKey::S, PLAIN);
    type_key(&mut shell, PhysicalKey::Tab, PLAIN);
    assert_ne!(shell.focus, 0);
    type_key(&mut shell, PhysicalKey::LeftBracket, PLAIN);
    type_key(&mut shell, PhysicalKey::Space, PLAIN);
    assert_eq!((shell.page(), shell.query()), (Page::Search, "s^"));
}

#[test]
fn an_accent_that_makes_a_new_password_too_long_is_not_cut_off() {
    let mut shell = entry_on(FRENCH);
    shell.open(Page::Password);
    shell.focus = 0;
    shell.secret.set(&"a".repeat(MAX_PASSWORD_BYTES));
    type_key(&mut shell, PhysicalKey::LeftBracket, PLAIN);
    type_key(&mut shell, PhysicalKey::T, PLAIN);
    // One more than a password can have, so the page refuses it.
    assert_eq!(shell.secret.len, MAX_PASSWORD_BYTES + 1);
}

#[test]
fn a_sign_that_was_not_typed_is_told_until_it_is_taken_back() {
    use PhysicalKey::*;
    let mut shell = entry_on(FRENCH);
    for key in [T, Digit2, T] {
        type_key(&mut shell, key, PLAIN);
    }
    assert_eq!(shell.flow.password_to_show(), "tt");
    assert_eq!(shell.notice(), UI.keyboard_not_ascii());
    type_key(&mut shell, Backspace, PLAIN);
    assert_eq!(shell.notice(), "");
    // The waiting accent of this key is outside ASCII too, so Enter and a click send nothing.
    let start = || {
        let mut shell = entry_on(GERMAN);
        type_key(&mut shell, T, PLAIN);
        type_key(&mut shell, Equal, PLAIN);
        assert!(shell.accent.is_some());
        shell
    };
    let mut shell = start();
    type_key(&mut shell, Enter, PLAIN);
    assert_eq!(shell.broker.attempts, 0);
    assert_eq!(shell.notice(), UI.keyboard_not_ascii());
    type_key(&mut shell, Enter, PLAIN);
    assert_eq!(shell.broker.attempts, 1);
    let mut shell = start();
    let button = shell.controls(1280, 720, 1)[1].unwrap().bounds;
    let at = (button.x as u32 + 4, button.y as u32 + 4);
    shell.mouse(at, true, true, 1280, 720, 1);
    shell.mouse(at, false, false, 1280, 720, 1);
    assert_eq!(shell.broker.attempts, 0);
    assert_eq!(shell.notice(), UI.keyboard_not_ascii());
}

#[test]
fn a_gap_during_a_wait_is_told_after_it() {
    let mut shell = locked_out(10_000);
    shell.setup.keys.chosen = Some(FRENCH);
    shell.advance_time(1);
    for key in [PhysicalKey::T, PhysicalKey::Digit2, PhysicalKey::T] {
        type_key(&mut shell, key, PLAIN);
    }
    assert_eq!(shell.flow.password_to_show(), "tt");
    assert!(shell.notice().starts_with(UI.retry_prefix()));
    shell.advance_time(10_000);
    assert_eq!(shell.notice(), UI.keyboard_not_ascii());
    // An answer about the settings does not take its place.
    shell.set_settings_notice("");
    assert_eq!(shell.notice(), UI.keyboard_not_ascii());
    type_key(&mut shell, PhysicalKey::Enter, PLAIN);
    assert_ne!(shell.notice(), UI.keyboard_not_ascii());
}

#[test]
fn a_choice_that_is_lost_without_an_answer_clears_what_was_typed_with_it() {
    for silent in [true, false] {
        let mut shell = entry();
        shell.connect_settings(31, 1, 100, 0);
        shell.setup.keys.chosen = Some(FRENCH);
        shell.setup.stage = setup::Stage::Saving;
        // The last try.
        shell.setup.failed = setup::TRIES - 1;
        shell.name_layout();
        assert_eq!(shell.lines()[2], "Keyboard: Français (AZERTY)");
        type_key(&mut shell, PhysicalKey::Q, PLAIN);
        assert_eq!(shell.flow.password_to_show(), "a");
        if silent {
            shell.settings_tick(100);
        } else {
            shell.settings_send_failed();
        }
        assert_eq!(shell.flow.password_to_show(), "", "{silent}");
        assert_eq!(shell.lines()[2], UI.keyboard_layout());
        assert_eq!(shell.notice(), UI.keyboard_cleared());
    }
}

#[test]
fn a_new_password_and_a_recovery_key_name_their_layout() {
    for (keyboard, name) in [
        (FRENCH, "Keyboard: Français (AZERTY)"),
        (GREEK, "Keyboard: English (US)"),
    ] {
        let mut shell = entry_on(keyboard);
        for page in [Page::Password, Page::RecoveryCopy] {
            shell.recovery = Recovery::Shown;
            shell.open(page);
            assert_eq!((shell.page(), shell.notice_line()), (page, name));
        }
        shell.open(Page::Password);
        // The board on the screen shows its own letters.
        shell.keyboard = Some(Layout::Abc);
        assert_eq!(shell.notice_line(), "");
        shell.keyboard = None;
        shell.notice.set(UI.password_mismatch());
        assert_eq!(shell.notice_line(), UI.password_mismatch());
    }
}

#[test]
fn a_chosen_password_is_asked_again_on_another_layout() {
    let mut shell = entry();
    shell.connect_settings(31, 1, 100, 0);
    shell.open(Page::Password);
    shell.secret.set("12345678");
    shell.confirm.set("12345678");
    shell.open(Page::Summary);
    assert_ne!(shell.held_secret_bytes(), 0);
    settings_answer(&mut shell, proto::COMMITTED, FRENCH);
    assert_eq!(
        (shell.page(), shell.held_secret_bytes()),
        (Page::Password, 0)
    );
    assert_eq!(shell.notice(), UI.keyboard_cleared());
}

#[test]
fn another_layout_clears_what_was_typed() {
    for (keyboard, left) in [(GERMAN, ""), (0, "a"), (GREEK, "a")] {
        let mut shell = entry();
        shell.connect_settings(31, 1, 100, 0);
        type_key(&mut shell, PhysicalKey::A, PLAIN);
        settings_answer(&mut shell, proto::COMMITTED, keyboard);
        assert_eq!(shell.flow.password_to_show(), left, "{keyboard}");
        let told = if left.is_empty() {
            UI.keyboard_cleared()
        } else {
            ""
        };
        assert_eq!(shell.notice(), told);
        type_key(&mut shell, PhysicalKey::B, PLAIN);
        assert_eq!(shell.notice(), told);
    }
    // Nothing was typed, so nothing is told.
    assert_eq!(entry_on(FRENCH).notice(), "");
}

#[test]
fn a_new_settings_service_makes_the_layout_unknown_again() {
    let mut shell = entry_on(FRENCH);
    type_key(&mut shell, PhysicalKey::A, PLAIN);
    shell.connect_settings(32, 2, 100, 0);
    assert_eq!(shell.flow.password_to_show(), "");
    assert_eq!(shell.lines()[2], UI.keyboard_layout());
}

#[test]
fn a_space_with_right_alt_still_held_is_not_lost() {
    let mut typed = 0;
    for number in 0..32 {
        let layout = ui_core::Layout::numbered(number);
        let space = layout.text(&mut None, PhysicalKey::Space, ALTGR, &mut [0; 6]) == Some(" ");
        let mut shell = entry_on(number);
        type_key(&mut shell, PhysicalKey::Space, ALTGR);
        let expected = if space && layout.latin { " " } else { "" };
        assert_eq!(shell.flow.password_to_show(), expected, "{number}");
        typed += usize::from(space && layout.latin);
    }
    assert_ne!(typed, 0);
}

#[test]
fn a_layout_without_latin_letters_searches_but_types_no_password() {
    let mut shell = entry_on(GREEK);
    type_key(&mut shell, PhysicalKey::A, PLAIN);
    assert_eq!(shell.flow.password_to_show(), "a");
    shell.open(Page::Launcher);
    type_key(&mut shell, PhysicalKey::A, SHIFT);
    assert_eq!((shell.page(), shell.query()), (Page::Search, "α"));
}

#[test]
fn a_recovery_key_is_typed_on_every_layout() {
    use PhysicalKey::*;
    for (keyboard, digits, z) in [(0, PLAIN, Z), (FRENCH, SHIFT, W), (GERMAN, PLAIN, Y)] {
        let mut shell = entry_on(keyboard);
        shell.page = Page::RecoveryCopy;
        shell.recovery = Recovery::Shown;
        shell.focus = 0;
        type_key(&mut shell, Digit7, digits);
        type_key(&mut shell, z, PLAIN);
        assert_eq!(shell.recovery_copy[0].as_str(), "7Z", "{keyboard}");
    }
}

#[test]
fn a_notice_at_the_bottom_can_be_read_in_full_at_every_text_size() {
    use crate::settings::Theme;
    use nieuw_os_graphics::probe;
    let wait = std::format!("{}65535", UI.sign_in_chip_wait());
    let long = [UI.accounts_unread(), UI.storage_unconfirmed(), &wait];
    let both = std::format!("{} {}", UI.app_stop_timeout(), UI.storage_unconfirmed());
    for (w, h, s) in [
        (800, 500, 1),
        (1280, 720, 1),
        (1600, 1000, 2),
        (2560, 1440, 2),
    ] {
        for percent in [100, 125, 150, 175, 200] {
            for (page, forgot) in [
                (Page::Settings, Forgot::No),
                (Page::Users, Forgot::No),
                (Page::Session, Forgot::No),
                (Page::Auth, Forgot::No),
                (Page::Auth, Forgot::Explained),
                (Page::Search, Forgot::No),
                (Page::ProfileName, Forgot::No),
                (Page::Password, Forgot::No),
                (Page::Summary, Forgot::No),
            ] {
                for theme in [Theme::Dark, Theme::Light, Theme::Contrast] {
                    for text in [UI.settings_defaulted(), UI.settings_not_saved()]
                        .into_iter()
                        .chain(long)
                        .chain((page == Page::Session).then_some(&*both))
                    {
                        let mut shell = Shell::new(true);
                        shell.settings.text_percent = percent;
                        shell.settings.set_theme(theme);
                        shell.open(page);
                        shell.forgot = forgot;
                        shell.notice.set(text);
                        let place = std::format!(
                            "{page:?} {forgot:?} {w}x{h}@{s} {percent} {theme:?} {text}"
                        );
                        let mut pixels = std::vec![0; (w * h) as usize];
                        let drawn = probe::record(|| {
                            let mut canvas =
                                Canvas::new(Rect::new(0, 0, w, h), &mut pixels).unwrap();
                            shell.render(&mut canvas, w, h, s, 0);
                        });
                        let at = shell.notice_bounds(shell.panel(w, h, s), s);
                        assert!(at.y + at.height as i32 <= h as i32, "{place}: {at:?}");
                        let size = if shell.says_above() {
                            Size::Body
                        } else {
                            Size::Small
                        };
                        let font = shell.font(size, Weight::Regular, s);
                        let lines: std::vec::Vec<_> =
                            settings::wrap(text, font, at.width).collect();
                        for line in &lines {
                            let seen = drawn
                                .iter()
                                .any(|t| t.text == *line && t.lost == 0 && t.contrast >= 450);
                            assert!(seen, "{place}: {line}");
                        }
                        // The space under the last letters may reach into the edge of a button.
                        let words = Rect::new(at.x, at.y, at.width, at.height - 4 * s);
                        let first = shell.controls(w, h, s)[0].unwrap().bounds.y;
                        for c in shell.controls(w, h, s).iter().flatten() {
                            let end = c.bounds.y + c.bounds.height as i32;
                            // Search has no line that it can give away: its results do.
                            let free = page == Page::Search && c.bounds.y > first;
                            assert!(
                                (free || !c.bounds.intersects(words)) && end <= h as i32,
                                "{place}: {}",
                                c.label
                            );
                        }
                    }
                }
            }
        }
    }
}

/// Presses the button for another layout and chooses `keyboard`.
fn ask_for(shell: &mut Shell<PendingBroker>, keyboard: u8) {
    let row = shell.keys_row();
    let controls = shell.controls(1280, 720, 1);
    assert_eq!(controls[row].unwrap().label, UI.keyboard_row());
    shell.focus = row;
    type_key(shell, PhysicalKey::Enter, PLAIN);
    assert_eq!(shell.page(), Page::Keyboard);
    assert_eq!(shell.notice_line(), UI.keyboard_start_only());
    shell.activate(keys::KEYS + keyboard);
}

#[test]
fn another_layout_on_the_sign_in_page_is_saved_only_after_the_sign_in() {
    let mut shell = entry_on(0);
    type_key(&mut shell, PhysicalKey::Q, PLAIN);
    ask_for(&mut shell, FRENCH);
    assert_eq!(shell.flow.password_len(), 0);
    // Going on keeps the choice for this start, and tells that the password is gone.
    shell.activate(16);
    assert_eq!(shell.page(), Page::Auth);
    assert_eq!(shell.lines()[2], "Keyboard: Français (AZERTY)");
    assert_eq!(shell.notice(), UI.keyboard_cleared());
    type_key(&mut shell, PhysicalKey::Q, PLAIN);
    assert_eq!(shell.flow.password_to_show(), "a");
    shell.settings_tick(1);
    shell.open(Page::Lock);
    shell.open(Page::Auth);
    assert_eq!(shell.key_layout(true).name, "Français (AZERTY)");
    assert!(shell.take_settings_request().is_none());
    // Somebody signed in.
    shell.save_keys();
    let request = shell.take_settings_request().unwrap();
    assert_eq!(request[6..8], proto::OP_KEYBOARD.to_le_bytes());
    // Without an answer nothing is stored, but the start goes on with the same keys.
    shell.setup.stage = setup::Stage::Saving;
    shell.lose_setup();
    assert!(shell.unsaved);
    assert_eq!(shell.key_layout(true).name, "Français (AZERTY)");
}

#[test]
fn only_going_on_keeps_a_layout_and_nothing_shows_the_session_behind_it() {
    let start = || {
        let mut shell = entry_on(GERMAN);
        shell.setup_preview = false;
        ask_for(&mut shell, FRENCH);
        assert!(shell.stops_here() && shell.signs_in() && !shell.shows_desktop());
        shell
    };
    let leave: [fn(&mut Shell<PendingBroker>); 6] = [
        |shell| type_key(shell, PhysicalKey::Escape, PLAIN),
        |shell| {
            shell.activate(17);
        },
        |shell| shell.lock(),
        |shell| shell.open(Page::Desktop),
        |shell| shell.open(Page::Session),
        |shell| shell.open(Page::Settings),
    ];
    for (at, leave) in leave.into_iter().enumerate() {
        let mut shell = start();
        leave(&mut shell);
        let page = if at == 2 { Page::Lock } else { Page::Auth };
        assert_eq!(shell.page(), page, "{at}");
        assert_eq!(shell.key_layout(true).name, "Deutsch (QWERTZ)");
        assert!(!shell.asks_keys() && shell.setup.keys.start.is_none());
        // The page is of the sign-in only.
        shell.open(Page::Keyboard);
        assert_eq!(shell.page(), Page::Users);
    }
    // A stop that is refused is told on the page, and an answer about the settings leaves it.
    let mut shell = start();
    shell.app_stop_refused();
    let told = String::from(shell.notice());
    shell.set_settings_notice("");
    assert_eq!((shell.page(), shell.notice()), (Page::Keyboard, &*told));
    assert_eq!(told, UI.app_stop_locked());
}

#[test]
fn a_layout_chosen_before_the_settings_are_read_saves_nothing_else() {
    let german = settings::Language::from_code("de").unwrap();
    let stored = proto::defaults().with_language(german);
    let mut shell = entry();
    shell.connect_settings(31, 1, 100, 0);
    ask_for(&mut shell, FRENCH);
    shell.activate(16);
    // Somebody signs in before the first answer.
    shell.save_keys();
    settings_answer_with(&mut shell, proto::COMMITTED, 0, stored);
    assert_eq!(shell.settings.region.language, german);
    let request = shell.take_settings_request().unwrap();
    assert_eq!(request[6..8], proto::OP_KEYBOARD.to_le_bytes());
    // The mark on an open page follows the answer, until the person chooses.
    for (chosen, name) in [(false, "Deutsch (QWERTZ)"), (true, "Français (AZERTY)")] {
        let mut shell = entry();
        shell.connect_settings(31, 1, 100, 0);
        shell.ask_keys();
        if chosen {
            shell.activate(keys::KEYS + FRENCH);
        }
        settings_answer(&mut shell, proto::COMMITTED, GERMAN);
        shell.activate(16);
        assert_eq!(shell.key_layout(true).name, name);
    }
}

#[test]
fn a_recovery_key_can_be_typed_on_another_layout() {
    let mut shell = recovery_start();
    shell.accounts_reply(Some(&[listed(9, "Anna")]));
    let choose = |shell: &mut FirstUse, layout: Option<u8>| {
        assert!(shell.enabled(KEY_KEYS));
        shell.focus = KEY_KEYS;
        type_first_use(shell, PhysicalKey::Enter);
        assert_eq!((shell.page(), shell.reset), (Page::Keyboard, Reset::Key));
        assert_eq!(shell.notice_line(), UI.keyboard_here_only());
        assert!(no_secret(shell) && shell.stops_here());
        if let Some(layout) = layout {
            shell.activate(keys::KEYS + layout);
            shell.activate(16);
        }
    };
    // Back, Escape and a lock keep the layout that was in use.
    let ways: [fn(&mut FirstUse); 3] = [
        |shell| {
            shell.activate(17);
        },
        |shell| type_first_use(shell, PhysicalKey::Escape),
        |shell| shell.lock(),
    ];
    for leave in ways {
        choose(&mut shell, None);
        shell.activate(keys::KEYS + FRENCH);
        leave(&mut shell);
        assert_eq!(
            (shell.page(), shell.reset),
            (Page::RecoveryCopy, Reset::Key)
        );
        assert_eq!(shell.key_layout(true).name, "English (US)");
    }
    // What was typed goes, and the page says so.
    type_first_use(&mut shell, PhysicalKey::A);
    choose(&mut shell, Some(FRENCH));
    assert_eq!(shell.page(), Page::RecoveryCopy);
    assert_eq!(shell.notice(), UI.keyboard_cleared());
    type_first_use(&mut shell, PhysicalKey::Q);
    assert_eq!(shell.recovery_copy[0].as_str(), "A");
    assert_eq!(shell.notice_line(), "Keyboard: Français (AZERTY)");
    // The new password too, and nothing is saved.
    (shell.reset, shell.reset_until) = (Reset::Checking, ENROL_MS);
    assert!(!shell.enabled(KEY_KEYS));
    shell.activate(ASK_KEYS);
    assert_eq!(shell.page(), Page::RecoveryCopy);
    assert!(shell.enrolment_reply(EnrolReply::KeyRight));
    type_first_use(&mut shell, PhysicalKey::Q);
    assert_eq!((shell.page(), shell.secret.as_str()), (Page::Password, "a"));
    assert_eq!(shell.setup.stage, setup::Stage::Off);
    assert!(shell.take_settings_request().is_none());
}

/// Somebody signed in with the German layout stored, and opened Settings.
fn settings_on_german() -> Shell<PendingBroker> {
    let (mut shell, request) = opening();
    assert!(shell.broker_reply(BrokerReply::opened(request)));
    assert!(shell.finish_unlock());
    shell.connect_settings(31, 1, 100, 0);
    settings_answer(&mut shell, proto::COMMITTED, GERMAN);
    shell.open(Page::Settings);
    shell
}
fn choose_in_settings(shell: &mut Shell<PendingBroker>, keyboard: u8) {
    shell.activate(SettingTarget::Keyboard.action());
    assert!(shell.page() == Page::Keyboard && shell.asked_by_settings());
    if !shell.chosen_keys(keys::KEYS + keyboard) {
        shell.activate(keys::KEYS + keyboard);
    }
    shell.activate(16);
    shell.activate(16);
    assert_eq!(shell.page(), Page::Settings);
}

#[test]
fn a_stored_choice_of_settings_replaces_that_of_the_sign_in_page() {
    // The save of the sign-in page failed: its choice counts, but is not stored.
    let mut shell = settings_on_german();
    shell.setup.keys.start = Some(FRENCH);
    shell.setup.keys.chosen = Some(FRENCH);
    // Back to the stored one, also when another setting is changed meanwhile.
    choose_in_settings(&mut shell, GERMAN);
    let request = shell.take_settings_request().expect("asked again");
    assert_eq!(shell.key_layout(true).name, "Français (AZERTY)");
    shell.activate_setting(SettingTarget::Theme.action());
    settings_reply_to(
        &mut shell,
        request,
        proto::COMMITTED,
        GERMAN,
        proto::defaults(),
    );
    assert_eq!(shell.key_layout(true).name, "Deutsch (QWERTZ)");
    assert!(shell.setup.keys.start.is_none());
}

#[test]
fn a_late_answer_leaves_a_newer_choice_of_the_sign_in_page() {
    let mut shell = settings_on_german();
    choose_in_settings(&mut shell, 0);
    let request = shell.take_settings_request().unwrap();
    shell.lock();
    shell.open(Page::Auth);
    ask_for(&mut shell, FRENCH);
    shell.activate(16);
    settings_reply_to(&mut shell, request, proto::COMMITTED, 0, proto::defaults());
    assert_eq!(shell.key_layout(true).name, "Français (AZERTY)");
    assert_eq!(shell.setup.keys.start, Some(FRENCH));
}

#[test]
fn a_page_that_opened_during_a_save_marks_what_was_stored() {
    let mut shell = settings_on_german();
    choose_in_settings(&mut shell, FRENCH);
    let request = shell.take_settings_request().unwrap();
    shell.activate(SettingTarget::Keyboard.action());
    assert!(shell.chosen_keys(keys::KEYS + GERMAN));
    settings_reply_to(
        &mut shell,
        request,
        proto::COMMITTED,
        FRENCH,
        proto::defaults(),
    );
    assert!(shell.chosen_keys(keys::KEYS + FRENCH));
}

#[test]
fn the_sign_in_page_waits_for_a_save_before_another_layout() {
    let mut shell = entry_on(GERMAN);
    shell.setup.stage = setup::Stage::Saving;
    shell.ask_keys();
    assert_eq!((shell.page(), shell.notice()), (Page::Auth, UI.fs_saving()));
}

#[test]
fn a_screen_reader_hears_the_proposal_before_the_layouts() {
    use crate::scene::{sem1, Scene};
    use ui_core::semantics::{Node, Role, States};

    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    scene.shell.setup_preview = true;
    scene.shell.open(Page::Keyboard);
    let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
    let count = scene.sem1_nodes(&mut nodes).unwrap();
    let nodes = &nodes[..count];
    let place = |test: &dyn Fn(&Node<'_>) -> bool| nodes.iter().position(test).unwrap();
    let said = place(&|n| n.role == Role::Status && n.label.starts_with(UI.keyboard_proposed()));
    let first = place(&|n| n.states.contains(States::FOCUSED));
    assert!(said < first && nodes[first].states.contains(States::SELECTED));
    // Reaching the first layout with the keyboard says it too.
    assert_eq!(nodes[first].described_by, Some(nodes[said].id));
}

#[test]
fn going_on_without_another_choice_stores_nothing() {
    // The settings were not read yet when the page opened.
    let mut shell = entry();
    shell.connect_settings(31, 1, 100, 0);
    let row = shell.keys_row();
    shell.focus = row;
    type_key(&mut shell, PhysicalKey::Enter, PLAIN);
    assert_eq!(shell.page(), Page::Keyboard);
    shell.activate(16);
    assert_eq!((shell.page(), shell.setup.keys.start), (Page::Auth, None));
    settings_answer(&mut shell, proto::COMMITTED, FRENCH);
    assert_eq!(shell.key_layout(true).name, "Français (AZERTY)");

    // A choice of Settings is still on its way.
    let mut shell = settings_on_german();
    choose_in_settings(&mut shell, FRENCH);
    let request = shell.take_settings_request().unwrap();
    shell.lock();
    shell.open(Page::Auth);
    shell.ask_keys();
    shell.activate(16);
    settings_reply_to(
        &mut shell,
        request,
        proto::COMMITTED,
        FRENCH,
        proto::defaults(),
    );
    assert_eq!(shell.key_layout(true).name, "Français (AZERTY)");
    assert_eq!(
        (shell.setup.keys.start, shell.setup.keys.chosen),
        (None, None)
    );
}

#[test]
fn a_double_click_on_back_does_not_stop_the_computer() {
    for (w, h) in [(800, 500), (800, 600), (1280, 720)] {
        let mut shell = entry_on(GERMAN);
        shell.ask_keys();
        shell.now_ms += 1000;
        let all = shell.controls(w, h, 1);
        let back = all.iter().flatten().find(|c| c.label == UI.editor_back());
        let b = back.unwrap().bounds;
        // Each place of the button, because another page lies under it after the first click.
        for x in (b.x as u32 + 4..b.x as u32 + b.width).step_by(16) {
            for press in [true, false, true, false] {
                let effect = shell.mouse((x, b.y as u32 + b.height / 2), press, press, w, h, 1);
                assert!(matches!(effect.command, Command::None), "{w}x{h} {x}");
            }
            assert_eq!(shell.page(), Page::Auth);
            shell.ask_keys();
            shell.now_ms += 1000;
        }
    }
}

#[test]
fn a_layout_of_a_newer_version_shows_as_the_first_one_and_is_kept() {
    let mut shell = entry_on(200);
    shell.ask_keys();
    assert!(shell.chosen_keys(keys::KEYS));
    assert_eq!(shell.keys_cells()[0], ("English (US)", keys::KEYS));
    shell.activate(16);
    assert_eq!((shell.page(), shell.setup.keys.start), (Page::Auth, None));
    let (mut shell, request) = opening();
    assert!(shell.broker_reply(BrokerReply::opened(request)));
    assert!(shell.finish_unlock());
    shell.connect_settings(31, 1, 100, 0);
    settings_answer(&mut shell, proto::COMMITTED, 200);
    shell.open(Page::Settings);
    shell.activate(SettingTarget::Keyboard.action());
    assert!(shell.chosen_keys(keys::KEYS));
}

#[test]
fn the_field_to_try_keys_draws_a_password_from_private_letters() {
    use nieuw_os_graphics::probe;
    let backing = std::vec![0; crate::scene::MAX_PIXELS];
    for (w, h, scale) in [(800, 500, 1), (1280, 720, 1), (1920, 1080, 2)] {
        for percent in [100, 125, 200] {
            let draw = |typed: &str| {
                let mut scene = crate::scene::Scene::new(w, h, scale, [1, 2]).unwrap();
                scene.shell.settings.text_percent = percent;
                scene.shell.setup_preview = true;
                scene.shell.open(Page::TryKeys);
                scene.shell.try_text(typed);
                let mut frame = std::vec![0; (w * h) as usize];
                let reads = probe::letter_reads(|| {
                    let all = Rect::new(0, 0, w, h);
                    scene.render(all, &mut frame, &backing).unwrap();
                });
                (reads, frame)
            };
            // A password that is longer than the field too.
            let (one, first) = draw("wWmM#@%& 0123");
            let (other, second) = draw("iIl1.,;: jtfr");
            assert!(!one.is_empty() && one == other, "{w} {percent}");
            assert!(first != second, "{w} {percent}: nothing was drawn");
            // A sign that no password holds still shows.
            assert!(draw("é").1 != draw("è").1, "{w} {percent}");
        }
    }
}

/// The board leaves no line above the fields, so the refusal stays below them.
#[test]
fn a_refusal_is_drawn_also_with_the_keyboard_on_the_screen() {
    use nieuw_os_graphics::probe;
    for (w, h, s) in [(800, 500, 1), (1280, 720, 1), (2560, 1440, 2)] {
        for percent in [100, 150, 200] {
            for page in [Page::ProfileName, Page::Password] {
                let mut shell = Shell::new(true);
                shell.settings.text_percent = percent;
                shell.open(page);
                shell.keyboard = Some(Layout::Abc);
                shell.notice.set(UI.password_mismatch());
                let mut pixels = std::vec![0; (w * h) as usize];
                let drawn = probe::record(|| {
                    let mut canvas = Canvas::new(Rect::new(0, 0, w, h), &mut pixels).unwrap();
                    shell.render(&mut canvas, w, h, s, 0);
                });
                let at = shell.notice_bounds(shell.panel(w, h, s), s);
                let font = shell.font(Size::Small, Weight::Regular, s);
                for line in settings::wrap(UI.password_mismatch(), font, at.width) {
                    assert!(
                        drawn
                            .iter()
                            .any(|t| t.text == line && t.lost == 0 && t.contrast >= 450),
                        "{page:?} {w}x{h}@{s} {percent}: {line}"
                    );
                }
            }
        }
    }
}
