//! Host tests against a model of the kernel session table. The model follows
//! A03-GRANT-RETIREMENT-NOTE.md section 1 and the K1c error codes; it is not
//! the kernel. Native negatives on the TEST profile are still required.
use super::*;
use crate::session::{Account, BrokerReply, Phase, SessionFlow};
use std::vec::Vec;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Call {
    Open(u64),
    SetState(u64, u64),
    Retire(u64),
}

#[derive(Clone, Copy, Default)]
struct Slot {
    generation: u32,
    state: u64, // 0 Free, 1 Active, 2 Locked
    user: u64,
}

struct Model {
    slots: [Slot; SLOTS],
    log: Vec<Call>,
    retire_error: Option<Refusal>,
    unlock_error: Option<Refusal>,
}
impl Model {
    fn new() -> Self {
        Self {
            slots: [Slot {
                generation: 1,
                ..Slot::default()
            }; SLOTS],
            log: Vec::new(),
            retire_error: None,
            unlock_error: None,
        }
    }
    fn live(&self, key: u64) -> Result<usize, Refusal> {
        let index = (key & 0xffff_ffff) as usize;
        match self.slots.get(index) {
            Some(slot) if slot.state != 0 && u64::from(slot.generation) == key >> 32 => Ok(index),
            _ => Err(Refusal::Revoked),
        }
    }
    /// Retirement completed by the kernel itself (issuer death, an epoch
    /// overflow): the generation advances and the old key is `Revoked`.
    fn retire_in_kernel(&mut self, key: u64) {
        let index = self.live(key).unwrap();
        self.slots[index].state = 0;
        self.slots[index].generation += 1;
    }
    fn calls_with(&self, key: u64) -> usize {
        self.log
            .iter()
            .filter(|call| matches!(call, Call::SetState(k, _) | Call::Retire(k) if *k == key))
            .count()
    }
}
impl SessionCalls for Model {
    fn open(&mut self, user: u64) -> Result<u64, Refusal> {
        self.log.push(Call::Open(user));
        if user == 0 {
            return Err(Refusal::Other(-1));
        }
        let index = self
            .slots
            .iter()
            .position(|slot| slot.state == 0)
            .ok_or(Refusal::Quota)?;
        self.slots[index].state = ACTIVE;
        self.slots[index].user = user;
        Ok(index as u64 | u64::from(self.slots[index].generation) << 32)
    }
    fn set_state(&mut self, key: u64, state: u64) -> Result<u64, Refusal> {
        self.log.push(Call::SetState(key, state));
        let index = self.live(key)?;
        if state == ACTIVE {
            if let Some(error) = self.unlock_error {
                return Err(error);
            }
        }
        if state != ACTIVE && state != LOCKED {
            return Err(Refusal::Other(-1));
        }
        self.slots[index].state = state;
        Ok(0)
    }
    fn retire(&mut self, key: u64) -> Result<u64, Refusal> {
        self.log.push(Call::Retire(key));
        if let Some(error) = self.retire_error {
            return Err(error);
        }
        self.retire_in_kernel(self.live(key).map(|_| key)?);
        Ok(0)
    }
}

/// Fixture authentication (TEST): grants when `grant` is set.
struct Fixture {
    grant: bool,
    waits: bool,
    locks: usize,
}
impl AuthBroker for Fixture {
    fn method_available(&self, _: AccountId, _: AuthMethod) -> bool {
        true
    }
    fn begin(&mut self, _: AuthRequest, _: &[u8]) -> Result<(), AuthFailure> {
        Ok(())
    }
    fn activate(&mut self, _: AuthRequest, _: &BrokerTicket) -> Result<(), AuthFailure> {
        if self.grant {
            Ok(())
        } else {
            Err(AuthFailure::Denied)
        }
    }
    fn activate_waits(&self) -> bool {
        self.waits
    }
    fn lock(&mut self) {
        self.locks += 1;
    }
}

type Broker = PrincipalBroker<Fixture, Model>;

