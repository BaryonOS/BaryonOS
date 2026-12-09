#![no_std]
#![forbid(unsafe_code)]
//! A03 grant broker fixture: a fixed wire codec plus the broker decision.
//! The broker is the trusted adapter of `nieuw-os-task-grant-core`: the only
//! identity it accepts is the kernel-supplied sender PID of each IPC message.
//! The request's claimed actor field exists solely to prove it is ignored.
//!
//! Security invariant (A03-T2c): a client's request causes a volume READ of
//! object O only while the broker holds a live task-grant-core grant with
//! actor == the kernel-supplied sender, object (O, rev) where rev is O's
//! current volume revision, and right READ. Every grant-decision denial is
//! decided before, and makes zero, transport calls. The broker builds every
//! volume request itself and only ever sends STAT (startup registration,
//! re-registration after a Stale READ, and the revision check that replaces
//! READ for an empty object) and READ with selector 0; it has no write path
//! and never relays client bytes to the volume.

use nieuw_os_task_grant_core::{Actor, Duration, Error, Grants, Handle, Object, Operation, Rights};
use volume_core::client::{Client, Transport};
use volume_core::{wire, Status};

pub mod dialog;

use dialog::{decode_ask, Asked, Dialog, Grant, Session, OP_ASK};

/// Message tag of every broker request and reply ("A3TG").
pub const TAG: u64 = 0x4133_5447;
/// Request: operation, object id, claimed actor PID (three little-endian u64).
pub const REQUEST_SIZE: usize = 24;
/// Reply: status, data length, then at most `DATA_MAX` data bytes.
pub const REPLY_SIZE: usize = 32;
pub const DATA_MAX: usize = 16;

pub const OP_READ: u64 = 1;
pub const OP_WRITE: u64 = 2;
pub const OP_CLOSE: u64 = 3;
/// A request claiming to report a process exit. Always denied: retirement is
/// driven only by the kernel's capability lifecycle (`client_gone`), never by
/// an app message.
pub const OP_RETIRE: u64 = 4;

pub const STATUS_OK: u64 = 1;
pub const STATUS_DENIED: u64 = 2;
pub const STATUS_BAD_REQUEST: u64 = 3;
/// Broker-to-helper ordering signal: the owner's first phase is served.
pub const STATUS_GO: u64 = 4;
/// Broker-to-owner ordering signal: the helper's phase is served.
pub const STATUS_RESUME: u64 = 5;
/// Host-only, not yet on the native wire: session principal revision 5
/// section 5 step 1 (`session_of` reports the sender unbound). It is decided
/// before any prompt and reveals nothing about the user. Every other session
/// failure, including a non-`Active` state, answers `STATUS_DENIED`.
pub const STATUS_DENIED_NO_SESSION: u64 = 6;

/// Kernel errors on a client's reply endpoint (owned by that client).
const REVOKED: i64 = -10;
const CLOSED: i64 = -9;
const AGAIN: i64 = -8;

/// A03-T2c-3 (owner option A, reply-endpoint closure): classify a kernel error
/// from probing or sending to a client's reply endpoint. `Some(true)`: the
/// client's authority is gone (Revoked after its exit or an ancestor revoke,
/// Closed after it dropped its last RECV), so retire all its grants (fail
/// closed). `Some(false)`: the client is alive (queue full). `None`: any other
/// error is the broker's own fault and must not be read as a client exit.
pub fn client_gone(code: i64) -> Option<bool> {
    match code {
        REVOKED | CLOSED => Some(true),
        AGAIN => Some(false),
        _ => None,
    }
}

pub const OBJECT_ONE: u64 = 1;
pub const OBJECT_TWO: u64 = 2;
/// The volume objects the broker registers at startup (domain 0 ids).
pub const OBJECTS: [u64; 2] = [OBJECT_ONE, OBJECT_TWO];
/// Revision of the fixture objects (`FixtureVolume`, first commit in tests).
pub const REVISION: u64 = 1;
/// Fixed, known content of object 1.
pub const CONTENT: &[u8; 12] = b"A03 grant ok";
/// Boot-scoped epoch. PIDs are never reused within a boot (see README), so
/// the PID alone distinguishes process incarnations in this fixture.
pub const EPOCH: u64 = 1;

/// Fixture rights bits and duration code of the kernel bootstrap grant word.
pub const RIGHT_READ: u64 = 1;
pub const RIGHT_WRITE: u64 = 2;
pub const RIGHT_EXPORT: u64 = 4;
pub const DURATION_UNTIL_CLOSE: u64 = 1;
pub const DURATION_SESSION: u64 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    pub op: u64,
    pub object: u64,
    /// App-supplied and untrusted; never used for any decision.
    pub claimed_actor: u64,
}

fn get(bytes: &[u8], index: usize) -> u64 {
    let mut word = [0; 8];
    word.copy_from_slice(&bytes[index * 8..index * 8 + 8]);
    u64::from_le_bytes(word)
}

/// Rejects a wrong length or unknown operation. `OP_ASK` decodes (R6), but
/// only `Broker::ask_in_session` acts on it; `handle` denies it.
pub fn decode_request(payload: &[u8]) -> Option<Request> {
    if payload.len() != REQUEST_SIZE {
        return None;
    }
    let request = Request {
        op: get(payload, 0),
        object: get(payload, 1),
        claimed_actor: get(payload, 2),
    };
    matches!(
        request.op,
        OP_READ | OP_WRITE | OP_CLOSE | OP_RETIRE | OP_ASK
    )
    .then_some(request)
}

pub fn encode_request(request: Request) -> [u8; REQUEST_SIZE] {
    let mut bytes = [0; REQUEST_SIZE];
    bytes[..8].copy_from_slice(&request.op.to_le_bytes());
    bytes[8..16].copy_from_slice(&request.object.to_le_bytes());
    bytes[16..].copy_from_slice(&request.claimed_actor.to_le_bytes());
    bytes
}

pub fn encode_reply(status: u64, data: &[u8]) -> [u8; REPLY_SIZE] {
    let length = data.len().min(DATA_MAX);
    let mut bytes = [0; REPLY_SIZE];
    bytes[..8].copy_from_slice(&status.to_le_bytes());
    bytes[8..16].copy_from_slice(&(length as u64).to_le_bytes());
    bytes[16..16 + length].copy_from_slice(&data[..length]);
    bytes
}

/// Returns (status, data, length); rejects a wrong size or oversized length.
pub fn decode_reply(payload: &[u8]) -> Option<(u64, [u8; DATA_MAX], usize)> {
    if payload.len() != REPLY_SIZE {
        return None;
    }
    let length = usize::try_from(get(payload, 1)).ok()?;
    if length > DATA_MAX {
        return None;
    }
    let mut data = [0; DATA_MAX];
    data[..length].copy_from_slice(&payload[16..16 + length]);
    Some((get(payload, 0), data, length))
}

/// The authenticated actor for a kernel-supplied sender PID. There is no app
/// principal registry yet, so the PID also stands in for the app identity.
pub fn actor(pid: u64) -> Actor {
    Actor {
        app: pid,
        pid,
        epoch: EPOCH,
    }
}

mod scope {
    /// Owner of volume domain 0 (A03 object scope, B1/B4). The broker copies
    /// the kernel-written startup word once, at construction; the field is
    /// private and nothing can change it afterwards, so no request or IPC
    /// supplies or rewrites an owner.
    ///
    /// ```
    /// use nieuw_os_task_grant_broker_example::DomainOwner;
    /// let owner = DomainOwner::from_startup_word(7);
    /// assert!(owner.admits(7) && !owner.admits(8));
    /// ```
    ///
    /// ```compile_fail
    /// let mut owner = nieuw_os_task_grant_broker_example::DomainOwner::from_startup_word(7);
    /// owner.0 = 8; // private: the owner cannot be rewritten after the copy
    /// ```
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct DomainOwner(u64);

    impl DomainOwner {
        /// From the kernel-written startup word; 0 means no recorded owner.
        pub const fn from_startup_word(word: u64) -> Self {
            Self(word)
        }

        /// The owner check: true only when a nonzero owner equals
        /// `session_user`, the kernel-reported user of the sender's session.
        /// Owner 0 denies every user. No administrator or system owner
        /// encoding is defined yet; when one is, it must deny here as well.
        pub const fn admits(self, session_user: u64) -> bool {
            self.0 != 0 && session_user == self.0
        }
    }
}

pub use scope::DomainOwner;

const HANDLES: usize = 4;

/// One issued grant: holder, object, core handle and bound session.
type Entry = (Actor, Object, Handle, Option<Session>);

pub struct Broker<T: Transport> {
    /// Sole client of volume domain 0; only STAT and READ are ever sent.
    volume: Client<T>,
    grants: Grants<2, HANDLES>,
    /// Mirror of the core's registered objects with each one's exact length
    /// at that revision (`Client::read` needs it), indexed like `OBJECTS`.
    registered: [Option<(Object, usize)>; 2],
    /// Broker-side index of issued grants: holder, object, core handle and the
    /// session the grant is bound to (spec revision 5 section 5: key, user,
    /// `switch_epoch`). `None` only for the unscoped test/fixture entry.
    handles: [Option<Entry>; HANDLES],
    /// Owner of volume domain 0, fixed at construction.
    owner: DomainOwner,
}

impl<T: Transport> Broker<T> {
    /// A broker with no recorded domain owner: `handle_in_session` denies
    /// every request.
    pub fn new(transport: T, epoch: u64) -> Self {
        Self::with_owner(transport, epoch, DomainOwner::from_startup_word(0))
    }

