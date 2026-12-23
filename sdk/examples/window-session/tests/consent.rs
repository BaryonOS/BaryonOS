use nieuw_os_window_session::consent::Consent;

fn runs() -> bool {
    false
}
fn ended() -> bool {
    true
}

#[test]
fn a_second_consent_after_the_right_was_given_is_never_refused() {
    let mut consent = Consent::default();
    assert!(consent.ask(1, 1));
    assert!(!consent.ask(2, 1));
    consent.answered(true);
    assert!(!consent.refuse(1, ended));
    // A new screen sends it again and the kernel gives the right only once.
    assert!(consent.ask(1, 2));
    consent.answered(false);
    assert!(!consent.refuse(2, ended) && consent.asked.is_none());
}

#[test]
fn a_refusal_reaches_its_screen_once_and_a_later_consent_can_succeed() {
    let mut consent = Consent::default();
    assert!(consent.ask(1, 1) && !consent.refuse(1, runs));
    consent.answered(false);
    assert!(consent.refuse(1, runs));
    consent.heard(1);
    assert!(!consent.refuse(1, runs));
    assert!(consent.ask(2, 1));
    consent.answered(true);
    assert!(!consent.refuse(1, ended));
}

#[test]
fn a_new_screen_does_not_hear_the_refusal_of_an_older_one() {
    let mut consent = Consent::default();
    assert!(consent.ask(1, 1));
    consent.answered(false);
    assert!(!consent.refuse(2, runs));
    // That the installer ended does concern it, and only once.
    assert!(consent.refuse(2, ended));
    consent.heard(2);
    assert!(!consent.refuse(2, ended));
    // Its own consent is answered.
    assert!(consent.ask(1, 2));
    consent.answered(false);
    assert!(consent.refuse(2, runs));
}

#[test]
fn each_screen_hears_that_the_installer_ended_after_the_answer_to_its_consent() {
    let mut consent = Consent::default();
    assert!(consent.ask(1, 1) && !consent.refuse(1, ended));
    consent.answered(false);
    for _ in 0..2 {
        assert!(consent.refuse(1, ended));
        consent.heard(1);
    }
    assert!(!consent.refuse(1, ended) && consent.refuse(2, ended));
}

#[test]
fn the_request_of_a_new_screen_takes_the_place_of_an_older_one() {
    let mut consent = Consent::default();
    assert!(consent.ask(1, 1) && consent.ask(2, 2));
    assert_eq!(consent.asked, Some(2));
    consent.answered(false);
    assert!(consent.refuse(2, runs) && !consent.refuse(1, runs));
}

#[test]
fn a_denied_consent_is_refused_but_not_while_the_kernel_may_give_the_right() {
    let mut consent = Consent::default();
    assert!(consent.ask(1, 1));
    assert!(!consent.deny(1) && !consent.refuse(1, ended));
    consent.answered(false);
    consent.heard(1);
    assert!(consent.deny(1) && consent.refuse(1, runs));
    assert!(consent.ask(1, 1));
    consent.answered(true);
    assert!(consent.deny(1) && !consent.refuse(1, ended));
}