fn broker() -> Broker {
    let auth = Fixture {
        grant: true,
        waits: false,
        locks: 0,
    };
    PrincipalBroker::new(auth, Principal::new(Model::new()))
}

/// Starts an activation that the service has not answered.
fn waiting(flow: &mut SessionFlow, broker: &mut Broker) -> AuthRequest {
    broker.auth.waits = true;
    if flow.phase() != Phase::CredentialEntry {
        flow.select_account(Account::LocalUser(user(7))).unwrap();
    }
    enter(flow);
    let request = flow.submit(broker).unwrap();
    flow.apply_reply(BrokerReply::granted(request, ticket()))
        .unwrap();
    flow.activate(broker).unwrap();
    request
}

/// As the shell calls it: only through the trait.
fn lock_as_shell(broker: &mut impl AuthBroker) {
    broker.lock();
}

#[test]
fn a_lock_of_the_shell_reaches_the_kernel_session_and_the_service() {
    let (mut flow, mut b) = (SessionFlow::new(), broker());
    sign_in(&mut flow, &mut b, 7);
    lock_as_shell(&mut b);
    assert_eq!(b.principal.active(), None);
    assert_eq!(b.auth.locks, 1);
    assert_eq!(
        model(&b).log,
        [Call::Open(7), Call::SetState(1 << 32, LOCKED)]
    );
}

#[test]
fn a_waiting_activation_binds_only_when_the_service_opened_it() {
    let (mut flow, mut b) = (SessionFlow::new(), broker());
    let request = waiting(&mut flow, &mut b);
    assert_eq!(flow.phase(), Phase::SessionStarting);
    assert!(model(&b).log.is_empty());
    let reply = b.opened(request);
    flow.apply_reply(reply).unwrap();
    assert_eq!(flow.phase(), Phase::Desktop);
    assert_eq!(b.principal.active(), Some((1 << 32, user(7))));
    // The same answer again binds nothing.
    lock_as_shell(&mut b);
    let _ = b.opened(request);
    assert_eq!(b.principal.active(), None);
}

#[test]
fn a_late_opening_after_a_lock_binds_nothing() {
    let (mut flow, mut b) = (SessionFlow::new(), broker());
    let old = waiting(&mut flow, &mut b);
    flow.lock().unwrap();
    lock_as_shell(&mut b);
    let _ = b.opened(old);
    assert!(model(&b).log.is_empty());
    flow.unlock().unwrap();
    let new = waiting(&mut flow, &mut b);
    let _ = b.opened(old);
    assert!(model(&b).log.is_empty());
    let reply = b.opened(new);
    flow.apply_reply(reply).unwrap();
    assert_eq!(flow.phase(), Phase::Desktop);
}

fn user(id: u64) -> AccountId {
    AccountId::new(id).unwrap()
}

fn ticket() -> BrokerTicket {
    BrokerTicket::from_broker([7; 32]).unwrap()
}

/// Synthetic credential, fresh per call (decimal digits of a random hasher
/// output); the fixture authenticator ignores its bytes. Never a fixed value.
fn enter(flow: &mut SessionFlow) {
    use core::hash::{BuildHasher, Hasher};
    use std::string::ToString;
    let synthetic = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish()
        .to_string();
    for byte in synthetic.bytes() {
        flow.push_password_byte(byte).unwrap();
    }
}

/// Authenticate `id` through the flow; returns the phase reached.
fn sign_in(flow: &mut SessionFlow, broker: &mut Broker, id: u64) -> Phase {
    if flow.phase() != Phase::CredentialEntry {
        flow.select_account(Account::LocalUser(user(id))).unwrap();
    }
    enter(flow);
    let request = flow.submit(broker).unwrap();
    flow.apply_reply(BrokerReply::granted(request, ticket()))
        .unwrap();
    let _ = flow.activate(broker);
    flow.phase()
}

fn model(broker: &Broker) -> &Model {
    broker.principal.kernel()
}