    /// Registers each of `OBJECTS` at its current volume revision (STAT). An
    /// object whose STAT fails stays unregistered and can never be granted.
    /// `owner` must come from the kernel-written startup word, never from IPC.
    pub fn with_owner(transport: T, epoch: u64, owner: DomainOwner) -> Self {
        let mut broker = Self {
            owner,
            volume: Client::new(transport, epoch, 1),
            grants: Grants::new(1),
            registered: [None; 2],
            handles: [None; HANDLES],
        };
        for (slot, id) in OBJECTS.into_iter().enumerate() {
            if let Ok(stat) = broker.volume.stat(id) {
                let object = Object {
                    id,
                    revision: stat.revision,
                };
                // Fresh two-slot table with distinct ids: registration cannot fail.
                if broker.grants.register_object(object).is_ok() {
                    broker.registered[slot] = Some((object, stat.length));
                }
            }
        }
        broker
    }

    /// FIXTURE: stands in for the trusted permission dialog (U-owned, not
    /// built). Only the trusted bootstrap may call this, never a request.
    /// Public only for host tests and the `fixture-profile` build of the
    /// `native-task-grant` broker; the volume broker commits through
    /// `trusted_grant_in_session`.
    #[cfg(any(test, feature = "fixture-profile"))]
    pub fn trusted_grant(
        &mut self,
        pid: u64,
        object: u64,
        revision: u64,
        rights: u64,
        duration: u64,
    ) -> Result<(), Error> {
        self.grant_bound(pid, object, revision, rights, duration, None)
    }

    fn grant_bound(
        &mut self,
        pid: u64,
        object: u64,
        revision: u64,
        rights: u64,
        duration: u64,
        session: Option<Session>,
    ) -> Result<(), Error> {
        if pid == 0 || rights & !(RIGHT_READ | RIGHT_WRITE | RIGHT_EXPORT) != 0 {
            return Err(Error::Denied);
        }
        let duration = match duration {
            DURATION_UNTIL_CLOSE => Duration::UntilClose,
            DURATION_SESSION => Duration::Session,
            _ => return Err(Error::Denied),
        };
        self.reclaim();
        let slot = self
            .handles
            .iter()
            .position(Option::is_none)
            .ok_or(Error::GrantTableFull)?;
        let (holder, object) = (
            actor(pid),
            Object {
                id: object,
                revision,
            },
        );
        let handle = self.grants.grant(
            holder,
            object,
            Rights {
                read: rights & RIGHT_READ != 0,
                write: rights & RIGHT_WRITE != 0,
                export: rights & RIGHT_EXPORT != 0,
            },
            duration,
        )?;
        self.handles[slot] = Some((holder, object, handle, session));
        Ok(())
    }

    /// Commit of a dialog decision (dialog spec section 5; B condition on
    /// #723): re-checks, immediately before the commit, that `session_user`
    /// (the user of the requester's re-queried `Active` session) is the
    /// domain owner, that `grant.revision` is still the object's registered
    /// revision, and that no `RIGHT_EXPORT` is granted (Security Floor item
    /// 4). Any mismatch is `Error::Denied` and commits nothing.
    /// `trusted_grant` stays the unscoped FIXTURE entry of `apply_fixture`.
    /// The grant is bound to `session` (key, user, `switch_epoch`) and is
    /// retired once the requester's session no longer `resumes` it.
    pub fn trusted_grant_in_session(
        &mut self,
        session: Session,
        grant: &Grant,
    ) -> Result<(), Error> {
        if !self.commit_ok(session.user, grant) {
            return Err(Error::Denied);
        }
        self.grant_bound(
            grant.requester,
            grant.object,
            grant.revision,
            grant.rights,
            grant.duration,
            Some(session),
        )
    }

    /// Commit of a `Decided::Grant` (B n1 and n5 on #841): `fresh` is the
    /// requester's record re-queried immediately before the commit. It must
    /// equal the decided session as a whole (key, user and both epochs), so a
    /// lock, unlock, switch or retirement between decide and commit denies
    /// and commits nothing.
    pub fn commit_decided(
        &mut self,
        decided: Session,
        fresh: Option<Session>,
        grant: &Grant,
    ) -> Result<(), Error> {
        if fresh != Some(decided) {
            return Err(Error::Denied);
        }
        self.trusted_grant_in_session(decided, grant)
    }

    /// The re-check of `trusted_grant_in_session`, also for `Dialog::decide`'s
    /// `commit_ok`, so that a failure there denies and cools down (D12).
    pub fn commit_ok(&self, session_user: u64, grant: &Grant) -> bool {
        let current = Object {
            id: grant.object,
            revision: grant.revision,
        };
        self.owner.admits(session_user)
            && self.object(grant.object) == Some(current)
            && grant.rights & RIGHT_EXPORT == 0
    }

    /// D13: whether live grants of `sender` on the currently registered
    /// object `id` already authorize every right in `rights`. Zero rights,
    /// `RIGHT_EXPORT` and unknown bits are never covered.
    pub fn covers(&self, sender: u64, id: u64, rights: u64) -> bool {
        let Some(object) = self.object(id) else {
            return false;
        };
        let actor = actor(sender);
        rights != 0
            && rights & !(RIGHT_READ | RIGHT_WRITE) == 0
            && [
                (RIGHT_READ, Operation::Read),
                (RIGHT_WRITE, Operation::Write),
            ]
            .into_iter()
            .all(|(bit, operation)| rights & bit == 0 || self.permitted(actor, object, operation))
    }

    /// Frees index entries whose core grant no longer authorizes anything
    /// (closed, revoked or retired). Live session grants keep their entry.
    fn reclaim(&mut self) {
        for slot in &mut self.handles {
            if let Some((holder, object, handle, _)) = *slot {
                let live = [Operation::Read, Operation::Write, Operation::Export]
                    .into_iter()
                    .any(|operation| {
                        self.grants
                            .authorize(handle, holder, object, operation)
                            .is_ok()
                    });
                if !live {
                    *slot = None;
                }
            }
        }
    }

    fn slot(id: u64) -> Option<usize> {
        OBJECTS.iter().position(|known| *known == id)
    }

    /// The object as currently registered (id and authoritative revision).
    fn object(&self, id: u64) -> Option<Object> {
        Some(self.registered[Self::slot(id)?]?.0)
    }

    /// The whole READ decision; sends nothing. `sender` must be the
    /// kernel-supplied sender PID. Returns the granted (O, rev) to fetch.
    pub fn authorize_read(&self, sender: u64, id: u64) -> Option<Object> {
        let object = self.object(id)?;
        self.permitted(actor(sender), object, Operation::Read)
            .then_some(object)
    }

    /// Fetches at most `DATA_MAX` bytes of an authorised object. Every non-OK
    /// outcome answers DENIED without data and retires all grants on it.
    fn read(&mut self, granted: Object) -> (u64, [u8; DATA_MAX], usize) {
        let Some(slot) = Self::slot(granted.id) else {
            return (STATUS_DENIED, [0; DATA_MAX], 0);
        };
        let length = self.registered[slot].map_or(0, |(_, length)| length);
        let mut data = [0; DATA_MAX];
        // shortcut: streams the whole object to return its first DATA_MAX
        // bytes (`Client::read` needs the exact length); add a bounded read
        // when objects grow beyond fixture size.
        let result = if length == 0 {
            // `Client::read` sends nothing for an empty object; STAT still
            // checks that (O, rev) is O's current state.
            match self.volume.stat(granted.id) {
                Ok(stat) if stat.revision == granted.revision => Ok(0),
                Ok(_) => Err(Status::Stale),
                Err((status, _)) => Err(status),
            }
        } else {
            self.volume
                .read(granted.id, granted.revision, length, |offset, bytes| {
                    if offset < DATA_MAX {
                        let count = bytes.len().min(DATA_MAX - offset);
                        data[offset..offset + count].copy_from_slice(&bytes[..count]);
                    }
                })
        };
        match result {
            Ok(_) => (STATUS_OK, data, length.min(DATA_MAX)),
            Err(status) => {
                self.retire_object(slot, granted, status);
                (STATUS_DENIED, [0; DATA_MAX], 0)
            }
        }
    }

    /// Fail closed after a failed READ of `granted`. Stale: re-STAT and
    /// advance the registered revision, which retires every grant on the
    /// object. Any other failure (NotFound, protocol or transport error, or a
    /// failed re-STAT) revokes every grant on the object while keeping its
    /// registration: the broker can no longer vouch that (O, rev) is O's
    /// current state (deleted, volume replaced, reply lost), and the cost of a
    /// transient failure is only a fresh trusted grant.
    fn retire_object(&mut self, slot: usize, granted: Object, status: Status) {
        if status == Status::Stale {
            if let Ok(stat) = self.volume.stat(granted.id) {
                let object = Object {
                    id: granted.id,
                    revision: stat.revision,
                };
                if self.grants.advance_revision(object).is_ok() {
                    self.registered[slot] = Some((object, stat.length));
                    self.reclaim();
                    return;
                }
            }
        }
        for (_, object, handle, _) in self.handles.iter().flatten() {
            if object.id == granted.id {
                // A stale handle is already dead; nothing else to retire.
                let _ = self.grants.revoke(*handle);
            }
        }
        self.reclaim();
    }

    fn permitted(&self, actor: Actor, object: Object, operation: Operation) -> bool {
        self.handles.iter().flatten().any(|(_, _, handle, _)| {
            self.grants
                .authorize(*handle, actor, object, operation)
                .is_ok()
        })
    }

    /// Live grants held by `pid` on any known object, derived from the table.
    pub fn live_grants(&self, pid: u64) -> u64 {
        let actor = actor(pid);
        self.handles
            .iter()
            .flatten()
            .filter(|(holder, object, handle, _)| {
                *holder == actor
                    && [Operation::Read, Operation::Write, Operation::Export]
                        .into_iter()
                        .any(|operation| {
                            self.grants
                                .authorize(*handle, actor, *object, operation)
                                .is_ok()
                        })
            })
            .count() as u64
    }

