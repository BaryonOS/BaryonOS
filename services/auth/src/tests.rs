//! Host analogues of the native negatives N1-N8 in #564 c7552865463, U's
//! changes C1-C3 (#564 c7553262563) and the strict AUTH1 parse. Native
//! evidence on window-session is still required.
use super::*;

const HZ: u64 = 100;
const SURFACE: u32 = 7;
const GOOD: &[u8] = b"correct horse";
/// The lock epoch in which every sign-in here begins, and the one after a LOCK.
const EPOCH: u64 = 5;
const LATER: u64 = 6;

fn svc() -> Service {
    let mut s = Service::new(HZ, SURFACE, true);
    assert!(s.add_account(42, Name::new(b"primary").unwrap()));
    s
}

/// Sends from the bound surface and checks the receive buffer was wiped.
fn send(s: &mut Service, now: u64, mut msg: [u8; SIZE]) -> Step {
    let step = s.request(SURFACE, now, EPOCH, &mut msg);
    assert_eq!(msg, [0; SIZE], "receive buffer must be wiped on every path");
    step
}

fn decode(r: [u8; SIZE]) -> (i32, Snapshot, Vec<u8>) {
    let (_, _, status, snap, extra) = decode_reply(&r).expect("well-formed reply");
    (status, snap, extra.to_vec())
}

fn reply_of(step: Step) -> (i32, Snapshot, Vec<u8>) {
    match step {
        Step::Reply(r) => decode(r),
        _ => panic!("expected a reply"),
    }
}

fn verify_msg(id: u64, secret: &[u8]) -> [u8; SIZE] {
    wire::verify(id, 42, Method::Password, secret).unwrap()
}

/// What the TPM releases for GOOD.
fn unsealed() -> protector::Secret {
    protector::Secret::new([0x5e; 32])
}

/// VERIFY with `secret`; the stand-in verifier accepts only GOOD.
fn attempt(s: &mut Service, now: u64, secret: &[u8]) -> (i32, Snapshot, Vec<u8>) {
    attempt_for(s, now, 42, secret)
}

fn attempt_for(s: &mut Service, now: u64, account: u64, secret: &[u8]) -> (i32, Snapshot, Vec<u8>) {
    let msg = wire::verify(1, account, Method::Password, secret).unwrap();
    match send(s, now, msg) {
        Step::Verify {
            secret,
            verification,
            ..
        } => {
            let unsealed = (secret.as_bytes() == GOOD).then(unsealed);
            decode(
                s.verified(verification, now, unsealed.as_ref(), [9; TICKET])
                    .unwrap(),
            )
        }
        other => reply_of(other),
    }
}

fn activate(s: &mut Service, now: u64, ticket: [u8; TICKET]) -> Step {
    send(s, now, wire::request(ACTIVATE, 2, &ticket).unwrap())
}

/// ACTIVATE with the ticket of `attempt`: the unlock chain starts.
fn chain(s: &mut Service) -> Verification {
    match activate(s, 0, [9; TICKET]) {
        Step::Unlock(attempt) => attempt,
        _ => panic!("expected an unlock"),
    }
}

fn unlock(s: &mut Service, account: u64) {
    assert_eq!(attempt_for(s, 0, account, GOOD).0, GRANTED);
    assert_eq!(s.unlocked_account(), None);
    let running = chain(s);
    assert_eq!(s.unlocked_account(), None);
    assert_eq!(reply_of(s.unlocked(running, 0, true)).0, GRANTED);
    assert_eq!(s.state(), State::Unlocked);
    assert_eq!(s.unlocked_account(), Some(account));
}

fn list(s: &mut Service, start: u8) -> Vec<(u64, Vec<u8>)> {
    let (status, _, extra) = reply_of(send(
        s,
        0,
        wire::request(LIST, 6, &[start, 0, 0, 0, 0, 0, 0, 0]).unwrap(),
    ));
    assert_eq!(status, GRANTED);
    let count = usize::from(extra[1]);
    assert_eq!(extra.len(), 8 + count * ENTRY);
    (0..count)
        .map(|i| {
            let e = &extra[8 + i * ENTRY..8 + (i + 1) * ENTRY];
            let id = u64::from_le_bytes(e[..8].try_into().unwrap());
            (id, e[9..9 + usize::from(e[8])].to_vec())
        })
        .collect()
}

#[test]
fn strict_parse_rejects_noncanonical_messages() {
    let good = verify_msg(5, GOOD);
    assert!(matches!(
        parse(&good),
        Some(Request::Verify { account: 42, .. })
    ));
    let mut bad = Vec::new();
    for (at, value) in [
        (1, 2u8),
        (12, 1),
        (0, VERIFY | REPLY),
        (HEADER + 9, 1),
        (HEADER + 8, 3),
    ] {
        let mut m = good;
        m[at] = value;
        bad.push(m);
    }
    let mut padded = good;
    padded[SIZE - 1] = 1;
    bad.push(padded);
    let mut long = good;
    long[HEADER + 14] = GOOD.len() as u8 + 1; // secret_len disagrees with body_len
    bad.push(long);
    bad.push(wire::request(STATUS, 1, &[0]).unwrap());
    bad.push(wire::request(CANCEL, 1, &[0]).unwrap());
    bad.push(wire::request(ACTIVATE, 1, &[0; TICKET - 1]).unwrap());
    bad.push(wire::request(LOCK, 1, &[1, 0, 0, 0, 0, 0, 0, 1]).unwrap());
    bad.push(wire::request(LOCK, 1, &[4, 0, 0, 0, 0, 0, 0, 0]).unwrap());
    bad.push(wire::request(LIST, 1, &[0, 0, 0, 0, 0, 0, 0, 1]).unwrap());
    bad.push(wire::request(VERIFY, 1, &[0; 16]).unwrap()); // empty secret
    bad.push(wire::request(10, 1, &[]).unwrap());
    bad.push(wire::request(EXTEND, 1, &[0]).unwrap());
    let enrol = wire::enrol(1, b"Ada", GOOD).unwrap();
    assert!(matches!(
        parse(&enrol),
        Some(Request::Enrol { name: b"Ada", .. })
    ));
    for (at, value) in [(HEADER + 3, 1u8), (HEADER + 8, 0xff), (HEADER + 11, 8)] {
        let mut m = enrol;
        m[at] = value; // reserved byte, invalid UTF-8, secret_len mismatch
        bad.push(m);
    }
    for m in &bad {
        assert_eq!(parse(m), None);
    }
    assert!(wire::enrol(1, b"Ada", b"short").is_none());
    assert!(wire::enrol(1, &[b'a'; MAX_NAME + 1], GOOD).is_none());
    assert!(wire::verify(1, 1, Method::LocalPin, &[]).is_none());
    assert!(wire::verify(1, 1, Method::LocalPin, &[1; MAX_SECRET + 1]).is_none());
    assert!(parse(&wire::verify(1, 1, Method::LocalPin, &[1; MAX_SECRET]).unwrap()).is_some());
    assert!(parse(&wire::enrol(1, &[b'a'; MAX_NAME], &[1; MAX_SECRET]).unwrap()).is_some());
    assert_eq!(
        parse(&wire::request(LOCK, 1, &[2, 0, 0, 0, 0, 0, 0, 0]).unwrap()),
        Some(Request::Lock {
            reason: Reason::Idle
        })
    );
}

#[test]
fn n3_invalid_is_counted_and_wiped() {
    let mut s = svc();
    let mut m = verify_msg(3, GOOD);
    m[1] = 9;
    let (status, snap, _) = reply_of(send(&mut s, 0, m));
    assert_eq!((status, snap.failures), (INVALID, 1));
}