#[test]
fn sign_in_binds_one_session_to_the_authenticated_account() {
    let (mut flow, mut b) = (SessionFlow::new(), broker());
    assert_eq!(sign_in(&mut flow, &mut b, 7), Phase::Desktop);
    assert_eq!(b.principal.active(), Some((1 << 32, user(7))));
    assert_eq!(model(&b).log, [Call::Open(7)]);
}

#[test]
fn lock_and_unlock_by_the_same_user_keep_the_key() {
    let (mut flow, mut b) = (SessionFlow::new(), broker());
    sign_in(&mut flow, &mut b, 7);
    let key = 1 << 32;
    flow.lock().unwrap();
    b.lock().unwrap();
    assert_eq!(b.principal.active(), None);
    flow.unlock().unwrap();
    assert_eq!(sign_in(&mut flow, &mut b, 7), Phase::Desktop);
    assert_eq!(b.principal.active(), Some((key, user(7))));
    assert_eq!(
        model(&b).log,
        [
            Call::Open(7),
            Call::SetState(key, LOCKED),
            Call::SetState(key, ACTIVE)
        ]
    );
}

#[test]
fn switch_user_locks_the_first_and_a_third_user_retires_nobody() {
    let (mut flow, mut b) = (SessionFlow::new(), broker());
    sign_in(&mut flow, &mut b, 7);
    flow.lock().unwrap();
    flow.unlock().unwrap();
    flow.cancel().unwrap();
    assert_eq!(sign_in(&mut flow, &mut b, 8), Phase::Desktop);
    assert_eq!(b.principal.active(), Some((1 | 1 << 32, user(8))));
    assert_eq!(model(&b).slots[0].state, LOCKED);
    let calls = model(&b).log.len();
    flow.lock().unwrap();
    flow.unlock().unwrap();
    flow.cancel().unwrap();
    assert_ne!(sign_in(&mut flow, &mut b, 9), Phase::Desktop);
    assert_eq!(model(&b).log.len(), calls, "a full table makes no call");
    assert_eq!(model(&b).slots.map(|slot| slot.user), [7, 8]);
}

#[test]
fn switching_back_locks_the_other_user_and_unlocks_the_held_key() {
    let (mut flow, mut b) = (SessionFlow::new(), broker());
    sign_in(&mut flow, &mut b, 7);
    flow.lock().unwrap();
    flow.unlock().unwrap();
    flow.cancel().unwrap();
    sign_in(&mut flow, &mut b, 8);
    let (first, second) = (1 << 32, 1 | 1 << 32);
    flow.lock().unwrap();
    flow.unlock().unwrap();
    flow.cancel().unwrap();
    let before = model(&b).log.len();
    assert_eq!(sign_in(&mut flow, &mut b, 7), Phase::Desktop);
    assert_eq!(b.principal.active(), Some((first, user(7))));
    assert_eq!(
        model(&b).log[before..],
        [
            Call::SetState(second, LOCKED),
            Call::SetState(first, ACTIVE)
        ]
    );
    assert_eq!(model(&b).slots.map(|slot| slot.state), [ACTIVE, LOCKED]);
}

#[test]
fn sign_out_retires_and_the_next_sign_in_gets_a_new_generation() {
    let (mut flow, mut b) = (SessionFlow::new(), broker());
    sign_in(&mut flow, &mut b, 7);
    let old = 1 << 32;
    assert_eq!(b.sign_out(), Ok(0));
    flow.sign_out().unwrap();
    assert_eq!(b.principal.active(), None);
    assert_eq!(sign_in(&mut flow, &mut b, 7), Phase::Desktop);
    assert_eq!(b.principal.active(), Some((2 << 32, user(7))));
    assert_eq!(model(&b).calls_with(old), 1, "the old key is never reused");
    assert_eq!(b.sign_out(), Ok(0));
    assert_eq!(b.sign_out(), Err(Error::NoSession));
}

