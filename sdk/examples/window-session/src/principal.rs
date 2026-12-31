//! A03 box 4: the trusted session flow that turns an authenticated sign-in
//! into a kernel session principal.
//!
//! Contract: docs/handoffs/A/A03-SESSION-PRINCIPAL-SPEC.md revision 5, 4.6,
//! and the kernel ABI in docs/implementation/A03-SESSION-KERNEL-FIXTURE.md.
//! The session service holds `SESSION_ISSUE` only, so this flow uses
//! `session_open` (0xD2), `session_set_state` (0xD3) and `session_retire`
//! (0xD4); 0xD0/0xD1 belong to observers such as the task-grant broker.
//!
//! Identity source: [`PrincipalBroker`] is the only caller of the binding
//! path, for the `AuthRequest` that `SessionFlow` gave to `AuthBroker::activate`
//! after a granted reply: at once, or in [`PrincipalBroker::opened`] for a service
//! that answers later. [`Principal::sign_in`] is the other way in, for a request that the
//! kernel stamped with the process of the authentication service. The user id is that request's account. No other public function takes a user id, key or PID, so an
//! app-supplied identity has no route to `session_open`.
//!
//! Issuer (K, 3 December 2026): window-init (INIT, the launcher) is the single
//! `SESSION_ISSUE` holder, never the restartable compositor; the kernel accepts
//! 0xD2-0xD4 only from INIT's slot under `session-issue`.
//!
//! The broker fixture uses a simulated authentication reply. Native sign-in
//! uses the current AUTH process and the lock epoch. Opening this session
//! does not unlock document keys.
use crate::session::{
    AccountId, AuthBroker, AuthFailure, AuthMethod, AuthRequest, BrokerReply, BrokerTicket,
};

pub const ACTIVE: u64 = 1;
pub const LOCKED: u64 = 2;
/// One active and one locked session (spec 4.1, `MAX_SESSION_OBJECTS`).
pub const SLOTS: usize = 2;

/// Kernel refusals this flow distinguishes (`capability_core::Error` codes).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Refusal {
    /// -10: stale generation, retiring or retired key.
    Revoked,
    /// -7: no free slot, or an epoch that cannot advance.
    Quota,
    Other(i64),
}
impl Refusal {
    pub const fn from_code(code: i64) -> Self {
        match code {
            -10 => Self::Revoked,
            -7 => Self::Quota,
            other => Self::Other(other),
        }
    }
}

/// The three `SESSION_ISSUE` calls; the native adapter binds the issue handle.
pub trait SessionCalls {
    fn open(&mut self, user: u64) -> Result<u64, Refusal>;
    fn set_state(&mut self, key: u64, state: u64) -> Result<u64, Refusal>;
    fn retire(&mut self, key: u64) -> Result<u64, Refusal>;
    /// The lock epoch of the sign-in that the next `open` or unlock belongs to.
    fn epoch(&mut self, _epoch: u64) {}
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// Both slots are held by other users; nothing is retired silently.
    Full,
    /// The held key is gone in the kernel; it is forgotten, sign in again.
    Revoked,
    /// No session is active for this operation.
    NoSession,
    Kernel(Refusal),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Held {
    key: u64,
    user: AccountId,
    active: bool,
    /// A replacement asked to retire it and the kernel refused; it is never
    /// unlocked again, only retried (A a1 on #844).
    retiring: bool,
}

pub struct Principal<K: SessionCalls> {
    kernel: K,
    held: [Option<Held>; SLOTS],
}
impl<K: SessionCalls> Principal<K> {
    pub const fn new(kernel: K) -> Self {
        Self {
            kernel,
            held: [None; SLOTS],
        }
    }

    /// Key and user of the active session, for diagnostics and tests.
    pub fn active(&self) -> Option<(u64, AccountId)> {
        self.held
            .iter()
            .flatten()
            .find(|held| held.active)
            .map(|held| (held.key, held.user))
    }

    pub fn kernel(&self) -> &K {
        &self.kernel
    }

    /// After authentication only (see the module comment). The same user's
    /// locked session is unlocked with its key unchanged (U1); another user
    /// first locks the active session, then gets a session of their own.
    fn bind(&mut self, user: AccountId) -> Result<u64, Error> {
        // A pending replacement completes before any sign-in, or none happens.
        for index in 0..SLOTS {
            if self.held[index].is_some_and(|held| held.retiring) {
                self.retire_at(index)?;
            }
        }
        if let Some(index) = self.find(|held| held.user == user) {
            let held = self.held[index].ok_or(Error::NoSession)?;
            if held.active {
                return Ok(held.key);
            }
            self.lock()?;
            return match self.kernel.set_state(held.key, ACTIVE) {
                Ok(_) => {
                    self.held[index] = Some(Held {
                        active: true,
                        ..held
                    });
                    Ok(held.key)
                }
                Err(refusal) => Err(self.drop_held(index, refusal)),
            };
        }
        let free = self.find_free().ok_or(Error::Full)?;
        self.lock()?;
        let key = self.kernel.open(user.get()).map_err(Error::Kernel)?;
        self.held[free] = Some(Held {
            key,
            user,
            active: true,
            retiring: false,
        });
        Ok(key)
    }

