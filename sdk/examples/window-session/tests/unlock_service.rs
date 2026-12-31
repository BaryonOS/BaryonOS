//! The sign-in service and the steps of init together. Their queues between them can
//! hold messages of an attempt that a LOCK ended, which no test of one side shows. The
//! test tries every order of events; `World` is the adapter of both
//! sides, the kernel, and the volume.
//!
//! It assumes what the contract asks of the adapters: one queue in order each way, the
//! new epoch and `Locked` in one move, and an immediate answer to `Start` and
//! `Connect`. Not in it: an enrolment, a wrong password and its delay, the end of AUTH,
//! and a replaced screen. The tests of the service cover the wrong password.
use auth_core::{protector, wire, Name, Service, State, Step, Supply, Verification};
use nieuw_os_window_session::unlock::{self, Event, Request, Unlock};
use std::collections::{HashSet, VecDeque};
use wire::{Method, ACTIVATE, CANCEL, KEYS_LIVE, LOCK, SIZE, TICKET};

const HZ: u64 = 100;
/// Never the number of a Key Service: those count up from 1.
const AUTH: u64 = u64::MAX;
const ACCOUNT: u64 = 42;
/// Withdrawals, locks, refusals and faults in one run.
const LIMIT: u8 = 6;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Move {
    Verify,
    Verified,
    Activate,
    /// The person withdraws in the screen, or locks through init.
    Cancel,
    Lock,
    /// The next message of a queue arrives. `false`: the Key Service refuses the secret.
    ToInit,
    ToAuth(bool),
    LockDone,
    Read(bool),
    KeyEnds,
    /// The deadline of the sign-in passes.
    Late,
}
impl Move {
    fn disturbs(self) -> bool {
        use Move::*;
        matches!(
            self,
            Cancel | Lock | ToAuth(false) | Read(false) | KeyEnds | Late
        )
    }
}
const MOVES: [Move; 13] = [
    Move::Verify,
    Move::Verified,
    Move::Activate,
    Move::Cancel,
    Move::Lock,
    Move::ToInit,
    Move::ToAuth(true),
    Move::ToAuth(false),
    Move::LockDone,
    Move::Read(true),
    Move::Read(false),
    Move::KeyEnds,
    Move::Late,
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum ToAuth {
    Tell,
    State(u64),
    Opened,
}

struct World {
    auth: Service,
    init: Unlock,
    /// The last step of init, which is its phase.
    phase: unlock::Step,
    /// Sign-ins so far. The number at a handle is the one of its sign-in.
    sign_ins: u64,
    checks: VecDeque<(Verification, u64)>,
    running: Option<(Verification, u64)>,
    to_init: VecDeque<Request>,
    to_auth: VecDeque<ToAuth>,
    reads: VecDeque<u64>,
    locking: bool,
    open: bool,
    /// The kernel: its lock epoch, and the Key Service with whether it has the secret.
    epoch: u64,
    key: Option<(u64, bool)>,
    now: u64,
    count: u64,
    disturbances: u8,
    /// The deadline of the last sign-in passed.
    late: bool,
}

impl World {
    fn new(path: &[Move]) -> Self {
        let mut auth = Service::new(HZ, 7, true);
        assert!(auth.add_account(ACCOUNT, Name::new(b"primary").unwrap()));
        let (init, step) = Unlock::new(AUTH);
        let mut world = Self {
            auth,
            init,
            phase: step,
            sign_ins: 0,
            checks: VecDeque::new(),
            running: None,
            to_init: VecDeque::new(),
            to_auth: VecDeque::new(),
            reads: VecDeque::new(),
            locking: false,
            open: false,
            epoch: 1,
            key: None,
            now: 0,
            count: 0,
            disturbances: 0,
            late: false,
        };
        world.carry_out(step);
        path.iter().for_each(|next| world.go(*next));
        world
    }

    fn carry_out(&mut self, step: unlock::Step) {
        if step != unlock::Step::Wait {
            self.phase = step;
        }
        match step {
            unlock::Step::Wait => {}
            unlock::Step::Lock => (self.open, self.locking) = (false, true),
            unlock::Step::Tell => self.to_auth.push_back(ToAuth::Tell),
            unlock::Step::Start { epoch } => {
                let started = (epoch == self.epoch).then_some(self.count);
                self.key = started.map(|pid| (pid, false)).or(self.key);
                self.event(Event::Started(started));
            }
            unlock::Step::Read { epoch, .. } => self.reads.push_back(epoch),
            unlock::Step::Send { epoch } => self.to_auth.push_back(ToAuth::State(epoch)),
            unlock::Step::Connect { epoch } => {
                let whole = epoch == self.epoch && self.key.is_some_and(|(_, secret)| secret);
                self.event(Event::Connected(whole));
            }
            unlock::Step::Open { .. } => {
                self.open = true;
                self.to_auth.push_back(ToAuth::Opened);
            }
        }
    }

    fn event(&mut self, event: Event) {
        let step = self.init.on(event);
        self.carry_out(step);
    }

    fn answer(&mut self, step: Step) {
        let epoch = self.auth.lock_epoch();
        match step {
            Step::Verify { verification, .. } => {
                self.sign_ins += 1;
                self.late = false;
                self.checks.push_back((verification, self.sign_ins));
            }
            Step::Unlock(attempt) => {
                self.running = Some((attempt, self.sign_ins));
                let account = ACCOUNT;
                self.to_init.push_back(Request::Start { account, epoch });
            }
            Step::Lock => self.to_init.push_back(Request::Lock),
            Step::Drop | Step::Reply(_) => {}
            Step::Draw | Step::Enrol { .. } | Step::Renew { .. } | Step::Recover => unreachable!(),
        }
    }

    fn send(&mut self, message: Option<[u8; SIZE]>) {
        let step = self
            .auth
            .request(7, self.now, self.epoch, &mut message.unwrap());
        self.answer(step);
    }

    fn can(&self, next: Move) -> bool {
        if next.disturbs() && self.disturbances == LIMIT {
            return false;
        }
        match next {
            Move::Verify => self.auth.state() == State::Locked && self.checks.is_empty(),
            Move::Verified => !self.checks.is_empty(),
            Move::Activate => self.auth.state() == State::Authenticated,
            Move::Cancel => !matches!(self.auth.state(), State::Locked | State::Locking),
            Move::Lock => true,
            Move::ToInit => !self.to_init.is_empty(),
            Move::ToAuth(true) => !self.to_auth.is_empty(),
            Move::ToAuth(false) => matches!(self.to_auth.front(), Some(ToAuth::State(_))),
            Move::LockDone => self.locking,
            Move::Read(_) => !self.reads.is_empty(),
            Move::KeyEnds => self.key.is_some() && !self.locking,
            Move::Late => {
                matches!(self.auth.state(), State::Authenticated | State::Unlocking)
            }
        }
    }

    fn go(&mut self, next: Move) {
        self.count += 1;
        self.disturbances += u8::from(next.disturbs());
        let id = self.count;
        match next {
            Move::Verify => self.send(wire::verify(id, ACCOUNT, Method::Password, b"x")),
            Move::Verified => {
                let (check, _) = self.checks.pop_front().unwrap();
                let secret = protector::Secret::new([5; 32]);
                self.auth
                    .verified(check, self.now, Some(&secret), [9; TICKET]);
            }
            Move::Activate => self.send(wire::request(ACTIVATE, id, &[9; TICKET])),
            // In an open session the same button means LOCK.
            Move::Cancel => {
                let open = self.auth.state() == State::Unlocked;
                self.send(wire::request(if open { LOCK } else { CANCEL }, id, &[]));
            }
            Move::Lock => {
                self.event(Event::Lock);
            }
            Move::ToInit => {
                let request = self.to_init.pop_front().unwrap();
                let sender = AUTH;
                self.event(Event::Message { sender, request });
            }
            Move::ToAuth(accepted) => match self.to_auth.pop_front().unwrap() {
                ToAuth::Tell => {
                    self.auth.lock_started(self.epoch);
                    self.auth.lock_done(self.now, true);
                }
                ToAuth::State(epoch) => self.supply(epoch, accepted),
                ToAuth::Opened => {
                    if let Some((attempt, _)) = self.running.take() {
                        let step = self.auth.unlocked(attempt, self.now, true);
                        self.answer(step);
                    }
                }
            },
            Move::LockDone => {
                (self.locking, self.key) = (false, None);
                self.epoch += 1;
                self.event(Event::Locked);
            }
            Move::Read(read) => {
                let epoch = self.reads.pop_front().unwrap();
                self.event(Event::State { epoch, read });
            }
            Move::KeyEnds => {
                let (pid, _) = self.key.take().unwrap();
                self.event(Event::Ended(pid));
            }
            Move::Late => {
                self.late = true;
                self.now += 31 * HZ;
                self.auth.expire(self.now);
            }
        }
    }

    /// The adapter of AUTH: the secret goes to whatever Key Service runs now.
    fn supply(&mut self, epoch: u64, accepted: bool) {
        let Some((attempt, number)) = self.running.take() else {
            return;
        };
        let given = match self.auth.unlock_secret(&attempt, epoch, self.now) {
            Supply::Stale => return self.running = Some((attempt, number)),
            Supply::Secret(_) => true,
            Supply::Refused => false,
        };
        if let Some((_, secret)) = self.key.as_mut().filter(|_| given) {
            *secret = true;
        }
        let epoch = self.auth.lock_epoch();
        // The kernel takes the signal of the Key Service only in its own epoch.
        if given && accepted && self.key.is_some() && epoch == self.epoch {
            self.running = Some((attempt, number));
            let account = ACCOUNT;
            self.to_init.push_back(Request::Open { account, epoch });
        } else {
            let step = self.auth.unlocked(attempt, self.now, false);
            self.answer(step);
        }
    }

    /// Everything that decides what can still happen. An epoch counts only as equal to
    /// that of the kernel or the one that AUTH kept, or not.
    fn view(&self) -> String {
        let auth = &self.auth;
        let kept = auth.lock_epoch();
        let same = |epoch: u64| (epoch == self.epoch, epoch == kept);
        let own = |number: &u64| *number == self.sign_ins;
        format!(
            "{:?} {} {} {} {:?} {:?} {:?} {:?} {:?} {:?} {} {} {:?} {}",
            auth.state(),
            self.keys_live(),
            kept == self.epoch,
            self.late,
            self.running.as_ref().map(|(_, number)| own(number)),
            self.checks
                .iter()
                .map(|(_, number)| own(number))
                .collect::<Vec<_>>(),
            core::mem::discriminant(&self.phase),
            self.to_init
                .iter()
                .map(|request| match request {
                    Request::Start { epoch, .. } => (0, same(*epoch)),
                    Request::Open { epoch, .. } => (1, same(*epoch)),
                    Request::Lock => (2, (false, false)),
                })
                .collect::<Vec<_>>(),
            self.to_auth
                .iter()
                .map(|message| match message {
                    ToAuth::Tell => (0, (false, false)),
                    ToAuth::State(epoch) => (1, same(*epoch)),
                    ToAuth::Opened => (2, (false, false)),
                })
                .collect::<Vec<_>>(),
            self.reads
                .iter()
                .map(|epoch| same(*epoch))
                .collect::<Vec<_>>(),
            self.locking,
            self.open,
            self.key.map(|(_, secret)| secret),
            self.disturbances,
        )
    }

    fn keys_live(&self) -> bool {
        self.auth.snapshot(self.now).flags & KEYS_LIVE != 0
    }

    /// What must hold in this state, or what does not.
    fn wrong(&self, path: &[Move]) -> Option<&'static str> {
        let state = self.auth.state();
        let secret = self.key.is_some_and(|(_, secret)| secret);
        if secret && !self.keys_live() {
            return Some("the Key Service has the secret, AUTH says that no keys live");
        }
        if self.open && self.key.is_some() && !secret {
            return Some("the session is open with a Key Service that has no secret");
        }
        let messages = self.checks.len() + self.to_init.len() + self.to_auth.len();
        if self.locking || messages + self.reads.len() != 0 {
            return None;
        }
        // Nothing is under way any more.
        if self.open != (state == State::Unlocked) {
            return Some("AUTH and init do not agree on the open session");
        }
        if !matches!(
            state,
            State::Locked | State::Authenticated | State::Unlocked
        ) {
            return Some("AUTH waits for a message that nobody sends");
        }
        if state == State::Locked && self.key.is_some() {
            return Some("the session is locked and the Key Service lives");
        }
        (state == State::Locked && !Self::new(path).signs_in())
            .then_some("a sign-in without any fault does not open the session")
    }

    fn signs_in(mut self) -> bool {
        self.go(Move::Verify);
        for _ in 0..12 {
            let next = [
                Move::Verified,
                Move::Activate,
                Move::ToInit,
                Move::LockDone,
                Move::Read(true),
                Move::ToAuth(true),
            ]
            .into_iter()
            .find(|next| self.can(*next));
            match next {
                Some(next) => self.go(next),
                None => break,
            }
        }
        self.auth.state() == State::Unlocked && self.open
    }
}

#[test]
fn no_order_of_events_separates_the_sign_in_service_from_init() {
    let mut seen = HashSet::new();
    let mut paths = VecDeque::from([Vec::new()]);
    while let Some(path) = paths.pop_front() {
        let world = World::new(&path);
        if !seen.insert(world.view()) {
            continue;
        }
        if let Some(wrong) = world.wrong(&path) {
            panic!("{wrong}: {path:?}");
        }
        let next = MOVES.into_iter().filter(|next| world.can(*next));
        paths.extend(next.map(|next| [path.as_slice(), &[next]].concat()));
    }
    println!("{} states", seen.len());
}
