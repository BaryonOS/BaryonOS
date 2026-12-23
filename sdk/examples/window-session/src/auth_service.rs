//! The authentication service as one turn of its loop: first use, sign-in and lock.
//!
//! It answers the screen (AUTH1), reads and writes the records of the account, asks
//! the TPM and tells init which session to open. Its adapters are the traits below;
//! endpoints, start words and system calls are theirs. `docs/implementation/SIGN-IN-CONTRACT.md`
//! has the rules, `auth_core::Service` the states and the delay after a wrong guess.
//!
//! **It protects no files.** It opens a session without a Key Service, so what a
//! person stores is not encrypted by this sign-in.
//!
//! One task at a time uses the TPM and the disk. While it runs, [`Desk::turn`] goes on
//! between its steps: the screen gets `BUSY`, and a lock counts.
use auth_core::protector::{self, Account, Fault, Op, Tpm};
use auth_core::wire::{self, Method, SIZE, TICKET};
use auth_core::{Name, Secret, Service, Step, Store, Verification};
use keyring_core::o2::records::{Branch, State};
use keyring_core::o2::rk::RecoveryKey;
use keyring_core::o2::sets::{select, Side, Slots};
use keyring_core::o2::{recovery, side, O2Error};
use keyring_core::Drbg;
use zeroize::{Zeroize, Zeroizing};