    /// Trusted lifecycle operation: `pid` must come from an authenticated
    /// capability lifecycle (`client_gone`), never from a request. Returns the
    /// grants retired.
    pub fn retire_process(&mut self, pid: u64) -> Result<u64, Error> {
        let before = self.live_grants(pid);
        self.grants.retire_process(actor(pid))?;
        let after = self.live_grants(pid);
        self.reclaim();
        Ok(before - after)
    }

    /// Revokes every entry for which `retire` holds; returns how many live
    /// grants were revoked.
    fn revoke_where(&mut self, mut retire: impl FnMut(Actor, Option<Session>) -> bool) -> u64 {
        let mut retired = 0;
        for (holder, object, handle, bound) in self.handles.iter().flatten() {
            let live = [Operation::Read, Operation::Write, Operation::Export]
                .into_iter()
                .any(|operation| {
                    self.grants
                        .authorize(*handle, *holder, *object, operation)
                        .is_ok()
                });
            if live && retire(*holder, *bound) && self.grants.revoke(*handle).is_ok() {
                retired += 1;
            }
        }
        self.reclaim();
        retired
    }

    /// Spec section 5 step 4 (grant-retirement note section 2 item 1):
    /// `sender`'s session-bound grants whose session does not `resume` the
    /// sender's current `Active` session are retired before any decision.
    fn retire_unbound(&mut self, sender: u64, current: Session) -> u64 {
        let sender = actor(sender);
        self.revoke_where(|holder, bound| {
            holder == sender && bound.is_some_and(|b| !b.resumes(current))
        })
    }

    /// Grant-retirement note section 2 item 2: on each `SESSION_OBSERVE`
    /// poll, `query` returns the raw `session_query` record of a bound key
    /// (`None` for `Revoked` or any error). Every session-bound grant whose
    /// session does not `survive` that result is retired; `Locked` keeps its
    /// grants (U1). Returns the grants retired.
    pub fn sweep(&mut self, mut query: impl FnMut(u64) -> Option<[u64; 5]>) -> u64 {
        self.revoke_where(|_, bound| bound.is_some_and(|b| !b.survives(query(b.key))))
    }

    /// Session-scoped request path (session principal revision 5, section 5
    /// steps 1–3 and 5). `session` is the sender's kernel session record
    /// (`Session::from_record` of `session_of`), never a request field; `None`
    /// (not `Active`) denies everything, CLOSE included (stricter than step
    /// 2). The owner check runs next: a mismatch, or owner 0, denies before
    /// any object or grant lookup, prompt or transport call. An OK reply is
    /// sent only if `recheck` (`session_query` of the key, taken immediately
    /// before the reply) still `resumes` the session: same key, user and
    /// `switch_epoch`; `unlock_epoch` is not compared (U1). The native volume
    /// broker serves every request here, with the owner from kernel word 472.
    pub fn handle_in_session(
        &mut self,
        sender: u64,
        session: Option<Session>,
        request: Request,
        recheck: impl FnOnce() -> Option<Session>,
    ) -> (u64, [u8; DATA_MAX], usize) {
        const DENIED: (u64, [u8; DATA_MAX], usize) = (STATUS_DENIED, [0; DATA_MAX], 0);
        let Some(session) = session.filter(|s| self.owner.admits(s.user)) else {
            return DENIED;
        };
        self.retire_unbound(sender, session);
        let reply = self.decide(sender, request);
        if reply.0 == STATUS_OK && !recheck().is_some_and(|now| session.resumes(now)) {
            return DENIED;
        }
        reply
    }

    /// `OP_ASK` (dialog spec section 5), in the spec order: no `Active`
    /// session, then the owner scope (section 2 item 7), then a malformed ask
    /// word (`STATUS_BAD_REQUEST`), then step 3 (`RIGHT_EXPORT`, zero rights,
    /// unknown duration), then an unregistered object, all answer before the
    /// covering check and with zero prompts. A covering grant (step 4, D13)
    /// answers `STATUS_OK` with zero prompts, subject to the same `recheck`
    /// as `handle_in_session`. Otherwise `dialog.ask` decides steps 5–7.
    /// Returns the status to answer now, or `None` when the reply is deferred
    /// because the entry was queued.
    pub fn ask_in_session(
        &mut self,
        dialog: &mut Dialog,
        sender: u64,
        session: Option<Session>,
        request: Request,
        now: u64,
        recheck: impl FnOnce() -> Option<Session>,
    ) -> Option<u64> {
        let Some(session) = session.filter(|s| self.owner.admits(s.user)) else {
            return Some(STATUS_DENIED);
        };
        self.retire_unbound(sender, session);
        if request.op != OP_ASK {
            return Some(STATUS_DENIED);
        }
        let Some((rights, duration)) = decode_ask(request.claimed_actor) else {
            return Some(STATUS_BAD_REQUEST);
        };
        if dialog::ask_refused(rights, duration) {
            return Some(STATUS_DENIED);
        }
        let Some(object) = self.object(request.object) else {
            return Some(STATUS_DENIED);
        };
        if self.covers(sender, object.id, rights) {
            let resumed = recheck().is_some_and(|now| session.resumes(now));
            return Some(if resumed { STATUS_OK } else { STATUS_DENIED });
        }
        match dialog.ask(
            sender,
            object.id,
            object.revision,
            request.claimed_actor,
            session,
            now,
        ) {
            Asked::Queued => None,
            Asked::BadRequest => Some(STATUS_BAD_REQUEST),
            Asked::Denied => Some(STATUS_DENIED),
        }
    }

    /// Decides one request without session or owner scope. `sender` must be
    /// the kernel-supplied sender PID. Returns the reply status, data and data
    /// length (as `decode_reply`). `OP_ASK` is always DENIED here. B's
    /// condition (no public bypass): public only for host tests and the
    /// `fixture-profile` build of the `native-task-grant` broker.
    #[cfg(any(test, feature = "fixture-profile"))]
    pub fn handle(&mut self, sender: u64, request: Request) -> (u64, [u8; DATA_MAX], usize) {
        self.decide(sender, request)
    }

    fn decide(&mut self, sender: u64, request: Request) -> (u64, [u8; DATA_MAX], usize) {
        const DENIED: (u64, [u8; DATA_MAX], usize) = (STATUS_DENIED, [0; DATA_MAX], 0);
        const OK: (u64, [u8; DATA_MAX], usize) = (STATUS_OK, [0; DATA_MAX], 0);
        let actor = actor(sender);
        let Some(object) = self.object(request.object) else {
            return DENIED;
        };
        match request.op {
            OP_READ => match self.authorize_read(sender, request.object) {
                Some(granted) => self.read(granted),
                None => DENIED,
            },
            // No write path exists: an authorized write is only acknowledged
            // and never reaches the volume.
            OP_WRITE if self.permitted(actor, object, Operation::Write) => OK,
            // close() succeeds for a non-holder without retiring anything, so
            // only an actor holding a live grant on the object may close it.
            OP_CLOSE
                if [Operation::Read, Operation::Write, Operation::Export]
                    .into_iter()
                    .any(|operation| self.permitted(actor, object, operation)) =>
            {
                match self.grants.close(actor, object) {
                    Ok(()) => OK,
                    Err(_) => DENIED,
                }
            }
            _ => DENIED,
        }
    }
}

/// FIXTURE for the native bin until T2c-2 wires a real volume domain: a
/// read-only stand-in that answers STAT and READ (selector 0) for `OBJECTS`
/// at `REVISION` (object 1 holds `CONTENT`, object 2 is empty) and refuses
/// every other request. Replies still pass `Client`'s strict validation.
pub struct FixtureVolume {
    pub epoch: u64,
}

