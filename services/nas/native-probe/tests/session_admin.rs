use nieuw_os_nas_core::Error;
use nieuw_os_nas_probe::{session_admin, session_recheck, user_principal, LocalBinding};

const ACTIVE: u64 = 1;
const LOCKED: u64 = 2;

fn denied(record: [u64; 5]) -> bool {
    matches!(session_admin(&record), Err(Error::Denied))
}

#[test]
fn active_session_names_the_user_not_the_key() {
    let first = session_admin(&[1 | 1 << 32, 7, ACTIVE, 0, 0]).ok().unwrap();
    assert_eq!(&first.0[..8], b"NOSUSER1");
    assert_eq!(&first.0[8..16], &7u64.to_le_bytes());
    assert!(first.0[16..].iter().all(|&b| b == 0));
    // A new boot or session (other key, epochs) of the same user is the same admin.
    let again = session_admin(&[2 << 32, 7, ACTIVE, 3, 1]).ok().unwrap();
    assert!(first == again);
    let other = session_admin(&[1 | 1 << 32, 8, ACTIVE, 0, 0]).ok().unwrap();
    assert!(first != other);
    // Separate namespace from the PID-based guest principal.
    assert!(first != LocalBinding::principal(7));
}

#[test]
fn only_a_bound_active_session_with_a_user_counts() {
    assert!(denied([1 << 32, 7, LOCKED, 0, 0]));
    for state in [0, 3, 4, u64::MAX] {
        assert!(denied([1 << 32, 7, state, 0, 0]));
    }
    assert!(denied([0, 7, ACTIVE, 0, 0]));
    assert!(denied([1 << 32, 0, ACTIVE, 0, 0]));
}

#[test]
fn user_zero_is_never_an_administrator() {
    assert!(matches!(user_principal(0), Err(Error::Denied)));
    let admin = user_principal(7).ok().unwrap();
    assert!(admin == session_admin(&[1 << 32, 7, ACTIVE, 0, 0]).ok().unwrap());
    // An Active session of another user is not the manifest administrator.
    assert!(admin != session_admin(&[1 << 32, 9, ACTIVE, 0, 0]).ok().unwrap());
}

#[test]
fn recheck_requires_the_ingress_key_and_user() {
    let ingress = [1 | 1 << 32, 7, ACTIVE, 0, 0];
    // Same-user lock and unlock in between: epochs moved, still the same session.
    assert!(session_recheck(&ingress, &[1 | 1 << 32, 7, ACTIVE, 1, 0]).is_ok());
    // Active, but a different key (a new session of the same user).
    assert!(matches!(
        session_recheck(&ingress, &[2 << 32, 7, ACTIVE, 0, 0]),
        Err(Error::Denied)
    ));
    assert!(matches!(
        session_recheck(&ingress, &[1 | 1 << 32, 8, ACTIVE, 0, 0]),
        Err(Error::Denied)
    ));
    assert!(matches!(
        session_recheck(&ingress, &[1 | 1 << 32, 7, LOCKED, 0, 0]),
        Err(Error::Denied)
    ));
}

// --- Dispatch wiring (P04 box 1: A2, A3, A5, B3, B4, K4) ---------------------

use core::cell::Cell;
use nieuw_os_nas_core::{Entropy, Service, Storage, Workspace, SNAPSHOT_BYTES};
use nieuw_os_nas_probe::{dispatch, Frame, Ingress, Op, RequestContext};

const ADMIN_PID: u64 = 11;
const GUEST_PID: u64 = 12;
const KEY: u64 = 1 << 32 | 1;
const USER: u64 = 1;
const OK: Option<[u64; 5]> = Some([KEY, USER, ACTIVE, 0, 0]);

#[derive(Default)]
struct Memory {
    bytes: Option<Box<[u8; SNAPSHOT_BYTES]>>,
    writes: usize,
}
impl Storage for Memory {
    fn load(&mut self, out: &mut [u8; SNAPSHOT_BYTES]) -> Result<Option<usize>, Error> {
        Ok(self.bytes.as_ref().map(|bytes| {
            out.copy_from_slice(bytes.as_slice());
            SNAPSHOT_BYTES
        }))
    }
    fn replace(&mut self, bytes: &[u8; SNAPSHOT_BYTES]) -> Result<(), Error> {
        self.bytes = Some(Box::new(*bytes));
        self.writes += 1;
        Ok(())
    }
}
struct Random(u8);
impl Entropy for Random {
    fn fill(&mut self, out: &mut [u8; 32]) -> Result<(), Error> {
        self.0 += 1;
        out.fill(self.0);
        Ok(())
    }
}

/// Runs one request. The session answers come from `answers` in call order;
/// every call must name the kernel-supplied administrator sender.
fn run(
    service: &mut Service<'_, Memory>,
    admin: bool,
    request: Frame,
    answers: &[Option<[u64; 5]>],
) -> (Result<Frame, Error>, usize) {
    let binding = LocalBinding::new(ADMIN_PID, GUEST_PID).unwrap();
    let calls = Cell::new(0);
    let session = |pid: u64| {
        assert_eq!(
            pid, ADMIN_PID,
            "session_of only on the administrator sender"
        );
        let index = calls.get();
        calls.set(index + 1);
        answers[index]
    };
    let context = RequestContext {
        binding: &binding,
        ingress: if admin {
            Ingress::Administrator
        } else {
            Ingress::Guest
        },
        sender: if admin { ADMIN_PID } else { GUEST_PID },
        now: 100,
        recover: false,
        session: &session,
    };
    let result = dispatch(
        service,
        &context,
        &request.encode(false).unwrap(),
        &mut Random(9),
    )
    .map(|(bytes, _)| Frame::decode(&bytes, true).unwrap());
    (result, calls.get())
}

