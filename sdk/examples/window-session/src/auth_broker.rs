//! The screen's side of a sign-in: `AuthBroker` and `ProfileEnrolment` over AUTH1
//! messages, as docs/implementation/SIGN-IN-CONTRACT.md section 3 lists them.
//!
//! One request runs at a time. After a lock, a timeout or a withdrawal only LOCK is sent
//! until the service says that it is locked, so nothing of before can open a session.
use crate::{
    session::{
        AccountId, AuthBroker, AuthFailure, AuthMethod, AuthRequest, BrokerReply, BrokerTicket,
        RetryPolicy,
    },
    shell::{EnrolFailure, EnrolReply, ListedAccount, ProfileEnrolment, Shell, Unread},
};
use auth_core::wire::{self, Cause, Method, Reason, ENTRY, MAX_ACCOUNTS, MAX_NAME, SIZE};
use core::cell::RefCell;
use keyring_core::o2::rk::RecoveryKey;
use zeroize::{Zeroize, Zeroizing};

/// Before a request that found the service busy goes again.
const AGAIN_MS: u64 = 100;
/// The state in which the service has stopped until a restart.
const STOPPED: u8 = auth_core::State::Unavailable as u8;
const NOBODY: AccountId = match AccountId::new(u64::MAX) {
    Some(id) => id,
    None => panic!(),
};

pub type Bytes = Zeroizing<[u8; SIZE]>;
/// The messages of the present service process only.
pub trait Channel {
    /// Another value: another process, or 0 for none.
    fn peer(&mut self) -> u64;
    /// `false`: the queue is full.
    fn send(&mut self, message: &[u8; SIZE]) -> bool;
    fn receive(&mut self) -> Option<Bytes>;
}

#[derive(Clone, Copy)]
enum Ask {
    Verify(AuthRequest),
    Activate(AuthRequest),
    Enrol,
    Extend,
    Confirm,
    /// The recovery key in a recovery start.
    Key,
    Renew,
    /// One start of the recovery environment.
    Recover,
    List,
    Lock,
}
#[derive(Clone, Copy)]
struct Pending {
    ask: Ask,
    id: u64,
    sent: bool,
    /// Not before this moment.
    from: u64,
}
#[derive(Clone, Copy)]
struct Entry {
    id: AccountId,
    name: [u8; MAX_NAME],
    length: usize,
}
struct Desk<C> {
    channel: C,
    peer: u64,
    now: u64,
    last: u64,
    pending: Option<Pending>,
    /// The bytes of `pending`, all zero without one. They never move, because erasing a
    /// moved password leaves the first copy behind.
    message: [u8; SIZE],
    /// The person asked for the list while something else ran.
    list: bool,
    /// The service has a password or a recovery key of a new account, or what the key of
    /// an existing one opened.
    enrolling: Option<u64>,
    /// The right key gave it, for one new password.
    ticket: Option<Zeroizing<[u8; wire::TICKET]>>,
    stopped: bool,
    /// The last reply said that this start tries an update.
    update_trial: bool,
    /// A reply said that the recovery copy runs.
    recovery_copy: bool,
    /// A reply said that this is a recovery start.
    recovery_start: bool,
    /// A reply said that the TPM is an older one.
    older_chip: bool,
    accounts: [Option<Entry>; MAX_ACCOUNTS],
    listed: usize,
    /// `accounts` is the whole list, and no account was made since the service sent it.
    complete: bool,
}

/// What [`Broker::pump`] has for the shell.
enum Answer {
    Broker(BrokerReply),
    Key(Bytes, usize),
    Extension(Option<(u8, u64)>),
    Created(AccountId),
    Failed(EnrolFailure),
    KeyRight,
    Renewed,
    /// Whether the disk holds the request for a recovery start.
    Recovery(bool),
    /// No new password, and when the service listens again.
    Refused(EnrolFailure, Option<RetryPolicy>),
    Accounts(Option<RetryPolicy>),
    Unread(Option<Cause>),
}

pub struct Broker<C>(RefCell<Desk<C>>);
impl<C: Channel> Broker<C> {
    pub const fn new(channel: C) -> Self {
        Self(RefCell::new(Desk {
            channel,
            peer: 0,
            now: 0,
            last: 0,
            pending: None,
            message: [0; SIZE],
            list: false,
            enrolling: None,
            ticket: None,
            stopped: false,
            update_trial: false,
            recovery_copy: false,
            recovery_start: false,
            older_chip: false,
            accounts: [None; MAX_ACCOUNTS],
            listed: 0,
            complete: false,
        }))
    }

    /// The account of this computer while the service lists exactly one.
    pub fn only_account(&self) -> Option<AccountId> {
        let desk = self.0.borrow();
        (desk.complete && desk.listed == 1)
            .then(|| desk.accounts[0].map(|entry| entry.id))
            .flatten()
    }