/// The largest object that a place of the record store can hold.
pub const PLACE_MAX: usize = nieuw_os_settings_volume_example::records::MAX;
/// How long the record store may take to answer, and init to take a message.
const WAIT_SECS: u64 = 30;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Turn {
    /// Ticks of the kernel.
    pub now: u64,
    /// The lock epoch of the kernel. Every lock that init completes raises it.
    pub epoch: u64,
    /// The process that the kernel launched as the screen; 0 while there is none.
    pub screen: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Presence {
    Absent,
    /// Stored, but its bytes are not what was written.
    Damaged,
    /// This number of bytes.
    Present(usize),
}

/// One of the two places of the records.
pub struct Place {
    pub presence: Presence,
    /// What a write must name to replace it; 0 when nothing was ever stored.
    pub revision: u64,
    pub bytes: [u8; PLACE_MAX],
}
impl Place {
    const EMPTY: Self = Self {
        presence: Presence::Absent,
        revision: 0,
        bytes: [0; PLACE_MAX],
    };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StoreError {
    /// A load read nothing, or a save certainly stored nothing.
    Failed,
    /// The answer to a save was lost: only a load tells what is stored.
    Unknown,
}

/// The only way to the disk. One request at a time.
pub trait Records {
    /// Reads both places anew. `None` while the answer is under way: call again.
    fn load(&mut self, places: &mut [Place; 2]) -> Option<Result<(), StoreError>>;
    /// Replaces a place that is at `revision` with one commit. [`Records::saved`] has
    /// the answer.
    fn save(&mut self, place: usize, revision: u64, record: &[u8]);
    fn saved(&mut self) -> Option<Result<(), StoreError>>;
}

/// AUTH1 messages; both directions carry secrets, so an implementation erases its copies.
pub trait Screen {
    /// The process number comes from the kernel.
    fn receive(&mut self) -> Option<(u32, [u8; SIZE])>;
    /// `false`: the queue is full. The same message comes again in a later turn.
    fn reply(&mut self, message: &[u8; SIZE]) -> bool;
}

/// To init. `false`: the queue is full. The same request comes again in a later turn.
pub trait Session {
    /// The account that signed in and the lock epoch in which that began. Init binds
    /// the session only while that is still the epoch.
    fn open(&mut self, account: u64, epoch: u64) -> bool;
    /// The epoch of a later turn shows that it is done.
    fn lock(&mut self) -> bool;
}

pub trait Machine {
    /// Waits for a message, for at most one tick, and reads the clock and the epoch.
    fn wait(&mut self) -> Turn;
    /// `false`: there is no random device, so no account can be made.
    fn entropy(&mut self, out: &mut [u8; 32]) -> bool;
    /// Of the running boot.
    fn branch(&mut self) -> Option<Branch>;
}

/// What goes on while a task runs.
struct Desk<R, S, I, M> {
    service: Service,
    records: R,
    screen: S,
    session: I,
    machine: M,
    hz: u64,
    turn: Option<Turn>,
    /// Replies that the screen has not taken. A new message is read only when there is
    /// none, so there are two at most: the answer to it and that of the running task.
    replies: [Zeroizing<[u8; SIZE]>; 2],
    waiting: usize,
    /// The unlock that init has not taken yet, and when to give up.
    opening: Option<(Verification, u64)>,
    /// Init must lock; whether it took the request.
    locking: Option<bool>,
    /// The person asked for the list of a store that could not be read.
    read_again: bool,
}

impl<R, S: Screen, I: Session, M: Machine> Desk<R, S, I, M> {
    fn now(&self) -> u64 {
        self.turn.map_or(0, |turn| turn.now)
    }

    /// One turn without the TPM and the disk. Returns the task that the screen asked
    /// for, which never happens while another one runs.
    fn turn(&mut self) -> Option<Step> {
        let turn = self.machine.wait();
        let last = self.turn.replace(turn);
        if last.map(|last| last.screen) != Some(turn.screen) {
            self.service.rebind(turn.screen);
            self.replies.iter_mut().for_each(|reply| reply.zeroize());
            self.waiting = 0;
        }
        self.service.expire(turn.now);
        if last.is_some_and(|last| last.epoch != turn.epoch) {
            // A lock is complete, whoever asked for it.
            (self.opening, self.locking) = (None, None);
            self.service.lock_started(turn.epoch);
            let reply = self.service.lock_done(turn.now, true);
            self.reply(reply);
        }
        self.tell_init(turn.now);
        self.send(turn.now);
        if self.waiting != 0 {
            return None;
        }
        let (sender, mut message) = self.screen.receive()?;
        self.read_again |= sender == turn.screen
            && message[0] == wire::LIST
            && self.service.store() == Store::Unreadable;
        let step = self
            .service
            .request(sender, turn.now, turn.epoch, &mut message);
        match step {
            Step::Verify { .. } | Step::Draw | Step::Enrol { .. } => return Some(step),
            step => self.follow(step),
        }
        self.send(turn.now);
        None
    }

    fn follow(&mut self, step: Step) {
        match step {
            Step::Reply(reply) => self.reply(Some(reply)),
            Step::Unlock(attempt) => {
                let until = self.now().saturating_add(WAIT_SECS * self.hz);
                self.opening = Some((attempt, until));
            }
            Step::Lock => (self.opening, self.locking) = (None, Some(false)),
            Step::Drop | Step::Verify { .. } | Step::Draw | Step::Enrol { .. } => {}
        }
    }

    fn tell_init(&mut self, now: u64) {
        if self.locking == Some(false) && self.session.lock() {
            self.locking = Some(true);
        }
        let Some((attempt, until)) = self.opening.take() else {
            return;
        };
        let Some((account, epoch)) = self.service.unlocking() else {
            return;
        };
        let opened = self.session.open(account, epoch);
        if opened || now >= until {
            let step = self.service.unlocked(attempt, now, opened);
            self.follow(step);
        } else {
            self.opening = Some((attempt, until));
        }
    }

    fn reply(&mut self, reply: Option<[u8; SIZE]>) {
        let Some(mut reply) = reply else { return };
        if let Some(free) = self.replies.get_mut(self.waiting) {
            free.copy_from_slice(&reply);
            self.waiting += 1;
        }
        reply.zeroize();
    }

    fn send(&mut self, now: u64) {
        while self.waiting != 0 {
            let first = &mut self.replies[0];
            // The recovery key waited too long in the full queue.
            let (op, id) = wire::ids(first);
            let granted = first[12..16] == wire::GRANTED.to_le_bytes();
            if op == wire::ENROL | wire::REPLY && granted && !self.service.offers() {
                let mut late = wire::reply(
                    wire::ENROL,
                    id,
                    wire::LOCKED,
                    self.service.snapshot(now),
                    &[],
                );
                first.copy_from_slice(&late);
                late.zeroize();
            }
            if !self.screen.reply(&self.replies[0]) {
                return;
            }
            self.replies[0].zeroize();
            self.replies.swap(0, 1);
            self.waiting -= 1;
        }
    }

    /// A turn between the steps of a task.
    fn go_on(&mut self) {
        let step = self.turn();
        let now = self.now();
        // `Service` answers BUSY to every one of these while a task runs.
        let refused = match step {
            None => return,
            Some(Step::Verify { verification, .. }) => {
                self.service.verified(verification, now, None, [0; TICKET])
            }
            Some(Step::Draw) => self.service.offered(now, None),
            Some(_) => self.service.enrolled(now, None),
        };
        self.reply(refused);
    }
}

/// The TPM of a task. A lock ends an enrolment after the operation that runs.
struct Watched<'a, T, R, S, I, M> {
    tpm: &'a mut T,
    desk: &'a mut Desk<R, S, I, M>,
}
impl<T: Tpm, R, S: Screen, I: Session, M: Machine> Tpm for Watched<'_, T, R, S, I, M> {
    fn run(&mut self, op: Op, request: &[u8], reply: &mut [u8]) -> Result<(), Fault> {
        if self.desk.service.stopped() {
            return Err(Fault::Unavailable);
        }
        let result = self.tpm.run(op, request, reply);
        self.desk.go_on();
        if self.desk.service.stopped() {
            return Err(Fault::Unavailable);
        }
        result
    }
}