#[test]
fn signing_out_the_other_locked_session_preserves_the_active_session() {
    let (mut flow, mut b) = (SessionFlow::new(), broker());
    sign_in(&mut flow, &mut b, 7);
    flow.lock().unwrap();
    flow.unlock().unwrap();
    flow.cancel().unwrap();
    sign_in(&mut flow, &mut b, 8);
    let (first, second) = (1 << 32, 1 | 1 << 32);
    let before = model(&b).log.len();
    assert_eq!(b.sign_out_other_locked(), Ok(0));
    assert_eq!(model(&b).live(first), Err(Refusal::Revoked));
    assert_eq!(model(&b).live(second), Ok(1));
    assert_eq!(model(&b).slots[1].state, ACTIVE);
    assert_eq!(b.principal.active(), Some((second, user(8))));
    assert_eq!(model(&b).log[before..], [Call::Retire(first)]);
    let before = model(&b).log.len();
    assert_eq!(b.sign_out_other_locked(), Err(Error::NoSession));
    assert_eq!(model(&b).log.len(), before);
}

#[test]
fn other_locked_sign_out_refuses_ambiguity_and_retries_retirement_failure() {
    let (mut flow, mut b) = (SessionFlow::new(), broker());
    sign_in(&mut flow, &mut b, 7);
    flow.lock().unwrap();
    flow.unlock().unwrap();
    flow.cancel().unwrap();
    sign_in(&mut flow, &mut b, 8);
    b.principal.kernel.retire_error = Some(Refusal::Other(-5));
    assert_eq!(
        b.sign_out_other_locked(),
        Err(Error::Kernel(Refusal::Other(-5)))
    );
    assert_eq!(model(&b).slots.map(|slot| slot.state), [LOCKED, ACTIVE]);
    b.principal.kernel.retire_error = None;
    assert_eq!(b.sign_out_other_locked(), Ok(0));

    let (mut flow, mut b) = (SessionFlow::new(), broker());
    sign_in(&mut flow, &mut b, 7);
    flow.lock().unwrap();
    flow.unlock().unwrap();
    flow.cancel().unwrap();
    sign_in(&mut flow, &mut b, 8);
    b.lock().unwrap();
    let before = model(&b).log.len();
    assert_eq!(b.sign_out_other_locked(), Err(Error::NoSession));
    assert_eq!(model(&b).log.len(), before);
    assert_eq!(model(&b).slots.map(|slot| slot.state), [LOCKED, LOCKED]);
}

#[test]
fn stale_generation_is_forgotten_and_never_unlocks() {
    let (mut flow, mut b) = (SessionFlow::new(), broker());
    sign_in(&mut flow, &mut b, 7);
    let old = 1 << 32;
    flow.lock().unwrap();
    b.lock().unwrap();
    b.principal.kernel.retire_in_kernel(old);
    flow.unlock().unwrap();
    assert_eq!(sign_in(&mut flow, &mut b, 7), Phase::CredentialEntry);
    assert_eq!(b.principal.active(), None);
    assert_eq!(model(&b).calls_with(old), 2);
    // A fresh sign-in opens a new session; the stale key is not presented.
    assert_eq!(sign_in(&mut flow, &mut b, 7), Phase::Desktop);
    assert_eq!(b.principal.active(), Some((2 << 32, user(7))));
    assert_eq!(model(&b).calls_with(old), 2);
}

#[test]
fn a_session_retired_by_the_kernel_is_gone_at_sign_out() {
    let (mut flow, mut b) = (SessionFlow::new(), broker());
    sign_in(&mut flow, &mut b, 7);
    b.principal.kernel.retire_in_kernel(1 << 32);
    assert_eq!(b.sign_out(), Ok(0));
    assert_eq!(b.principal.active(), None);
    assert_eq!(b.lock(), Ok(()));
    assert_eq!(model(&b).calls_with(1 << 32), 1);
}

#[test]
fn a_lock_refused_as_revoked_drops_the_key() {
    let (mut flow, mut b) = (SessionFlow::new(), broker());
    sign_in(&mut flow, &mut b, 7);
    b.principal.kernel.retire_in_kernel(1 << 32);
    assert_eq!(b.lock(), Err(Error::Revoked));
    assert_eq!(b.principal.active(), None);
    assert_eq!(b.sign_out(), Err(Error::NoSession));
}