    /// Once per turn of the compositor. Returns whether the shell changed.
    /// Not inlined, as `ask` and `turn`: what they leave on the stack is erased after each turn.
    #[inline(never)]
    pub fn pump<B: AuthBroker, E: ProfileEnrolment>(
        &self,
        now_ms: u64,
        shell: &mut Shell<B, E>,
    ) -> bool {
        let mut changed = false;
        loop {
            // The shell calls the broker again from an answer, so nothing is borrowed then.
            let answer = self.0.borrow_mut().turn(now_ms);
            changed |= match answer {
                None => return changed | shell.show_recovery_copy(),
                Some(Answer::Broker(reply)) => shell.broker_reply(reply),
                // Bytes that are no text are no key either: the shell refuses the reply.
                Some(Answer::Key(text, length)) => shell.enrolment_reply(EnrolReply::Key(
                    core::str::from_utf8(&text[..length]).unwrap_or(""),
                )),
                Some(Answer::Extension(answer)) => shell.extension_reply(answer),
                Some(Answer::Created(id)) => shell.enrolment_reply(EnrolReply::Created(id)),
                Some(Answer::Failed(failure)) => shell.enrolment_reply(EnrolReply::Failed(failure)),
                Some(Answer::KeyRight) => shell.enrolment_reply(EnrolReply::KeyRight),
                Some(Answer::Recovery(asked)) => shell.recovery_reply(asked),
                Some(Answer::Renewed) => shell.enrolment_reply(EnrolReply::Renewed),
                Some(Answer::Refused(failure, retry)) => {
                    shell.enrolment_reply(EnrolReply::Refused(failure, retry))
                }
                Some(Answer::Unread(cause)) => shell.accounts_unknown(match cause {
                    Some(Cause::Disk) => Unread::Drive,
                    Some(Cause::Records) => Unread::Damaged,
                    Some(Cause::Newer) => Unread::Newer,
                    Some(Cause::LittleMemory) => Unread::LittleMemory,
                    _ => Unread::Unknown,
                }),
                Some(Answer::Accounts(retry)) => {
                    let (accounts, count) = {
                        let desk = self.0.borrow();
                        (desk.accounts, desk.listed)
                    };
                    // Every place below `count` is filled; the others are not shown.
                    let list = accounts.each_ref().map(|entry| {
                        let (id, name) = entry.as_ref().map_or((NOBODY, ""), |entry| {
                            let name = core::str::from_utf8(&entry.name[..entry.length]);
                            (entry.id, name.unwrap_or(""))
                        });
                        ListedAccount { id, name, retry }
                    });
                    shell.accounts_reply(Some(&list[..count]))
                }
            };
        }
    }
}

impl<C: Channel> Desk<C> {
    #[inline(never)]
    fn ask(&mut self, ask: Ask, message: impl FnOnce(u64) -> Option<[u8; SIZE]>) -> bool {
        self.last += 1;
        let Some(message) = message(self.last).map(Zeroizing::new) else {
            return false;
        };
        self.message.copy_from_slice(&*message);
        self.pending = Some(Pending {
            ask,
            id: self.last,
            sent: false,
            from: 0,
        });
        true
    }

    /// Whatever ran is over for the screen; the service must end it as well.
    fn withdraw(&mut self) {
        self.list |= matches!(&self.pending, Some(Pending { ask: Ask::List, .. }));
        (self.enrolling, self.ticket) = (None, None);
        self.ask(Ask::Lock, |id| {
            wire::request(wire::LOCK, id, &(Reason::User as u64).to_le_bytes())
        });
    }

    fn ask_list(&mut self) {
        let start = self.listed as u64;
        self.ask(Ask::List, |id| {
            wire::request(wire::LIST, id, &start.to_le_bytes())
        });
    }

    #[inline(never)]
    fn turn(&mut self, now: u64) -> Option<Answer> {
        let answer = self.step(now);
        if self.pending.is_none() {
            self.message.zeroize();
        }
        answer
    }
    fn step(&mut self, now: u64) -> Option<Answer> {
        self.now = now;
        let peer = self.channel.peer();
        if peer != self.peer {
            // Init completed a lock before the kernel started the new process.
            (self.peer, self.stopped) = (peer, false);
            let enrolling = core::mem::take(&mut self.enrolling);
            self.ticket = None;
            match self.pending.take().map(|pending| pending.ask) {
                Some(Ask::Verify(request) | Ask::Activate(request)) => {
                    return Some(Answer::Broker(BrokerReply::denied(
                        request,
                        AuthFailure::ServiceFailure,
                    )))
                }
                Some(Ask::List) => self.list = true,
                // It may have been stored before the service ended.
                Some(Ask::Renew) => return Some(Answer::Refused(EnrolFailure::Unknown, None)),
                // The disk may hold it. Asking again shows that without a second write.
                Some(Ask::Recover) => return Some(Answer::Recovery(false)),
                _ if enrolling.is_some() => return Some(Answer::Failed(EnrolFailure::Rejected)),
                _ => {}
            }
        }
        while let Some(bytes) = self.channel.receive() {
            let Some((op, id, status, snapshot, extra)) = wire::decode_reply(&bytes) else {
                continue;
            };
            let Some(pending) = self.pending.take_if(|pending| {
                pending.sent && pending.id == id && self.message[0] == op & !wire::REPLY
            }) else {
                continue;
            };
            self.stopped |= snapshot.state == STOPPED;
            self.update_trial = snapshot.flags & wire::UPDATE_TRIAL != 0;
            self.recovery_copy |= snapshot.flags & wire::RECOVERY_COPY != 0;
            self.recovery_start |= snapshot.flags & wire::RECOVERY_START != 0;
            self.older_chip |= snapshot.flags & wire::OLDER_CHIP != 0;
            let retry = (snapshot.retry_after_ms != 0)
                .then(|| RetryPolicy::new(now.saturating_add(snapshot.retry_after_ms)));
            let answer = self.answer(pending, status, retry, extra);
            if answer.is_some() {
                return answer;
            }
        }
        if self.pending.is_none() && core::mem::take(&mut self.list) {
            (self.accounts, self.listed) = ([None; MAX_ACCOUNTS], 0);
            self.complete = false;
            self.ask_list();
        }
        if let Some(pending) = &mut self.pending {
            if !pending.sent && now >= pending.from && peer != 0 {
                pending.sent = self.channel.send(&self.message);
            }
        }
        None
    }

    fn again(&mut self, mut pending: Pending) -> Option<Answer> {
        (pending.sent, pending.from) = (false, self.now.saturating_add(AGAIN_MS));
        self.pending = Some(pending);
        None
    }