pub struct AuthService<R, S, I, M> {
    desk: Desk<R, S, I, M>,
    drbg: Option<Drbg>,
    places: [Place; 2],
    /// A load that took too long can still be answered. That answer is too old.
    late: bool,
}

impl<R: Records, S: Screen, I: Session, M: Machine> AuthService<R, S, I, M> {
    /// `hz`: the ticks in a second.
    pub fn new(hz: u64, records: R, screen: S, session: I, machine: M) -> Self {
        Self {
            desk: Desk {
                service: Service::new(hz, 0, false).without_keys(),
                records,
                screen,
                session,
                machine,
                hz,
                turn: None,
                replies: [Zeroizing::new([0; SIZE]), Zeroizing::new([0; SIZE])],
                waiting: 0,
                opening: None,
                locking: None,
                read_again: true,
            },
            drbg: None,
            places: [const { Place::EMPTY }; 2],
            late: false,
        }
    }

    /// Call it without end. It returns after one message and the task of that message.
    pub fn turn(&mut self, tpm: &mut impl Tpm) {
        let mut step = self.desk.turn();
        if core::mem::take(&mut self.desk.read_again) {
            self.read_accounts();
        }
        // The secrets stay in place: a move would leave a copy.
        let reply = match step {
            None => return,
            Some(Step::Verify {
                verification,
                account,
                method,
                ref mut secret,
            }) => {
                let mut ticket = [0; TICKET];
                let mut unsealed = self.check(tpm, account, method, secret);
                secret.wipe();
                match &mut self.drbg {
                    _ if unsealed.is_none() => {}
                    Some(drbg) => drbg.fill(&mut ticket),
                    None => unsealed = None,
                }
                let now = self.desk.now();
                let service = &mut self.desk.service;
                service.verified(verification, now, unsealed.as_ref(), ticket)
            }
            Some(Step::Draw) => {
                let key = self
                    .seed()
                    .then_some(self.drbg.as_mut())
                    .flatten()
                    .map(RecoveryKey::generate);
                self.desk.service.offered(self.desk.now(), key)
            }
            Some(Step::Enrol {
                name,
                ref mut secret,
                ref key,
            }) => {
                let account = self.create(tpm, name, secret, key);
                self.desk.service.enrolled(self.desk.now(), account)
            }
            Some(_) => return,
        };
        self.desk.reply(reply);
        self.desk.send(self.desk.now());
    }

    /// Mixes new entropy in. `false`: there is none.
    fn seed(&mut self) -> bool {
        let mut raw = Zeroizing::new([0; 32]);
        if !self.desk.machine.entropy(&mut raw) {
            return false;
        }
        match &mut self.drbg {
            Some(drbg) => drbg.reseed(&raw[..]),
            empty => *empty = Some(Drbg::from_entropy(&raw[..])),
        }
        true
    }

    /// Reads both places as they are now.
    fn load(&mut self) -> bool {
        let until = self.deadline();
        loop {
            match self.desk.records.load(&mut self.places) {
                Some(_) if self.late => self.late = false,
                Some(result) => return result.is_ok(),
                None if self.desk.now() >= until => {
                    self.late = true;
                    return false;
                }
                None => self.desk.go_on(),
            }
        }
    }

    fn deadline(&self) -> u64 {
        self.desk.now().saturating_add(WAIT_SECS * self.desk.hz)
    }

    /// Both places are certainly empty.
    fn empty(&self) -> bool {
        self.places
            .iter()
            .all(|place| place.presence == Presence::Absent)
    }

    fn read_accounts(&mut self) {
        self.desk.service.set_store(Store::Reading);
        let read = self.load();
        let store = match current(&self.places) {
            _ if !read => Store::Unreadable,
            Ok((_, state)) if self.desk.service.add_account(state.account, state.name) => {
                Store::Read
            }
            _ if self.empty() => Store::Read,
            _ => Store::Unreadable,
        };
        self.desk.service.set_store(store);
    }

