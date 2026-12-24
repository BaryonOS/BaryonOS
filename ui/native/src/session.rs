//! Bounded login interaction, without an authentication implementation.
//!
//! Only a trusted adapter may implement [`AuthBroker`] or deliver [`BrokerReply`].
//! That adapter must authenticate its IPC peer and enforce service/capability
//! binding. These Rust types do not authenticate an issuer or grant kernel rights.
//! The separate VM guest path never reports authenticated user identity.
use zeroize::Zeroize;

pub const MAX_PASSWORD_BYTES: usize = 128;
pub const TICKET_BYTES: usize = 32;
/// Model timeout in boot-monotonic milliseconds; the service enforces its own.
pub const AUTH_TIMEOUT_MS: u64 = 30_000;
/// How long a person can choose a new password after the recovery key.
pub const NEW_PASSWORD_MS: u64 = 600_000;
/// How long the service may take to store a new password.
pub const RENEW_MS: u64 = 60_000;
pub const MAX_RETRY_ACCOUNTS: usize = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AccountId(u64);
impl AccountId {
    pub const fn new(value: u64) -> Option<Self> {
        if value == 0 {
            None
        } else {
            Some(Self(value))
        }
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Account {
    LocalUser(AccountId),
    /// Explicit disposable VM profile, with no password or user-key unlock.
    VmGuest,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuthMethod {
    Password,
    LocalPin,
    Fingerprint,
    Fido2SecurityKey,
    RecoveryMethod,
}
impl AuthMethod {
    /// Source compatibility for the existing preview; use Fido2SecurityKey.
    #[allow(non_upper_case_globals)]
    pub const Fido2: Self = Self::Fido2SecurityKey;

    const fn needs_secret(self) -> bool {
        matches!(self, Self::Password | Self::LocalPin | Self::RecoveryMethod)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuthPurpose {
    Login,
    Unlock,
}

/// Public service-instance binding, not entropy or proof of an issuer.
/// The native adapter must derive this from authenticated boot/session facts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AuthContext {
    boot_id: u64,
    session_id: u64,
    purpose: AuthPurpose,
}
impl AuthContext {
    pub const fn new(boot_id: u64, session_id: u64, purpose: AuthPurpose) -> Option<Self> {
        if boot_id == 0 || session_id == 0 {
            None
        } else {
            Some(Self {
                boot_id,
                session_id,
                purpose,
            })
        }
    }
    pub const fn boot_id(self) -> u64 {
        self.boot_id
    }
    pub const fn session_id(self) -> u64 {
        self.session_id
    }
    pub const fn purpose(self) -> AuthPurpose {
        self.purpose
    }
}

/// Service-supplied earliest retry on the same boot-monotonic clock.
/// This UI cache is additional defense, never the service's rate limiter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RetryPolicy {
    retry_at_ms: u64,
}
impl RetryPolicy {
    pub const fn new(retry_at_ms: u64) -> Self {
        Self { retry_at_ms }
    }
    pub const fn retry_at_ms(self) -> u64 {
        self.retry_at_ms
    }
}

#[derive(Clone, Copy)]
struct AccountRetry {
    account: AccountId,
    policy: RetryPolicy,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    AccountSelection,
    CredentialEntry,
    Authenticating,
    /// The recovery key was right. The person chooses a new password, or opens
    /// the session without one.
    NewPassword,
    SessionStarting,
    Desktop,
    Locked,
    /// Terminal fail-closed state; `last_failure` keeps the reason if there is one.
    Unavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuthFailure {
    Denied,
    Unavailable,
    TimedOut,
    InvalidReply,
    TemporarilyLocked(RetryPolicy),
    Cancelled,
    HardwareUnavailable,
    HardwareRemoved,
    /// The security chip takes no password for now.
    ChipLocked,
    /// The computer started from a release or in a way that nobody approved.
    StartChanged,
    /// The stored sign-in data does not match its account.
    RecordsDamaged,
    /// The drive with the sign-in data does not answer.
    DriveUnavailable,
    /// An update is being tried, so nothing lasting is made before a restart.
    TrialStart,
    ServiceFailure,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    WrongPhase,
    NoAccount,
    GuestHasNoCredential,
    EmptyPassword,
    PasswordFull,
    InvalidPasswordByte,
    EmptyCredential,
    CredentialFull,
    InvalidCredentialByte,
    InvalidTime,
    RetryCapacity,
    StaleReply,
    InvalidTicket,
    CounterExhausted,
    Auth(AuthFailure),
}

/// Public correlation metadata; never a password, challenge, or authority.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AuthRequest {
    id: u64,
    epoch: u64,
    account: AccountId,
    method: AuthMethod,
    context: AuthContext,
    deadline_ms: u64,
}
impl AuthRequest {
    pub const fn id(self) -> u64 {
        self.id
    }
    pub const fn epoch(self) -> u64 {
        self.epoch
    }
    pub const fn account(self) -> AccountId {
        self.account
    }
    pub const fn method(self) -> AuthMethod {
        self.method
    }
    pub const fn context(self) -> AuthContext {
        self.context
    }
    pub const fn deadline_ms(self) -> u64 {
        self.deadline_ms
    }
}

/// Opaque service-issued activation handle, deliberately not Debug/Clone/Copy.
///
/// Construction is for the trusted broker adapter after authenticating the
/// service response. Nonzero bytes are only format validation, not verification
/// of the issuer. The session service must validate this handle again at use.
pub struct BrokerTicket([u8; TICKET_BYTES]);
impl BrokerTicket {
    pub fn from_broker(bytes: [u8; TICKET_BYTES]) -> Result<Self, Error> {
        if bytes.iter().all(|byte| *byte == 0) {
            Err(Error::InvalidTicket)
        } else {
            Ok(Self(bytes))
        }
    }

    pub fn as_bytes(&self) -> &[u8; TICKET_BYTES] {
        &self.0
    }
}
impl Drop for BrokerTicket {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

/// A trusted adapter's reply, bound to the complete original request.
/// Never decode an untrusted application's claim into this type.
pub struct BrokerReply {
    request: AuthRequest,
    outcome: Outcome,
}
enum Outcome {
    Granted(BrokerTicket),
    Opened,
    Failed(AuthFailure),
}
impl BrokerReply {
    pub fn granted(request: AuthRequest, ticket: BrokerTicket) -> Self {
        Self {
            request,
            outcome: Outcome::Granted(ticket),
        }
    }

    /// The session of `request` is open; only for a broker whose activation waits.
    pub fn opened(request: AuthRequest) -> Self {
        Self {
            request,
            outcome: Outcome::Opened,
        }
    }

    pub fn denied(request: AuthRequest, failure: AuthFailure) -> Self {
        Self {
            request,
            outcome: Outcome::Failed(failure),
        }
    }
}

/// Implement only at the trusted IPC boundary to separate authentication and
/// session services. `begin` must not retain the borrowed secret. `activate`
/// must validate the issuer, handle, account/boot/session/purpose binding,
/// challenge freshness, deadline, revocation and scope at the service, then
/// atomically start the authorized session or return failure. Service-side
/// rate limiting survives UI restart/method switching; UI time is not authority.
/// Cancellation must also be delivered to the service by the native adapter.
/// A UI caller cannot make itself authenticated by setting a boolean.
pub trait AuthBroker {
    fn method_available(&self, account: AccountId, method: AuthMethod) -> bool;
    fn begin(&mut self, request: AuthRequest, password: &[u8]) -> Result<(), AuthFailure>;
    fn activate(&mut self, request: AuthRequest, ticket: &BrokerTicket) -> Result<(), AuthFailure>;
    /// Sends a new password for the account whose recovery key was right, and
    /// returns. The answer to `request` is a new ticket or a failure. Only
    /// [`AuthFailure::TrialStart`] leaves `ticket` usable.
    fn renew(
        &mut self,
        _request: AuthRequest,
        _ticket: &BrokerTicket,
        _password: &[u8],
    ) -> Result<(), AuthFailure> {
        Err(AuthFailure::Unavailable)
    }
    /// True when `activate` only sends and the outcome arrives as a reply to
    /// the same request: [`BrokerReply::opened`] or a failure.
    fn activate_waits(&self) -> bool {
        false
    }
    /// Sends a request for the accounts; the answer goes to the shell.
    /// `Unavailable` means that this broker has no list at all. Report a
    /// service that does not answer now as any other failure.
    fn list_accounts(&mut self) -> Result<(), AuthFailure> {
        Err(AuthFailure::Unavailable)
    }
    /// The person locked, or left a request or an activation that still runs.
    /// Send the lock and return; the screen does not wait for it. There is no
    /// default, because a broker that drops it leaves the session open.
    fn lock(&mut self);
    /// Whether the desktop may open without a sign-in. Fixed for a broker: it
    /// never depends on an account or on whether the service answers now.
    fn guest_allowed(&self) -> bool {
        false
    }
}

/// Safe native default until a real authenticated service adapter exists.
pub struct UnavailableBroker;
impl AuthBroker for UnavailableBroker {
    // Nobody signs in here, so there is nothing to lock.
    fn lock(&mut self) {}
    // The disposable VM profile: there is no service, so there are no accounts.
    fn guest_allowed(&self) -> bool {
        true
    }
    fn method_available(&self, _: AccountId, _: AuthMethod) -> bool {
        false
    }
    fn begin(&mut self, _: AuthRequest, _: &[u8]) -> Result<(), AuthFailure> {
        Err(AuthFailure::Unavailable)
    }
    fn activate(&mut self, _: AuthRequest, _: &BrokerTicket) -> Result<(), AuthFailure> {
        Err(AuthFailure::Unavailable)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SessionIdentity {
    Authenticated(AccountId),
    VmGuest,
}

// No Debug/Clone/Copy. Renderers observe a length, and the text only through
// `password_to_show`.
struct Password {
    bytes: [u8; MAX_PASSWORD_BYTES],
    len: usize,
}
impl Password {
    const fn new() -> Self {
        Self {
            bytes: [0; MAX_PASSWORD_BYTES],
            len: 0,
        }
    }

    fn clear(&mut self) {
        self.bytes.zeroize();
        self.len = 0;
    }
}
impl Drop for Password {
    fn drop(&mut self) {
        self.clear();
    }
}

/// Allocator-free interaction state. The already pinned zeroize implementation
/// clears owned password/ticket buffers; this does not erase temporary copies,
/// registers, crash images or another process's storage.
pub struct SessionFlow {
    phase: Phase,
    account: Option<Account>,
    method: AuthMethod,
    password: Password,
    epoch: u64,
    next_request: u64,
    pending: Option<AuthRequest>,
    /// Limit of the step after the first answer; replaces the one of `pending`.
    opening_until_ms: Option<u64>,
    /// End of the time to choose a new password, also after a refusal.
    new_password_until_ms: u64,
    ticket: Option<BrokerTicket>,
    identity: Option<SessionIdentity>,
    last_failure: Option<AuthFailure>,
    context: AuthContext,
    now_ms: u64,
    retry: [Option<AccountRetry>; MAX_RETRY_ACCOUNTS],
}
impl Default for SessionFlow {
    fn default() -> Self {
        Self::new()
    }
}
impl SessionFlow {
    /// Local preview/test correlation only. A real adapter must use
    /// with_context and the *_at methods with authenticated monotonic time.
    /// Separate new() instances are deliberately not global identities.
    pub const fn new() -> Self {
        Self::with_context(AuthContext {
            boot_id: 1,
            session_id: 1,
            purpose: AuthPurpose::Login,
        })
    }

    pub const fn with_context(context: AuthContext) -> Self {
        Self {
            phase: Phase::AccountSelection,
            account: None,
            method: AuthMethod::Password,
            password: Password::new(),
            epoch: 1,
            next_request: 1,
            pending: None,
            opening_until_ms: None,
            new_password_until_ms: 0,
            ticket: None,
            identity: None,
            last_failure: None,
            context,
            now_ms: 0,
            retry: [None; MAX_RETRY_ACCOUNTS],
        }
    }

    pub const fn phase(&self) -> Phase {
        self.phase
    }
    pub const fn selected_account(&self) -> Option<Account> {
        self.account
    }
    pub const fn method(&self) -> AuthMethod {
        self.method
    }
    pub const fn password_len(&self) -> usize {
        self.password.len
    }
    pub const fn pending_request(&self) -> Option<AuthRequest> {
        self.pending
    }
    pub const fn identity(&self) -> Option<SessionIdentity> {
        self.identity
    }
    pub const fn last_failure(&self) -> Option<AuthFailure> {
        self.last_failure
    }
    pub const fn context(&self) -> AuthContext {
        self.context
    }

    pub fn select_account(&mut self, account: Account) -> Result<(), Error> {
        self.invalidate()?;
        self.account = Some(account);
        self.method = AuthMethod::Password;
        self.phase = Phase::CredentialEntry;
        Ok(())
    }

    pub fn select_method(&mut self, method: AuthMethod) -> Result<(), Error> {
        if !matches!(self.phase, Phase::CredentialEntry | Phase::Authenticating) {
            return Err(Error::WrongPhase);
        }
        self.local_account()?;
        self.invalidate()?;
        self.method = method;
        self.phase = Phase::CredentialEntry;
        Ok(())
    }

    pub fn push_password_byte(&mut self, byte: u8) -> Result<(), Error> {
        self.require_password_entry()?;
        self.push_secret_byte(byte)
    }

    /// Method-specific entry; PIN uses ASCII digits, recovery remains opaque.
    /// The authenticated service must enforce its actual credential policy.
    pub fn push_secret_byte(&mut self, byte: u8) -> Result<(), Error> {
        self.require_secret_entry()?;
        if byte == 0
            || byte.is_ascii_control()
            || (self.method == AuthMethod::LocalPin && !byte.is_ascii_digit())
        {
            return Err(if self.method == AuthMethod::Password {
                Error::InvalidPasswordByte
            } else {
                Error::InvalidCredentialByte
            });
        }
        if self.password.len == MAX_PASSWORD_BYTES {
            return Err(if self.method == AuthMethod::Password {
                Error::PasswordFull
            } else {
                Error::CredentialFull
            });
        }
        self.password.bytes[self.password.len] = byte;
        self.password.len += 1;
        Ok(())
    }

    /// Removes one UTF-8 scalar's bytes if the input adapter supplied UTF-8.
    pub fn backspace_password(&mut self) -> Result<(), Error> {
        self.require_password_entry()?;
        self.backspace_secret()
    }

    pub fn backspace_secret(&mut self) -> Result<(), Error> {
        self.require_secret_entry()?;
        if self.password.len > 0 {
            let mut start = self.password.len - 1;
            while start > 0 && self.password.bytes[start] & 0xc0 == 0x80 {
                start -= 1;
            }
            self.password.bytes[start..self.password.len].zeroize();
            self.password.len = start;
        }
        Ok(())
    }

    /// The typed password, only for the field of the trusted screen while the
    /// person asks to see it. Never for semantics, logs or a message.
    pub fn password_to_show(&self) -> &str {
        core::str::from_utf8(&self.password.bytes[..self.password.len]).unwrap_or_default()
    }

    pub fn clear_password(&mut self) {
        self.password.clear();
    }

    /// Compatibility for the local preview, with no autonomous clock source.
    pub fn submit(&mut self, broker: &mut impl AuthBroker) -> Result<AuthRequest, Error> {
        self.submit_at(broker, self.now_ms)
    }

    pub fn submit_at(
        &mut self,
        broker: &mut impl AuthBroker,
        now_ms: u64,
    ) -> Result<AuthRequest, Error> {
        self.advance_time(now_ms)?;
        if self.phase != Phase::CredentialEntry {
            return Err(Error::WrongPhase);
        }
        let account = self.local_account()?;
        if let Some(policy) = self.retry_policy() {
            self.password.clear();
            self.last_failure = Some(AuthFailure::TemporarilyLocked(policy));
            return Err(Error::Auth(AuthFailure::TemporarilyLocked(policy)));
        }
        if !broker.method_available(account, self.method) {
            self.password.clear();
            self.last_failure = Some(AuthFailure::Unavailable);
            return Err(Error::Auth(AuthFailure::Unavailable));
        }
        if self.method.needs_secret() && self.password.len == 0 {
            return Err(if self.method == AuthMethod::Password {
                Error::EmptyPassword
            } else {
                Error::EmptyCredential
            });
        }
        let Some(deadline_ms) = now_ms.checked_add(AUTH_TIMEOUT_MS) else {
            return Err(self.fail_closed(Error::InvalidTime));
        };
        let id = self.next_request;
        let Some(next) = self.next_request.checked_add(1) else {
            return self.exhausted();
        };
        self.next_request = next;
        let request = AuthRequest {
            id,
            epoch: self.epoch,
            account,
            method: self.method,
            context: self.context,
            deadline_ms,
        };
        let result = broker.begin(request, &self.password.bytes[..self.password.len]);
        self.password.clear();
        match result {
            Ok(()) => {
                self.pending = Some(request);
                self.opening_until_ms = None;
                self.last_failure = None;
                self.phase = Phase::Authenticating;
                Ok(request)
            }
            // This account or method cannot be used now; another one may.
            Err(failure @ AuthFailure::Unavailable) => {
                self.record_failure(account, failure)?;
                Err(Error::Auth(failure))
            }
            Err(failure) => Err(self.refuse(account, failure)),
        }
    }

    /// Compatibility for the local preview. Real adapters pass current time.
    pub fn apply_reply(&mut self, reply: BrokerReply) -> Result<(), Error> {
        self.apply_reply_at(reply, self.now_ms)
    }

    pub fn apply_reply_at(&mut self, reply: BrokerReply, now_ms: u64) -> Result<(), Error> {
        self.advance_time(now_ms)?;
        // Only a request that still runs is pending.
        if self.pending != Some(reply.request) {
            return Err(Error::StaleReply);
        }
        let failure = match reply.outcome {
            // The first answer to a recovery key: nothing is open yet.
            Outcome::Granted(ticket)
                if self.phase == Phase::Authenticating
                    && reply.request.method == AuthMethod::RecoveryMethod
                    && self.ticket.is_none() =>
            {
                let Some(until) = now_ms.checked_add(NEW_PASSWORD_MS) else {
                    return Err(self.fail_closed(Error::InvalidTime));
                };
                self.ticket = Some(ticket);
                self.opening_until_ms = Some(until);
                self.new_password_until_ms = until;
                self.phase = Phase::NewPassword;
                return Ok(());
            }
            Outcome::Granted(ticket) if self.phase == Phase::Authenticating => {
                self.ticket = Some(ticket);
                self.phase = Phase::SessionStarting;
                return Ok(());
            }
            Outcome::Opened
                if self.phase == Phase::SessionStarting
                    && self.ticket.is_none()
                    && self.opening_until_ms.is_some() =>
            {
                self.open_session(reply.request);
                return Ok(());
            }
            // Refused before anything was written: the ticket is still good.
            Outcome::Failed(failure @ AuthFailure::TrialStart)
                if self.phase == Phase::Authenticating && self.ticket.is_some() =>
            {
                self.phase = Phase::NewPassword;
                self.opening_until_ms = Some(self.new_password_until_ms);
                self.last_failure = Some(failure);
                return Err(Error::Auth(failure));
            }
            Outcome::Failed(failure) => failure,
            _ => AuthFailure::InvalidReply,
        };
        Err(self.refuse(reply.request.account, failure))
    }

    /// Sends the new password. The session opens with the ticket of the answer.
    pub fn renew_at(
        &mut self,
        broker: &mut impl AuthBroker,
        password: &[u8],
        now_ms: u64,
    ) -> Result<(), Error> {
        self.advance_time(now_ms)?;
        if self.phase != Phase::NewPassword {
            return Err(Error::WrongPhase);
        }
        let request = self.pending.ok_or(Error::WrongPhase)?;
        let ticket = self.ticket.as_ref().ok_or(Error::InvalidTicket)?;
        let Some(until) = now_ms.checked_add(RENEW_MS) else {
            return Err(self.fail_closed(Error::InvalidTime));
        };
        match broker.renew(request, ticket, password) {
            Ok(()) => {
                self.opening_until_ms = Some(until);
                self.last_failure = None;
                self.phase = Phase::Authenticating;
                Ok(())
            }
            // Refused before anything was written: the ticket is still good.
            Err(failure @ AuthFailure::TrialStart) => {
                self.last_failure = Some(failure);
                Err(Error::Auth(failure))
            }
            Err(failure) => Err(self.refuse(request.account, failure)),
        }
    }

    /// Opens the session with the recovery key alone. The old password stays.
    pub fn keep_password(&mut self) -> Result<(), Error> {
        if self.phase != Phase::NewPassword {
            return Err(Error::WrongPhase);
        }
        self.phase = Phase::SessionStarting;
        Ok(())
    }

    /// Compatibility for the local preview. Real adapters pass current time.
    pub fn activate(&mut self, broker: &mut impl AuthBroker) -> Result<(), Error> {
        self.activate_at(broker, self.now_ms)
    }

    pub fn activate_at(&mut self, broker: &mut impl AuthBroker, now_ms: u64) -> Result<(), Error> {
        self.advance_time(now_ms)?;
        if self.phase != Phase::SessionStarting {
            return Err(Error::WrongPhase);
        }
        let request = self.pending.ok_or(Error::WrongPhase)?;
        let ticket = self.ticket.take().ok_or(Error::InvalidTicket)?;
        let Some(until) = now_ms.checked_add(AUTH_TIMEOUT_MS) else {
            return Err(self.fail_closed(Error::InvalidTime));
        };
        match broker.activate(request, &ticket) {
            Ok(()) if broker.activate_waits() => self.opening_until_ms = Some(until),
            Ok(()) => self.open_session(request),
            Err(failure) => return Err(self.refuse(request.account, failure)),
        }
        Ok(())
    }

    fn open_session(&mut self, request: AuthRequest) {
        self.pending = None;
        self.identity = Some(SessionIdentity::Authenticated(request.account));
        self.phase = Phase::Desktop;
    }

    /// Explicit opt-in to a VM fixture. Does not call an authentication broker.
    pub fn begin_guest(&mut self) -> Result<(), Error> {
        if self.phase != Phase::CredentialEntry || self.account != Some(Account::VmGuest) {
            return Err(Error::WrongPhase);
        }
        self.invalidate()?;
        self.phase = Phase::SessionStarting;
        Ok(())
    }

    /// Activates only the selected disposable guest workspace, with no user keys.
    pub fn activate_guest(&mut self) -> Result<(), Error> {
        if self.phase != Phase::SessionStarting || self.account != Some(Account::VmGuest) {
            return Err(Error::WrongPhase);
        }
        self.identity = Some(SessionIdentity::VmGuest);
        self.phase = Phase::Desktop;
        Ok(())
    }

    pub fn cancel(&mut self) -> Result<(), Error> {
        self.invalidate()?;
        self.account = None;
        self.context.purpose = AuthPurpose::Login;
        self.phase = Phase::AccountSelection;
        Ok(())
    }

    /// The native adapter must revoke/cover the real session before returning
    /// input to an untrusted surface. This model cannot revoke kernel grants.
    pub fn lock(&mut self) -> Result<(), Error> {
        let open = matches!(self.identity, Some(SessionIdentity::Authenticated(_)));
        self.invalidate()?;
        if open {
            self.context.purpose = AuthPurpose::Unlock;
        }
        // The page for the recovery key is closed by now.
        if self.method == AuthMethod::RecoveryMethod {
            self.method = AuthMethod::Password;
        }
        self.phase = Phase::Locked;
        Ok(())
    }

    /// Shows credentials again; does not restore any previous session identity.
    pub fn unlock(&mut self) -> Result<(), Error> {
        if self.phase != Phase::Locked {
            return Err(Error::WrongPhase);
        }
        self.invalidate()?;
        self.phase = if self.account.is_some() {
            Phase::CredentialEntry
        } else {
            Phase::AccountSelection
        };
        Ok(())
    }

    pub fn sign_out(&mut self) -> Result<(), Error> {
        self.cancel()
    }

    /// UI timeout defense; the service must independently use its own clock.
    /// Both pending authentication and a granted-but-unused ticket expire.
    pub fn advance_time(&mut self, now_ms: u64) -> Result<(), Error> {
        if now_ms < self.now_ms {
            return Err(self.fail_closed(Error::InvalidTime));
        }
        self.now_ms = now_ms;
        for entry in &mut self.retry {
            if entry.is_some_and(|entry| entry.policy.retry_at_ms <= now_ms) {
                *entry = None;
            }
        }
        if let Some(request) = self.pending {
            if now_ms >= self.opening_until_ms.unwrap_or(request.deadline_ms) {
                self.record_failure(request.account, AuthFailure::TimedOut)?;
                return Err(Error::Auth(AuthFailure::TimedOut));
            }
        }
        Ok(())
    }

    pub fn retry_policy(&self) -> Option<RetryPolicy> {
        let Some(Account::LocalUser(account)) = self.account else {
            return None;
        };
        self.retry.iter().flatten().find_map(|entry| {
            (entry.account == account && entry.policy.retry_at_ms > self.now_ms)
                .then_some(entry.policy)
        })
    }

    fn record_failure(&mut self, account: AccountId, failure: AuthFailure) -> Result<(), Error> {
        self.password.clear();
        self.pending = None;
        self.ticket = None;
        self.identity = None;
        self.last_failure = Some(failure);
        self.phase = Phase::CredentialEntry;
        if let AuthFailure::TemporarilyLocked(policy) = failure {
            if let Err(error) = self.remember_retry(account, policy) {
                return Err(self.fail_closed(error));
            }
        }
        Ok(())
    }

    /// A refusal by the service. One that stopped, or that lost its chip,
    /// ends sign-in until a restart.
    fn refuse(&mut self, account: AccountId, failure: AuthFailure) -> Error {
        if let Err(error) = self.record_failure(account, failure) {
            return error;
        }
        if matches!(
            failure,
            AuthFailure::Unavailable
                | AuthFailure::HardwareUnavailable
                | AuthFailure::HardwareRemoved
                | AuthFailure::ChipLocked
                | AuthFailure::StartChanged
                | AuthFailure::DriveUnavailable
        ) {
            self.account = None;
            self.phase = Phase::Unavailable;
        }
        Error::Auth(failure)
    }

    /// Keeps a wait that the service reports, also without an attempt here.
    pub fn remember_retry(&mut self, account: AccountId, policy: RetryPolicy) -> Result<(), Error> {
        if policy.retry_at_ms <= self.now_ms {
            return Err(Error::Auth(AuthFailure::InvalidReply));
        }
        // No active policy is evicted. The authoritative limiter is at
        // the service and survives even a terminated/restarted UI.
        let slot = self
            .retry
            .iter()
            .position(|entry| entry.is_some_and(|entry| entry.account == account))
            .or_else(|| self.retry.iter().position(Option::is_none))
            .ok_or(Error::RetryCapacity)?;
        let retry_at_ms = self.retry[slot].map_or(policy.retry_at_ms, |old| {
            old.policy.retry_at_ms.max(policy.retry_at_ms)
        });
        self.retry[slot] = Some(AccountRetry {
            account,
            policy: RetryPolicy::new(retry_at_ms),
        });
        Ok(())
    }

    fn fail_closed(&mut self, error: Error) -> Error {
        self.password.clear();
        self.pending = None;
        self.ticket = None;
        self.identity = None;
        self.account = None;
        if self.phase != Phase::Unavailable {
            self.last_failure = Some(AuthFailure::ServiceFailure);
        }
        self.phase = Phase::Unavailable;
        error
    }

    fn local_account(&self) -> Result<AccountId, Error> {
        match self.account {
            Some(Account::LocalUser(account)) => Ok(account),
            Some(Account::VmGuest) => Err(Error::GuestHasNoCredential),
            None => Err(Error::NoAccount),
        }
    }

    fn require_password_entry(&self) -> Result<(), Error> {
        if self.phase != Phase::CredentialEntry || self.method != AuthMethod::Password {
            return Err(Error::WrongPhase);
        }
        self.local_account().map(|_| ())
    }

    fn require_secret_entry(&self) -> Result<(), Error> {
        if self.phase != Phase::CredentialEntry || !self.method.needs_secret() {
            return Err(Error::WrongPhase);
        }
        self.local_account().map(|_| ())
    }

    fn invalidate(&mut self) -> Result<(), Error> {
        self.password.clear();
        self.pending = None;
        self.ticket = None;
        self.identity = None;
        if self.phase == Phase::Unavailable {
            return Err(Error::CounterExhausted);
        }
        self.last_failure = None;
        let Some(epoch) = self.epoch.checked_add(1) else {
            return self.exhausted();
        };
        self.epoch = epoch;
        Ok(())
    }

    fn exhausted<T>(&mut self) -> Result<T, Error> {
        self.password.clear();
        self.pending = None;
        self.ticket = None;
        self.identity = None;
        self.account = None;
        self.phase = Phase::Unavailable;
        Err(Error::CounterExhausted)
    }
}