    fn answer(
        &mut self,
        pending: Pending,
        status: i32,
        retry: Option<RetryPolicy>,
        extra: &[u8],
    ) -> Option<Answer> {
        let denied = |request, failure| Some(Answer::Broker(BrokerReply::denied(request, failure)));
        let failure = match status {
            wire::DENIED => AuthFailure::Denied,
            wire::THROTTLED => {
                AuthFailure::TemporarilyLocked(retry.unwrap_or(RetryPolicy::new(self.now)))
            }
            _ => match Cause::read(extra) {
                Some(cause) => stopped_by(cause, extra),
                None if status == wire::UNAVAILABLE => AuthFailure::Unavailable,
                None => AuthFailure::ServiceFailure,
            },
        };
        let not_made = match (Cause::read(extra), status) {
            (Some(Cause::TrialStart), _) => EnrolFailure::TrialStart,
            (Some(Cause::SignedIn), _) => EnrolFailure::RestartFirst,
            (Some(Cause::NoTpm), _) => EnrolFailure::NoChip,
            (Some(Cause::TpmSilent), _) => EnrolFailure::ChipSilent,
            (Some(Cause::NotApproved), _) => EnrolFailure::StartChanged,
            (Some(Cause::TpmLockout), _) => EnrolFailure::ChipLocked(Cause::minutes(extra)),
            (Some(Cause::Disk), _) => EnrolFailure::DriveUnavailable,
            (Some(Cause::NoRandom), _) => EnrolFailure::RandomUnavailable,
            (Some(Cause::Newer), _) => EnrolFailure::Newer,
            (_, wire::UNAVAILABLE) if matches!(pending.ask, Ask::Enrol) => {
                EnrolFailure::Unavailable
            }
            _ => EnrolFailure::Rejected,
        };
        match (pending.ask, status) {
            (
                Ask::Verify(_)
                | Ask::Enrol
                | Ask::Extend
                | Ask::Confirm
                | Ask::Key
                | Ask::Renew
                | Ask::Recover
                | Ask::List,
                wire::BUSY,
            ) => self.again(pending),
            (Ask::Recover, _) => Some(Answer::Recovery(status == wire::GRANTED)),
            (Ask::Key, wire::GRANTED) if extra.len() == wire::TICKET => {
                let ticket = self.ticket.insert(Zeroizing::new([0; wire::TICKET]));
                ticket.copy_from_slice(extra);
                Some(Answer::KeyRight)
            }
            (Ask::Renew, wire::GRANTED) => {
                self.enrolling = None;
                Some(Answer::Renewed)
            }
            (Ask::Key | Ask::Renew, _) => {
                self.enrolling = None;
                let refused = match (status, Cause::read(extra)) {
                    (wire::DENIED, _) if matches!(pending.ask, Ask::Key) => EnrolFailure::WrongKey,
                    (wire::THROTTLED, _) => EnrolFailure::Throttled,
                    (_, Some(Cause::Records)) => EnrolFailure::Damaged,
                    _ => not_made,
                };
                Some(Answer::Refused(refused, retry))
            }
            (Ask::Verify(request), wire::GRANTED) => {
                let ticket = extra.try_into().ok().map(Zeroizing::new);
                match ticket.map(|bytes| BrokerTicket::from_broker(*bytes)) {
                    Some(Ok(ticket)) => Some(Answer::Broker(BrokerReply::granted(request, ticket))),
                    _ => denied(request, AuthFailure::InvalidReply),
                }
            }
            (Ask::Activate(request), wire::GRANTED) => {
                Some(Answer::Broker(BrokerReply::opened(request)))
            }
            (Ask::Verify(request) | Ask::Activate(request), _) => denied(request, failure),
            (Ask::Enrol, wire::GRANTED) => {
                let mut text = Zeroizing::new([0; SIZE]);
                text[..extra.len()].copy_from_slice(extra);
                Some(Answer::Key(text, extra.len()))
            }
            (Ask::Enrol, _) => {
                self.enrolling = None;
                Some(Answer::Failed(not_made))
            }
            (Ask::Extend, wire::GRANTED) if !self.stopped => {
                let [count @ 1..=10, ticks @ ..] = extra else {
                    return Some(Answer::Failed(EnrolFailure::Rejected));
                };
                let until = ticks
                    .try_into()
                    .ok()
                    .map(u64::from_le_bytes)
                    .and_then(|ticks| ticks.checked_mul(10));
                Some(match until {
                    Some(ms) if ms > self.now => Answer::Extension(Some((*count, ms))),
                    _ => Answer::Failed(EnrolFailure::Rejected),
                })
            }
            // ENROL can reach the service a few ticks after the screen started its clock.
            (Ask::Extend, wire::INVALID) if !self.stopped => Some(Answer::Extension(None)),
            (Ask::Extend, _) => Some(Answer::Failed(EnrolFailure::Rejected)),
            (Ask::Confirm, wire::INVALID) if matches!(extra, [1..=8]) => {
                Some(Answer::Failed(EnrolFailure::Group(extra[0])))
            }
            (Ask::Confirm, _) => {
                self.enrolling = None;
                let account = extra.try_into().ok().map(u64::from_le_bytes);
                Some(match account.and_then(AccountId::new) {
                    Some(id) if status == wire::GRANTED => Answer::Created(id),
                    _ => Answer::Failed(not_made),
                })
            }
            (Ask::List, wire::GRANTED) => match self.page(extra) {
                Some(true) => Some(Answer::Accounts(retry)),
                Some(false) => {
                    self.ask_list();
                    None
                }
                None => Some(Answer::Unread(None)),
            },
            (Ask::List, _) => Some(Answer::Unread(Cause::read(extra))),
            // It is locked, or it has stopped.
            (Ask::Lock, wire::GRANTED | wire::UNAVAILABLE) => None,
            (Ask::Lock, _) => self.again(pending),
        }
    }