    /// For the authentication service in its own process. `sender` is the process that
    /// the kernel stamped on the request and `service` the one that the kernel started.
    /// `epoch` is that of the sign-in: the kernel refuses it after a lock.
    pub fn sign_in(
        &mut self,
        sender: u64,
        service: u64,
        user: AccountId,
        epoch: u64,
    ) -> Result<u64, Error> {
        if service == 0 || sender != service {
            return Err(Error::NoSession);
        }
        // So that the kernel is asked for this epoch, also for the same person.
        self.lock()?;
        self.kernel.epoch(epoch);
        self.bind(user)
    }

    /// Lock the active session; its key and generation stay valid.
    pub fn lock(&mut self) -> Result<(), Error> {
        let Some(index) = self.find(|held| held.active) else {
            return Ok(());
        };
        let held = self.held[index].ok_or(Error::NoSession)?;
        match self.kernel.set_state(held.key, LOCKED) {
            Ok(_) => {
                self.held[index] = Some(Held {
                    active: false,
                    ..held
                });
                Ok(())
            }
            Err(refusal) => Err(self.drop_held(index, refusal)),
        }
    }

    /// Sign-out: retire the active session. A locked session is retired by
    /// its own user's sign-out or by a replacement (`retire_all`). The caller has already cut input
    /// and answered pending prompts (spec 4.6 order); it shows sign-in after.
    pub fn sign_out(&mut self) -> Result<u64, Error> {
        let index = self.find(|held| held.active).ok_or(Error::NoSession)?;
        self.retire_at(index)
    }

    /// Replacement: the flow is reset or fails closed, or the service instance
    /// is replaced. Every held key is retired before any new sign-in; a key
    /// whose retirement fails for another reason stays held (still covered).
    pub fn retire_all(&mut self) -> Result<(), Error> {
        let mut result = Ok(());
        for index in 0..SLOTS {
            if self.held[index].is_some() {
                if let Err(error) = self.retire_at(index) {
                    result = Err(error);
                }
            }
        }
        result
    }

    fn retire_at(&mut self, index: usize) -> Result<u64, Error> {
        let held = self.held[index].ok_or(Error::NoSession)?;
        match self.kernel.retire(held.key) {
            Ok(count) => {
                self.held[index] = None;
                Ok(count)
            }
            // Already retired by the kernel: the session is gone either way.
            Err(Refusal::Revoked) => {
                self.held[index] = None;
                Ok(0)
            }
            Err(refusal) => {
                self.held[index] = Some(Held {
                    retiring: true,
                    ..held
                });
                Err(Error::Kernel(refusal))
            }
        }
    }

    /// A refused state change: a stale key is forgotten and never presented
    /// again; a key whose epoch cannot advance is retired.
    fn drop_held(&mut self, index: usize, refusal: Refusal) -> Error {
        match refusal {
            Refusal::Revoked => {
                self.held[index] = None;
                Error::Revoked
            }
            Refusal::Quota => {
                let _ = self.retire_at(index);
                Error::Kernel(refusal)
            }
            Refusal::Other(_) => Error::Kernel(refusal),
        }
    }

    fn find(&self, matches: impl Fn(&Held) -> bool) -> Option<usize> {
        self.held
            .iter()
            .position(|held| held.as_ref().is_some_and(&matches))
    }

    fn find_free(&self) -> Option<usize> {
        self.held.iter().position(Option::is_none)
    }
}

/// Wraps the authentication broker: a granted activation completes only when
/// the kernel session is bound, so the desktop never opens without one.
/// Both fields stay private: direct access to `auth` could activate without `bind`.
pub struct PrincipalBroker<B: AuthBroker, K: SessionCalls> {
    auth: B,
    principal: Principal<K>,
    /// The activation that the service has not answered yet.
    opening: Option<AuthRequest>,
}
impl<B: AuthBroker, K: SessionCalls> PrincipalBroker<B, K> {
    pub const fn new(auth: B, principal: Principal<K>) -> Self {
        Self {
            auth,
            principal,
            opening: None,
        }
    }

    /// Lock the active kernel session before presenting the lock screen, and pass
    /// the lock on. An activation that still waits opens nothing any more.
    pub fn lock(&mut self) -> Result<(), Error> {
        self.opening = None;
        let locked = self.principal.lock();
        self.auth.lock();
        locked
    }