/// A fresh store with one Active namespace the guest accepted.
fn store(work: &mut Workspace) -> (Service<'_, Memory>, [u8; 32]) {
    let mut service = Service::initialize(
        Memory::default(),
        user_principal(USER).unwrap(),
        &mut Random(1),
        work,
    )
    .ok()
    .unwrap();
    let mut invite = Frame::new(Op::Invite, 1);
    invite.value = 128;
    let offer = run(&mut service, true, invite, &[OK]).0.ok().unwrap();
    let mut accept = Frame::new(Op::Accept, 1);
    accept.namespace = offer.namespace;
    accept.value = offer.value;
    accept.length = 32;
    accept.data[..32].copy_from_slice(&offer.data[..32]);
    let reply = run(&mut service, false, accept, &[]).0.ok().unwrap();
    assert_eq!(reply.status, None);
    (service, offer.namespace)
}

fn committing(namespace: [u8; 32]) -> [Frame; 3] {
    [Op::SetQuota, Op::Revoke, Op::Evict].map(|op| {
        let mut frame = Frame::new(op, 1);
        frame.namespace = namespace;
        if op == Op::SetQuota {
            frame.value = 256;
        }
        frame
    })
}

fn writes(service: Service<'_, Memory>) -> usize {
    service.into_storage().writes
}

#[test]
fn a_refused_or_non_active_ingress_session_is_denied_without_a_reply() {
    let mut work = Workspace::new();
    let (mut service, namespace) = store(&mut work);
    // None: the kernel refused (Closed, Type, Revoked, BadHandle). Then Locked,
    // Retiring, an unknown state, a key of 0 and user 0.
    for answer in [
        None,
        Some([KEY, USER, LOCKED, 0, 0]),
        Some([KEY, USER, 3, 0, 0]),
        Some([KEY, USER, 9, 0, 0]),
        Some([0, USER, ACTIVE, 0, 0]),
        Some([KEY, 0, ACTIVE, 0, 0]),
    ] {
        for request in committing(namespace) {
            let (result, calls) = run(&mut service, true, request, &[answer]);
            assert!(matches!(result, Err(Error::Denied)));
            assert_eq!(calls, 1);
        }
    }
    assert_eq!(writes(service), 3);
}

#[test]
fn the_commit_recheck_denies_a_revoked_closed_or_replaced_session_without_writing() {
    let mut work = Workspace::new();
    let (mut service, namespace) = store(&mut work);
    for later in [
        None,                                // Revoked or Closed at the commit point
        Some([KEY, USER, LOCKED, 0, 0]),     // Locked in between
        Some([2 << 32, USER, ACTIVE, 0, 0]), // Active, but a different key
        Some([KEY, 2, ACTIVE, 0, 0]),        // Active, but a different user
    ] {
        for request in committing(namespace) {
            let (result, calls) = run(&mut service, true, request, &[OK, later]);
            assert_eq!(result.ok().unwrap().status, Some(Error::Denied));
            assert_eq!(calls, 2);
        }
    }
    // Initialize, invite and accept only: no denied commit replaced the store.
    assert_eq!(writes(service), 3);
}

#[test]
fn a_same_user_lock_and_unlock_before_the_commit_point_still_commits() {
    let mut work = Workspace::new();
    let (mut service, namespace) = store(&mut work);
    let relocked = Some([KEY, USER, ACTIVE, 1, 0]);
    for request in committing(namespace) {
        let (result, calls) = run(&mut service, true, request, &[OK, relocked]);
        assert_eq!(result.ok().unwrap().status, None);
        assert_eq!(calls, 2);
    }
    assert_eq!(writes(service), 6);
}

#[test]
fn an_active_session_of_another_user_is_not_the_manifest_administrator() {
    let mut work = Workspace::new();
    let (mut service, namespace) = store(&mut work);
    let other = Some([KEY, 2, ACTIVE, 0, 0]);
    let mut usage = Frame::new(Op::Usage, 1);
    usage.namespace = namespace;
    let (result, _) = run(&mut service, true, usage, &[other]);
    assert_eq!(result.ok().unwrap().status, Some(Error::Denied));
    for request in committing(namespace) {
        let (result, _) = run(&mut service, true, request, &[other, other]);
        assert_eq!(result.ok().unwrap().status, Some(Error::Denied));
    }
    assert_eq!(writes(service), 3);
}

#[test]
fn the_guest_ingress_never_queries_a_session_or_matches_a_legacy_admin_record() {
    // A pre-box-1 store whose administrator is the guest's own NOSPROC1 principal.
    let mut work = Workspace::new();
    let mut service = Service::initialize(
        Memory::default(),
        LocalBinding::principal(GUEST_PID),
        &mut Random(1),
        &mut work,
    )
    .ok()
    .unwrap();
    let mut invite = Frame::new(Op::Invite, 1);
    invite.value = 128;
    let (result, calls) = run(&mut service, false, invite, &[]);
    assert!(matches!(result, Err(Error::Denied)));
    assert_eq!(calls, 0);
    // Nor does the administrator ingress: NOSUSER1 never equals NOSPROC1.
    let mut invite = Frame::new(Op::Invite, 1);
    invite.value = 128;
    let (result, _) = run(&mut service, true, invite, &[OK]);
    assert_eq!(result.ok().unwrap().status, Some(Error::Denied));
    assert_eq!(writes(service), 1);
}