    /// Takes one page of the list. `Some(true)`: it was the last one.
    fn page(&mut self, extra: &[u8]) -> Option<bool> {
        let (head, entries) = extra.split_first_chunk::<8>()?;
        let (total, count) = (usize::from(head[0]), usize::from(head[1]));
        if total > MAX_ACCOUNTS
            || entries.len() != count * ENTRY
            || self.listed + count > total
            || (count == 0 && self.listed != total)
        {
            return None;
        }
        for entry in entries.as_chunks::<ENTRY>().0 {
            let (id, rest) = entry.split_first_chunk::<8>()?;
            let (&length, name) = rest.split_first()?;
            let length = usize::from(length);
            core::str::from_utf8(name.get(..length)?).ok()?;
            self.accounts[self.listed] = Some(Entry {
                id: AccountId::new(u64::from_le_bytes(*id))?,
                name: name.try_into().ok()?,
                length,
            });
            self.listed += 1;
        }
        self.complete = self.listed == total;
        Some(self.complete)
    }

    /// Whether a new request can start. A list that is being read starts again after it.
    fn free(&mut self) -> bool {
        if matches!(&self.pending, Some(Pending { ask: Ask::List, .. })) {
            self.pending = None;
            self.list = true;
        }
        self.pending.is_none() && self.peer != 0 && !self.stopped
    }
}

fn stopped_by(cause: Cause, extra: &[u8]) -> AuthFailure {
    match cause {
        // Only first use is refused for these.
        // The list said the last one before anybody could try.
        Cause::TrialStart | Cause::SignedIn | Cause::LittleMemory => AuthFailure::ServiceFailure,
        Cause::NoTpm => AuthFailure::HardwareRemoved,
        Cause::TpmSilent => AuthFailure::HardwareUnavailable,
        Cause::NotApproved => AuthFailure::StartChanged,
        Cause::TpmLockout => AuthFailure::ChipLocked(Cause::minutes(extra)),
        Cause::Records => AuthFailure::RecordsDamaged,
        Cause::Disk => AuthFailure::DriveUnavailable,
        Cause::NoRandom => AuthFailure::RandomUnavailable,
        Cause::Newer => AuthFailure::RecordsNewer,
    }
}

fn asked<E>(asked: bool, or: E) -> Result<(), E> {
    asked.then_some(()).ok_or(or)
}

impl<C: Channel> AuthBroker for &Broker<C> {
    fn method_available(&self, _: AccountId, method: AuthMethod) -> bool {
        method == AuthMethod::Password && !self.0.borrow().stopped
    }
    fn update_trial(&self) -> bool {
        self.0.borrow().update_trial
    }
    fn recovery_copy(&self) -> bool {
        self.0.borrow().recovery_copy
    }
    fn older_chip(&self) -> bool {
        self.0.borrow().older_chip
    }
    fn recovery_start(&self) -> bool {
        self.0.borrow().recovery_start
    }
    fn offers_recovery(&self) -> bool {
        let desk = self.0.borrow();
        !(desk.peer == 0
            || desk.stopped
            || desk.update_trial
            || desk.recovery_copy
            || desk.recovery_start)
    }
    fn ask_recovery(&mut self) -> Result<(), AuthFailure> {
        let mut desk = self.0.borrow_mut();
        let sent =
            desk.free() && desk.ask(Ask::Recover, |id| wire::request(wire::RECOVER, id, &[]));
        asked(sent, AuthFailure::Unavailable)
    }
    fn begin(&mut self, request: AuthRequest, password: &[u8]) -> Result<(), AuthFailure> {
        let mut desk = self.0.borrow_mut();
        if desk.stopped {
            return Err(AuthFailure::Unavailable);
        }
        let account = request.account().get();
        let sent = request.method() == AuthMethod::Password
            && desk.free()
            && desk.ask(Ask::Verify(request), |id| {
                wire::verify(id, account, Method::Password, password)
            });
        asked(sent, AuthFailure::ServiceFailure)
    }
    fn activate(&mut self, request: AuthRequest, ticket: &BrokerTicket) -> Result<(), AuthFailure> {
        let mut desk = self.0.borrow_mut();
        let sent = desk.free()
            && desk.ask(Ask::Activate(request), |id| {
                wire::request(wire::ACTIVATE, id, ticket.as_bytes())
            });
        asked(sent, AuthFailure::ServiceFailure)
    }
    fn activate_waits(&self) -> bool {
        true
    }
    fn list_accounts(&mut self) -> Result<(), AuthFailure> {
        let mut desk = self.0.borrow_mut();
        // An answer to an older request is not the answer to this one.
        if matches!(&desk.pending, Some(Pending { ask: Ask::List, .. })) {
            desk.pending = None;
        }
        desk.list = true;
        Ok(())
    }
    fn lock(&mut self) {
        self.0.borrow_mut().withdraw();
    }
}