#[test]
fn n4_foreign_sender_is_dropped_without_reply() {
    let mut s = svc();
    let mut m = verify_msg(1, GOOD);
    assert!(matches!(
        s.request(SURFACE + 1, 0, EPOCH, &mut m),
        Step::Drop
    ));
    assert_eq!(m, [0; SIZE]);
    assert_eq!(s.snapshot(0).failures, 0);
    s.rebind(SURFACE + 1);
    assert!(matches!(send(&mut s, 0, verify_msg(1, GOOD)), Step::Drop));
}

#[test]
fn n1_wrong_secret_is_denied_without_ticket() {
    let mut s = svc();
    let (status, snap, extra) = attempt(&mut s, 0, b"wrong");
    assert_eq!(
        (status, snap.failures, s.state()),
        (DENIED, 1, State::Locked)
    );
    assert!(extra.is_empty());
    assert_eq!(reply_of(activate(&mut s, 0, [9; TICKET])).0, DENIED);
}

#[test]
fn n2_backoff_throttles_even_the_correct_secret_in_ms() {
    let mut s = svc();
    for _ in 0..4 {
        attempt(&mut s, 0, b"wrong");
    }
    let (status, snap, _) = attempt(&mut s, HZ, GOOD);
    assert_eq!((status, snap.retry_after_ms), (THROTTLED, 1000));
    assert_eq!(attempt(&mut s, 2 * HZ, GOOD).0, GRANTED);
    let schedule: Vec<u64> = (1..=14).map(delay_secs).collect();
    assert_eq!(
        schedule,
        [0, 0, 0, 2, 4, 8, 16, 32, 64, 128, 256, 300, 300, 300]
    );
}

#[test]
fn n2_exhausted_budget_is_terminal_and_locked() {
    let mut s = svc();
    let mut now = 0;
    for _ in 0..MAX_FAILURES {
        now += MAX_DELAY_SECS * HZ;
        attempt(&mut s, now, b"wrong");
    }
    assert_eq!(s.state(), State::Unavailable);
    now += MAX_DELAY_SECS * HZ;
    assert_eq!(attempt(&mut s, now, GOOD).0, UNAVAILABLE);
    assert_eq!(
        reply_of(send(&mut s, now, wire::request(STATUS, 1, &[]).unwrap())).0,
        UNAVAILABLE
    );
}

#[test]
fn one_request_in_flight() {
    let mut s = svc();
    assert!(matches!(
        send(&mut s, 0, verify_msg(1, GOOD)),
        Step::Verify { .. }
    ));
    assert_eq!(reply_of(send(&mut s, 0, verify_msg(2, GOOD))).0, BUSY);
    assert_eq!(s.state(), State::Verifying);
}

fn lock_msg() -> [u8; SIZE] {
    wire::request(LOCK, 4, &[1, 0, 0, 0, 0, 0, 0, 0]).unwrap()
}

fn cancel_msg() -> [u8; SIZE] {
    wire::request(CANCEL, 3, &[]).unwrap()
}

fn supplied(s: &mut Service, attempt: &Verification, now: u64) -> bool {
    matches!(s.unlock_secret(attempt, EPOCH, now), Supply::Secret(_))
}

/// Nothing of a sign-in is left, not even in the memory of the service.
fn assert_wiped(s: &mut Service) {
    assert_eq!(
        (s.ticket, *s.unsealed, s.expiry),
        ([0; TICKET], [0; 32], None)
    );
    let latest = Verification(s.verification);
    assert!(!supplied(s, &latest, 0));
    assert_eq!(s.unlocked_account(), None);
}

#[test]
fn lock_and_cancel_do_not_wait_for_the_verifier() {
    for message in [lock_msg(), cancel_msg()] {
        for (outcome, failures) in [(Some(unsealed()), 0), (None, 1)] {
            let mut s = svc();
            let verification = begin(&mut s, 42, GOOD);
            assert_eq!(reply_of(send(&mut s, 0, message)).0, GRANTED);
            assert_eq!(s.state(), State::Locked);
            // The late outcome opens nothing; a wrong guess still counts.
            assert!(s
                .verified(verification, 0, outcome.as_ref(), [9; TICKET])
                .is_none());
            assert_eq!(s.state(), State::Locked);
            assert_eq!(s.snapshot(0).failures, failures);
            assert_wiped(&mut s);
            assert_eq!(reply_of(activate(&mut s, 0, [9; TICKET])).0, DENIED);
        }
    }
}

#[test]
fn lock_and_cancel_end_a_running_unlock_through_lock() {
    for message in [lock_msg(), cancel_msg()] {
        let mut s = svc();
        attempt(&mut s, 0, GOOD);
        let running = chain(&mut s);
        // The chain may have opened a Key Service: never LOCKED without LOCK.
        assert!(matches!(send(&mut s, 0, message), Step::Lock));
        assert_eq!(s.state(), State::Locking);
        assert_wiped(&mut s);
        assert!(matches!(s.unlocked(running, 0, true), Step::Drop));
        assert_eq!(s.state(), State::Locking);
        assert_eq!(reply_of(send(&mut s, 0, lock_msg())).0, BUSY);
        let (status, snap, _) = decode(s.lock_done(0, true).unwrap());
        assert_eq!((status, snap.flags & KEYS_LIVE), (GRANTED, 0));
        assert_eq!(s.state(), State::Locked);
    }
}

#[test]
fn the_secret_lives_with_its_ticket_and_no_longer() {
    let end = TICKET_SECS * HZ;
    // No message has to come: the deadline alone ends the sign-in.
    let mut s = svc();
    attempt(&mut s, 0, GOOD);
    s.expire(end - 1);
    assert_eq!(s.state(), State::Authenticated);
    assert_eq!(*s.unsealed, *unsealed());
    let early = Verification(s.verification);
    assert!(!supplied(&mut s, &early, 0), "only for a running unlock");
    s.expire(end);
    assert_eq!(s.state(), State::Locked);
    assert_wiped(&mut s);

    // A running unlock gets it until the same deadline.
    for (now, given) in [(end - 1, true), (end, false)] {
        let mut s = svc();
        attempt(&mut s, 0, GOOD);
        let running = chain(&mut s);
        assert_eq!(supplied(&mut s, &running, now), given);
        match s.unlocked(running, now, given) {
            Step::Lock => assert!(!given),
            step => assert_eq!((reply_of(step).0, given), (GRANTED, true)),
        }
        assert_eq!((*s.unsealed, s.expiry), ([0; 32], None));
    }

    // Every other end of a sign-in wipes it at once.
    let ends: [fn(&mut Service); 5] = [
        |s| assert_eq!(reply_of(send(s, 0, lock_msg())).0, GRANTED),
        |s| assert_eq!(reply_of(send(s, 0, cancel_msg())).0, GRANTED),
        |s| assert_eq!(reply_of(activate(s, 0, [8; TICKET])).0, DENIED),
        |s| s.surface_exited(),
        |s| assert!(matches!(s.rebind(SURFACE + 1), Step::Drop)),
    ];
    for end in ends {
        let mut s = svc();
        attempt(&mut s, 0, GOOD);
        end(&mut s);
        assert_eq!(s.state(), State::Locked);
        assert_wiped(&mut s);
    }
}

#[test]
fn full_path_grants_once_and_resets_the_counter() {
    let mut s = svc();
    attempt(&mut s, 0, b"wrong");
    let (status, _, ticket) = attempt(&mut s, 0, GOOD);
    assert_eq!((status, ticket.as_slice()), (GRANTED, &[9u8; TICKET][..]));
    let running = chain(&mut s);
    let (status, snap, extra) = reply_of(s.unlocked(running, 0, true));
    assert_eq!(
        (status, snap.failures, &extra[..4]),
        (GRANTED, 0, &1u32.to_le_bytes()[..])
    );
    assert_eq!(snap.flags, TEST_SECRET | KEYS_LIVE);
    // A stray ACTIVATE never moves an unlocked session.
    assert_eq!(reply_of(activate(&mut s, 0, [9; TICKET])).0, DENIED);
    assert_eq!(s.state(), State::Unlocked);
    assert_eq!(s.unlocked_account(), Some(42));
}