impl Transport for FixtureVolume {
    fn call(&mut self, body: &[u8; wire::SIZE]) -> Result<[u8; wire::SIZE], Status> {
        let request = wire::header(body);
        let content: &[u8] = match request.object {
            OBJECT_ONE => CONTENT,
            OBJECT_TWO => &[],
            _ => return Ok(wire::error_reply(&request, self.epoch, Status::NotFound, 0)),
        };
        let mut reply = wire::Header::new(
            request.operation,
            request.request_id,
            self.epoch,
            request.object,
        );
        reply.revision = REVISION;
        match request.operation {
            wire::STAT => {
                const NAME: &[u8] = b"fixture";
                let mut data = [0; wire::STAT_LENGTH as usize];
                data[..NAME.len()].copy_from_slice(NAME);
                data[48..56].copy_from_slice(&1u64.to_le_bytes()); // created
                data[56..64].copy_from_slice(&1u64.to_le_bytes()); // modified
                data[72..80].copy_from_slice(&REVISION.to_le_bytes()); // version
                reply.length = wire::STAT_LENGTH;
                reply.name_length = NAME.len() as u32;
                reply.aux = content.len() as u64;
                Ok(wire::encode(&reply, &data))
            }
            wire::READ
                if request.revision == REVISION
                    && request.name_length == 0
                    && request.aux <= content.len() as u64 =>
            {
                let data = &content[request.aux as usize..];
                let data = &data[..data.len().min(request.count as usize)];
                reply.aux = request.aux;
                reply.length = data.len() as u32;
                Ok(wire::encode(&reply, data))
            }
            wire::READ => Ok(wire::error_reply(&request, self.epoch, Status::Stale, 0)),
            _ => Ok(wire::error_reply(&request, self.epoch, Status::NoSys, 0)),
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::{cell::RefCell, rc::Rc, vec, vec::Vec};

    use super::*;
    use dialog::Decided;
    use volume_core::{service::Service, table::Table, Disk, SECTOR, VOLUME_SECTORS};

    #[test]
    fn only_revoked_or_closed_reply_endpoints_retire() {
        assert_eq!(client_gone(-10), Some(true));
        assert_eq!(client_gone(-9), Some(true));
        // A live client with a full queue is not an exit.
        assert_eq!(client_gone(-8), Some(false));
        // BadHandle and every other code are broker faults, never an exit.
        for code in [-1, -2, -3, -4, -5, -6, -7, -11, 0, 1] {
            assert_eq!(client_gone(code), None);
        }
    }

    const OWNER: u64 = 3;
    const HELPER: u64 = 4;
    const VOLUME_EPOCH: u64 = 7;

    struct Memory(Vec<[u8; SECTOR]>);

    impl Disk for Memory {
        fn read(&mut self, sector: u64, buffer: &mut [u8; SECTOR]) -> Result<(), Status> {
            *buffer = *self.0.get(sector as usize).ok_or(Status::Range)?;
            Ok(())
        }
        fn write(&mut self, sector: u64, buffer: &[u8; SECTOR]) -> Result<(), Status> {
            *self.0.get_mut(sector as usize).ok_or(Status::Range)? = *buffer;
            Ok(())
        }
        fn flush(&mut self) -> Result<(), Status> {
            Ok(())
        }
    }

    /// The real volume service on a RAM disk, reached as domain 0.
    type Volume = Rc<RefCell<(Service, Memory)>>;

    fn serve(volume: &Volume, request: &[u8; wire::SIZE]) -> [u8; wire::SIZE] {
        let (service, disk) = &mut *volume.borrow_mut();
        service.handle(0, request, disk)
    }

    /// The broker's transport: records every request operation. `fault`
    /// replaces the service with a transport error or a NotFound reply.
    struct Recorder {
        volume: Volume,
        ops: Vec<u16>,
        fault: Option<Status>,
        /// 1-based call number answered with a Stale reply.
        stale_at: Option<usize>,
        /// 1-based call number failed with a transport error.
        fail_at: Option<usize>,
    }

    impl Transport for Recorder {
        fn call(&mut self, request: &[u8; wire::SIZE]) -> Result<[u8; wire::SIZE], Status> {
            let header = wire::header(request);
            // Pin the request shape: only STAT or READ, a known object, and
            // READ selector 0 (current content, never history).
            assert!(matches!(header.operation, wire::STAT | wire::READ));
            assert!(OBJECTS.contains(&header.object));
            if header.operation == wire::READ {
                assert_eq!(header.name_length, 0);
            }
            self.ops.push(header.operation);
            let call = Some(self.ops.len());
            if call == self.fail_at {
                return Err(Status::Io);
            }
            if call == self.stale_at {
                return Ok(wire::error_reply(&header, VOLUME_EPOCH, Status::Stale, 0));
            }
            match self.fault {
                Some(Status::NotFound) => Ok(wire::error_reply(
                    &header,
                    VOLUME_EPOCH,
                    Status::NotFound,
                    0,
                )),
                Some(status) => Err(status),
                None => Ok(serve(&self.volume, request)),
            }
        }
    }

    /// Test-harness client that seeds content; never the broker, not recorded.
    struct Seeder(Volume);

    impl Transport for Seeder {
        fn call(&mut self, request: &[u8; wire::SIZE]) -> Result<[u8; wire::SIZE], Status> {
            Ok(serve(&self.0, request))
        }
    }

    fn seed(seeder: &mut Client<Seeder>, object: u64, expected: u64, content: &[u8]) -> u64 {
        seeder
            .write(
                object,
                expected,
                b"seed",
                content.len(),
                |offset, buffer| buffer.copy_from_slice(&content[offset..offset + buffer.len()]),
            )
            .unwrap()
            .0
    }

    /// Seeds objects 1 and 2 (first commit is `REVISION`), then starts the broker.
    fn setup_with(one: &[u8]) -> (Broker<Recorder>, Client<Seeder>) {
        setup_owned(one, DomainOwner::from_startup_word(0))
    }

    fn setup_owned(one: &[u8], owner: DomainOwner) -> (Broker<Recorder>, Client<Seeder>) {
        let volume = Rc::new(RefCell::new((
            Service::new(VOLUME_EPOCH, Table::EMPTY, false),
            Memory(vec![[0; SECTOR]; VOLUME_SECTORS as usize]),
        )));
        let mut seeder = Client::new(Seeder(volume.clone()), VOLUME_EPOCH, 50_000);
        assert_eq!(seed(&mut seeder, OBJECT_ONE, 0, one), REVISION);
        assert_eq!(seed(&mut seeder, OBJECT_TWO, 0, b"two"), REVISION);
        let recorder = Recorder {
            volume,
            ops: Vec::new(),
            fault: None,
            stale_at: None,
            fail_at: None,
        };
        let broker = Broker::with_owner(recorder, VOLUME_EPOCH, owner);
        assert_eq!(ops(&broker), [wire::STAT, wire::STAT]);
        (broker, seeder)
    }

    fn broker() -> Broker<Recorder> {
        setup_with(CONTENT).0
    }

    fn ops(broker: &Broker<Recorder>) -> &[u16] {
        &broker.volume.transport.ops
    }

    /// The broker never sends anything but STAT and READ (selector 0).
    fn assert_read_only(broker: &Broker<Recorder>) {
        assert!(
            ops(broker)
                .iter()
                .all(|op| matches!(*op, wire::STAT | wire::READ)),
            "{:?}",
            ops(broker)
        );
    }

    fn read(broker: &mut Broker<Recorder>, sender: u64, object: u64) -> (u64, Vec<u8>) {
        let (status, data, length) = broker.handle(sender, request(OP_READ, object, sender));
        (status, data[..length].to_vec())
    }

    fn granted() -> Broker<Recorder> {
        let mut broker = broker();
        broker
            .trusted_grant(
                OWNER,
                OBJECT_ONE,
                REVISION,
                RIGHT_READ,
                DURATION_UNTIL_CLOSE,
            )
            .unwrap();
        broker
    }

    #[test]
    fn closed_grants_free_their_index_entries() {
        let mut broker = broker();
        for _ in 0..HANDLES + 2 {
            broker
                .trusted_grant(
                    OWNER,
                    OBJECT_ONE,
                    REVISION,
                    RIGHT_READ,
                    DURATION_UNTIL_CLOSE,
                )
                .unwrap();
            assert_eq!(
                broker.handle(OWNER, request(OP_CLOSE, OBJECT_ONE, OWNER)).0,
                STATUS_OK
            );
        }
        for _ in 0..HANDLES {
            broker
                .trusted_grant(OWNER, OBJECT_ONE, REVISION, RIGHT_READ, DURATION_SESSION)
                .unwrap();
        }
        // Live session grants are never reclaimed.
        assert_eq!(
            broker.trusted_grant(OWNER, OBJECT_ONE, REVISION, RIGHT_READ, DURATION_SESSION),
            Err(Error::GrantTableFull)
        );
    }

    fn request(op: u64, object: u64, claimed_actor: u64) -> Request {
        Request {
            op,
            object,
            claimed_actor,
        }
    }

    // A03 box 5 (host): object-ownership and scope check before any prompt.
    const USER_A: u64 = 0x0a;
    const USER_B: u64 = 0x0b;

    /// An `Active` session of `user`; distinct epochs (R1).
    fn session(user: u64) -> Session {
        Session {
            key: 0x21,
            user,
            unlock_epoch: 1,
            switch_epoch: 5,
        }
    }

    /// `handle_in_session` with an unchanged session at the reply re-check.
    fn in_session(
        broker: &mut Broker<Recorder>,
        sender: u64,
        user: u64,
        request: Request,
    ) -> (u64, [u8; DATA_MAX], usize) {
        let s = session(user);
        broker.handle_in_session(sender, Some(s), request, || Some(s))
    }

    /// A broker owned by `owner` with a live READ grant on object 1 for OWNER,
    /// so every deny below is decided by the owner check alone.
    fn owned_granted(owner: u64) -> Broker<Recorder> {
        let mut broker = setup_owned(CONTENT, DomainOwner::from_startup_word(owner)).0;
        broker
            .trusted_grant(
                OWNER,
                OBJECT_ONE,
                REVISION,
                RIGHT_READ,
                DURATION_UNTIL_CLOSE,
            )
            .unwrap();
        broker
    }

    #[test]
    fn owner_check_admits_only_the_recorded_nonzero_owner() {
        let owner = DomainOwner::from_startup_word(USER_A);
        assert!(owner.admits(USER_A));
        assert!(!owner.admits(USER_B));
        assert!(!owner.admits(0));
        let none = DomainOwner::from_startup_word(0);
        for user in [0, USER_A, USER_B, u64::MAX] {
            assert!(!none.admits(user));
        }
    }

    #[test]
    fn owner_session_is_served() {
        let mut broker = owned_granted(USER_A);
        let (status, data, length) = in_session(
            &mut broker,
            OWNER,
            USER_A,
            request(OP_READ, OBJECT_ONE, OWNER),
        );
        assert_eq!((status, &data[..length]), (STATUS_OK, &CONTENT[..]));
    }

    #[test]
    fn other_user_is_denied_before_any_lookup_or_transport_call() {
        let mut broker = owned_granted(USER_A);
        for op in [OP_READ, OP_WRITE, OP_CLOSE, OP_RETIRE] {
            for object in [OBJECT_ONE, OBJECT_TWO, 99] {
                assert_eq!(
                    in_session(&mut broker, OWNER, USER_B, request(op, object, OWNER)),
                    (STATUS_DENIED, [0; DATA_MAX], 0)
                );
            }
        }
        // Only the two startup STATs: the deny reached no transport.
        assert_eq!(ops(&broker), [wire::STAT, wire::STAT]);
        // The grant is untouched (the CLOSE above was denied, not applied).
        assert_eq!(broker.live_grants(OWNER), 1);
    }

    #[test]
    fn owner_zero_denies_every_session() {
        for mut broker in [owned_granted(0), granted()] {
            for user in [0, USER_A, USER_B] {
                assert_eq!(
                    in_session(
                        &mut broker,
                        OWNER,
                        user,
                        request(OP_READ, OBJECT_ONE, OWNER)
                    )
                    .0,
                    STATUS_DENIED
                );
            }
            assert_eq!(ops(&broker), [wire::STAT, wire::STAT]);
            assert_eq!(broker.live_grants(OWNER), 1);
        }
    }

    #[test]
    fn owner_is_fixed_after_construction() {
        let mut broker = owned_granted(USER_A);
        // Requests carrying the other user's id in every app-supplied field
        // change nothing: the owner comes only from the startup word.
        for op in [OP_READ, OP_WRITE, OP_CLOSE, OP_RETIRE, USER_B] {
            let _ = broker.handle(OWNER, request(op, USER_B, USER_B));
            let _ = in_session(&mut broker, OWNER, USER_B, request(op, USER_B, USER_B));
        }
        assert_eq!(broker.owner, DomainOwner::from_startup_word(USER_A));
        assert_eq!(
            in_session(
                &mut broker,
                OWNER,
                USER_B,
                request(OP_READ, OBJECT_ONE, OWNER)
            )
            .0,
            STATUS_DENIED
        );
        assert_eq!(
            in_session(
                &mut broker,
                OWNER,
                USER_A,
                request(OP_READ, OBJECT_ONE, OWNER)
            )
            .0,
            STATUS_OK
        );
    }

    #[test]
    fn owner_reads_only_what_was_granted() {
        let mut broker = granted();
        assert_eq!(
            read(&mut broker, OWNER, OBJECT_ONE),
            (STATUS_OK, CONTENT.to_vec())
        );
        assert_eq!(
            broker.handle(OWNER, request(OP_WRITE, OBJECT_ONE, OWNER)).0,
            STATUS_DENIED
        );
        assert_eq!(
            broker.handle(OWNER, request(OP_READ, OBJECT_TWO, OWNER)).0,
            STATUS_DENIED
        );
        assert_eq!(
            broker.handle(OWNER, request(OP_READ, 99, OWNER)).0,
            STATUS_DENIED
        );
    }

    #[test]
    fn claimed_actor_is_ignored() {
        let mut broker = granted();
        assert_eq!(
            broker.handle(HELPER, request(OP_READ, OBJECT_ONE, OWNER)).0,
            STATUS_DENIED
        );
        // A false claim by the owner itself also changes nothing.
        assert_eq!(
            broker.handle(OWNER, request(OP_READ, OBJECT_ONE, HELPER)).0,
            STATUS_OK
        );
    }

    #[test]
    fn helper_cannot_close_owner_grant() {
        let mut broker = granted();
        assert_eq!(
            broker
                .handle(HELPER, request(OP_CLOSE, OBJECT_ONE, OWNER))
                .0,
            STATUS_DENIED
        );
        assert_eq!(
            broker.handle(OWNER, request(OP_READ, OBJECT_ONE, OWNER)).0,
            STATUS_OK
        );
    }

    #[test]
    fn owner_close_revokes() {
        let mut broker = granted();
        assert_eq!(
            broker.handle(OWNER, request(OP_CLOSE, OBJECT_ONE, OWNER)).0,
            STATUS_OK
        );
        assert_eq!(
            broker.handle(OWNER, request(OP_READ, OBJECT_ONE, OWNER)).0,
            STATUS_DENIED
        );
        assert_eq!(
            broker.handle(OWNER, request(OP_CLOSE, OBJECT_ONE, OWNER)).0,
            STATUS_DENIED
        );
    }

    #[test]
    fn forged_retire_is_denied_and_retires_nothing() {
        let mut broker = granted();
        for sender in [HELPER, OWNER] {
            assert_eq!(
                broker
                    .handle(sender, request(OP_RETIRE, OBJECT_ONE, OWNER))
                    .0,
                STATUS_DENIED
            );
        }
        assert_eq!(broker.live_grants(OWNER), 1);
        assert_eq!(
            broker.handle(OWNER, request(OP_READ, OBJECT_ONE, OWNER)).0,
            STATUS_OK
        );
    }

    #[test]
    fn exit_retires_only_that_process() {
        let mut broker = granted();
        broker
            .trusted_grant(HELPER, OBJECT_TWO, REVISION, RIGHT_READ, DURATION_SESSION)
            .unwrap();
        assert_eq!(broker.retire_process(OWNER), Ok(1));
        assert_eq!(broker.live_grants(OWNER), 0);
        assert_eq!(broker.live_grants(HELPER), 1);
        assert_eq!(
            broker.handle(HELPER, request(OP_READ, OBJECT_ONE, OWNER)).0,
            STATUS_DENIED
        );
        assert_eq!(
            broker.handle(OWNER, request(OP_READ, OBJECT_ONE, OWNER)).0,
            STATUS_DENIED
        );
        assert_eq!(broker.retire_process(OWNER), Ok(0));
    }

    #[test]
    fn no_fixture_grant_denies_everything() {
        let mut broker = broker();
        for op in [OP_READ, OP_WRITE, OP_CLOSE] {
            assert_eq!(
                broker.handle(OWNER, request(op, OBJECT_ONE, OWNER)).0,
                STATUS_DENIED
            );
        }
    }

    #[test]
    fn invalid_fixture_is_rejected() {
        let mut broker = broker();
        assert!(broker
            .trusted_grant(OWNER, 99, REVISION, RIGHT_READ, DURATION_UNTIL_CLOSE)
            .is_err());
        assert!(broker
            .trusted_grant(OWNER, OBJECT_ONE, 2, RIGHT_READ, DURATION_UNTIL_CLOSE)
            .is_err());
        assert!(broker
            .trusted_grant(OWNER, OBJECT_ONE, REVISION, 0, DURATION_UNTIL_CLOSE)
            .is_err());
        assert!(broker
            .trusted_grant(OWNER, OBJECT_ONE, REVISION, 8, DURATION_UNTIL_CLOSE)
            .is_err());
        assert!(broker
            .trusted_grant(OWNER, OBJECT_ONE, REVISION, RIGHT_READ, 0)
            .is_err());
        assert!(broker
            .trusted_grant(0, OBJECT_ONE, REVISION, RIGHT_READ, DURATION_UNTIL_CLOSE)
            .is_err());
    }

    #[test]
    fn wire_rejects_wrong_length_and_unknown_op() {
        let good = encode_request(request(OP_READ, OBJECT_ONE, OWNER));
        assert_eq!(
            decode_request(&good),
            Some(request(OP_READ, OBJECT_ONE, OWNER))
        );
        assert_eq!(decode_request(&good[..23]), None);
        let mut long = [0u8; REQUEST_SIZE + 1];
        long[..REQUEST_SIZE].copy_from_slice(&good);
        assert_eq!(decode_request(&long), None);
        // R6: OP_ASK (5) now decodes; 6 is the first unknown operation.
        let ask = request(OP_ASK, OBJECT_ONE, dialog::encode_ask(RIGHT_READ, 1));
        assert_eq!(decode_request(&encode_request(ask)), Some(ask));
        for op in [0, 6, u64::MAX] {
            assert_eq!(
                decode_request(&encode_request(request(op, OBJECT_ONE, OWNER))),
                None
            );
        }
        let reply = encode_reply(STATUS_OK, CONTENT);
        let (status, data, length) = decode_reply(&reply).unwrap();
        assert_eq!((status, &data[..length]), (STATUS_OK, &CONTENT[..]));
        assert_eq!(decode_reply(&reply[..31]), None);
        let mut oversized = reply;
        oversized[8..16].copy_from_slice(&17u64.to_le_bytes());
        assert_eq!(decode_reply(&oversized), None);
    }

    // A03 box 6, native slice 1 host preparation: OP_ASK step order, the
    // covering check, the reply re-check and the dialog commit re-check.

    const ASK_READ: u64 = dialog::encode_ask(RIGHT_READ, DURATION_UNTIL_CLOSE);
    const DIALOG_PIN: u64 = 9;

    fn ask(
        broker: &mut Broker<Recorder>,
        d: &mut Dialog,
        user: Option<u64>,
        object: u64,
        word: u64,
    ) -> Option<u64> {
        let s = user.map(session);
        broker.ask_in_session(d, OWNER, s, request(OP_ASK, object, word), 0, || s)
    }

    #[test]
    fn unscoped_handle_denies_ask_even_with_a_grant() {
        let mut broker = granted();
        for word in [ASK_READ, OWNER] {
            assert_eq!(
                broker.handle(OWNER, request(OP_ASK, OBJECT_ONE, word)),
                (STATUS_DENIED, [0; DATA_MAX], 0)
            );
        }
        assert_eq!(ops(&broker), [wire::STAT, wire::STAT]);
        assert_eq!(broker.live_grants(OWNER), 1);
    }

    #[test]
    fn ask_owner_scope_precedes_export_covering_and_prompt() {
        // N7 on the dialog route: a non-owner, a missing session or a
        // non-ASK op is DENIED with zero prompts, whatever the ask word.
        let mut broker = owned_granted(USER_A);
        let mut d = Dialog::new(1, DIALOG_PIN);
        let export = dialog::encode_ask(RIGHT_READ | RIGHT_EXPORT, DURATION_UNTIL_CLOSE);
        for word in [ASK_READ, export, 1 << 16] {
            for user in [Some(USER_B), Some(0), None] {
                assert_eq!(
                    ask(&mut broker, &mut d, user, OBJECT_ONE, word),
                    Some(STATUS_DENIED)
                );
            }
        }
        let s = Some(session(USER_A));
        assert_eq!(
            broker.ask_in_session(
                &mut d,
                OWNER,
                s,
                request(OP_READ, OBJECT_ONE, ASK_READ),
                0,
                || s
            ),
            Some(STATUS_DENIED)
        );
        assert_eq!((d.pending(), d.next_prompt()), (0, None));
        assert_eq!(ops(&broker), [wire::STAT, wire::STAT]);
    }

    #[test]
    fn ask_export_is_denied_before_the_covering_check() {
        // D11 before D13: a live grant that even includes EXPORT never turns
        // an export ask into OK, and nothing is prompted.
        let mut broker = setup_owned(CONTENT, DomainOwner::from_startup_word(USER_A)).0;
        broker
            .trusted_grant(
                OWNER,
                OBJECT_ONE,
                REVISION,
                RIGHT_READ | RIGHT_EXPORT,
                DURATION_UNTIL_CLOSE,
            )
            .unwrap();
        // covers() itself never covers export, unknown bits or an unknown object.
        assert!(broker.covers(OWNER, OBJECT_ONE, RIGHT_READ));
        for rights in [RIGHT_EXPORT, RIGHT_READ | RIGHT_EXPORT, RIGHT_READ | 8] {
            assert!(!broker.covers(OWNER, OBJECT_ONE, rights));
        }
        assert!(!broker.covers(OWNER, 99, RIGHT_READ));
        let mut d = Dialog::new(1, DIALOG_PIN);
        for rights in [RIGHT_EXPORT, RIGHT_READ | RIGHT_EXPORT] {
            let word = dialog::encode_ask(rights, DURATION_UNTIL_CLOSE);
            assert_eq!(
                ask(&mut broker, &mut d, Some(USER_A), OBJECT_ONE, word),
                Some(STATUS_DENIED)
            );
        }
        // Zero rights and an unknown duration are step 3 as well.
        for word in [
            dialog::encode_ask(0, DURATION_UNTIL_CLOSE),
            dialog::encode_ask(RIGHT_READ, 3),
        ] {
            assert_eq!(
                ask(&mut broker, &mut d, Some(USER_A), OBJECT_ONE, word),
                Some(STATUS_DENIED)
            );
        }
        assert_eq!(d.pending(), 0);
    }

    #[test]
    fn ask_malformed_word_and_unknown_object() {
        let mut broker = owned_granted(USER_A);
        let mut d = Dialog::new(1, DIALOG_PIN);
        assert_eq!(
            ask(
                &mut broker,
                &mut d,
                Some(USER_A),
                OBJECT_ONE,
                ASK_READ | 1 << 16
            ),
            Some(STATUS_BAD_REQUEST)
        );
        assert_eq!(
            ask(&mut broker, &mut d, Some(USER_A), 99, ASK_READ),
            Some(STATUS_DENIED)
        );
        assert_eq!(d.pending(), 0);
    }

    #[test]
    fn covering_grant_answers_without_a_prompt() {
        // D13, with the U1 reply re-check.
        let mut broker = owned_granted(USER_A);
        let mut d = Dialog::new(1, DIALOG_PIN);
        assert_eq!(
            ask(&mut broker, &mut d, Some(USER_A), OBJECT_ONE, ASK_READ),
            Some(STATUS_OK)
        );
        assert_eq!((d.pending(), d.next_prompt()), (0, None));
        let s = session(USER_A);
        let ask_read = request(OP_ASK, OBJECT_ONE, ASK_READ);
        let unlocked = Session {
            unlock_epoch: 2,
            ..s
        };
        assert_eq!(
            broker.ask_in_session(&mut d, OWNER, Some(s), ask_read, 0, || Some(unlocked)),
            Some(STATUS_OK)
        );
        let switched = Session {
            switch_epoch: 6,
            ..s
        };
        for recheck in [Some(switched), None] {
            assert_eq!(
                broker.ask_in_session(&mut d, OWNER, Some(s), ask_read, 0, || recheck),
                Some(STATUS_DENIED)
            );
        }
        // Not covered: another holder, more rights, another object.
        let read_write = dialog::encode_ask(RIGHT_READ | RIGHT_WRITE, DURATION_UNTIL_CLOSE);
        assert!(!broker.covers(HELPER, OBJECT_ONE, RIGHT_READ));
        assert!(!broker.covers(OWNER, OBJECT_ONE, RIGHT_READ | RIGHT_WRITE));
        assert!(!broker.covers(OWNER, OBJECT_TWO, RIGHT_READ));
        assert!(!broker.covers(OWNER, OBJECT_ONE, 0));
        assert_eq!(
            ask(&mut broker, &mut d, Some(USER_A), OBJECT_ONE, read_write),
            None
        );
        assert_eq!(d.pending(), 1);
        assert_eq!(ops(&broker), [wire::STAT, wire::STAT]);
    }

    #[test]
    fn reply_recheck_ignores_unlock_epoch_only() {
        // R3: an OK READ reply resumes after a same-user lock and unlock, and
        // is withheld on any other change.
        let s = session(USER_A);
        let mut broker = owned_granted(USER_A);
        let read_one = request(OP_READ, OBJECT_ONE, OWNER);
        let unlocked = Session {
            unlock_epoch: 2,
            ..s
        };
        let (status, data, length) =
            broker.handle_in_session(OWNER, Some(s), read_one, || Some(unlocked));
        assert_eq!((status, &data[..length]), (STATUS_OK, &CONTENT[..]));
        for recheck in [
            Some(Session {
                switch_epoch: 6,
                ..s
            }),
            Some(Session { key: 0x22, ..s }),
            Some(Session { user: USER_B, ..s }),
            None,
        ] {
            assert_eq!(
                broker.handle_in_session(OWNER, Some(s), read_one, || recheck),
                (STATUS_DENIED, [0; DATA_MAX], 0)
            );
        }
        // No Active session: denied before any transport call.
        let before = ops(&broker).len();
        assert_eq!(
            broker
                .handle_in_session(OWNER, None, read_one, || Some(s))
                .0,
            STATUS_DENIED
        );
        assert_eq!(ops(&broker).len(), before);
    }

    fn dialog_grant(revision: u64, rights: u64) -> Grant {
        Grant {
            requester: OWNER,
            object: OBJECT_ONE,
            revision,
            rights,
            duration: DURATION_UNTIL_CLOSE,
        }
    }

    #[test]
    fn dialog_commit_rechecks_owner_revision_and_export() {
        let mut broker = setup_owned(CONTENT, DomainOwner::from_startup_word(USER_A)).0;
        for (user, grant) in [
            (USER_B, dialog_grant(REVISION, RIGHT_READ)),
            (0, dialog_grant(REVISION, RIGHT_READ)),
            (USER_A, dialog_grant(REVISION + 1, RIGHT_READ)),
            (USER_A, dialog_grant(REVISION, RIGHT_READ | RIGHT_EXPORT)),
            (
                USER_A,
                Grant {
                    object: 99,
                    ..dialog_grant(REVISION, RIGHT_READ)
                },
            ),
        ] {
            assert_eq!(
                broker.trusted_grant_in_session(session(user), &grant),
                Err(Error::Denied)
            );
        }
        assert_eq!(broker.live_grants(OWNER), 0);
        let grant = dialog_grant(REVISION, RIGHT_READ);
        assert_eq!(
            broker.trusted_grant_in_session(session(USER_A), &grant),
            Ok(())
        );
        assert_eq!(broker.live_grants(OWNER), 1);
        // Owner 0 commits nothing.
        let mut unowned = setup_with(CONTENT).0;
        assert_eq!(
            unowned.trusted_grant_in_session(session(USER_A), &grant),
            Err(Error::Denied)
        );
    }

    #[test]
    fn failed_commit_after_an_allow_commits_nothing() {
        // A Decided::Grant whose commit fails (grant table full) must be
        // answered DENIED by the caller; the error is surfaced, not swallowed.
        let mut broker = setup_owned(CONTENT, DomainOwner::from_startup_word(USER_A)).0;
        for _ in 0..HANDLES {
            broker
                .trusted_grant(HELPER, OBJECT_ONE, REVISION, RIGHT_READ, DURATION_SESSION)
                .unwrap();
        }
        assert_eq!(
            broker.trusted_grant_in_session(session(USER_A), &dialog_grant(REVISION, RIGHT_READ)),
            Err(Error::GrantTableFull)
        );
        assert_eq!(broker.live_grants(OWNER), 0);
    }

    #[test]
    fn decided_grant_commits_only_in_the_same_whole_session() {
        // B n5 on #841: the native commit predicate, tested on the host.
        let decided = session(USER_A);
        let grant = dialog_grant(REVISION, RIGHT_READ);
        let mut broker = setup_owned(CONTENT, DomainOwner::from_startup_word(USER_A)).0;
        for fresh in [
            None,
            Some(Session {
                switch_epoch: decided.switch_epoch + 1,
                ..decided
            }),
            Some(Session {
                unlock_epoch: decided.unlock_epoch + 1,
                ..decided
            }),
            Some(Session {
                key: decided.key + (1 << 32),
                ..decided
            }),
            Some(session(USER_B)),
        ] {
            assert_eq!(
                broker.commit_decided(decided, fresh, &grant),
                Err(Error::Denied)
            );
        }
        assert_eq!(broker.live_grants(OWNER), 0);
        assert_eq!(
            broker.commit_decided(decided, Some(decided), &grant),
            Ok(())
        );
        assert_eq!(broker.live_grants(OWNER), 1);
    }

    // A03 box 7 (host): grants bound to the session principal and retired
    // with it (A03-GRANT-RETIREMENT-NOTE.md section 2).
    fn bound_broker() -> (Broker<Recorder>, Session) {
        let mut broker = setup_owned(CONTENT, DomainOwner::from_startup_word(USER_A)).0;
        let s = session(USER_A);
        broker
            .trusted_grant_in_session(s, &dialog_grant(REVISION, RIGHT_READ))
            .unwrap();
        (broker, s)
    }

    fn read_in(broker: &mut Broker<Recorder>, current: Option<Session>) -> u64 {
        let read_one = request(OP_READ, OBJECT_ONE, OWNER);
        broker
            .handle_in_session(OWNER, current, read_one, || current)
            .0
    }

    #[test]
    fn bound_grant_is_honoured_in_its_own_session() {
        let (mut broker, s) = bound_broker();
        assert_eq!(read_in(&mut broker, Some(s)), STATUS_OK);
        assert_eq!(broker.live_grants(OWNER), 1);
    }

    #[test]
    fn switch_or_reused_key_retires_the_grant_at_use() {
        for changed in [
            // Another session became Active in between (KS4).
            |s: Session| Session {
                switch_epoch: s.switch_epoch + 1,
                ..s
            },
            // Same slot, next generation after a completed retirement (KS2).
            |s: Session| Session {
                key: s.key + (1 << 32),
                ..s
            },
        ] {
            let (mut broker, s) = bound_broker();
            assert_eq!(read_in(&mut broker, Some(changed(s))), STATUS_DENIED);
            assert_eq!(broker.live_grants(OWNER), 0);
            // Retired, not suspended: the original session does not revive it.
            assert_eq!(read_in(&mut broker, Some(s)), STATUS_DENIED);
        }
    }

    #[test]
    fn stale_covering_grant_never_answers_an_ask() {
        // B n3 on #841: a grant from before a switch must not cover an ask in
        // the same key after it; the ask path retires it before step 4.
        let (mut broker, s) = bound_broker();
        let mut d = Dialog::new(1, DIALOG_PIN);
        let switched = Session {
            switch_epoch: s.switch_epoch + 1,
            ..s
        };
        let ask_read = request(OP_ASK, OBJECT_ONE, ASK_READ);
        let answer = broker.ask_in_session(&mut d, OWNER, Some(switched), ask_read, 0, || {
            Some(switched)
        });
        assert_ne!(answer, Some(STATUS_OK));
        assert_eq!(broker.live_grants(OWNER), 0);
    }

    #[test]
    fn lock_denies_without_retiring_and_unlock_resumes() {
        let (mut broker, s) = bound_broker();
        // Locked: `session_of` yields no Active record (KS3).
        assert_eq!(read_in(&mut broker, None), STATUS_DENIED);
        assert_eq!(broker.live_grants(OWNER), 1);
        // Unlock advances only `unlock_epoch` (U1).
        let unlocked = Session {
            unlock_epoch: s.unlock_epoch + 1,
            ..s
        };
        assert_eq!(read_in(&mut broker, Some(unlocked)), STATUS_OK);
    }

    #[test]
    fn sweep_retires_dead_or_switched_sessions_and_keeps_locked_ones() {
        let s = session(USER_A);
        let record =
            |state: u64, s: Session| Some([s.key, s.user, state, s.unlock_epoch, s.switch_epoch]);
        let cases: [(Option<[u64; 5]>, u64); 7] = [
            (None, 1), // Revoked: sign-out (KS1), reused slot (KS2), forged key
            (record(dialog::SESSION_ACTIVE, s), 0),
            (
                record(
                    dialog::SESSION_LOCKED,
                    Session {
                        unlock_epoch: 9,
                        ..s
                    },
                ),
                0,
            ),
            (
                record(
                    dialog::SESSION_ACTIVE,
                    Session {
                        switch_epoch: 6,
                        ..s
                    },
                ),
                1,
            ),
            (
                record(
                    dialog::SESSION_LOCKED,
                    Session {
                        switch_epoch: 6,
                        ..s
                    },
                ),
                1,
            ),
            (record(3, s), 1), // Retiring
            (
                record(dialog::SESSION_ACTIVE, Session { user: USER_B, ..s }),
                1,
            ),
        ];
        for (result, retired) in cases {
            let (mut broker, _) = bound_broker();
            // An unscoped (test/fixture) grant is never swept.
            broker
                .trusted_grant(HELPER, OBJECT_TWO, REVISION, RIGHT_READ, DURATION_SESSION)
                .unwrap();
            let mut queried = Vec::new();
            assert_eq!(
                broker.sweep(|key| {
                    queried.push(key);
                    result
                }),
                retired
            );
            assert_eq!(queried, [s.key]);
            assert_eq!(broker.live_grants(OWNER), 1 - retired);
            assert_eq!(broker.live_grants(HELPER), 1);
        }
    }

    #[test]
    fn dialog_denials_reach_the_app_as_denied() {
        // D15 and a closed route (pin 0) through ask_in_session.
        let mut broker = owned_granted(USER_A);
        let read_write = dialog::encode_ask(RIGHT_READ | RIGHT_WRITE, DURATION_UNTIL_CLOSE);
        let mut d = Dialog::new(1, DIALOG_PIN);
        assert_eq!(
            ask(&mut broker, &mut d, Some(USER_A), OBJECT_ONE, read_write),
            None
        );
        assert_eq!(
            ask(&mut broker, &mut d, Some(USER_A), OBJECT_ONE, read_write),
            Some(STATUS_DENIED)
        );
        assert_eq!(d.pending(), 1);
        let mut closed = Dialog::new(1, 0);
        assert_eq!(
            ask(
                &mut broker,
                &mut closed,
                Some(USER_A),
                OBJECT_ONE,
                read_write
            ),
            Some(STATUS_DENIED)
        );
        assert_eq!(closed.pending(), 0);
    }

    #[test]
    fn failed_commit_recheck_in_decide_denies_and_cools() {
        // D12 with the broker predicate: a revision moved after the prompt.
        let broker = setup_owned(CONTENT, DomainOwner::from_startup_word(USER_A)).0;
        let s = session(USER_A);
        let mut d = Dialog::new(1, DIALOG_PIN);
        assert_eq!(
            d.ask(OWNER, OBJECT_ONE, REVISION + 1, ASK_READ, s, 0),
            Asked::Queued
        );
        let nonce = d.next_prompt().unwrap().nonce;
        d.sent(0);
        let decision = dialog::encode_decision(&dialog::Decision {
            nonce,
            verdict: dialog::VERDICT_ALLOW,
            rights: RIGHT_READ,
            duration: DURATION_UNTIL_CLOSE,
        });
        let commit = |g: &Grant| broker.commit_ok(s.user, g);
        assert_eq!(
            d.decide(DIALOG_PIN, &decision, 1, |_| Some(s), commit),
            Decided::Denied(OWNER)
        );
        // The pair cooled down: an immediate re-ask makes no prompt.
        assert_eq!(
            d.ask(OWNER, OBJECT_ONE, REVISION, ASK_READ, s, 2),
            Asked::Denied
        );
        assert!(!broker.commit_ok(USER_B, &dialog_grant(REVISION, RIGHT_READ)));
        assert!(broker.commit_ok(USER_A, &dialog_grant(REVISION, RIGHT_READ)));
    }

    #[test]
    fn dialog_allow_commits_then_covers() {
        // D1 then D13 on the host: ask, prompt, allow, commit, covered ask.
        let mut broker = setup_owned(CONTENT, DomainOwner::from_startup_word(USER_A)).0;
        let mut d = Dialog::new(1, DIALOG_PIN);
        let s = session(USER_A);
        assert_eq!(
            ask(&mut broker, &mut d, Some(USER_A), OBJECT_ONE, ASK_READ),
            None
        );
        let prompt = d.next_prompt().unwrap();
        assert_eq!((prompt.requester, prompt.user), (OWNER, USER_A));
        d.sent(0);
        let decision = dialog::encode_decision(&dialog::Decision {
            nonce: prompt.nonce,
            verdict: dialog::VERDICT_ALLOW,
            rights: RIGHT_READ,
            duration: DURATION_UNTIL_CLOSE,
        });
        let commit = |g: &Grant| broker.commit_ok(s.user, g);
        let Decided::Grant(grant, decided) =
            d.decide(DIALOG_PIN, &decision, 1, |_| Some(s), commit)
        else {
            panic!("allow did not decide a grant");
        };
        assert_eq!(decided, s);
        assert_eq!(broker.trusted_grant_in_session(decided, &grant), Ok(()));
        assert_eq!(
            ask(&mut broker, &mut d, Some(USER_A), OBJECT_ONE, ASK_READ),
            Some(STATUS_OK)
        );
        assert_eq!((d.pending(), d.next_prompt()), (0, None));
    }

    // A03-T2c-1: READ of real volume objects through the broker.

    #[test]
    fn granted_read_returns_seeded_bytes_via_stat_and_read_only() {
        let mut broker = granted();
        assert_eq!(
            read(&mut broker, OWNER, OBJECT_ONE),
            (STATUS_OK, CONTENT.to_vec())
        );
        assert_eq!(ops(&broker), [wire::STAT, wire::STAT, wire::READ]);
    }

    #[test]
    fn long_object_returns_its_first_data_max_bytes() {
        // Longer than one READ reply, so several READs; still nothing else.
        let long: Vec<u8> = (0..300u32).map(|byte| byte as u8).collect();
        let (mut broker, _) = setup_with(&long);
        broker
            .trusted_grant(OWNER, OBJECT_ONE, REVISION, RIGHT_READ, DURATION_SESSION)
            .unwrap();
        assert_eq!(
            read(&mut broker, OWNER, OBJECT_ONE),
            (STATUS_OK, long[..DATA_MAX].to_vec())
        );
        assert!(ops(&broker)[2..].iter().all(|op| *op == wire::READ));
        assert!(ops(&broker).len() > 3);
    }

    #[test]
    fn ungranted_object_is_denied_without_transport_calls() {
        let mut broker = granted();
        for object in [OBJECT_TWO, 0, 99] {
            assert_eq!(read(&mut broker, OWNER, object), (STATUS_DENIED, vec![]));
        }
        assert_eq!(ops(&broker), [wire::STAT, wire::STAT]);
    }

    #[test]
    fn forged_actor_is_denied_without_transport_calls() {
        let mut broker = granted();
        let (status, _, length) = broker.handle(HELPER, request(OP_READ, OBJECT_ONE, OWNER));
        assert_eq!((status, length), (STATUS_DENIED, 0));
        assert_eq!(ops(&broker), [wire::STAT, wire::STAT]);
    }

    #[test]
    fn read_after_close_is_denied_without_transport_calls() {
        let mut broker = granted();
        assert_eq!(
            broker.handle(OWNER, request(OP_CLOSE, OBJECT_ONE, OWNER)).0,
            STATUS_OK
        );
        assert_eq!(
            read(&mut broker, OWNER, OBJECT_ONE),
            (STATUS_DENIED, vec![])
        );
        assert_eq!(ops(&broker), [wire::STAT, wire::STAT]);
    }

    #[test]
    fn read_after_retirement_is_denied_without_transport_calls() {
        let mut broker = granted();
        assert_eq!(broker.retire_process(OWNER), Ok(1));
        assert_eq!(
            read(&mut broker, OWNER, OBJECT_ONE),
            (STATUS_DENIED, vec![])
        );
        assert_eq!(ops(&broker), [wire::STAT, wire::STAT]);
    }

    #[test]
    fn rewritten_object_is_stale_denied_and_retires_the_grant() {
        let (mut broker, mut seeder) = setup_with(CONTENT);
        broker
            .trusted_grant(OWNER, OBJECT_ONE, REVISION, RIGHT_READ, DURATION_SESSION)
            .unwrap();
        let revision = seed(&mut seeder, OBJECT_ONE, REVISION, b"rewritten");
        assert!(revision > REVISION);
        assert_eq!(
            read(&mut broker, OWNER, OBJECT_ONE),
            (STATUS_DENIED, vec![])
        );
        // READ answered Stale; the re-STAT re-registered the new revision.
        assert_eq!(
            ops(&broker),
            [wire::STAT, wire::STAT, wire::READ, wire::STAT]
        );
        assert_eq!(broker.live_grants(OWNER), 0);
        assert_eq!(
            read(&mut broker, OWNER, OBJECT_ONE),
            (STATUS_DENIED, vec![])
        );
        assert_eq!(ops(&broker).len(), 4);
        // Only a fresh decision about the current revision reads again.
        assert!(broker
            .trusted_grant(OWNER, OBJECT_ONE, REVISION, RIGHT_READ, DURATION_SESSION)
            .is_err());
        broker
            .trusted_grant(OWNER, OBJECT_ONE, revision, RIGHT_READ, DURATION_SESSION)
            .unwrap();
        assert_eq!(
            read(&mut broker, OWNER, OBJECT_ONE),
            (STATUS_OK, b"rewritten".to_vec())
        );
        assert_read_only(&broker);
    }

    #[test]
    fn empty_object_read_is_revision_checked() {
        let (mut broker, mut seeder) = setup_with(b"");
        broker
            .trusted_grant(OWNER, OBJECT_ONE, REVISION, RIGHT_READ, DURATION_SESSION)
            .unwrap();
        assert_eq!(read(&mut broker, OWNER, OBJECT_ONE), (STATUS_OK, vec![]));
        assert_eq!(ops(&broker), [wire::STAT, wire::STAT, wire::STAT]);
        let revision = seed(&mut seeder, OBJECT_ONE, REVISION, b"rewritten");
        assert!(revision > REVISION);
        assert_eq!(
            read(&mut broker, OWNER, OBJECT_ONE),
            (STATUS_DENIED, vec![])
        );
        assert_eq!(broker.live_grants(OWNER), 0);
        broker
            .trusted_grant(OWNER, OBJECT_ONE, revision, RIGHT_READ, DURATION_SESSION)
            .unwrap();
        assert_eq!(
            read(&mut broker, OWNER, OBJECT_ONE),
            (STATUS_OK, b"rewritten".to_vec())
        );
        assert_read_only(&broker);
    }

    #[test]
    fn not_found_and_transport_errors_are_denied_and_retire_the_grant() {
        for fault in [Status::NotFound, Status::Io, Status::Unknown] {
            let mut broker = granted();
            broker.volume.transport.fault = Some(fault);
            assert_eq!(
                read(&mut broker, OWNER, OBJECT_ONE),
                (STATUS_DENIED, vec![])
            );
            assert_eq!(ops(&broker), [wire::STAT, wire::STAT, wire::READ]);
            assert_eq!(broker.live_grants(OWNER), 0);
            broker.volume.transport.fault = None;
            assert_eq!(
                read(&mut broker, OWNER, OBJECT_ONE),
                (STATUS_DENIED, vec![])
            );
            assert_eq!(ops(&broker).len(), 3);
            // Registration is kept: a fresh grant on the same revision reads.
            broker
                .trusted_grant(OWNER, OBJECT_ONE, REVISION, RIGHT_READ, DURATION_SESSION)
                .unwrap();
            assert_eq!(
                read(&mut broker, OWNER, OBJECT_ONE),
                (STATUS_OK, CONTENT.to_vec())
            );
        }
    }

    #[test]
    fn only_stat_and_read_are_ever_sent() {
        let (mut broker, mut seeder) = setup_with(CONTENT);
        let all = RIGHT_READ | RIGHT_WRITE | RIGHT_EXPORT;
        broker
            .trusted_grant(OWNER, OBJECT_ONE, REVISION, all, DURATION_UNTIL_CLOSE)
            .unwrap();
        broker
            .trusted_grant(HELPER, OBJECT_TWO, REVISION, all, DURATION_SESSION)
            .unwrap();
        for sender in [OWNER, HELPER] {
            for object in [OBJECT_ONE, OBJECT_TWO, 99] {
                for op in [OP_READ, OP_WRITE, OP_RETIRE] {
                    broker.handle(sender, request(op, object, OWNER));
                }
            }
        }
        // An authorised write is acknowledged without reaching the volume.
        let before = ops(&broker).len();
        assert_eq!(
            broker.handle(OWNER, request(OP_WRITE, OBJECT_ONE, OWNER)).0,
            STATUS_OK
        );
        assert_eq!(ops(&broker).len(), before);
        seed(&mut seeder, OBJECT_TWO, REVISION, b"stale");
        broker.handle(HELPER, request(OP_READ, OBJECT_TWO, HELPER));
        broker.volume.transport.fault = Some(Status::Io);
        broker.handle(OWNER, request(OP_READ, OBJECT_ONE, OWNER));
        broker.volume.transport.fault = None;
        for sender in [OWNER, HELPER] {
            broker.handle(sender, request(OP_CLOSE, OBJECT_ONE, sender));
            broker.retire_process(sender).unwrap();
        }
        assert!(ops(&broker).contains(&wire::READ));
        assert_read_only(&broker);
    }

    #[test]
    fn fixture_volume_serves_the_native_script() {
        let mut broker = Broker::new(FixtureVolume { epoch: EPOCH }, EPOCH);
        broker
            .trusted_grant(OWNER, OBJECT_ONE, REVISION, RIGHT_READ, DURATION_SESSION)
            .unwrap();
        broker
            .trusted_grant(OWNER, OBJECT_TWO, REVISION, RIGHT_READ, DURATION_SESSION)
            .unwrap();
        let (status, data, length) = broker.handle(OWNER, request(OP_READ, OBJECT_ONE, OWNER));
        assert_eq!((status, &data[..length]), (STATUS_OK, &CONTENT[..]));
        assert_eq!(
            broker.handle(OWNER, request(OP_READ, OBJECT_TWO, OWNER)),
            (STATUS_OK, [0; DATA_MAX], 0)
        );
        assert_eq!(
            broker.handle(HELPER, request(OP_READ, OBJECT_ONE, OWNER)).0,
            STATUS_DENIED
        );
    }

    /// A Stale READ (call 3) whose re-STAT (call 4) fails or is not newer
    /// must revoke every grant on the object yet keep its registration.
    fn stale_without_newer_revision_revokes(fail_restat: bool) {
        let mut broker = granted();
        broker
            .trusted_grant(HELPER, OBJECT_ONE, REVISION, RIGHT_READ, DURATION_SESSION)
            .unwrap();
        broker.volume.transport.stale_at = Some(3);
        broker.volume.transport.fail_at = fail_restat.then_some(4);
        assert_eq!(
            read(&mut broker, OWNER, OBJECT_ONE),
            (STATUS_DENIED, vec![])
        );
        assert_eq!(
            ops(&broker),
            [wire::STAT, wire::STAT, wire::READ, wire::STAT]
        );
        assert_eq!(
            (broker.live_grants(OWNER), broker.live_grants(HELPER)),
            (0, 0)
        );
        for sender in [OWNER, HELPER] {
            assert_eq!(
                read(&mut broker, sender, OBJECT_ONE),
                (STATUS_DENIED, vec![])
            );
        }
        assert_eq!(ops(&broker).len(), 4);
        // Registration stays at the volume's current revision.
        broker
            .trusted_grant(OWNER, OBJECT_ONE, REVISION, RIGHT_READ, DURATION_SESSION)
            .unwrap();
        assert_eq!(
            read(&mut broker, OWNER, OBJECT_ONE),
            (STATUS_OK, CONTENT.to_vec())
        );
    }

    #[test]
    fn stale_then_failed_restat_revokes_and_keeps_registration() {
        stale_without_newer_revision_revokes(true);
    }

    #[test]
    fn stale_then_not_newer_restat_revokes_and_keeps_registration() {
        stale_without_newer_revision_revokes(false);
    }
}