impl<C: Channel> ProfileEnrolment for &Broker<C> {
    fn available(&self) -> bool {
        let desk = self.0.borrow();
        desk.peer != 0 && !desk.stopped
    }
    fn begin(&mut self, name: &str, secret: &[u8]) -> Result<(), EnrolFailure> {
        let mut desk = self.0.borrow_mut();
        let sent =
            desk.free() && desk.ask(Ask::Enrol, |id| wire::enrol(id, name.as_bytes(), secret));
        if sent {
            desk.enrolling = Some(desk.last);
        }
        asked(sent, EnrolFailure::Unavailable)
    }
    fn extend(&mut self) -> Result<(), EnrolFailure> {
        let mut desk = self.0.borrow_mut();
        let enrol = desk.enrolling.ok_or(EnrolFailure::Rejected)?;
        asked(
            desk.free()
                && desk.ask(Ask::Extend, |id| {
                    wire::request(wire::EXTEND, id, &enrol.to_le_bytes())
                }),
            EnrolFailure::Rejected,
        )
    }
    fn confirm(&mut self, copy: &[u8]) -> Result<(), EnrolFailure> {
        let mut desk = self.0.borrow_mut();
        let sent = desk.enrolling.is_some()
            && desk.free()
            && desk.ask(Ask::Confirm, |id| wire::confirm(id, copy));
        if sent {
            // The account can be there whatever the answer is, so the list is read again.
            (desk.complete, desk.list) = (false, true);
        }
        asked(sent, EnrolFailure::Rejected)
    }
    fn check_key(&mut self, account: Option<AccountId>, key: &[u8]) -> Result<(), EnrolFailure> {
        // The key has its own check value, so a typing error costs no attempt.
        if RecoveryKey::decode(key).is_err() {
            return Err(EnrolFailure::Typo);
        }
        let mut desk = self.0.borrow_mut();
        // Without an account the service gives the answer to a wrong key.
        let account = account.unwrap_or(NOBODY).get();
        let sent = desk.free()
            && desk.ask(Ask::Key, |id| {
                wire::verify(id, account, Method::Recovery, key)
            });
        if sent {
            desk.enrolling = Some(desk.last);
        }
        asked(sent, EnrolFailure::Unavailable)
    }
    fn renew(&mut self, secret: &[u8]) -> Result<(), EnrolFailure> {
        let mut desk = self.0.borrow_mut();
        let ticket = desk.ticket.take().ok_or(EnrolFailure::Rejected)?;
        let sent = desk.free() && desk.ask(Ask::Renew, |id| wire::renew(id, &ticket, secret));
        asked(sent, EnrolFailure::Rejected)
    }
    fn abandon(&mut self) {
        let mut desk = self.0.borrow_mut();
        if desk.enrolling.is_some() {
            desk.withdraw();
        }
    }
}

/// The link of the compositor with the service.
#[cfg(all(feature = "sign-in", not(test)))]
pub mod native {
    use super::{Bytes, Channel, SIZE};
    use crate::sign_in::AUTH_TAG;
    use core::cell::{Cell, RefCell};
    use nieuw_os_sdk_runtime::{native, peer::Peer, Outgoing, Received};
    use zeroize::{Zeroize, Zeroizing};