#[test]
fn tickets_are_one_time_bound_and_expire() {
    let mut s = svc();
    attempt(&mut s, 0, GOOD);
    assert_eq!(reply_of(activate(&mut s, 0, [8; TICKET])).0, DENIED);
    assert_eq!(s.state(), State::Locked);
    assert_eq!(s.account, None);
    assert_eq!(reply_of(activate(&mut s, 0, [9; TICKET])).0, DENIED);

    attempt(&mut s, 0, GOOD);
    assert_eq!(
        reply_of(activate(&mut s, TICKET_SECS * HZ, [9; TICKET])).0,
        DENIED
    );
    assert_eq!(s.account, None);

    attempt(&mut s, 0, GOOD);
    assert_eq!(
        reply_of(send(&mut s, 0, wire::request(CANCEL, 3, &[]).unwrap())).0,
        GRANTED
    );
    assert_eq!(s.account, None);
    assert_eq!(reply_of(activate(&mut s, 0, [9; TICKET])).0, DENIED);
}

#[test]
fn n5_surface_exit_returns_to_locked() {
    let mut s = svc();
    attempt(&mut s, 0, GOOD);
    s.surface_exited();
    assert_eq!(s.state(), State::Locked);
    assert_eq!(reply_of(activate(&mut s, 0, [9; TICKET])).0, DENIED);

    let abandoned = begin(&mut s, 42, GOOD);
    s.surface_exited();
    assert!(
        s.verified(abandoned, 0, Some(&unsealed()), [9; TICKET])
            .is_none(),
        "abandoned verify grants nothing"
    );
    assert_eq!(s.state(), State::Locked);
}

fn begin(s: &mut Service, account: u64, secret: &[u8]) -> Verification {
    begin_at(s, 0, account, secret)
}

fn begin_at(s: &mut Service, now: u64, account: u64, secret: &[u8]) -> Verification {
    let msg = wire::verify(1, account, Method::Password, secret).unwrap();
    let Step::Verify {
        verification,
        account: requested,
        method,
        secret: forwarded,
    } = send(s, now, msg)
    else {
        panic!("expected verification");
    };
    assert_eq!(requested, account);
    assert_eq!(method, Method::Password);
    assert!(forwarded.as_bytes() == secret);
    assert_eq!(s.unlocked_account(), None);
    verification
}

#[test]
fn unknown_account_matches_wrong_secret_even_on_verifier_success() {
    let mut none = Service::new(HZ, SURFACE, true);
    none.set_store(Store::Read);
    // Unused entries contain zero, including every slot before first enrolment.
    for (mut missing, account) in [(none, 0), (svc(), 0), (svc(), 73)] {
        let mut wrong = svc();
        for _ in 0..4 {
            let token = begin(&mut missing, account, GOOD);
            let other = begin(&mut wrong, 42, b"wrong");
            let denied = missing
                .verified(token, 0, Some(&unsealed()), [9; TICKET])
                .unwrap();
            assert_eq!(denied, wrong.verified(other, 0, None, [9; TICKET]).unwrap());
            let (status, _, extra) = decode(denied);
            assert_eq!(status, DENIED);
            assert!(extra.is_empty());
            assert!(missing.expiry.is_none());
            assert_eq!(missing.state(), State::Locked);
            assert_eq!(missing.unlocked_account(), None);
        }
        let throttled = attempt_for(&mut missing, HZ, account, GOOD);
        assert_eq!(throttled, attempt(&mut wrong, HZ, b"wrong"));
        assert_eq!((throttled.0, throttled.1.retry_after_ms), (THROTTLED, 1000));
        assert_eq!(reply_of(activate(&mut missing, HZ, [9; TICKET])).0, DENIED);
    }
}

#[test]
fn unknown_account_cannot_gain_membership_during_verification() {
    let mut s = svc();
    let old = begin(&mut s, 42, GOOD);
    s.surface_exited();
    assert!(s.verified(old, 0, Some(&unsealed()), [8; TICKET]).is_none());
    let pending = begin(&mut s, 0, GOOD);
    assert!(s.add_account(0, Name::new(b"secondary").unwrap()));
    assert_eq!(s.state(), State::Verifying);
    assert_eq!(
        decode(
            s.verified(pending, 0, Some(&unsealed()), [9; TICKET])
                .unwrap()
        )
        .0,
        DENIED
    );
    assert!(s.expiry.is_none());
    assert_eq!(s.unlocked_account(), None);
    // AUTH1 allows an explicitly enrolled local account numbered zero.
    unlock(&mut s, 0);
}

#[test]
fn n5_abandoned_verification_cannot_complete_a_replacement_attempt() {
    let mut s = svc();
    assert!(s.add_account(73, Name::new(b"secondary").unwrap()));
    let old = begin(&mut s, 42, GOOD);
    s.rebind(SURFACE);
    assert!(s.verified(old, 0, Some(&unsealed()), [9; TICKET]).is_none());
    assert_eq!(s.state(), State::Locked);
    let current = begin(&mut s, 73, b"wrong");
    assert_eq!(
        decode(s.verified(current, 0, None, [0; TICKET]).unwrap()).0,
        DENIED
    );
    assert_eq!(s.state(), State::Locked);
    assert_eq!(s.unlocked_account(), None);

    let old = begin(&mut s, 42, b"wrong");
    s.surface_exited();
    assert!(s.verified(old, 0, None, [0; TICKET]).is_none());
    // The refusal of the TPM counts, although nobody waits for it.
    assert_eq!(s.snapshot(0).failures, 2);
    let current = begin(&mut s, 73, GOOD);
    assert_eq!(
        decode(
            s.verified(current, 0, Some(&unsealed()), [7; TICKET])
                .unwrap()
        )
        .0,
        GRANTED
    );
    assert_eq!(s.unlocked_account(), None);
    let Step::Unlock(running) = activate(&mut s, 0, [7; TICKET]) else {
        panic!("expected an unlock")
    };
    assert_eq!(s.unlocked_account(), None);
    let (result, _, body) = reply_of(s.unlocked(running, 0, true));
    assert_eq!(result, GRANTED);
    assert_eq!(body, 1u64.to_le_bytes());
    assert_eq!(s.unlocked_account(), Some(73));
}

#[test]
fn verification_numbers_never_wrap() {
    let mut s = svc();
    s.verification = u64::MAX;
    assert_eq!(
        reply_of(send(&mut s, 0, verify_msg(1, GOOD))).0,
        UNAVAILABLE
    );
    assert_eq!(s.state(), State::Unavailable);
    assert_eq!(s.unlocked_account(), None);
}

#[test]
fn n6_failed_unlock_step_stays_locked() {
    let mut s = svc();
    attempt(&mut s, 0, GOOD);
    let running = chain(&mut s);
    assert!(matches!(s.unlocked(running, 0, false), Step::Lock));
    assert_eq!(decode(s.lock_done(0, true).unwrap()).0, LOCKED);
    assert_eq!(s.state(), State::Locked);
    let again = Verification(s.verification);
    assert!(matches!(s.unlocked(again, 0, true), Step::Drop));
    assert_eq!(s.unlocked_account(), None);
}