    /// `U` when the secret opens the records of `account`. The work is the same for an
    /// account that does not exist: `Service` refuses that one.
    fn check(
        &mut self,
        tpm: &mut impl Tpm,
        account: u64,
        method: Method,
        secret: &Secret,
    ) -> Option<protector::Secret> {
        if self.drbg.is_none() {
            self.seed();
        }
        if !self.load() {
            return None;
        }
        let (slots, state) = current(&self.places).ok()?;
        let unsealed = match method {
            Method::Password => {
                let desk = &mut self.desk;
                protector::unlock(&mut Watched { tpm, desk }, &slots, secret.as_bytes()).ok()?
            }
            Method::Recovery => {
                let key = RecoveryKey::decode(secret.as_bytes()).ok()?;
                recovery::open(slots[3]?, state.account, &key).ok()?
            }
            // No account has one.
            Method::LocalPin => return None,
        };
        (state.account == account).then_some(unsealed)
    }

    /// The new account, once its records are stored and read back. `None`: it was not
    /// made, or nobody can tell; the list is then read again before it is answered.
    fn create(
        &mut self,
        tpm: &mut impl Tpm,
        name: Name,
        secret: &mut Secret,
        key: &RecoveryKey,
    ) -> Option<u64> {
        let branch = self.desk.machine.branch()?;
        if !self.load() || !self.empty() {
            self.desk.service.set_store(Store::Unreadable);
            return None;
        }
        if !self.seed() {
            return None;
        }
        let drbg = self.drbg.as_mut()?;
        let mut random = || {
            let mut bytes = [0; 8];
            drbg.fill(&mut bytes);
            u64::from_le_bytes(bytes)
        };
        let (mut number, key_number) = (random(), random());
        while number == 0 {
            number = random();
        }
        let new = Account {
            number,
            name,
            taken: &[],
            branch,
        };
        let desk = &mut self.desk;
        let tpm = &mut Watched { tpm, desk };
        let password = secret.as_bytes();
        let (set, u) = protector::enrol(tpm, drbg, &new, password, (key_number, key)).ok()?;
        // Both ways in are tried before anything is stored.
        let slots = set.slots();
        let opened = protector::unlock(tpm, &slots, password).ok()?;
        let recovered = recovery::open(slots[3]?, number, key).ok()?;
        secret.wipe();
        if *opened != *u || *recovered != *u {
            return None;
        }
        let mut record = [0; side::SIDE_MAX];
        let length = side::pack(&slots, &mut record).ok()?;
        if self.desk.service.stopped() {
            return None;
        }
        self.store(&record[..length]).then_some(number)
    }

    /// Whether `record` is the only stored one, which only reading can tell.
    fn store(&mut self, record: &[u8]) -> bool {
        self.desk.records.save(0, self.places[0].revision, record);
        let until = self.deadline();
        let answer = loop {
            match self.desk.records.saved() {
                Some(Err(StoreError::Failed)) => return false,
                Some(answer) => break Some(answer),
                None if self.desk.now() >= until => break None,
                None => self.desk.go_on(),
            }
        };
        let read = self.load();
        let [stored, other] = &self.places;
        let same = stored.presence == Presence::Present(record.len())
            && stored.bytes[..record.len()] == *record
            && other.presence == Presence::Absent;
        // Without an answer the write can still come, so an empty place proves nothing.
        let known = read && (same || (answer.is_some() && self.empty()));
        if !known {
            self.desk.service.set_store(Store::Unreadable);
        }
        read && same
    }
}

/// The records with which the account signs in. A damaged place does not stop the
/// other one: whoever can damage it can also delete it, and the TPM decides anyway.
fn current(places: &[Place; 2]) -> Result<(Slots<'_>, State), O2Error> {
    let mut sides: [Slots; 2] = [[None; 4]; 2];
    for (slots, place) in sides.iter_mut().zip(places) {
        if let Presence::Present(length) = place.presence {
            let bytes = place.bytes.get(..length).ok_or(O2Error::Format)?;
            *slots = side::unpack(bytes)?;
        }
    }
    let state = sides.iter().find_map(|slots| slots[0]);
    let account = State::decode(state.ok_or(O2Error::NoSet)?)?.account;
    // No session of this service changes the keys of a document: that revision is 0.
    let selection = select(&sides[0], &sides[1], account, 0)?;
    let slots = match selection.side {
        Side::A => sides[0],
        Side::B => sides[1],
    };
    Ok((slots, selection.state))
}
