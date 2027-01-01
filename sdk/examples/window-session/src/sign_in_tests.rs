//! Init's side against a model of the kernel. The native trial repeats the lock between
//! init's look at the epoch and its call.
use super::*;
use crate::principal::{Refusal, ACTIVE};
use std::vec::Vec;

const AUTH: u64 = 40;

struct Kernel {
    /// The lock epoch of the kernel, which init can read too early.
    epoch: u64,
    named: u64,
    active: bool,
}
impl SessionCalls for Kernel {
    fn open(&mut self, _: u64) -> Result<u64, Refusal> {
        self.set_state(1, ACTIVE).map(|_| 1)
    }
    fn set_state(&mut self, _: u64, state: u64) -> Result<u64, Refusal> {
        if state == ACTIVE && self.named != self.epoch {
            return Err(Refusal::Revoked);
        }
        self.active = state == ACTIVE;
        Ok(0)
    }
    fn retire(&mut self, _: u64) -> Result<u64, Refusal> {
        self.active = false;
        Ok(0)
    }
    fn epoch(&mut self, epoch: u64) {
        self.named = epoch;
    }
}
fn init(epoch: u64) -> SignIn<Kernel> {
    let mut init = SignIn::new(Kernel {
        epoch,
        named: 0,
        active: false,
    });
    init.service(AUTH);
    init
}
fn open(epoch: u64) -> [u8; SIZE] {
    Message::Open { account: 7, epoch }.encode()
}
/// What the service and the screen hear in one turn.
fn heard(init: &mut SignIn<Kernel>) -> (Option<Message>, Vec<Vec<u8>>) {
    let (mut service, mut screen) = (None, Vec::new());
    init.send(
        |bytes| {
            service = Message::decode(bytes);
            true
        },
        |bytes| {
            screen.push(bytes.to_vec());
            true
        },
    );
    (service, screen)
}
fn opened(epoch: u64, bound: bool) -> Option<Message> {
    Some(Message::Opened { epoch, bound })
}
fn active(init: &SignIn<Kernel>) -> bool {
    init.principal.kernel().active
}

#[test]
fn a_sign_in_opens_the_session_and_a_lock_closes_it() {
    let mut init = init(3);
    assert!(!init.is_open() && init.account() == 0);
    init.message(AUTH, &open(3), 3);
    assert!(init.is_open() && init.account() == 7);
    let (service, screen) = heard(&mut init);
    assert_eq!(service, opened(3, true));
    assert_eq!(screen.len(), 1);
    assert_eq!(crate::app_exit::session_opened(&screen[0]), Some(3));
    assert!(active(&init));
    assert_eq!(heard(&mut init), (None, Vec::new()));

    init.message(AUTH, &Message::Lock { epoch: 3 }.encode(), 3);
    assert!(!init.is_open());
    assert!(!init.lock_turn(|| false));
    assert!(!active(&init) && !init.is_open());
    assert_eq!(heard(&mut init).1.len(), 0);
    assert!(init.lock_turn(|| true));
    assert_eq!(heard(&mut init).1, [SESSION_LOCKED.to_vec()]);
    init.screen_replaced();
    assert_eq!(heard(&mut init).1.len(), 0);
    // The same person goes on later; another one is a change.
    assert!(!init.is_open() && init.account() == 7);
}

#[test]
fn only_the_present_service_in_the_present_epoch_opens() {
    let mut init = init(3);
    // Another process, no process and a service that ended.
    init.message(AUTH + 1, &open(3), 3);
    init.message(0, &open(3), 3);
    assert_eq!(heard(&mut init), (None, Vec::new()));
    init.service(AUTH + 1);
    init.message(AUTH, &open(3), 3);
    assert_eq!(heard(&mut init), (None, Vec::new()));
    // The right process with an old epoch.
    init.message(AUTH + 1, &open(2), 3);
    assert_eq!(heard(&mut init), (opened(2, false), Vec::new()));
    // A lock between init's look at the epoch and its call: the kernel decides.
    init.message(AUTH + 1, &open(2), 2);
    assert_eq!(heard(&mut init), (opened(2, false), Vec::new()));
    assert!(!active(&init) && init.account() == 0);
}

#[test]
fn a_lock_that_is_under_way_refuses_a_sign_in() {
    let mut init = init(3);
    init.ask_lock();
    init.message(AUTH, &open(3), 3);
    assert_eq!(heard(&mut init).0, opened(3, false));
    assert!(!active(&init) && !init.is_open());
}

#[test]
fn a_request_from_before_a_lock_of_init_does_not_end_the_next_sign_in() {
    let mut init = init(4);
    // The service asked in epoch 3, when init locked by itself.
    init.ask_lock();
    assert!(init.lock_turn(|| true));
    init.message(AUTH, &Message::Lock { epoch: 3 }.encode(), 4);
    assert!(init.lock_turn(|| panic!("a second lock")));
    init.message(AUTH, &open(4), 4);
    assert_eq!(heard(&mut init).0, opened(4, true));
    assert!(init.is_open());
    // One of the present epoch locks.
    init.message(AUTH, &Message::Lock { epoch: 4 }.encode(), 4);
    assert!(!init.lock_turn(|| false));
    assert!(init.is_busy());
}

#[test]
fn the_same_person_with_an_old_epoch_is_refused_while_the_session_is_open() {
    let mut init = init(3);
    init.message(AUTH, &open(3), 3);
    init.message(AUTH, &open(2), 2);
    assert_eq!(heard(&mut init).0, opened(2, false));
}

#[test]
fn an_answer_never_reaches_the_next_service_and_a_new_screen_hears_of_the_session() {
    let mut init = init(3);
    init.message(AUTH, &open(3), 3);
    init.service(AUTH + 1);
    let (service, screen) = heard(&mut init);
    assert_eq!((service, screen.len()), (None, 1));
    init.screen_replaced();
    let (_, screen) = heard(&mut init);
    assert_eq!(crate::app_exit::session_opened(&screen[0]), Some(3));
}

#[test]
fn a_full_queue_keeps_the_message() {
    let mut init = init(3);
    init.message(AUTH, &open(3), 3);
    init.send(|_| false, |_| false);
    assert!(init.is_busy());
    let (service, screen) = heard(&mut init);
    assert_eq!((service, screen.len()), (opened(3, true), 1));
    assert!(!init.is_busy());
}

#[test]
fn other_bytes_are_no_message() {
    for message in [
        Message::Lock { epoch: 3 },
        Message::Open {
            account: 7,
            epoch: 3,
        },
        Message::Opened {
            epoch: 3,
            bound: true,
        },
    ] {
        let bytes = message.encode();
        assert_eq!(Message::decode(&bytes), Some(message));
        assert_eq!(Message::decode(&bytes[..SIZE - 1]), None);
    }
    for words in [
        [0, 0, 0],
        [1, 0, 3],
        [1, 7, 0],
        [2, 0, 0],
        [2, 1, 3],
        [3, 2, 3],
        [4, 0, 0],
    ] {
        let bytes: Vec<u8> = words.iter().flat_map(|w: &u64| w.to_le_bytes()).collect();
        assert_eq!(Message::decode(&bytes), None);
    }
}