    pub struct Link {
        service: Cell<Option<Peer>>,
        /// One request runs at a time, so one answer is enough. All zero: none, because the
        /// first byte of an answer never is. It is erased in its place.
        answer: RefCell<[u8; SIZE]>,
    }
    impl Link {
        #[allow(clippy::new_without_default)] // Only for one static.
        pub const fn new() -> Self {
            Self {
                service: Cell::new(None),
                answer: RefCell::new([0; SIZE]),
            }
        }
        /// Who the service is now.
        pub fn set(&self, service: Peer) {
            self.service.set(Some(service));
        }
        /// `false`: this message is not from the service. One with its tag from anybody else,
        /// such as a service that has ended, is dropped here: it can hold a recovery key too.
        pub fn take(&self, message: &Received) -> bool {
            let pid = self.service.get().map_or(0, |service| service.pid());
            if pid == 0 || message.sender() != pid {
                return message.tag() == AUTH_TAG;
            }
            if message.tag() == AUTH_TAG
                && message.cap_count() == 0
                && message.payload().len() == SIZE
            {
                self.answer.borrow_mut().copy_from_slice(message.payload());
            }
            true
        }
    }
    impl Channel for &Link {
        fn peer(&mut self) -> u64 {
            self.service.get().map_or(0, |service| service.pid())
        }
        fn send(&mut self, message: &[u8; SIZE]) -> bool {
            let to = self.service.get().and_then(|service| service.send());
            to.zip(Outgoing::new(AUTH_TAG, message).ok())
                .is_some_and(|(to, message)| native::send(to, &message).is_ok())
        }
        fn receive(&mut self) -> Option<Bytes> {
            let mut answer = self.answer.borrow_mut();
            let found = (answer[0] != 0).then(|| Zeroizing::new(*answer));
            answer.zeroize();
            found
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::num::NonZeroU16;

    #[derive(Default)]
    struct Queue {
        peer: u64,
        sent: usize,
        answer: Option<Bytes>,
    }
    impl Channel for Queue {
        fn peer(&mut self) -> u64 {
            self.peer
        }
        fn send(&mut self, _: &[u8; SIZE]) -> bool {
            self.sent += 1;
            true
        }
        fn receive(&mut self) -> Option<Bytes> {
            self.answer.take()
        }
    }

    /// A password that was sent and not answered yet.
    fn asked() -> Broker<Queue> {
        let broker = Broker::new(Queue {
            peer: 1,
            ..Queue::default()
        });
        let mut desk = broker.0.borrow_mut();
        assert!(desk.turn(0).is_none());
        assert!(desk.ask(Ask::Enrol, |id| wire::enrol(id, b"name", b"a password")));
        desk.enrolling = Some(desk.last);
        assert!(desk.turn(1).is_none() && desk.channel.sent == 1);
        drop(desk);
        broker
    }
    fn answered(desk: &mut Desk<Queue>, status: i32) -> Option<Answer> {
        answered_with(desk, status, 0)
    }
    fn answered_with(desk: &mut Desk<Queue>, status: i32, flags: u8) -> Option<Answer> {
        let snapshot = wire::Snapshot {
            state: auth_core::State::Locked as u8,
            flags,
            failures: 0,
            retry_after_ms: 0,
        };
        let id = desk.last;
        desk.channel.answer = Some(Zeroizing::new(wire::reply(
            wire::ENROL,
            id,
            status,
            snapshot,
            &[],
        )));
        desk.turn(2)
    }

    #[test]
    fn the_last_answer_says_whether_this_start_tries_an_update() {
        for (flags, told) in [(wire::OLDER_CHIP, false), (wire::UPDATE_TRIAL, true)] {
            let broker = asked();
            assert!(!(&broker).update_trial() && !(&broker).older_chip());
            answered_with(&mut broker.0.borrow_mut(), wire::LOCKED, flags);
            assert_eq!((&broker).update_trial(), told);
            assert_eq!((&broker).older_chip(), !told);
        }
    }

    #[test]
    fn a_reply_of_the_recovery_copy_replaces_every_page() {
        use crate::shell::Page;
        use nieuw_os_graphics::text::labels::UI;
        for flags in [0, wire::UPDATE_TRIAL, wire::RECOVERY_COPY] {
            let broker = asked();
            let mut shell = Shell::with_services(true, &broker, &broker, &[]);
            // Also when the list itself could not be read.
            answered_with(&mut broker.0.borrow_mut(), wire::UNAVAILABLE, flags);
            let recovery = flags == wire::RECOVERY_COPY;
            assert_eq!((&broker).recovery_copy(), recovery);
            assert_eq!(broker.pump(3, &mut shell), recovery);
            assert_eq!(shell.page() == Page::Auth, recovery);
            assert_eq!(shell.heading() == UI.system_damaged(), recovery);
            // It stays, and is not drawn again.
            assert!(!broker.pump(4, &mut shell));
            // A service that started again and says less changes nothing.
            let mut desk = broker.0.borrow_mut();
            (desk.pending, desk.list) = (None, false);
            assert!(desk.ask(Ask::Enrol, |id| wire::enrol(id, b"name", b"a password")));
            assert!(desk.turn(5).is_none());
            answered_with(&mut desk, wire::UNAVAILABLE, wire::KEYS_LIVE);
            assert!(desk.pending.is_none(), "the reply was read");
            drop(desk);
            assert_eq!((&broker).recovery_copy(), recovery);
        }
    }

    #[test]
    fn extra_time_is_bound_to_the_original_enrolment_and_the_latest_request() {
        let broker = asked();
        let reply = |id, extra: &[u8]| {
            Zeroizing::new(wire::reply(
                wire::EXTEND,
                id,
                wire::GRANTED,
                wire::Snapshot {
                    state: auth_core::State::Locked as u8,
                    flags: 0,
                    failures: 0,
                    retry_after_ms: 0,
                },
                extra,
            ))
        };
        let original = {
            let mut desk = broker.0.borrow_mut();
            assert!(matches!(
                answered(&mut desk, wire::GRANTED),
                Some(Answer::Key(..))
            ));
            desk.last
        };
        for count in 1..=2 {
            (&broker).extend().unwrap();
            let mut desk = broker.0.borrow_mut();
            assert!(
                matches!(wire::parse(&desk.message), Some(wire::Request::Extend {enrol}) if enrol == original)
            );
            assert!(desk.turn(3).is_none());
            let mut extra = [count; 9];
            extra[1..].copy_from_slice(&120_000u64.to_le_bytes());
            let id = desk.last;
            desk.channel.answer = Some(reply(id - 1, &extra));
            assert!(desk.turn(4).is_none());
            desk.channel.answer = Some(reply(id, &extra));
            assert!(
                matches!(desk.turn(5), Some(Answer::Extension(Some((n, 1_200_000)))) if n == count)
            );
        }
        (&broker).extend().unwrap();
        let mut desk = broker.0.borrow_mut();
        assert!(desk.turn(6).is_none());
        desk.channel.answer = Some(reply(desk.last, &[3; 8]));
        assert!(matches!(
            desk.turn(7),
            Some(Answer::Failed(EnrolFailure::Rejected))
        ));
    }

    #[test]
    fn a_password_is_erased_in_its_place_when_its_request_ends() {
        let broker = asked();
        let desk = &mut *broker.0.borrow_mut();
        desk.channel.peer = 2;
        assert!(desk.turn(2).is_some());
        assert_eq!(desk.message, [0; SIZE], "the service ended");

        let broker = asked();
        let desk = &mut *broker.0.borrow_mut();
        assert!(answered(desk, wire::BUSY).is_none());
        assert_ne!(desk.message, [0; SIZE], "it goes again");
        assert!(desk.turn(2 + AGAIN_MS).is_none() && desk.channel.sent == 2);
        assert!(answered(desk, wire::DENIED).is_some());
        assert_eq!(desk.message, [0; SIZE], "refused");
    }

    /// What the desk makes of one reply, without a queue.
    fn told(ask: Ask, status: i32, extra: &[u8]) -> Option<Answer> {
        let broker = asked();
        let desk = &mut *broker.0.borrow_mut();
        let mut pending = desk.pending.take().unwrap();
        pending.ask = ask;
        desk.answer(pending, status, None, extra)
    }

    #[test]
    fn a_sign_in_tells_why_it_cannot_be_done_now() {
        use AuthFailure::*;
        let seen: [_; 12] = core::array::from_fn(|byte| {
            let byte = byte as u8 + 1;
            let extra: &[u8] = if byte == 5 { &[5, 17, 1] } else { &[byte] };
            Cause::read(extra).map(|cause| (cause as usize, stopped_by(cause, extra)))
        });
        let expected = [
            ServiceFailure,
            HardwareRemoved,
            HardwareUnavailable,
            StartChanged,
            ChipLocked(NonZeroU16::new(273)),
            RecordsDamaged,
            DriveUnavailable,
            RandomUnavailable,
            RecordsNewer,
            ServiceFailure,
            ServiceFailure,
        ];
        for (at, failure) in expected.into_iter().enumerate() {
            assert_eq!(seen[at], Some((at + 1, failure)));
        }
        assert!(seen[11].is_none() && Cause::read(&[]).is_none() && Cause::read(&[1, 1]).is_none());
    }

    #[test]
    fn first_use_tells_why_nothing_was_made() {
        use EnrolFailure::*;
        for (cause, failure) in [
            (&[1][..], TrialStart),
            (&[2], NoChip),
            (&[3], ChipSilent),
            (&[4], StartChanged),
            (&[5, 0, 0], ChipLocked(None)),
            (&[5, 1, 0], ChipLocked(NonZeroU16::new(1))),
            (&[7], DriveUnavailable),
            (&[8], RandomUnavailable),
            (&[9], Newer),
            (&[10], RestartFirst),
        ] {
            for ask in [Ask::Enrol, Ask::Confirm] {
                let answer = told(ask, wire::UNAVAILABLE, cause);
                assert!(matches!(answer, Some(Answer::Failed(told)) if told == failure));
            }
        }
        let answer = told(Ask::Enrol, wire::UNAVAILABLE, &[]);
        assert!(matches!(answer, Some(Answer::Failed(Unavailable))));
        let answer = told(Ask::Confirm, wire::UNAVAILABLE, &[]);
        assert!(matches!(answer, Some(Answer::Failed(Rejected))));
    }

    fn reset_reply(broker: &Broker<Queue>, op: u8, status: i32, extra: &[u8]) -> Option<Answer> {
        let mut desk = broker.0.borrow_mut();
        let snapshot = wire::Snapshot {
            state: auth_core::State::Locked as u8,
            flags: wire::RECOVERY_START,
            failures: 1,
            retry_after_ms: 2_000,
        };
        let reply = wire::reply(op, desk.last, status, snapshot, extra);
        desk.channel.answer = Some(Zeroizing::new(reply));
        desk.turn(2)
    }
    fn key_asked() -> Broker<Queue> {
        let broker = Broker::new(Queue {
            peer: 1,
            ..Queue::default()
        });
        assert!(broker.0.borrow_mut().turn(0).is_none());
        let key = RecoveryKey::from_bytes([7; 16]);
        let text = key.encode();
        let typed: std::vec::Vec<u8> = text.iter().copied().filter(|b| *b != b'-').collect();
        let mut wrong = typed.clone();
        wrong[0] = if wrong[0] == b'A' { b'B' } else { b'A' };
        assert_eq!((&broker).check_key(None, &wrong), Err(EnrolFailure::Typo));
        assert_eq!(broker.0.borrow().channel.sent, 0);
        assert_eq!((&broker).check_key(None, &typed), Ok(()));
        assert!(broker.0.borrow_mut().turn(1).is_none());
        broker
    }

    #[test]
    fn a_right_recovery_key_is_good_for_one_new_password() {
        let broker = key_asked();
        assert!(!(&broker).recovery_start());
        assert_eq!(
            (&broker).renew(b"a new password"),
            Err(EnrolFailure::Rejected)
        );
        let answer = reset_reply(&broker, wire::VERIFY, wire::GRANTED, &[9; wire::TICKET]);
        assert!(matches!(answer, Some(Answer::KeyRight)) && (&broker).recovery_start());
        assert_eq!((&broker).renew(b"a new password"), Ok(()));
        let sent = wire::renew(
            broker.0.borrow().last,
            &[9; wire::TICKET],
            b"a new password",
        );
        assert!(broker.0.borrow().message == sent.unwrap());
        assert!(broker.0.borrow_mut().turn(1).is_none());
        // The service is still busy with the disk: the same request goes again.
        assert!(reset_reply(&broker, wire::RENEW, wire::BUSY, &[]).is_none());
        assert!(broker.0.borrow_mut().turn(2 + AGAIN_MS).is_none());
        let answer = reset_reply(&broker, wire::RENEW, wire::GRANTED, &[]);
        assert!(matches!(answer, Some(Answer::Renewed)));
        assert!(broker.0.borrow().message == [0; SIZE]);
        assert_eq!(
            (&broker).renew(b"a new password"),
            Err(EnrolFailure::Rejected)
        );
    }

    #[test]
    fn a_recovery_start_is_asked_until_the_disk_answers() {
        let start = || {
            let broker = Broker::new(Queue {
                peer: 1,
                ..Queue::default()
            });
            assert!(!(&broker).offers_recovery());
            assert!(broker.0.borrow_mut().turn(0).is_none());
            assert!((&broker).offers_recovery());
            assert_eq!((&broker).ask_recovery(), Ok(()));
            // One request at a time.
            assert_eq!((&broker).ask_recovery(), Err(AuthFailure::Unavailable));
            assert!(broker.0.borrow_mut().turn(1).is_none());
            broker
        };
        let reply = |broker: &Broker<Queue>, status, flags, now| {
            let mut desk = broker.0.borrow_mut();
            let snapshot = wire::Snapshot {
                state: auth_core::State::Locked as u8,
                flags,
                failures: 0,
                retry_after_ms: 0,
            };
            let reply = wire::reply(wire::RECOVER, desk.last, status, snapshot, &[]);
            desk.channel.answer = Some(Zeroizing::new(reply));
            desk.turn(now)
        };
        for (status, asked) in [
            (wire::GRANTED, true),
            (wire::UNAVAILABLE, false),
            (wire::INVALID, false),
        ] {
            let broker = start();
            let sent = broker.0.borrow().channel.sent;
            assert!(reply(&broker, wire::BUSY, 0, 2).is_none());
            assert!(broker.0.borrow_mut().turn(2 + AGAIN_MS).is_none());
            assert_eq!(broker.0.borrow().channel.sent, sent + 1);
            let answer = reply(&broker, status, 0, 3 + AGAIN_MS);
            assert!(matches!(answer, Some(Answer::Recovery(is)) if is == asked));
        }
        // The service ended: nobody knows, so the page does not say that it was asked.
        let broker = start();
        broker.0.borrow_mut().channel.peer = 2;
        let answer = broker.0.borrow_mut().turn(3);
        assert!(matches!(answer, Some(Answer::Recovery(false))));
        // No offer in the trial of an update, in the recovery copy or in a recovery start.
        for flag in [
            wire::UPDATE_TRIAL,
            wire::RECOVERY_COPY,
            wire::RECOVERY_START,
        ] {
            let broker = start();
            reply(&broker, wire::UNAVAILABLE, flag, 2);
            assert!(!(&broker).offers_recovery());
        }
    }

    #[test]
    fn a_new_password_that_was_refused_says_why() {
        for (status, extra, failure) in [
            (wire::DENIED, &[][..], EnrolFailure::WrongKey),
            (wire::THROTTLED, &[], EnrolFailure::Throttled),
            (
                wire::LOCKED,
                &[Cause::Disk as u8],
                EnrolFailure::DriveUnavailable,
            ),
            (wire::LOCKED, &[Cause::Newer as u8], EnrolFailure::Newer),
            (wire::LOCKED, &[Cause::Records as u8], EnrolFailure::Damaged),
            (wire::LOCKED, &[], EnrolFailure::Rejected),
        ] {
            let broker = key_asked();
            let Some(Answer::Refused(why, retry)) =
                reset_reply(&broker, wire::VERIFY, status, extra)
            else {
                panic!("{failure:?}");
            };
            assert_eq!((why, retry), (failure, Some(RetryPolicy::new(2_002))));
        }
        // A service that ends while it stores leaves the answer open, before that it does not.
        for renews in [false, true] {
            let broker = key_asked();
            reset_reply(&broker, wire::VERIFY, wire::GRANTED, &[9; wire::TICKET]);
            if renews {
                assert_eq!((&broker).renew(b"a new password"), Ok(()));
            }
            let mut desk = broker.0.borrow_mut();
            desk.channel.peer = 2;
            let answer = desk.turn(3);
            assert!(desk.ticket.is_none());
            assert!(match answer {
                Some(Answer::Refused(EnrolFailure::Unknown, None)) => renews,
                Some(Answer::Failed(EnrolFailure::Rejected)) => !renews,
                _ => false,
            });
        }
    }

    #[test]
    fn leaving_erases_the_ticket_here_and_at_the_service() {
        let broker = key_asked();
        reset_reply(&broker, wire::VERIFY, wire::GRANTED, &[9; wire::TICKET]);
        (&broker).abandon();
        let desk = broker.0.borrow();
        assert!(desk.ticket.is_none() && matches!(desk.pending.unwrap().ask, Ask::Lock));
    }

    /// Lets the service answer the list that the desk asks for, in pages of these sizes.
    fn list(desk: &mut Desk<Queue>, total: u8, pages: &[u8]) {
        desk.list = true;
        let mut start = 0;
        for &count in pages {
            assert!(desk.turn(2).is_none());
            let mut extra = std::vec![total, count, 0, 0, 0, 0, 0, 0];
            for id in start..start + count {
                extra.extend(u64::from(id + 1).to_le_bytes());
                extra.push(1);
                extra.extend([&b"a"[..], &[0; 31]].concat());
            }
            start += count;
            let snapshot = wire::Snapshot {
                state: auth_core::State::Locked as u8,
                flags: 0,
                failures: 0,
                retry_after_ms: 0,
            };
            let reply = wire::reply(wire::LIST, desk.last, wire::GRANTED, snapshot, &extra);
            desk.channel.answer = Some(Zeroizing::new(reply));
            assert_eq!(desk.turn(2).is_some(), start == total);
        }
    }

    #[test]
    fn only_a_whole_list_of_one_account_names_the_only_account() {
        let broker = Broker::new(Queue {
            peer: 1,
            ..Queue::default()
        });
        assert_eq!(broker.only_account(), None);
        for (total, pages) in [(0, &[0][..]), (2, &[2]), (2, &[1, 1]), (1, &[1])] {
            list(&mut broker.0.borrow_mut(), total, pages);
            let only = (total == 1).then(|| AccountId::new(1).unwrap());
            assert_eq!(broker.only_account(), only);
        }
        // One of two, and the second page never comes.
        list(&mut broker.0.borrow_mut(), 1, &[1]);
        let mut desk = broker.0.borrow_mut();
        desk.pending = None;
        desk.list = true;
        assert!(desk.turn(3).is_none());
        drop(desk);
        assert_eq!(broker.only_account(), None, "a list that is being read");
    }

    #[test]
    fn a_new_account_ends_what_was_known_before_its_answer() {
        let broker = asked();
        let mut desk = broker.0.borrow_mut();
        desk.pending = None;
        list(&mut desk, 1, &[1]);
        drop(desk);
        assert!(broker.only_account().is_some());
        (&broker).confirm(b"copy").unwrap();
        assert_eq!(broker.only_account(), None);
        // Also when no answer comes. The next free turn reads the list again.
        let mut desk = broker.0.borrow_mut();
        desk.pending = None;
        assert!(desk.turn(4).is_none());
        assert!(matches!(desk.pending, Some(Pending { ask: Ask::List, .. })));
    }
}