#[test]
fn a_late_outcome_of_a_withdrawn_unlock_never_opens_the_next_one() {
    let mut s = svc();
    attempt(&mut s, 0, GOOD);
    let old = chain(&mut s);
    assert!(matches!(send(&mut s, 0, cancel_msg()), Step::Lock));
    assert!(s.lock_done(0, true).is_some());
    attempt(&mut s, 0, GOOD);
    let current = chain(&mut s);
    // Neither the secret of the new attempt nor its session for the old chain.
    assert!(!supplied(&mut s, &old, 0));
    assert!(matches!(s.unlocked(old, 0, true), Step::Drop));
    assert_eq!(s.state(), State::Unlocking);
    assert_eq!(s.unlocked_account(), None);
    // The key state of an attempt that a LOCK ended does not end this one either.
    assert!(matches!(
        s.unlock_secret(&current, EPOCH - 1, 0),
        Supply::Stale
    ));
    assert!(supplied(&mut s, &current, 0));
    assert_eq!(reply_of(s.unlocked(current, 0, true)).0, GRANTED);
}

#[test]
fn a_failed_unlock_ends_through_lock_with_and_without_the_secret() {
    for (had, erased, status, state) in [
        (true, true, LOCKED, State::Locked),
        (true, false, UNAVAILABLE, State::Unavailable),
        // Init may have started a Key Service that still waits for the secret.
        (false, true, LOCKED, State::Locked),
    ] {
        let mut s = svc();
        // A confirmed LOCK first: afterwards no keys are live.
        unlock(&mut s, 42);
        assert!(matches!(send(&mut s, 0, lock_msg()), Step::Lock));
        assert!(s.lock_done(0, true).is_some());
        attempt(&mut s, 0, GOOD);
        let running = chain(&mut s);
        assert!(!had || supplied(&mut s, &running, 0));
        assert!(matches!(s.unlocked(running, 0, false), Step::Lock));
        assert_eq!(s.state(), State::Locking);
        assert_eq!(s.snapshot(0).flags & KEYS_LIVE != 0, had);
        assert_wiped(&mut s);
        // The LOCK answers ACTIVATE, never with GRANTED.
        let (answer, snap, _) = decode(s.lock_done(0, erased).unwrap());
        assert_eq!((answer, s.state()), (status, state));
        assert_eq!(snap.flags & KEYS_LIVE == 0, erased);
    }
}

#[test]
fn a_lock_of_init_ends_every_state_and_answers_who_waits() {
    fn authenticated(s: &mut Service) {
        attempt(s, 0, GOOD);
    }
    type Prepare = fn(&mut Service);
    let states: [(Prepare, Option<i32>); 5] = [
        (|_| {}, None),
        (
            |s| {
                begin(s, 42, GOOD);
            },
            Some(LOCKED),
        ),
        (authenticated, None),
        (
            |s| {
                authenticated(s);
                chain(s);
            },
            Some(LOCKED),
        ),
        (|s| unlock(s, 42), None),
    ];
    for (prepare, answer) in states {
        let mut s = svc();
        prepare(&mut s);
        // The late notice of a LOCK before this sign-in, then the one that ends it.
        let before = s.state();
        if before != State::Locked {
            s.lock_started(EPOCH);
            assert_eq!(s.state(), before);
            assert!(s.lock_done(0, true).is_none());
        }
        s.lock_started(LATER);
        assert_eq!(s.state(), State::Locking);
        assert_wiped(&mut s);
        for message in [lock_msg(), verify_msg(1, GOOD)] {
            assert_eq!(reply_of(send(&mut s, 0, message)).0, BUSY);
        }
        let latest = || Verification(1);
        if before == State::Verifying {
            assert!(s
                .verified(latest(), 0, Some(&unsealed()), [9; TICKET])
                .is_none());
        }
        assert!(matches!(s.unlocked(latest(), 0, true), Step::Drop));
        assert_eq!(s.lock_done(0, true).map(|reply| decode(reply).0), answer);
        assert_eq!((s.state(), s.snapshot(0).failures), (State::Locked, 0));
        assert!(s.lock_done(0, true).is_none());
        unlock(&mut s, 42);
    }
    // A failed LOCK is final, and init cannot lead the service out of that.
    let mut s = svc();
    s.lock_started(LATER);
    assert!(s.lock_done(0, false).is_none());
    assert_eq!(s.state(), State::Unavailable);
    s.lock_started(LATER);
    assert_eq!(s.state(), State::Unavailable);
}

#[test]
fn a_withdrawn_check_blocks_the_next_one_until_its_outcome() {
    let guess = |s: &mut Service, now| reply_of(send(s, now, verify_msg(1, b"wrong"))).0;
    let mut s = svc();
    for failures in 1..=4 {
        let running = begin(&mut s, 42, b"wrong");
        // A new screen gets no second check either.
        s.rebind(SURFACE);
        assert_eq!(guess(&mut s, 0), BUSY);
        for message in [cancel_msg(), lock_msg()] {
            assert_eq!(reply_of(send(&mut s, 0, message)).0, GRANTED);
            assert_eq!((s.state(), guess(&mut s, 0)), (State::Locked, BUSY));
        }
        assert_eq!(s.snapshot(0).failures, failures - 1);
        assert!(s.verified(running, 0, None, [9; TICKET]).is_none());
        assert_eq!(s.snapshot(0).failures, failures);
    }
    assert_eq!(guess(&mut s, 0), THROTTLED);
    let later = delay_secs(4) * s.hz;
    begin_at(&mut s, later, 42, b"wrong");
}

#[test]
fn a_withdrawn_check_that_was_right_waits_like_a_wrong_one() {
    let after = |account, outcome: Option<protector::Secret>| {
        let mut s = svc();
        (0..3).for_each(|_| s.fail(0));
        let running = begin(&mut s, account, GOOD);
        assert_eq!(reply_of(send(&mut s, 0, cancel_msg())).0, GRANTED);
        assert!(s
            .verified(running, 0, outcome.as_ref(), [9; TICKET])
            .is_none());
        let (status, seen, _) = reply_of(send(&mut s, 0, verify_msg(1, GOOD)));
        (status, seen.retry_after_ms, seen.failures)
    };
    let wait = delay_secs(4) * 1000;
    assert_eq!(after(42, None), (THROTTLED, wait, 4));
    assert_eq!(after(42, Some(unsealed())), (THROTTLED, wait, 3));
    // An account that does not exist is a wrong guess.
    assert_eq!(after(1, Some(unsealed())), (THROTTLED, wait, 4));
}

#[test]
fn a_used_up_budget_is_final_in_every_state() {
    fn malformed(s: &mut Service) {
        for _ in 0..MAX_FAILURES {
            send(s, 0, [0xff; SIZE]);
        }
    }
    // While the verifier runs: every request gets the reason, not BUSY.
    let mut s = svc();
    begin(&mut s, 42, GOOD);
    malformed(&mut s);
    assert_eq!(s.state(), State::Unavailable);
    for message in [lock_msg(), cancel_msg(), verify_msg(1, GOOD)] {
        assert_eq!(reply_of(send(&mut s, 0, message)).0, UNAVAILABLE);
    }
    // While the unlock runs: a failure ends through LOCK, with the same reason.
    let mut s = svc();
    attempt(&mut s, 0, GOOD);
    let running = chain(&mut s);
    malformed(&mut s);
    assert_eq!(s.state(), State::Unlocking);
    assert!(matches!(s.unlocked(running, 0, false), Step::Lock));
    assert_eq!(decode(s.lock_done(0, true).unwrap()).0, UNAVAILABLE);
    assert_eq!(s.state(), State::Unavailable);
}

#[test]
fn lock_clears_keys_live_only_when_confirmed() {
    let mut s = svc();
    unlock(&mut s, 42);
    let lock = || wire::request(LOCK, 4, &[1, 0, 0, 0, 0, 0, 0, 0]).unwrap();
    assert!(matches!(send(&mut s, 0, lock()), Step::Lock));
    assert_eq!(s.unlocked_account(), None);
    let (status, snap, _) = decode(s.lock_done(0, true).unwrap());
    assert_eq!(
        (status, snap.flags, s.state()),
        (GRANTED, TEST_SECRET, State::Locked)
    );

    unlock(&mut s, 42);
    assert!(matches!(send(&mut s, 0, lock()), Step::Lock));
    assert_eq!(s.unlocked_account(), None);
    let (status, snap, _) = decode(s.lock_done(0, false).unwrap());
    assert_eq!((status, snap.flags & KEYS_LIVE), (UNAVAILABLE, KEYS_LIVE));
    assert_eq!(s.state(), State::Unavailable);
}

