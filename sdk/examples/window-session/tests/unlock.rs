//! The attempt that opens a session, and everything that must not.
use nieuw_os_window_session::unlock::{Event, Request, Step, Unlock};

const AUTH: u64 = 11;
const KEY: u64 = 12;
const ACCOUNT: u64 = 42;
const EPOCH: u64 = 7;

fn message(request: Request) -> Event {
    Event::Message {
        sender: AUTH,
        request,
    }
}

fn start(account: u64, epoch: u64) -> Event {
    message(Request::Start { account, epoch })
}

fn open(account: u64, epoch: u64) -> Event {
    message(Request::Open { account, epoch })
}

fn state(epoch: u64, read: bool) -> Event {
    Event::State { epoch, read }
}

/// A complete unlock: each event with the one step that it allows.
fn attempt(account: u64, epoch: u64, key: u64) -> [(Event, Step); 5] {
    [
        (start(account, epoch), Step::Start { epoch }),
        (Event::Started(Some(key)), Step::Read { account, epoch }),
        (state(epoch, true), Step::Send { epoch }),
        (open(account, epoch), Step::Connect { epoch }),
        (Event::Connected(true), Step::Open { account }),
    ]
}

/// A locked machine after the first `done` events of an unlock.
fn after(done: usize) -> Unlock {
    let (mut machine, first) = Unlock::new(AUTH);
    assert_eq!(first, Step::Lock);
    assert_eq!(machine.on(Event::Locked), Step::Tell);
    for (event, step) in &attempt(ACCOUNT, EPOCH, KEY)[..done] {
        assert_eq!(machine.on(*event), *step);
    }
    machine
}

/// Locked: only a whole new attempt opens the session.
fn assert_locks_and_recovers(machine: &mut Unlock) {
    // Until the LOCK succeeded, nothing starts and nothing is asked again.
    for (event, _) in attempt(ACCOUNT, EPOCH, KEY) {
        assert_eq!(machine.on(event), Step::Wait);
    }
    assert_eq!(machine.on(Event::Locked), Step::Tell);
    // What the ended attempt still sends opens nothing.
    for (event, _) in &attempt(ACCOUNT, EPOCH, KEY)[1..] {
        assert_eq!(machine.on(*event), Step::Wait);
    }
    for (event, step) in attempt(ACCOUNT + 1, EPOCH + 1, KEY + 1) {
        // Reports about the ended attempt can still arrive during the new one.
        assert_eq!(machine.on(Event::Ended(KEY)), Step::Wait);
        assert_eq!(machine.on(state(EPOCH, false)), Step::Wait);
        assert_eq!(machine.on(event), step);
    }
}

#[test]
fn a_new_sign_in_service_starts_with_a_lock() {
    let (mut machine, first) = Unlock::new(AUTH);
    assert_eq!(first, Step::Lock);
    assert_locks_and_recovers(&mut machine);
}

#[test]
fn a_lock_a_refusal_or_an_end_stops_every_step() {
    for done in 1..=5 {
        for event in [
            Event::Lock,
            message(Request::Lock),
            Event::Started(None),
            state(EPOCH, false),
            Event::Connected(false),
        ] {
            let mut machine = after(done);
            assert_eq!(machine.on(event), Step::Lock, "{done} {event:?}");
            assert_locks_and_recovers(&mut machine);
        }
    }
    // The Key Service has a PID from the second step on.
    for done in 2..=5 {
        let mut machine = after(done);
        assert_eq!(machine.on(Event::Ended(KEY)), Step::Lock);
        assert_locks_and_recovers(&mut machine);
    }
}

#[test]
fn a_request_out_of_turn_locks() {
    let events = attempt(ACCOUNT, EPOCH, KEY).map(|(event, _)| event);
    for done in 1..=5 {
        for (turn, event) in events.iter().enumerate().filter(|(turn, _)| *turn != done) {
            let mut machine = after(done);
            assert_eq!(machine.on(*event), Step::Lock, "{done} {turn}");
            assert_locks_and_recovers(&mut machine);
        }
    }
    // The report must name this account in this epoch.
    for report in [open(ACCOUNT + 1, EPOCH), open(ACCOUNT, EPOCH - 1)] {
        let mut machine = after(3);
        assert_eq!(machine.on(report), Step::Lock);
    }
}

#[test]
fn strangers_and_late_answers_change_nothing() {
    let strangers = [
        Request::Lock,
        Request::Start {
            account: ACCOUNT,
            epoch: EPOCH,
        },
    ]
    .into_iter()
    .chain([Request::Open {
        account: ACCOUNT,
        epoch: EPOCH,
    }])
    .map(|request| Event::Message {
        sender: AUTH + 9,
        request,
    })
    .chain([
        Event::Ended(KEY + 9),
        state(EPOCH - 1, true),
        state(EPOCH - 1, false),
    ]);
    for event in strangers {
        for done in 0..=5 {
            let mut machine = after(done);
            assert_eq!(machine.on(event), Step::Wait, "{done} {event:?}");
            for (event, step) in &attempt(ACCOUNT, EPOCH, KEY)[done..] {
                assert_eq!(machine.on(*event), *step);
            }
        }
    }
}

#[test]
fn an_ended_sign_in_service_is_not_heard_any_more() {
    for done in 0..=5 {
        let mut machine = after(done);
        let locks = machine.on(Event::Ended(AUTH));
        assert_eq!(locks, if done == 0 { Step::Wait } else { Step::Lock });
        if done > 0 {
            assert_eq!(machine.on(Event::Locked), Step::Tell);
        }
        // Its messages can still be in the queue.
        assert_eq!(machine.on(start(ACCOUNT, EPOCH + 1)), Step::Wait);
        assert_eq!(machine.on(message(Request::Lock)), Step::Wait);
    }
}

#[test]
fn a_lock_or_a_withdrawal_before_the_start_ends_that_attempt() {
    // Of the person or of AUTH: the request to start can already be in the queue.
    for lock in [Event::Lock, message(Request::Lock)] {
        let mut machine = after(0);
        assert_eq!(machine.on(lock), Step::Lock);
        assert_locks_and_recovers(&mut machine);
    }
}