#[test]
fn forged_or_unauthenticated_identity_never_reaches_the_kernel() {
    // Authentication refuses activation: no session, no desktop.
    let (mut flow, mut b) = (SessionFlow::new(), broker());
    b.auth.grant = false;
    assert_ne!(sign_in(&mut flow, &mut b, 7), Phase::Desktop);
    assert!(model(&b).log.is_empty());
    // With authentication granting, the remaining refusals must come from the flow.
    b.auth.grant = true;
    // A reply for a request this flow did not make is stale.
    let mut other = SessionFlow::new();
    other.select_account(Account::LocalUser(user(8))).unwrap();
    enter(&mut other);
    let foreign = other.submit(&mut b).unwrap();
    flow.select_account(Account::LocalUser(user(7))).unwrap();
    enter(&mut flow);
    flow.submit(&mut b).unwrap();
    assert!(flow
        .apply_reply(BrokerReply::granted(foreign, ticket()))
        .is_err());
    assert!(flow.activate(&mut b).is_err());
    // The VM guest path never calls the session broker.
    let mut guest = SessionFlow::new();
    guest.select_account(Account::VmGuest).unwrap();
    guest.begin_guest().unwrap();
    guest.activate_guest().unwrap();
    assert!(model(&b).log.is_empty());
    assert_eq!(b.principal.active(), None);
}

#[test]
fn replacement_retires_every_held_key_and_keeps_a_failed_one() {
    let (mut flow, mut b) = (SessionFlow::new(), broker());
    sign_in(&mut flow, &mut b, 7);
    flow.lock().unwrap();
    flow.unlock().unwrap();
    flow.cancel().unwrap();
    sign_in(&mut flow, &mut b, 8);
    b.principal.kernel.retire_error = Some(Refusal::Other(-5));
    assert_eq!(b.retire_all(), Err(Error::Kernel(Refusal::Other(-5))));
    assert!(b.principal.active().is_some(), "a failed retire stays held");
    // The same user signing in again must not resume a key marked for
    // retirement: the retry still fails, so the sign-in is refused.
    flow.lock().unwrap();
    flow.unlock().unwrap();
    let before = model(&b).log.len();
    assert_eq!(sign_in(&mut flow, &mut b, 8), Phase::CredentialEntry);
    assert!(!model(&b).log[before..]
        .iter()
        .any(|call| matches!(call, Call::SetState(_, ACTIVE) | Call::Open(_))));
    b.principal.kernel.retire_error = None;
    assert_eq!(b.retire_all(), Ok(()));
    assert_eq!(b.principal.active(), None);
    assert_eq!(model(&b).slots.map(|slot| slot.state), [0, 0]);
    assert_eq!(model(&b).slots.map(|slot| slot.generation), [2, 2]);
}

#[test]
fn an_unlock_refused_for_quota_retires_the_session() {
    let (mut flow, mut b) = (SessionFlow::new(), broker());
    sign_in(&mut flow, &mut b, 7);
    let key = 1 << 32;
    flow.lock().unwrap();
    b.lock().unwrap();
    // An unlock_epoch that cannot advance answers Quota (K1c).
    b.principal.kernel.unlock_error = Some(Refusal::Quota);
    flow.unlock().unwrap();
    assert_eq!(sign_in(&mut flow, &mut b, 7), Phase::CredentialEntry);
    assert_eq!(b.principal.active(), None);
    assert_eq!(model(&b).log.last(), Some(&Call::Retire(key)));
    assert_eq!(model(&b).slots[0].generation, 2);
}

#[test]
fn refusal_codes_follow_capability_core() {
    assert_eq!(Refusal::from_code(-10), Refusal::Revoked);
    assert_eq!(Refusal::from_code(-7), Refusal::Quota);
    assert_eq!(Refusal::from_code(-5), Refusal::Other(-5));
}