#[test]
fn n7_test_flag_is_on_every_reply() {
    let mut s = svc();
    let mut empty = verify_msg(2, GOOD);
    empty[HEADER + 14] = 0;
    let replies = [
        reply_of(send(&mut s, 0, wire::request(STATUS, 1, &[]).unwrap())),
        reply_of(send(&mut s, 0, empty)),
        attempt(&mut s, 0, b"wrong"),
        attempt(&mut s, 0, GOOD),
    ];
    for (_, snap, _) in replies {
        assert_eq!(snap.flags & TEST_SECRET, TEST_SECRET);
    }
    assert_eq!(
        Service::new(HZ, SURFACE, false).snapshot(0).flags & TEST_SECRET,
        0
    );
}

fn empty() -> Service {
    let mut s = Service::new(HZ, SURFACE, false);
    s.set_store(Store::Read);
    s
}
fn enrol_msg() -> [u8; SIZE] {
    wire::enrol(5, b"Ada", GOOD).unwrap()
}
fn confirm_msg(copy: &[u8]) -> [u8; SIZE] {
    wire::confirm(8, copy).unwrap()
}
/// First use up to the key on the screen; returns its text.
fn offer(s: &mut Service, now: u64) -> Vec<u8> {
    assert!(matches!(send(s, now, enrol_msg()), Step::Draw));
    let (status, _, text) = decode(
        s.offered(now, Ok(RecoveryKey::from_bytes([0xA7; 16])))
            .unwrap(),
    );
    assert_eq!((status, text.len()), (GRANTED, 39));
    assert!(s.offers());
    text
}
fn copied(s: &mut Service) {
    let text = offer(s, 0);
    assert!(matches!(send(s, 0, confirm_msg(&text)), Step::Enrol { .. }));
}

#[test]
fn a_trial_start_ends_first_use_at_once() {
    let mut s = empty();
    assert!(
        s.offered(0, Err(Some(Cause::TrialStart))).is_none(),
        "nobody asked"
    );
    assert!(matches!(send(&mut s, 0, enrol_msg()), Step::Draw));
    assert!(s.draft.is_some());
    let mut waiting = s.offered(0, Err(Some(Cause::TrialStart))).unwrap();
    assert!(s.draft.is_none(), "the password is gone");
    assert!(s.pending.is_none());
    // The reply waits for a full queue while a lock comes.
    assert_eq!(reply_of(send(&mut s, 0, lock_msg())).0, GRANTED);
    s.recheck(0, &mut waiting);
    let (status, snap, extra) = decode(waiting);
    assert_eq!((status, snap.failures), (UNAVAILABLE, 0));
    assert_eq!(extra, [1]);
}

#[test]
fn first_use_time_only_extends_on_a_current_explicit_request() {
    let mut s = empty();
    let text = offer(&mut s, 0);
    let add = |id, enrol: u64| wire::request(EXTEND, id, &enrol.to_le_bytes()).unwrap();
    let mut end = OFFER_SECS * HZ;
    let warning = end - 60 * HZ;
    assert_eq!(reply_of(send(&mut s, warning - 1, add(10, 5))).0, INVALID);
    assert_eq!(reply_of(send(&mut s, warning, add(11, 6))).0, LOCKED);
    assert_eq!(reply_of(send(&mut s, warning, confirm_msg(b""))).0, INVALID);
    assert_eq!(s.draft.as_ref().unwrap().until, end);
    for count in 1u8..=10 {
        let now = end - 60 * HZ;
        let msg = add(11 + u64::from(count), 5);
        let (status, snap, extra) = reply_of(send(&mut s, now, msg));
        assert_eq!((status, snap.failures), (GRANTED, 0));
        assert_eq!(extra[0], count);
        let until = u64::from_le_bytes(extra[1..].try_into().unwrap());
        assert_eq!(until, end + OFFER_SECS * HZ);
        assert_eq!(reply_of(send(&mut s, now, msg)).0, INVALID);
        s.expire(end);
        assert!(s.offers());
        end += OFFER_SECS * HZ;
        assert_eq!(s.draft.as_ref().unwrap().until, end);
    }
    assert_eq!(reply_of(send(&mut s, end - 1, add(22, 5))).0, INVALID);
    assert_eq!(reply_of(send(&mut s, end, add(23, 5))).0, LOCKED);
    assert!(!s.offers());
    assert_eq!(reply_of(send(&mut s, end, confirm_msg(&text))).0, LOCKED);
}

#[test]
fn a_late_extension_cannot_survive_a_lock_or_reach_another_offer() {
    let now = OFFER_SECS * HZ - 1;
    let msg = wire::request(EXTEND, 9, &5u64.to_le_bytes()).unwrap();
    for len in [0, 7, 9] {
        assert!(parse(&wire::request(EXTEND, 9, &[0; 9][..len]).unwrap()).is_none());
    }
    let mut s = empty();
    offer(&mut s, 0);
    let mut copy = msg;
    assert!(matches!(
        s.request(SURFACE + 1, now, EPOCH, &mut copy),
        Step::Drop
    ));
    let mut copy = msg;
    assert_eq!(
        reply_of(s.request(SURFACE, now, LATER, &mut copy)).0,
        LOCKED
    );
    let Step::Reply(mut waiting) = send(&mut s, now, msg) else {
        panic!()
    };
    assert_eq!(decode(waiting).0, GRANTED);
    let later = now + OFFER_SECS * HZ;
    assert_eq!(reply_of(send(&mut s, later, msg)).0, INVALID);
    assert_eq!(reply_of(send(&mut s, later, lock_msg())).0, GRANTED);
    s.recheck(later, &mut waiting);
    assert_eq!(decode(waiting).0, LOCKED);
    assert!(decode(waiting).2.is_empty());
    assert_eq!(reply_of(send(&mut s, later, msg)).0, LOCKED);
}

#[test]
fn first_use_has_two_exchanges_and_nothing_partial() {
    let mut s = empty();
    // No random device: nothing waits.
    assert!(matches!(send(&mut s, 0, enrol_msg()), Step::Draw));
    assert_eq!(decode(s.offered(0, Err(None)).unwrap()).0, UNAVAILABLE);
    assert!(!s.offers());
    assert_eq!(reply_of(send(&mut s, 0, confirm_msg(b""))).0, LOCKED);

    let text = offer(&mut s, 0);
    // A typing error names its group, counts as no failure and ends nothing.
    for group in 0..8 {
        let mut typed = text.clone();
        typed[group * 5] = if typed[group * 5] == b'0' { b'1' } else { b'0' };
        for copy in [&typed[..], &text[..group * 5]] {
            let (status, snap, extra) = reply_of(send(&mut s, 0, confirm_msg(copy)));
            assert_eq!((status, snap.failures), (INVALID, 0));
            assert_eq!(extra, [group as u8 + 1]);
        }
    }
    let loose = String::from_utf8(text.clone()).unwrap().to_lowercase();
    let loose = loose.replace('-', " ");
    match send(&mut s, 0, confirm_msg(loose.as_bytes())) {
        Step::Enrol { name, secret, key } => {
            assert_eq!((name.as_bytes(), secret.as_bytes()), (&b"Ada"[..], GOOD));
            assert_eq!(key.encode()[..], text[..]);
        }
        _ => panic!("expected enrol"),
    }
    assert!(!s.offers() && !s.stopped());
    for message in [enrol_msg(), confirm_msg(&text), verify_msg(1, GOOD)] {
        assert_eq!(reply_of(send(&mut s, 0, message)).0, BUSY);
    }
    assert_eq!(decode(s.enrolled(0, Err(None)).unwrap()).0, UNAVAILABLE);
    assert!(list(&mut s, 0).is_empty());

    copied(&mut s);
    let (status, _, extra) = decode(s.enrolled(0, Ok(11)).unwrap());
    assert_eq!((status, &extra[..]), (GRANTED, &11u64.to_le_bytes()[..]));
    assert!(s.enrolled(0, Ok(12)).is_none(), "one outcome per request");
    assert_eq!(list(&mut s, 0), [(11, b"Ada".to_vec())]);

    // The store has room for one account, also in an open session.
    assert_eq!(reply_of(send(&mut s, 0, enrol_msg())).0, INVALID);
    unlock(&mut s, 11);
    assert_eq!(reply_of(send(&mut s, 0, enrol_msg())).0, INVALID);
}

