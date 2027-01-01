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
use auth_core::protector::{self, refusal, Account, Derive, Error, Fault, Op, Refusal, Tpm};
use auth_core::wire::{self, Cause, Method, SIZE, TICKET};
use auth_core::{Name, Secret, Service, Step, Store, Verification};
use keyring_core::o2::records::{Branch, State};
use keyring_core::o2::recovery::RCV_BYTES;
use keyring_core::o2::rk::RecoveryKey;
use keyring_core::o2::sets::{select, Pending, Side, Slots};
use keyring_core::o2::{side, O2Error};
use keyring_core::{Drbg, KEY_BYTES};
use zeroize::{Zeroize, Zeroizing};

/// The largest object that a place of the record store can hold.
pub const PLACE_MAX: usize = nieuw_os_settings_volume_example::records::MAX;
/// How long the record store may take to answer: a save can wait for three slow flushes
/// of the disk, as in `SYSTEM_REPLY_TICKS`.
const STORE_SECS: u64 = nieuw_os_sdk_runtime::SYSTEM_REPLY_TICKS.div_ceil(100);
/// How long the disk may take for the records of a sign-in: the screen gives up after 30
/// seconds, and then nobody hears that the disk is silent.
pub const CHECK_SECS: u64 = 20;
/// How long init may take for a message.
const WAIT_SECS: u64 = 30;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Turn {
    /// Ticks of the kernel.
    pub now: u64,
    /// The lock epoch of the kernel. Every lock that init completes raises it.
    pub epoch: u64,
    /// The process that the kernel launched as the screen; 0 while there is none, which
    /// is never the number of a sender.
    pub screen: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Presence {
    /// The disk said that nothing is stored here. No answer, a disk that is not mounted
    /// and a reading that failed are a [`StoreError`], also when the other place is fine.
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
    /// A read has no definitive answer yet; it supplies no absence evidence.
    Pending,
    /// A load read nothing, or a save certainly stored nothing.
    Failed,
    /// A newer version wrote the disk or a place. Only a load gives this.
    Newer,
    /// The answer to a save was lost: only a load tells what is stored. Never while the
    /// disk can still carry the save out, because then there is no answer yet.
    Unknown,
}

/// The only way to the disk. Requests are carried out in the order of the calls.
pub trait Records {
    /// Reads both places anew. `None` while the answer is under way: call again. The
    /// service can give up on a save and load: that load then shows what the save did,
    /// or stays without an answer as long as the save does. This also
    /// holds for the first load of a service and the saves of the one before it.
    fn load(&mut self, places: &mut [Place; 2]) -> Option<Result<(), StoreError>>;
    /// Replaces a place that is at `revision` with one commit; an empty record deletes it. [`Records::saved`] has
    /// the answer.
    fn save(&mut self, place: usize, revision: u64, record: &[u8]);
    /// The answer to the last save, once. It is kept until it is asked for, also after
    /// a load.
    fn saved(&mut self) -> Option<Result<(), StoreError>>;
}

/// AUTH1 messages; both directions carry secrets, so an implementation erases its copies.
pub trait Screen {
    /// The process number comes from the kernel. A message of another process than the
    /// one that [`Machine::wait`] named last gets no answer.
    fn receive(&mut self) -> Option<(u32, [u8; SIZE])>;
    /// For this process only: the recovery key and a ticket never reach a later screen,
    /// not even through a queue that both read. `false`: not taken, for example because
    /// the queue is full. The same message comes again in a later turn.
    fn reply(&mut self, screen: u32, message: &[u8; SIZE]) -> bool;
}

/// To init. `false`: the queue is full. The same request comes again in a later turn.
pub trait Session {
    /// The account that signed in and the lock epoch in which that began. Init binds
    /// the session only while that is still the epoch.
    fn open(&mut self, account: u64, epoch: u64) -> bool;
    /// The answer of init to an open: its epoch, and whether the session is bound. An
    /// answer with an earlier epoch is of a sign-in that a lock ended.
    fn opened(&mut self) -> Option<(u64, bool)>;
    /// `epoch`: of this turn; init drops a request from before a lock. The epoch of a later
    /// turn shows that it is done. Without that the service is
    /// unavailable until a restart.
    fn lock(&mut self, epoch: u64) -> bool;
}

/// The entropy source is that of the kernel. Without all the sources that it requires no
/// account can be made and, without a random ticket, nobody signs in.
pub trait Machine: keyring_core::EntropySource {
    /// Waits for a message, for at most one tick, and reads the clock and the epoch.
    fn wait(&mut self) -> Turn;
    /// Of the running boot, so that first use can refuse before it shows a recovery key.
    /// The TPM decides: an enrolment reads PCR 13 itself.
    fn branch(&mut self) -> Option<Branch>;
    /// The recovery copy runs because no installed copy can start. Only for the page
    /// that says so: nothing is refused or permitted for it.
    fn recovery_copy(&mut self) -> bool;
    /// The memory in which a password becomes a key is there. Without it nobody signs in, and
    /// there is no weaker way.
    fn roomy(&mut self) -> bool;
    /// The TPM has no P-384. Only for the advice at a new password.
    fn older_chip(&mut self) -> bool;
    /// The kernel is the recovery environment: only a recovery key and a new password.
    fn recovery(&mut self) -> bool;
    /// Asks the kernel for one start of the recovery environment. `Some(true)`: the disk
    /// holds the request. `None`: not known yet, so call again.
    fn ask_recovery(&mut self) -> Option<bool>;
}

/// An unlock that init has not confirmed.
struct Opening {
    attempt: Verification,
    /// Init took the request.
    asked: bool,
    /// When to give up.
    until: u64,
}

/// A lock that is not complete. The service never stops asking for it.
struct Locking {
    /// When to ask init, again if necessary.
    ask: u64,
    /// When the screen hears that it failed; `None` after that.
    until: Option<u64>,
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
    opening: Option<Opening>,
    locking: Option<Locking>,
    /// The person asked for the list of a store that could not be read.
    read_again: bool,
    /// The TPM accepted the secret of the check that runs. What fails after that has the
    /// [`Cause`] of a silent TPM: another one would show that the password was right.
    unsealed: bool,
}

impl<R, S: Screen, I: Session, M: Machine> Desk<R, S, I, M> {
    fn now(&self) -> u64 {
        self.turn.map_or(0, |turn| turn.now)
    }

    fn deadline(&self) -> u64 {
        self.now().saturating_add(WAIT_SECS * self.hz)
    }

    fn stored_by(&self) -> u64 {
        self.now().saturating_add(STORE_SECS * self.hz)
    }

    /// One turn without the TPM and the disk. Returns the task that the screen asked
    /// for, which never happens while another one runs.
    fn turn(&mut self) -> Option<Step> {
        let turn = self.machine.wait();
        let last = self.turn.replace(turn);
        if last.map(|last| last.screen) != Some(turn.screen) {
            // Nobody is left who asked for this session.
            if let Some(opening) = self.opening.take() {
                let step = self.service.unlocked(opening.attempt, turn.now, false);
                self.follow(step);
            }
            let step = self.service.rebind(turn.screen);
            self.follow(step);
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
            && matches!(self.service.store(), Store::Unreadable(_));
        let step = self
            .service
            .request(sender, turn.now, turn.epoch, &mut message);
        match step {
            Step::Verify { .. } | Step::Draw | Step::Enrol { .. } | Step::Renew { .. } => {
                return Some(step)
            }
            step => self.follow(step),
        }
        self.send(turn.now);
        None
    }

    fn follow(&mut self, step: Step) {
        match step {
            Step::Reply(reply) => self.reply(Some(reply)),
            Step::Unlock(attempt) => {
                self.opening = Some(Opening {
                    attempt,
                    asked: false,
                    until: self.deadline(),
                });
            }
            Step::Lock => {
                self.opening = None;
                self.locking = Some(Locking {
                    ask: self.now(),
                    until: Some(self.deadline()),
                });
            }
            Step::Recover => {
                let asked = self.machine.ask_recovery();
                let reply = self.service.recovery_asked(self.now(), asked);
                self.reply(reply);
            }
            Step::Drop
            | Step::Verify { .. }
            | Step::Draw
            | Step::Enrol { .. }
            | Step::Renew { .. } => {}
        }
    }

    fn tell_init(&mut self, now: u64) {
        let given_up = now.saturating_add(WAIT_SECS * self.hz);
        let epoch = self.turn.map_or(0, |turn| turn.epoch);
        if let Some(Locking { ask, until }) = &mut self.locking {
            if now >= *ask && self.session.lock(epoch) {
                // Once while the screen waits: a second request could end the next
                // session. After that there is none, so asking again is safe.
                (*ask, *until) = match until {
                    Some(_) => (u64::MAX, Some(given_up)),
                    None => (now.saturating_add(self.hz), None),
                };
            }
            if until.take_if(|until| now >= *until).is_some() {
                *ask = now;
                let reply = self.service.lock_done(now, false);
                self.reply(reply);
            }
        }
        // An answer without an unlock that waits for it is dropped here.
        let answer = self.session.opened();
        let Some(mut opening) = self.opening.take() else {
            return;
        };
        let Some((account, epoch)) = self.service.unlocking() else {
            return;
        };
        let bound = answer.filter(|(of, _)| opening.asked && *of == epoch);
        if bound.is_some() || now >= opening.until {
            // An answer that comes too late ends the attempt as none does.
            let bound = now < opening.until && bound.is_some_and(|(_, bound)| bound);
            let step = self.service.unlocked(opening.attempt, now, bound);
            self.follow(step);
        } else {
            opening.asked = opening.asked || self.session.open(account, epoch);
            self.opening = Some(opening);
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
            // It may have waited for a long time in the full queue.
            self.service.recheck(now, &mut self.replies[0]);
            let screen = self.turn.map_or(0, |turn| turn.screen);
            if !self.screen.reply(screen, &self.replies[0]) {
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
        // `Service` answers BUSY to these while a task of its own runs. They still come while
        // the disk is read or older records are deleted, and to a first use after the screen
        // that waited for a key ended. Nothing was tried, so no secret was wrong.
        let refused = match step {
            None => return,
            Some(Step::Verify { .. }) => self.service.unchecked(now, None),
            Some(Step::Draw) => self.service.offered(now, Err(None)),
            Some(Step::Renew { .. }) => self.service.renewed(now, Err(None)),
            Some(_) => self.service.enrolled(now, Err(None)),
        };
        self.reply(refused);
    }
}

/// The TPM of a task. Once a lock, a cancel or another screen withdrew the task, no other
/// operation begins: the outcome would open nothing.
struct Watched<'a, T, R, S, I, M> {
    tpm: &'a mut T,
    desk: &'a mut Desk<R, S, I, M>,
}
impl<T: Tpm, R, S: Screen, I: Session, M: Machine> Tpm for Watched<'_, T, R, S, I, M> {
    fn run(&mut self, op: Op, request: &[u8], reply: &mut [u8]) -> Result<(), Fault> {
        if self.desk.service.withdrawn() {
            return Err(Fault::Unavailable);
        }
        let result = self.tpm.run(op, request, reply);
        self.desk.unsealed |= op == Op::Unseal && result.is_ok();
        self.desk.go_on();
        let locked_out =
            matches!(result, Err(Fault::Refused(rc)) if refusal(rc) == Refusal::Lockout);
        if locked_out && !self.desk.service.withdrawn() {
            let mut seconds = [0; Op::Interval.reply_len()];
            let told = self.tpm.run(Op::Interval, &[], &mut seconds);
            let seconds = told.ok().map(|()| u32::from_le_bytes(seconds));
            self.desk.service.locked_out(seconds);
            self.desk.go_on();
        }
        result
    }
}

impl<T: Derive, R, S: Screen, I: Session, M: Machine> Derive for Watched<'_, T, R, S, I, M> {
    /// Nobody can stop it halfway. So afterwards the lock, the cancel and the
    /// screen count again, before the TPM gets the key: that costs no attempt.
    fn derive(
        &mut self,
        secret: &[u8],
        salt: &[u8; KEY_BYTES],
    ) -> Result<protector::Secret, Fault> {
        if self.desk.service.withdrawn() {
            return Err(Fault::Unavailable);
        }
        let key = self.tpm.derive(secret, salt);
        self.desk.go_on();
        if self.desk.service.withdrawn() {
            return Err(Fault::Unavailable);
        }
        key
    }
}

pub struct AuthService<R, S, I, M> {
    desk: Desk<R, S, I, M>,
    drbg: Option<Drbg>,
    /// A source repeated itself. That is a fault, so it is not asked again before a restart.
    stuck: bool,
    places: [Place; 2],
    /// A load that took too long can still be answered. That answer is too old.
    late: bool,
    /// A save got no answer in time: it can still be carried out.
    unanswered: bool,
    /// In the trial of an update: all that a sign-in needs gave a good answer, and nothing
    /// failed since; or when to ask again.
    ready: Result<(), u64>,
    /// A password just opened the account: older records can go.
    replaced: bool,
    /// The recovery record that the key opened: a new set gets no other one.
    opened: Option<[u8; RCV_BYTES]>,
}

impl<R: Records, S: Screen, I: Session, M: Machine> AuthService<R, S, I, M> {
    /// `hz`: the ticks in a second.
    pub fn new(hz: u64, records: R, screen: S, session: I, mut machine: M) -> Self {
        let trial = machine.branch() == Some(Branch::Open);
        let recovery_copy = machine.recovery_copy();
        let service = Service::new(hz, 0, false)
            .without_keys()
            .in_update_trial(trial)
            .in_recovery_copy(recovery_copy)
            .on_older_chip(machine.older_chip());
        let service = match machine.recovery() {
            true => service.for_recovery(),
            false => service,
        };
        Self {
            desk: Desk {
                service,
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
                unsealed: false,
            },
            drbg: None,
            stuck: false,
            places: [const { Place::EMPTY }; 2],
            late: false,
            unanswered: false,
            ready: Err(0),
            replaced: false,
            opened: None,
        }
    }

    /// In the trial of an update: whether a person could sign in with this release, or make
    /// the first account after the next start: 0 no, 1 yes, 2 yes and there is no account.
    pub fn works(&self) -> u64 {
        if self.ready.is_err() || self.desk.service.store() != Store::Read {
            return 0;
        }
        1 + u64::from(self.nothing())
    }

    /// Resumes an initial pending read once a second. Only an open update trial and the
    /// recovery environment also ask the random device and the TPM whether they can work.
    fn ask_ready(&mut self, tpm: &mut impl Tpm) {
        let now = self.desk.now();
        let recovery = self.desk.machine.recovery();
        let trial = recovery || self.desk.machine.branch() == Some(Branch::Open);
        if (trial || self.desk.service.store() == Store::Reading)
            && self.ready.is_err_and(|again| now >= again)
        {
            let read = if self.desk.service.store() == Store::Reading {
                self.read_accounts()
            } else {
                self.load(false).is_ok()
            };
            // An update that cannot sign anybody in here is not confirmed.
            let ready =
                trial && self.desk.machine.roomy() && (self.drbg.is_some() || self.seed()) && read;
            let answers = match recovery {
                true => protector::answers_in_recovery,
                false => protector::answers,
            };
            self.ready = match ready && answers(tpm) {
                true => Ok(()),
                false => Err(self.desk.now().saturating_add(self.desk.hz)),
            };
        }
    }

    /// Call it without end. It returns after one message and the task of that message.
    pub fn turn(&mut self, tpm: &mut (impl Tpm + Derive)) {
        let mut step = self.desk.turn();
        if core::mem::take(&mut self.desk.read_again) {
            self.read_accounts();
        }
        // The secrets stay in place: a move would leave a copy.
        let reply = match step {
            None => return self.ask_ready(tpm),
            Some(Step::Verify {
                verification,
                account,
                method,
                ref mut secret,
            }) => {
                self.desk.unsealed = false;
                let missing = if !self.desk.machine.roomy() {
                    // Not with a recovery key either: the new password would need it.
                    Some(Some(Cause::LittleMemory))
                } else if !(self.drbg.is_some() || self.seed()) {
                    Some(Some(Cause::NoRandom))
                } else {
                    let until = self.desk.now() + CHECK_SECS * self.desk.hz;
                    let read = self.load_by(until, true);
                    // A recovery key gets the same answer without records that can be read.
                    let unread = read.is_err()
                        || match method {
                            Method::Recovery => self.places.iter().any(newer),
                            _ => current(&self.places).is_err(),
                        };
                    unread.then(|| Some(self.fault(&read)))
                };
                if let Some(cause) = missing {
                    secret.wipe();
                    // A person who withdraws ends the read too: that is no fault.
                    if !self.desk.service.withdrawn() {
                        self.ready = Err(self.desk.now().saturating_add(self.desk.hz));
                    }
                    let reply = self.desk.service.unchecked(self.desk.now(), cause);
                    self.desk.reply(reply);
                    self.desk.send(self.desk.now());
                    return;
                }
                let unsealed = self.check(tpm, account, method, secret);
                secret.wipe();
                let mut ticket = [0; TICKET];
                if let Some(drbg) = self.drbg.as_mut().filter(|_| unsealed.is_ok()) {
                    drbg.fill(&mut ticket);
                }
                let now = self.desk.now();
                if matches!(unsealed, Err(Error::Tpm(_))) && !self.desk.service.withdrawn() {
                    self.ready = Err(now.saturating_add(self.desk.hz));
                }
                let shown = !self.desk.unsealed;
                // A start that tries an update changes no records.
                self.replaced = method == Method::Password
                    && unsealed.is_ok()
                    && self.desk.machine.branch() == Some(Branch::Closed);
                let service = &mut self.desk.service;
                let reply = match &unsealed {
                    Ok(unsealed) => service.verified(verification, now, Some(unsealed), ticket),
                    Err(Error::WrongSecret) => service.verified(verification, now, None, ticket),
                    // The TPM locks out by itself, another start has no approval, or the
                    // TPM or a record failed: the secret was not found wrong.
                    // Once the TPM took the password, any failure looks like a silent TPM.
                    Err(error) if shown => service.unchecked(now, cause(error)),
                    Err(_) => service.unchecked(now, Some(Cause::TpmSilent)),
                };
                ticket.zeroize();
                reply
            }
            Some(Step::Draw) => {
                let key = match self.desk.machine.branch() {
                    Some(Branch::Open | Branch::Sealed) => Err(Some(Cause::TrialStart)),
                    None => Err(Some(Cause::NotApproved)),
                    Some(Branch::Closed) => {
                        // Nobody writes a key down when the TPM is silent or this start
                        // cannot make an account.
                        let desk = &mut self.desk;
                        protector::admits(&mut Watched { tpm, desk })
                            .map_err(|error| cause(&error))
                            .and_then(|()| {
                                self.seed()
                                    .then_some(self.drbg.as_mut())
                                    .flatten()
                                    .map(RecoveryKey::generate)
                                    .ok_or(Some(Cause::NoRandom))
                            })
                    }
                };
                self.desk.service.offered(self.desk.now(), key)
            }
            Some(Step::Enrol {
                name,
                ref mut secret,
                ref mut key,
            }) => {
                let account = self.create(tpm, name, secret, key);
                self.desk.service.enrolled(self.desk.now(), account)
            }
            Some(Step::Renew {
                account,
                ref mut secret,
            }) => {
                let renewed = self.renew(tpm, account, secret);
                secret.wipe();
                self.desk.service.renewed(self.desk.now(), renewed)
            }
            Some(_) => return,
        };
        self.desk.reply(reply);
        self.desk.send(self.desk.now());
        if core::mem::take(&mut self.replaced) {
            self.finish_renewal();
        }
    }

    /// The first sign-in with a new password: the TPM refuses the older records from now on.
    /// This only cleans up, so a failure waits for the next sign-in.
    fn finish_renewal(&mut self) {
        let sides = sides(&self.places);
        let Ok((_, _, Pending::Resume(older))) = sides.and_then(|sides| chosen(&sides)) else {
            return;
        };
        let place = older as usize;
        let revision = self.places[place].revision;
        self.desk.records.save(place, revision, &[]);
        self.saved();
    }

    /// Stores records in which `secret` is the new password. `Ok`: they are stored. An error:
    /// they are certainly not, and the old password still counts.
    #[inline(never)]
    fn renew(
        &mut self,
        tpm: &mut (impl Tpm + Derive),
        account: u64,
        secret: &mut Secret,
    ) -> Result<(), Option<Cause>> {
        let mut record = [0; side::SIDE_MAX];
        let made = self.remake(tpm, account, secret, &mut record);
        // No secret waits for the save, which can take long.
        secret.wipe();
        // Nor what the moves of the derived key and of `U` left below this frame.
        #[cfg(all(target_arch = "x86_64", target_os = "none"))]
        nieuw_os_sdk_runtime::native::erase_stack();
        let (place, length) = made?;
        if self.desk.service.stopped() {
            return Err(None);
        }
        let record = &record[..length];
        let revision = self.places[place].revision;
        self.desk.records.save(place, revision, record);
        // Two passwords could count now, so there is no answer until the disk tells which.
        // The disk answers a save once: only while that answer is due, wait for it again.
        self.saved();
        while self.load(false).is_err() || self.unanswered {
            self.desk.go_on();
            if self.unanswered {
                self.saved();
            }
        }
        self.holds(place, record)
            .then_some(())
            .ok_or(Some(Cause::Disk))
    }

    /// The records for the new password, not stored yet: their place and length.
    #[inline(never)]
    fn remake(
        &mut self,
        tpm: &mut (impl Tpm + Derive),
        account: u64,
        secret: &Secret,
        record: &mut [u8; side::SIDE_MAX],
    ) -> Result<(usize, usize), Option<Cause>> {
        let read = self.load(true);
        let u = self.desk.service.renewal_secret().cloned().ok_or(None)?;
        if read.is_err() || self.places.iter().any(newer) {
            return Err(Some(self.fault(&read)));
        }
        if !self.seed() {
            return Err(Some(Cause::NoRandom));
        }
        let drbg = self.drbg.as_mut().ok_or(None)?;
        let sides = sides(&self.places).map_err(|_| Some(Cause::Records))?;
        let (side, state, pending) = chosen(&sides).map_err(|_| Some(Cause::Records))?;
        if state.account != account {
            return Err(Some(Cause::Records));
        }
        let desk = &mut self.desk;
        let tpm = &mut Watched { tpm, desk };
        let mut from = side;
        let password = secret.as_bytes();
        let mut set = protector::renew(tpm, drbg, &sides[from as usize], &u, password);
        // Only the record that the key opened can go on: this read is a later one.
        let known = |side: Side| {
            let record = sides[side as usize][3];
            record.is_some_and(|record| self.opened.is_some_and(|known| record == known))
        };
        // Forgotten again before the first sign-in: the counter still is that of the older
        // records. The new ones replace those that nobody signed in with.
        if let (Err(Error::NotApproved), Pending::Resume(older)) = (&set, pending) {
            from = older;
            set = protector::renew(tpm, drbg, &sides[from as usize], &u, password);
        }
        let set = set.map_err(|error| cause(&error))?;
        if !known(from) {
            return Err(Some(Cause::Records));
        }
        let length = side::pack(&set.slots(), record).map_err(|_| None)?;
        Ok((from.other() as usize, length))
    }

    fn holds(&self, place: usize, record: &[u8]) -> bool {
        let stored = &self.places[place];
        stored.presence == Presence::Present(record.len())
            && stored.bytes[..record.len()] == *record
    }

    /// Mixes new entropy in. `false`: there is none.
    fn seed(&mut self) -> bool {
        use keyring_core::HealthFailure::{Proportion, Repetition, SecondRepetition};
        if self.stuck {
            return false;
        }
        let seeded = keyring_core::seed(&mut self.desk.machine, &mut self.drbg);
        self.stuck = matches!(seeded, Err(Repetition | Proportion | SecondRepetition));
        seeded.is_ok()
    }

    /// Reads both places as they are now. With `withdraw` it ends as soon as nobody
    /// waits for the task any more.
    fn load(&mut self, withdraw: bool) -> Result<(), StoreError> {
        self.load_by(self.desk.stored_by(), withdraw)
    }

    fn load_by(&mut self, until: u64, withdraw: bool) -> Result<(), StoreError> {
        loop {
            match self.desk.records.load(&mut self.places) {
                Some(_) if self.late => self.late = false,
                Some(result) => return result,
                None if self.desk.now() >= until || (withdraw && self.desk.service.withdrawn()) => {
                    self.late = true;
                    return Err(if withdraw && self.desk.service.withdrawn() {
                        StoreError::Failed
                    } else {
                        StoreError::Pending
                    });
                }
                None => self.desk.go_on(),
            }
        }
    }

    /// Both places are certainly empty.
    fn empty(&self) -> bool {
        self.places
            .iter()
            .all(|place| place.presence == Presence::Absent)
    }

    fn read_accounts(&mut self) -> bool {
        if !self.desk.machine.roomy() {
            let cause = Cause::LittleMemory;
            self.desk.service.set_store(Store::Unreadable(cause));
            return false;
        }
        self.desk.service.set_store(Store::Reading);
        if self.unanswered {
            self.saved();
        }
        let read = self.load(false);
        let store = match current(&self.places) {
            _ if read == Err(StoreError::Pending) => Store::Reading,
            _ if read.is_err() => self.unreadable(&read),
            Ok((_, state)) if self.desk.service.add_account(state.account, state.name) => {
                Store::Read
            }
            _ if self.nothing() => Store::Read,
            _ => self.unreadable(&read),
        };
        self.desk.service.set_store(store);
        store == Store::Read
    }

    /// `U` when the secret opens the records just read, of `account`. The work is the same for an
    /// account that does not exist: `Service` refuses that one. `WrongSecret` for every
    /// guess that was found wrong; only that one counts.
    #[inline(never)]
    fn check(
        &mut self,
        tpm: &mut (impl Tpm + Derive),
        account: u64,
        method: Method,
        secret: &Secret,
    ) -> Result<protector::Secret, Error> {
        if method == Method::Recovery {
            let found = current(&self.places).ok();
            let found = found.filter(|(_, state)| state.account == account);
            let slots = found.as_ref().map(|(slots, _)| slots);
            let u = protector::check_key(slots, secret.as_bytes())?;
            self.opened = slots.and_then(|slots| slots[3]?.try_into().ok());
            return Ok(u);
        }
        let (slots, state) = current(&self.places)?;
        let unsealed = match method {
            Method::Password => {
                let desk = &mut self.desk;
                protector::unlock(&mut Watched { tpm, desk }, &slots, secret.as_bytes())?
            }
            // No account has a PIN.
            Method::LocalPin | Method::Recovery => return Err(Error::WrongSecret),
        };
        if state.account != account {
            return Err(Error::WrongSecret);
        }
        Ok(unsealed)
    }

    /// The new account, once its records are stored and read back. An error: it was not
    /// made, or nobody can tell; the list is then read again before it is answered.
    #[inline(never)]
    fn create(
        &mut self,
        tpm: &mut (impl Tpm + Derive),
        name: Name,
        secret: &mut Secret,
        key: &mut RecoveryKey,
    ) -> Result<u64, Option<Cause>> {
        let mut record = [0; side::SIDE_MAX];
        let made = self.make(tpm, name, secret, key, &mut record);
        // No secret waits for the save, which can take long.
        secret.wipe();
        key.wipe();
        // Nor what the moves of the derived key and of `U` left below this frame.
        #[cfg(all(target_arch = "x86_64", target_os = "none"))]
        nieuw_os_sdk_runtime::native::erase_stack();
        let (number, length) = made?;
        if self.desk.service.stopped() {
            return Err(None);
        }
        let stored = self.store(&record[..length]);
        stored.then_some(number).ok_or(Some(Cause::Disk))
    }

    /// Makes the records of a new account in `record`; returns its number and their
    /// length. Both ways in were tried with them.
    #[inline(never)]
    fn make(
        &mut self,
        tpm: &mut (impl Tpm + Derive),
        name: Name,
        secret: &Secret,
        key: &RecoveryKey,
        record: &mut [u8; side::SIDE_MAX],
    ) -> Result<(u64, usize), Option<Cause>> {
        let read = self.load(true);
        if self.desk.service.stopped() {
            return Err(None);
        }
        if read.is_err() || !self.empty() {
            self.desk.service.set_store(self.unreadable(&read));
            return Err(Some(self.fault(&read)));
        }
        if !self.seed() {
            return Err(Some(Cause::NoRandom));
        }
        let drbg = self.drbg.as_mut().ok_or(None)?;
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
        };
        let desk = &mut self.desk;
        let tpm = &mut Watched { tpm, desk };
        let password = secret.as_bytes();
        let set = protector::enrol(tpm, drbg, &new, password, (key_number, key));
        let (set, _) = set.map_err(|error| cause(&error))?;
        // Each of these also opens the epoch secret, so both give the same key.
        protector::unlock(tpm, &set.slots(), password).map_err(|error| cause(&error))?;
        protector::recover(&set.slots(), key).map_err(|_| None)?;
        let length = side::pack(&set.slots(), record).map_err(|_| None)?;
        Ok((number, length))
    }

    /// Waits for the answer to the last save.
    fn saved(&mut self) -> Option<Result<(), StoreError>> {
        let until = self.desk.stored_by();
        loop {
            match self.desk.records.saved() {
                None if self.desk.now() < until => self.desk.go_on(),
                answer => {
                    self.unanswered = answer.is_none();
                    return answer;
                }
            }
        }
    }

    /// Whether `record` is stored now, which only reading can tell.
    fn store(&mut self, record: &[u8]) -> bool {
        self.desk.records.save(0, self.places[0].revision, record);
        self.saved();
        let read = self.load(false);
        let same = read.is_ok() && self.holds(0, record);
        if !same && !(read.is_ok() && self.nothing()) {
            self.desk.service.set_store(self.unreadable(&read));
        }
        same
    }

    /// Why the places just read are no list. Empty ones are: a save without an answer can
    /// still come, so the disk is to blame.
    fn unreadable(&self, read: &Result<(), StoreError>) -> Store {
        Store::Unreadable(if read.is_ok() && self.empty() {
            Cause::Disk
        } else {
            self.fault(read)
        })
    }

    /// Why the places just read cannot be used. One place of a newer version is enough:
    /// the other one can be old or damaged, and neither says what is stored now.
    fn fault(&self, read: &Result<(), StoreError>) -> Cause {
        match read {
            Ok(()) if self.places.iter().any(newer) => Cause::Newer,
            Ok(()) => Cause::Records,
            Err(StoreError::Newer) => Cause::Newer,
            Err(_) => Cause::Disk,
        }
    }

    /// The disk just read has no account and gets none: an empty place proves nothing
    /// while a save without an answer can still come.
    fn nothing(&self) -> bool {
        self.empty() && !self.unanswered
    }
}