    /// The service opened the session of `request`: bind the kernel session, then
    /// give the reply to `SessionFlow`. Only the activation that still waits counts.
    pub fn opened(&mut self, request: AuthRequest) -> BrokerReply {
        if self
            .opening
            .take_if(|waiting| *waiting == request)
            .is_none()
        {
            return BrokerReply::denied(request, AuthFailure::InvalidReply);
        }
        match self.principal.bind(request.account()) {
            Ok(_) => BrokerReply::opened(request),
            Err(_) => BrokerReply::denied(request, AuthFailure::ServiceFailure),
        }
    }

    /// Retire the active session after input and pending prompts are cut off.
    pub fn sign_out(&mut self) -> Result<u64, Error> {
        self.principal.sign_out()
    }

    /// Retire the other session only when one session is active and one locked.
    /// The trusted caller must cut its input and deny its pending prompts first.
    pub fn sign_out_other_locked(&mut self) -> Result<u64, Error> {
        let held = &self.principal.held;
        if held
            .iter()
            .flatten()
            .filter(|session| session.active)
            .count()
            != 1
            || held
                .iter()
                .flatten()
                .filter(|session| !session.active)
                .count()
                != 1
        {
            return Err(Error::NoSession);
        }
        let index = self
            .principal
            .find(|session| !session.active)
            .ok_or(Error::NoSession)?;
        self.principal.retire_at(index)
    }

    /// Retire all held sessions when replacing or resetting the trusted flow.
    pub fn retire_all(&mut self) -> Result<(), Error> {
        self.opening = None;
        self.principal.retire_all()
    }
}
impl<B: AuthBroker, K: SessionCalls> AuthBroker for PrincipalBroker<B, K> {
    fn method_available(&self, account: AccountId, method: AuthMethod) -> bool {
        self.auth.method_available(account, method)
    }
    fn begin(&mut self, request: AuthRequest, password: &[u8]) -> Result<(), AuthFailure> {
        self.auth.begin(request, password)
    }
    fn activate(&mut self, request: AuthRequest, ticket: &BrokerTicket) -> Result<(), AuthFailure> {
        self.opening = None;
        self.auth.activate(request, ticket)?;
        if self.auth.activate_waits() {
            self.opening = Some(request);
            return Ok(());
        }
        self.principal
            .bind(request.account())
            .map(|_| ())
            .map_err(|_| AuthFailure::ServiceFailure)
    }
    fn activate_waits(&self) -> bool {
        self.auth.activate_waits()
    }
    fn list_accounts(&mut self) -> Result<(), AuthFailure> {
        self.auth.list_accounts()
    }
    fn lock(&mut self) {
        // The trait has no answer. A key that the kernel refuses is forgotten or
        // retired in `Principal::lock`.
        let _ = PrincipalBroker::lock(self);
    }
    fn guest_allowed(&self) -> bool {
        self.auth.guest_allowed()
    }
    fn update_trial(&self) -> bool {
        self.auth.update_trial()
    }
    fn recovery_copy(&self) -> bool {
        self.auth.recovery_copy()
    }
    fn older_chip(&self) -> bool {
        self.auth.older_chip()
    }
    fn recovery_start(&self) -> bool {
        self.auth.recovery_start()
    }
    fn offers_recovery(&self) -> bool {
        self.auth.offers_recovery()
    }
    fn ask_recovery(&mut self) -> Result<(), AuthFailure> {
        self.auth.ask_recovery()
    }
}

/// Native adapter over the runtime wrappers (kernel profiles with a sign-in).
#[cfg(all(feature = "session-issue", target_arch = "x86_64", target_os = "none"))]
pub mod native {
    use super::{Refusal, SessionCalls};
    use nieuw_os_sdk_runtime::{native, Error};

    pub struct Kernel {
        pub issue: u64,
        #[cfg(feature = "sign-in")]
        pub epoch: u64,
    }
    impl SessionCalls for Kernel {
        fn open(&mut self, user: u64) -> Result<u64, Refusal> {
            #[cfg(feature = "sign-in")]
            return native::session_open_in(self.issue, user, self.epoch).map_err(refusal);
            #[cfg(not(feature = "sign-in"))]
            native::session_open(self.issue, user).map_err(refusal)
        }
        fn set_state(&mut self, key: u64, state: u64) -> Result<u64, Refusal> {
            #[cfg(feature = "sign-in")]
            if state == super::ACTIVE {
                return native::session_unlock_in(self.issue, key, self.epoch).map_err(refusal);
            }
            native::session_set_state(self.issue, key, state).map_err(refusal)
        }
        fn retire(&mut self, key: u64) -> Result<u64, Refusal> {
            native::session_retire(self.issue, key).map_err(refusal)
        }
        #[cfg(feature = "sign-in")]
        fn epoch(&mut self, epoch: u64) {
            self.epoch = epoch;
        }
    }
    fn refusal(error: Error) -> Refusal {
        match error {
            Error::Kernel(code) => Refusal::from_code(code.into()),
            // A zero key or another ABI violation: fail closed, never bind.
            _ => Refusal::Other(0),
        }
    }
}

#[cfg(test)]
#[path = "principal_tests.rs"]
mod tests;