#[test]
fn everything_that_ends_first_use_erases_it() {
    let ended = |s: &mut Service, now, text: &[u8]| {
        assert!(s.draft.is_none());
        assert_eq!(reply_of(send(s, now, confirm_msg(text))).0, LOCKED);
        assert_eq!((s.state(), s.snapshot(now).failures), (State::Locked, 0));
    };
    for message in [lock_msg(), cancel_msg()] {
        let mut s = empty();
        let text = offer(&mut s, 0);
        assert_eq!(reply_of(send(&mut s, 0, message)).0, GRANTED);
        ended(&mut s, 0, &text);
    }
    let mut s = empty();
    let text = offer(&mut s, 0);
    s.rebind(SURFACE);
    ended(&mut s, 0, &text);
    let text = offer(&mut s, 0);
    // The notice of a lock that came before this first use changes nothing.
    s.lock_started(EPOCH);
    assert!(s.offers());
    s.lock_started(LATER);
    assert!(s.lock_done(0, true).is_none());
    ended(&mut s, 0, &text);
    let text = offer(&mut s, 7);
    let end = 7 + OFFER_SECS * HZ;
    s.expire(end - 1);
    assert!(s.offers());
    s.expire(end);
    ended(&mut s, end, &text);
}

#[test]
fn a_lock_of_the_screen_never_replaces_a_lock_of_init_that_runs() {
    let mut s = empty();
    assert!(matches!(send(&mut s, 0, enrol_msg()), Step::Draw));
    s.lock_started(LATER);
    assert_eq!(reply_of(send(&mut s, 0, lock_msg())).0, BUSY);
    s.lock_done(0, false);
    assert_eq!(s.state(), State::Unavailable, "the keys may still be there");
}

#[test]
fn a_lock_during_an_enrolment_is_answered_when_that_has_ended() {
    // By the screen: the answer is for the lock.
    for message in [lock_msg(), cancel_msg()] {
        for account in [Err(None), Ok(11)] {
            let mut s = empty();
            copied(&mut s);
            assert!(matches!(send(&mut s, 0, message), Step::Drop));
            assert!(s.stopped() && s.lock_done(0, true).is_none());
            assert_eq!(reply_of(send(&mut s, 0, lock_msg())).0, BUSY);
            let (status, _, extra) = decode(s.enrolled(0, account).unwrap());
            assert_eq!((status, extra.len()), (GRANTED, 0));
            assert_eq!(s.state(), State::Locked);
            // A write that was already sent counts.
            assert_eq!(list(&mut s, 0).len(), account.iter().count());
        }
    }
    // By init: the enrolment gets its own answer.
    for (account, status) in [(Err(Some(Cause::TpmSilent)), LOCKED), (Ok(11), GRANTED)] {
        let mut s = empty();
        copied(&mut s);
        s.lock_started(LATER);
        assert!(s.stopped() && s.lock_done(0, true).is_none());
        assert_eq!(decode(s.enrolled(0, account).unwrap()).0, status);
        assert_eq!(s.state(), State::Locked);
    }
    // By another screen: nobody is left to answer.
    let mut s = empty();
    copied(&mut s);
    s.rebind(SURFACE);
    assert!(s.stopped() && s.enrolled(0, Err(None)).is_none());
    assert_eq!(s.state(), State::Locked);
    copied(&mut s);
}

#[test]
fn an_unread_store_is_never_an_empty_one() {
    let list = || wire::request(LIST, 6, &[0; 8]).unwrap();
    for (store, enrol, listed) in [
        (Store::Reading, BUSY, BUSY),
        (Store::Unreadable(Cause::Disk), UNAVAILABLE, UNAVAILABLE),
    ] {
        let mut s = empty();
        s.set_store(store);
        for (message, expected) in [(enrol_msg(), enrol), (list(), listed)] {
            let (status, _, extra) = reply_of(send(&mut s, 0, message));
            assert_eq!(status, expected);
            assert_eq!(!extra.is_empty(), store == Store::Unreadable(Cause::Disk));
        }
        assert_eq!(s.snapshot(0).failures, 0);
    }
    let mut s = empty();
    s.set_store(Store::Reading);
    assert_eq!(reply_of(send(&mut s, 0, verify_msg(1, GOOD))).0, BUSY);
}

#[test]
fn a_check_and_an_enrolment_never_overlap() {
    let mut s = empty();
    let text = offer(&mut s, 0);
    let running = begin(&mut s, 42, GOOD);
    assert_eq!(reply_of(send(&mut s, 0, confirm_msg(&text))).0, BUSY);
    assert!(s.verified(running, 0, None, [9; TICKET]).is_some());
    let running = begin(&mut s, 42, GOOD);
    // The withdrawal also ends the first use.
    assert_eq!(reply_of(send(&mut s, 0, cancel_msg())).0, GRANTED);
    assert_eq!(reply_of(send(&mut s, 0, enrol_msg())).0, BUSY);
    assert!(s.verified(running, 0, None, [9; TICKET]).is_none());
    copied(&mut s);
}

#[test]
fn without_keys_no_reply_says_that_keys_live() {
    let mut s = svc().without_keys();
    let live = |s: &Service| s.snapshot(0).flags & KEYS_LIVE != 0;
    assert!(!live(&s));
    assert_eq!(attempt(&mut s, 0, GOOD).0, GRANTED);
    let running = chain(&mut s);
    assert_eq!(s.unlocking(), Some((42, EPOCH)));
    assert!(matches!(
        s.unlock_secret(&running, EPOCH, 0),
        Supply::Refused
    ));
    assert_eq!(reply_of(s.unlocked(running, 0, true)).0, GRANTED);
    assert!(!live(&s) && s.unlocking().is_none());
}

#[test]
fn a_recovery_key_in_verify_has_exactly_its_symbols() {
    for length in [1, 31, 32, 33, 39] {
        let message = wire::verify(1, 42, Method::Recovery, &vec![b'A'; length]).unwrap();
        assert_eq!(parse(&message).is_some(), length == RECOVERY_SECRET);
    }
    for copy in 0..=MAX_COPY {
        let mut message = confirm_msg(&vec![b'A'; copy]);
        assert!(parse(&message).is_some());
        message[HEADER] ^= 1;
        assert!(parse(&message).is_none());
    }
    assert!(wire::confirm(1, &[b'A'; MAX_COPY + 1]).is_none());
    assert!(parse(&wire::request(CONFIRM, 1, &[]).unwrap()).is_none());
}

