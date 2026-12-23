use nieuw_os_window_session::consent::Consent;

#[test]
fn a_second_consent_after_the_right_was_given_is_never_refused() {
    let mut consent = Consent::default();
    assert!(consent.ask(1));
    assert!(!consent.ask(2));
    consent.answered(true);
    assert!(!consent.refused);
    // A new screen sends it again and the kernel gives the right only once.
    assert!(consent.ask(1));
    consent.answered(false);
    assert!(!consent.refused && consent.asked.is_none());
}

#[test]
fn a_refusal_without_a_right_reaches_the_screen_and_a_later_consent_can_succeed() {
    let mut consent = Consent::default();
    assert!(consent.ask(1));
    consent.answered(false);
    assert!(consent.refused);
    consent.refused = false;
    assert!(consent.ask(2));
    consent.answered(true);
    assert!(!consent.refused);
}

#[test]
fn each_screen_hears_once_that_the_installer_ended_without_a_right() {
    let mut consent = Consent::default();
    assert!(consent.untold(1));
    // The answer to a consent goes first.
    assert!(consent.ask(1) && !consent.untold(1));
    consent.answered(false);
    assert!(!consent.untold(1));
    consent.refused = false;
    assert!(consent.untold(1));
    consent.told(1);
    assert!(!consent.untold(1) && consent.untold(2));
    // From the right on, only the installer knows what is on the disk.
    assert!(consent.ask(1));
    consent.answered(true);
    assert!(!consent.untold(2));
}