fn newer(place: &Place) -> bool {
    let Presence::Present(length) = place.presence else {
        return false;
    };
    let side = place.bytes.get(..length).map(side::unpack);
    matches!(side, Some(Err(O2Error::Newer)))
}

/// What the screen can tell about a failure. The caller tells another one once the TPM has
/// accepted the secret.
fn cause(error: &Error) -> Option<Cause> {
    match error {
        Error::WrongSecret | Error::Full | Error::NeedsPassword => None,
        Error::Lockout => Some(Cause::TpmLockout),
        Error::NotApproved => Some(Cause::NotApproved),
        Error::TpmChanged | Error::Records(_) => Some(Cause::Records),
        Error::Tpm(Fault::OtherStart) => Some(Cause::NotApproved),
        Error::Tpm(Fault::SignedIn) => Some(Cause::SignedIn),
        Error::Tpm(Fault::Absent) => Some(Cause::NoTpm),
        Error::Tpm(Fault::NoRandom) => Some(Cause::NoRandom),
        Error::Tpm(Fault::LittleMemory) => Some(Cause::LittleMemory),
        Error::Tpm(_) => Some(Cause::TpmSilent),
    }
}

/// The records with which the account signs in. A place that is damaged or holds no side
/// does not stop the other one: whoever can do that can also delete it, and the TPM decides
/// anyway. A side of a newer version does.
fn current(places: &[Place; 2]) -> Result<(Slots<'_>, State), O2Error> {
    let sides = sides(places)?;
    let (side, state, _) = chosen(&sides)?;
    Ok((sides[side as usize], state))
}

fn sides(places: &[Place; 2]) -> Result<[Slots<'_>; 2], O2Error> {
    let mut sides: [Slots; 2] = [[None; 4]; 2];
    for (slots, place) in sides.iter_mut().zip(places) {
        if let Presence::Present(length) = place.presence {
            let bytes = place.bytes.get(..length).ok_or(O2Error::Format)?;
            *slots = match side::unpack(bytes) {
                Err(O2Error::Newer) => return Err(O2Error::Newer),
                side => side.unwrap_or([None; 4]),
            };
        }
    }
    Ok(sides)
}

/// The side that counts, and what the older one still waits for.
fn chosen(sides: &[Slots; 2]) -> Result<(Side, State, Pending), O2Error> {
    let state = sides.iter().find_map(|slots| slots[0]);
    let account = State::decode(state.ok_or(O2Error::NoSet)?)?.account;
    // No session of this service changes the keys of a document: that revision is 0.
    let selection = select(&sides[0], &sides[1], account, 0)?;
    Ok((selection.side, selection.state, selection.pending))
}