#[test]
fn c3_list_is_paged_bounded_and_readable_while_locked() {
    let mut s = Service::new(HZ, SURFACE, true);
    for i in 0..MAX_ACCOUNTS as u64 {
        assert!(s.add_account(i, Name::new(format!("user{i}").as_bytes()).unwrap()));
    }
    assert!(!s.add_account(99, Name::new(b"extra").unwrap()));
    assert_eq!(s.state(), State::Locked);
    let first = list(&mut s, 0);
    let second = list(&mut s, LIST_PAGE as u8);
    assert_eq!(
        (first.len(), second.len()),
        (LIST_PAGE, MAX_ACCOUNTS - LIST_PAGE)
    );
    assert_eq!(second[0], (LIST_PAGE as u64, b"user5".to_vec()));
    assert!(list(&mut s, 200).is_empty());
    unlock(&mut s, 0);
    let (status, _, _) = reply_of(send(&mut s, 0, wire::enrol(5, b"x", GOOD).unwrap()));
    assert_eq!(status, INVALID, "registry full");
}

#[test]
fn the_screen_hears_of_an_update_until_somebody_signed_in() {
    let mut s = svc().in_update_trial(true);
    let told = |s: &Service| s.snapshot(0).flags & UPDATE_TRIAL != 0;
    assert!(told(&s));
    assert_eq!(attempt(&mut s, 0, b"wrong").0, DENIED);
    assert!(told(&s));
    s.retry_at = 0;
    unlock(&mut s, 42);
    assert!(!told(&s));
}

#[test]
fn every_reply_of_the_recovery_copy_says_so_and_none_says_it_otherwise() {
    for recovery_copy in [false, true] {
        let mut s = svc()
            .in_recovery_copy(recovery_copy)
            .on_older_chip(!recovery_copy);
        let told = |s: &Service| match s.snapshot(0).flags & (RECOVERY_COPY | OLDER_CHIP) {
            RECOVERY_COPY => true,
            OLDER_CHIP => false,
            _ => panic!("one of the two"),
        };
        assert_eq!(told(&s), recovery_copy);
        assert_eq!(attempt(&mut s, 0, b"wrong").0, DENIED);
        assert_eq!(told(&s), recovery_copy);
    }
}

const KEY: &[u8] = &[b'A'; RECOVERY_SECRET];
const NEW: &[u8] = b"battery staple";

/// A recovery start of a computer with account 42.
fn recovery() -> Service {
    let mut s = Service::new(HZ, SURFACE, false).for_recovery();
    assert!(s.add_account(42, Name::new(b"primary").unwrap()));
    s.set_store(Store::Read);
    s
}
/// VERIFY with a recovery key; `opens` is what the records say.
fn with_key(s: &mut Service, now: u64, account: u64, opens: bool) -> (i32, Snapshot, Vec<u8>) {
    let msg = wire::verify(1, account, Method::Recovery, KEY).unwrap();
    match send(s, now, msg) {
        Step::Verify {
            verification,
            method: Method::Recovery,
            ..
        } => {
            let u = opens.then(unsealed);
            decode(
                s.verified(verification, now, u.as_ref(), [9; TICKET])
                    .unwrap(),
            )
        }
        other => reply_of(other),
    }
}
fn renew(s: &mut Service, now: u64, ticket: u8) -> Step {
    send(s, now, wire::renew(10, &[ticket; TICKET], NEW).unwrap())
}
/// A renewal that runs.
fn renewing(s: &mut Service) {
    assert_eq!(with_key(s, 0, 42, true).0, GRANTED);
    let Step::Renew { account, secret } = renew(s, 1, 9) else {
        panic!("expected a renewal");
    };
    assert_eq!((account, secret.as_bytes()), (42, NEW));
    assert_eq!(s.renewal_secret().unwrap()[..], unsealed()[..]);
}

#[test]
fn renew_has_one_canonical_form() {
    for length in [MIN_ENROL_SECRET, MAX_SECRET] {
        let mut msg = wire::renew(1, &[9; TICKET], &vec![b'x'; length]).unwrap();
        assert!(
            matches!(parse(&msg), Some(Request::Renew { secret, .. }) if secret.len() == length)
        );
        msg[HEADER + TICKET] ^= 1;
        assert!(parse(&msg).is_none());
    }
    for length in [0, MIN_ENROL_SECRET - 1, MAX_SECRET + 1] {
        assert!(wire::renew(1, &[9; TICKET], &vec![b'x'; length]).is_none());
        let mut body = vec![9; TICKET];
        body.extend((length as u16).to_le_bytes());
        body.resize(body.len() + length, b'x');
        assert!(parse(&wire::request(RENEW, 1, &body).unwrap()).is_none());
    }
}

#[test]
fn each_kind_of_start_accepts_its_own_secret_only() {
    let mut s = svc();
    assert_eq!(with_key(&mut s, 0, 42, true).0, INVALID);
    assert_eq!(attempt(&mut s, 0, GOOD).0, GRANTED);
    // Not even with a live ticket, and that ticket stays good for its own use.
    assert_eq!(reply_of(renew(&mut s, 0, 9)).0, INVALID);
    assert!(matches!(activate(&mut s, 0, [9; TICKET]), Step::Unlock(_)));

    let mut s = recovery();
    assert_eq!(attempt(&mut s, 0, GOOD).0, INVALID);
    assert_eq!(with_key(&mut s, 0, 42, true).0, GRANTED);
    assert_eq!(reply_of(activate(&mut s, 0, [9; TICKET])).0, INVALID);
    for msg in [
        enrol_msg(),
        confirm_msg(KEY),
        wire::request(EXTEND, 9, &[0; 8]).unwrap(),
    ] {
        assert_eq!(reply_of(send(&mut s, 0, msg)).0, INVALID);
    }
    assert_eq!(s.unlocked_account(), None);
    assert_eq!(s.snapshot(0).failures, 0);
    assert!(matches!(renew(&mut s, 0, 9), Step::Renew { .. }));
}

#[test]
fn a_new_password_opens_no_session_and_forgets_no_failure() {
    let mut s = recovery();
    assert_eq!(with_key(&mut s, 0, 42, false).0, DENIED);
    assert_eq!(with_key(&mut s, 2 * HZ, 42, true).0, GRANTED);
    assert!(matches!(renew(&mut s, 2 * HZ, 9), Step::Renew { .. }));
    // Until the outcome is known nobody hears that either password counts.
    assert_eq!(reply_of(renew(&mut s, 2 * HZ, 9)).0, BUSY);
    let (status, snap, extra) = decode(s.renewed(2 * HZ, Ok(())).unwrap());
    assert_eq!((status, snap.failures, extra.len()), (GRANTED, 1, 0));
    assert_eq!((s.state(), s.unlocked_account()), (State::Locked, None));
    assert_eq!(snap.flags & KEYS_LIVE, 0);
    assert_wiped(&mut s);
    // One ticket sets one password.
    assert_eq!(reply_of(renew(&mut s, 2 * HZ, 9)).0, DENIED);
    assert!(s.renewed(2 * HZ, Ok(())).is_none());
}

#[test]
fn a_wrong_recovery_key_waits_and_tells_nothing() {
    for (account, opens) in [(42, false), (43, false), (43, true)] {
        let mut s = recovery();
        let mut empty = Service::new(HZ, SURFACE, false).for_recovery();
        empty.set_store(Store::Read);
        for s in [&mut s, &mut empty] {
            let (status, snap, extra) = with_key(s, 0, account, opens && account == 43);
            assert_eq!(
                (status, snap.retry_after_ms, extra.len()),
                (DENIED, 2000, 0)
            );
            // The right key does not shorten the wait either.
            assert_eq!(with_key(s, 2 * HZ - 1, 42, true).0, THROTTLED);
        }
        assert_eq!(with_key(&mut s, 2 * HZ, 42, true).0, GRANTED);
    }
    // Later failures wait as long as those of a password.
    let mut s = recovery();
    let mut now = 0;
    for failure in 1..MAX_FAILURES {
        let (status, snap, _) = with_key(&mut s, now, 42, false);
        assert_eq!(status, DENIED);
        assert_eq!(snap.retry_after_ms, delay_secs(failure).max(2) * 1000);
        now += snap.retry_after_ms * HZ / 1000;
    }
    with_key(&mut s, now, 42, false);
    assert_eq!(s.state(), State::Unavailable);
}

