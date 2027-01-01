//! Init's side of a sign-in: the messages of the authentication service, the lock and
//! what the screen hears of both. One turn of init calls the functions in this order:
//! [`SignIn::service`], [`SignIn::message`], [`SignIn::lock_turn`], then the notices.
use crate::{
    app_exit::{SESSION_LOCKED, SESSION_OPEN},
    principal::{Principal, SessionCalls},
    session::AccountId,
};

/// Tag of the messages between init and the authentication service.
pub const TAG: u64 = u64::from_le_bytes(*b"SIGNINI1");
/// Tag of the AUTH1 messages between the screen and the authentication service.
pub const AUTH_TAG: u64 = u64::from_le_bytes(*b"SIGNINA1");
pub const SIZE: usize = 24;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Message {
    /// To init: this account signed in, and this was the lock epoch when that began.
    Open { account: u64, epoch: u64 },
    /// To init: lock the session. This was the lock epoch when the service asked.
    Lock { epoch: u64 },
    /// From init: whether the session of the sign-in in this epoch is bound.
    Opened { epoch: u64, bound: bool },
}
impl Message {
    pub fn encode(self) -> [u8; SIZE] {
        let words = match self {
            Self::Open { account, epoch } => [1, account, epoch],
            Self::Lock { epoch } => [2, 0, epoch],
            Self::Opened { epoch, bound } => [3, u64::from(bound), epoch],
        };
        let mut out = [0; SIZE];
        for (bytes, word) in out.as_chunks_mut::<8>().0.iter_mut().zip(words) {
            bytes.copy_from_slice(&word.to_le_bytes());
        }
        out
    }
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let bytes: &[u8; SIZE] = bytes.try_into().ok()?;
        let mut words = [0; 3];
        for (word, bytes) in words.iter_mut().zip(bytes.as_chunks::<8>().0) {
            *word = u64::from_le_bytes(*bytes);
        }
        match words {
            [1, account, epoch] if account != 0 && epoch != 0 => {
                Some(Self::Open { account, epoch })
            }
            [2, 0, epoch] if epoch != 0 => Some(Self::Lock { epoch }),
            [3, bound @ 0..=1, epoch] if epoch != 0 => Some(Self::Opened {
                epoch,
                bound: bound == 1,
            }),
            _ => None,
        }
    }
}

pub struct SignIn<K: SessionCalls> {
    principal: Principal<K>,
    /// The process of the service that the kernel named last.
    service: u64,
    lock: bool,
    answer: Option<Message>,
    /// The epoch of the session that is open.
    open: Option<u64>,
    /// The account of the last session, also after a lock.
    account: u64,
    /// The notice for the present screen.
    notice: Option<[u8; 9]>,
    locked: bool,
}
impl<K: SessionCalls> SignIn<K> {
    pub const fn new(kernel: K) -> Self {
        Self {
            principal: Principal::new(kernel),
            service: 0,
            lock: false,
            answer: None,
            open: None,
            account: 0,
            notice: None,
            locked: false,
        }
    }

    /// The present process of the service. An answer to an earlier one is dropped.
    pub fn service(&mut self, pid: u64) {
        if pid != self.service {
            self.service = pid;
            self.answer = None;
        }
    }

    /// `epoch` is the lock epoch that init reads. It only refuses early: a lock can come
    /// after the reading, so the kernel compares again when it opens the session.
    pub fn message(&mut self, sender: u64, payload: &[u8], epoch: u64) {
        match Message::decode(payload) {
            _ if sender != self.service || sender == 0 => {}
            // After a later lock the request is done: another one would end the next sign-in.
            Some(Message::Lock { epoch: of }) => self.lock |= of >= epoch,
            Some(Message::Open { account, epoch: of }) => {
                let bound = !self.lock
                    && of == epoch
                    && AccountId::new(account).is_some_and(|account| {
                        self.principal
                            .sign_in(sender, self.service, account, of)
                            .is_ok()
                    });
                if bound {
                    (self.open, self.account) = (Some(of), account);
                    let mut notice = SESSION_OPEN;
                    notice[1..].copy_from_slice(&of.to_le_bytes());
                    self.notice = Some(notice);
                }
                self.answer = Some(Message::Opened { epoch: of, bound });
            }
            _ => {}
        }
    }

    /// Somebody is signed in and no lock was asked for.
    pub fn is_open(&self) -> bool {
        self.open.is_some() && !self.lock
    }

    /// Who signed in last; 0: nobody yet.
    pub fn account(&self) -> u64 {
        self.account
    }

    /// A lock, an answer or a notice waits for its next try.
    pub fn is_busy(&self) -> bool {
        self.lock || self.locked || self.answer.is_some() || self.notice.is_some()
    }

    /// Init asks for a lock itself.
    pub fn ask_lock(&mut self) {
        self.lock = true;
    }

    /// Goes on with a lock that somebody asked for; `kernel` locks and raises the epoch.
    /// `true`: no lock is under way.
    pub fn lock_turn(&mut self, kernel: impl FnOnce() -> bool) -> bool {
        if self.lock {
            // From the request on the screen hears of no session that is open.
            (self.open, self.notice) = (None, None);
            let sessions = self.principal.lock().is_ok() || self.principal.active().is_none();
            if sessions && kernel() {
                self.lock = false;
                self.locked = true;
            }
        }
        !self.lock
    }

    /// A new screen starts locked. It hears of a session that is still open.
    pub fn screen_replaced(&mut self) {
        self.locked = false;
        self.notice = self.open.map(|epoch| {
            let mut notice = SESSION_OPEN;
            notice[1..].copy_from_slice(&epoch.to_le_bytes());
            notice
        });
    }

    /// What is still to be told. `false` from a sender keeps the message for a later turn.
    pub fn send(
        &mut self,
        service: impl FnOnce(&[u8; SIZE]) -> bool,
        mut screen: impl FnMut(&[u8]) -> bool,
    ) {
        self.answer.take_if(|answer| service(&answer.encode()));
        if self.locked && screen(&SESSION_LOCKED) {
            self.locked = false;
        }
        // A lock and an opening keep their order.
        if !self.locked {
            self.notice.take_if(|notice| screen(notice));
        }
    }
}

#[cfg(test)]
#[path = "sign_in_tests.rs"]
mod tests;