#[test]
fn a_withdrawn_recovery_key_waits_as_a_wrong_one() {
    for opens in [false, true] {
        let mut s = recovery();
        let msg = wire::verify(1, 42, Method::Recovery, KEY).unwrap();
        let Step::Verify { verification, .. } = send(&mut s, 0, msg) else {
            panic!("expected a check");
        };
        assert_eq!(reply_of(send(&mut s, 0, cancel_msg())).0, GRANTED);
        let u = opens.then(unsealed);
        assert!(s
            .verified(verification, 0, u.as_ref(), [9; TICKET])
            .is_none());
        let snap = s.snapshot(0);
        assert_eq!((snap.retry_after_ms, snap.failures), (2000, !opens as u32));
    }
}

#[test]
fn a_renewal_never_starts_after_a_lock_whose_notice_is_late() {
    let mut s = recovery();
    with_key(&mut s, 0, 42, true);
    let mut msg = wire::renew(10, &[9; TICKET], NEW).unwrap();
    let step = s.request(SURFACE, 1, LATER, &mut msg);
    assert_eq!(reply_of(step).0, LOCKED);
    assert_eq!((s.state(), s.snapshot(1).failures), (State::Locked, 0));
    assert_wiped(&mut s);
}

#[test]
fn a_used_up_budget_waits_for_the_outcome_of_a_renewal() {
    for replaced in [false, true] {
        let mut s = recovery();
        renewing(&mut s);
        for _ in 0..MAX_FAILURES {
            assert_eq!(reply_of(send(&mut s, 2, [0xFF; SIZE])).0, INVALID);
        }
        assert!(!s.stopped() && s.renewal_secret().is_some());
        if replaced {
            s.rebind(SURFACE);
        } else {
            assert!(matches!(send(&mut s, 2, lock_msg()), Step::Drop));
        }
        assert_eq!(s.unsealed[..], [0; 32]);
        assert_eq!(s.renewed(3, Ok(())).is_none(), replaced);
        assert_eq!(s.state(), State::Unavailable);
    }
    // Without a lock the outcome is told, and then nothing more is accepted.
    let mut s = recovery();
    renewing(&mut s);
    for _ in 0..MAX_FAILURES {
        send(&mut s, 2, [0xFF; SIZE]);
    }
    assert_eq!(decode(s.renewed(3, Ok(())).unwrap()).0, GRANTED);
    assert_eq!(s.state(), State::Unavailable);
    assert_wiped(&mut s);
}

#[test]
fn a_used_up_budget_waits_for_the_outcome_of_a_first_use() {
    for locked in [false, true] {
        let mut s = empty();
        copied(&mut s);
        for _ in 0..MAX_FAILURES {
            assert_eq!(reply_of(send(&mut s, 2, [0xFF; SIZE])).0, INVALID);
        }
        assert!(!s.stopped());
        if locked {
            assert!(matches!(send(&mut s, 2, lock_msg()), Step::Drop));
        }
        assert_eq!(decode(s.enrolled(3, Ok(43)).unwrap()).0, GRANTED);
        assert_eq!(s.state(), State::Unavailable);
    }
}

#[test]
fn what_ends_an_accepted_recovery_key_erases_it() {
    let ends: [fn(&mut Service); 5] = [
        |s| assert_eq!(reply_of(send(s, 1, cancel_msg())).0, GRANTED),
        |s| assert_eq!(reply_of(send(s, 1, lock_msg())).0, GRANTED),
        |s| s.surface_exited(),
        |s| assert!(matches!(s.rebind(SURFACE), Step::Drop)),
        |s| s.lock_started(LATER),
    ];
    for end in ends {
        let mut s = recovery();
        with_key(&mut s, 0, 42, true);
        end(&mut s);
        assert_wiped(&mut s);
        s.lock_done(1, true);
        assert_eq!(reply_of(renew(&mut s, 1, 9)).0, DENIED);
    }
}

#[test]
fn an_accepted_recovery_key_ends_by_itself_and_with_a_wrong_ticket() {
    let mut s = recovery();
    with_key(&mut s, 0, 42, true);
    s.expire(RENEW_SECS * HZ - 1);
    assert_eq!(s.state(), State::Authenticated);
    s.expire(RENEW_SECS * HZ);
    assert_wiped(&mut s);
    assert_eq!(reply_of(renew(&mut s, RENEW_SECS * HZ, 9)).0, DENIED);

    let mut s = recovery();
    with_key(&mut s, 0, 42, true);
    assert_eq!(reply_of(renew(&mut s, 0, 8)).0, DENIED);
    assert_wiped(&mut s);
    assert_eq!(reply_of(renew(&mut s, 0, 9)).0, DENIED);
}

#[test]
fn what_ends_a_renewal_erases_at_once_and_waits_for_its_outcome() {
    for outcome in [Ok(()), Err(Some(Cause::Disk))] {
        for msg in [lock_msg(), cancel_msg()] {
            let mut s = recovery();
            renewing(&mut s);
            // The typing deadline does not end a renewal that runs.
            s.expire(RENEW_SECS * HZ * 2);
            assert!(!s.stopped() && s.renewal_secret().is_some());
            assert!(matches!(send(&mut s, 2, msg), Step::Drop));
            assert!(s.stopped() && s.withdrawn() && s.renewal_secret().is_none());
            assert_eq!(s.unsealed[..], [0; 32]);
            assert_eq!(with_key_busy(&mut s), BUSY);
            assert_eq!(decode(s.renewed(3, outcome).unwrap()).0, GRANTED);
            assert_eq!(s.state(), State::Locked);
        }
        // A lock of init: the screen still waits for its own answer.
        let mut s = recovery();
        renewing(&mut s);
        s.lock_started(LATER);
        assert!(s.stopped() && s.renewal_secret().is_none());
        assert_eq!(s.unsealed[..], [0; 32]);
        assert!(s.lock_done(2, true).is_none());
        let expected = if outcome.is_ok() { GRANTED } else { LOCKED };
        assert_eq!(decode(s.renewed(3, outcome).unwrap()).0, expected);
        assert_eq!(s.state(), State::Locked);
        // Another screen: nobody hears the outcome.
        let mut s = recovery();
        renewing(&mut s);
        assert!(matches!(s.rebind(SURFACE), Step::Drop));
        assert!(s.stopped() && s.renewal_secret().is_none());
        assert!(s.renewed(3, outcome).is_none());
        assert_eq!(s.state(), State::Locked);
    }
}
fn with_key_busy(s: &mut Service) -> i32 {
    with_key(s, 2, 42, true).0
}

#[test]
fn a_failed_renewal_says_why_and_can_be_tried_again() {
    let mut s = recovery();
    renewing(&mut s);
    let failed = s.renewed(3, Err(Some(Cause::Disk))).unwrap();
    assert_eq!(decode(failed).2, [Cause::Disk as u8]);
    assert_eq!(decode(failed).0, UNAVAILABLE);
    assert_wiped(&mut s);
    assert_eq!(s.snapshot(3).failures, 0);
    assert_eq!(with_key(&mut s, 3, 42, true).0, GRANTED);
}

#[test]
fn an_outcome_of_the_other_kind_changes_nothing() {
    let mut s = recovery();
    renewing(&mut s);
    assert!(s.enrolled(2, Ok(43)).is_none());
    assert!(s.renewal_secret().is_some());
    let mut s = empty();
    copied(&mut s);
    assert!(s.renewed(2, Ok(())).is_none());
    assert_eq!(decode(s.enrolled(2, Ok(43)).unwrap()).0, GRANTED);
}
