//! U04 S3 TEST leaf (`test-window-session-assist`, #1309): the assistive
//! broker's grant and the compositor's `0xD5` check, as designed in
//! docs/implementation/U04-ACCESSIBILITY-BROKER.md (sections 3, 8 and 11) and
//! ADR-U04-ASSIST-RIGHTS-20261209 (items 2, 5 and 6, C1-C5).
//!
//! FIXTURE: before any ring-3 instruction the kernel opens an `Active`
//! session for `FIXTURE_USER` with INIT as issuer, as a stand-in for sign-in.
//! No user is authenticated, and this is not the pre-login record of ADR item
//! 6. The kernel binds the broker, grants it a manifest `ASSIST_READ` and
//! closes `SESSION_ISSUE`. The compositor holds the only `SESSION_OBSERVE`
//! (granted again with every group) and checks the broker with `0xD5`. The
//! broker, which holds no `SESSION_OBSERVE`, calls `0xD5` once with its own
//! handle and must be refused. The kernel judges each outcome and prints
//! booleans only: never the mask, the broker PID or the session key (C5).
use super::*;
use capability_core::{
    ASSIST_ACT, ASSIST_READ, MAX_PROCESSES, SESSION_ACTIVE, SESSION_ISSUE, SESSION_OBSERVE,
};

pub(super) const ELF: &[u8] = include_bytes!(env!("NOS_WINDOW_ASSIST_ELF"));
const FIXTURE_USER: u64 = 1;
/// Compositor startup words (boot.rs `AssistLink`).
const OBSERVE_AT: u64 = 704;
const BROKER_AT: u64 = 712;
/// The broker's only handle (slot 1, generation 1), pinned by `manifest`. Its
/// `0xD5` presents it as the observe handle: a live non-observer handle is
/// `Type`.
const BROKER_HANDLE: u64 = 1 << 32 | 1;
/// One line per judged `0xD5` case, all printed in this order once every case
/// held: the broker's call races the compositor's.
const CASES: [&[u8]; 7] = [
    b"WINDOW:ASSIST:BROKER:PASS\n",
    b"WINDOW:ASSIST:SELF:PASS\n",
    b"WINDOW:ASSIST:APP:PASS\n",
    b"WINDOW:ASSIST:ABSENT:PASS\n",
    b"WINDOW:ASSIST:INVALID:PASS\n",
    b"WINDOW:ASSIST:BAD_HANDLE:PASS\n",
    b"WINDOW:ASSIST:FOREIGN_CALLER:PASS\n",
];

/// The session key, the current compositor's observe handle and the cases
/// seen (one bit each). Kernel-only; never written to a user page or the log.
static mut STATE: (u64, u64, u8) = (0, 0, 0);
fn state() -> &'static mut (u64, u64, u8) {
    // SAFETY: Single CPU with IF=0 in the kernel (native-smp is excluded);
    // only the serialised manifest, syscall and poll paths touch it and each
    // borrow ends before the next call.
    unsafe { &mut *ptr::addr_of_mut!(STATE) }
}

/// `(holders, nodes)` of `right` and the first holder's PID.
fn holders(e: &Engine, right: u64) -> ((usize, usize), u64) {
    let mut pids = [0u64; MAX_PROCESSES];
    let count = e.right_holders(right, &mut pids);
    (count, pids[0])
}

/// After every other slot registered and before any other grant.
pub(super) fn manifest(s: &State, e: &mut Engine) {
    let [init, calc, comp, broker] =
        [INIT, CALC, COMP, ASSIST_SLOT].map(|slot| s.processes[slot].pid);
    let issue = e
        .create_session_issue(init)
        .unwrap_or_else(|_| fail(b"ASSIST_SESSION_ISSUE"));
    // FIXTURE: the "authenticated" event of a real session service.
    let key = e
        .session_open(init, issue, FIXTURE_USER)
        .unwrap_or_else(|_| fail(b"ASSIST_SESSION_OPEN"));
    e.register_in_session(broker, init, issue, key)
        .unwrap_or_else(|_| fail(b"ASSIST_BROKER_BIND"));
    let read = e
        .create_assist(broker, ASSIST_READ)
        .unwrap_or_else(|_| fail(b"ASSIST_GRANT"));
    require(read == BROKER_HANDLE, b"ASSIST_BROKER_HANDLE");
    // N-A6: never derived, delegated or created twice; an unbound app gets none.
    require(
        e.derive(broker, read, ASSIST_READ) == Err(Error::Invalid)
            && e.bootstrap_delegate(broker, read, comp, ASSIST_READ) == Err(Error::Invalid)
            && e.check_delegation(broker, read, ASSIST_READ) == Err(Error::Invalid)
            && e.create_assist(broker, ASSIST_READ) == Err(Error::Access)
            && e.create_assist(calc, ASSIST_READ) == Err(Error::Type),
        b"ASSIST_DELEGATION",
    );
    e.close(init, issue)
        .unwrap_or_else(|_| fail(b"ASSIST_ISSUE_CLOSE"));
    require(
        e.session_open(init, issue, FIXTURE_USER) == Err(Error::BadHandle),
        b"ASSIST_ISSUE_CLOSED",
    );
    state().0 = key;
}

/// Every group construction: the new compositor is the only observer.
pub(super) fn link(s: &State, e: &mut Engine, comp: u64) {
    let observe = e
        .create_session_observe(comp)
        .unwrap_or_else(|_| fail(b"ASSIST_OBSERVE"));
    require(
        holders(e, SESSION_OBSERVE) == ((1, 1), comp),
        b"ASSIST_OBSERVE_CENSUS",
    );
    state().1 = observe;
    put(s, COMP, OBSERVE_AT, observe);
    put(s, COMP, BROKER_AT, s.processes[ASSIST_SLOT].pid);
}

/// The complete manifest, before the first ring-3 instruction.
pub(super) fn verify(s: &State) {
    let e = m4::engine();
    let [comp, broker] = [COMP, ASSIST_SLOT].map(|slot| s.processes[slot].pid);
    let (key, observe, _) = *state();
    require(
        holders(e, SESSION_ISSUE).0 == (0, 0)
            && holders(e, SESSION_OBSERVE) == ((1, 1), comp)
            && holders(e, ASSIST_READ) == ((1, 1), broker)
            && holders(e, ASSIST_ACT).0 == (0, 0)
            // N-A10: the ASSIST_READ handle is the broker's only authority.
            && e.process_usage(broker).map(|usage| usage.handles) == Ok(1)
            && e.live_sessions() == 1
            && e.assist_of(comp, observe, broker)
                .map(|(mask, found)| (mask, found.key, found.state))
                == Ok((ASSIST_READ, key, SESSION_ACTIVE)),
        b"ASSIST_MANIFEST",
    );
    serial::write(b"WINDOW:ASSIST:MANIFEST:PASS\n");
}

/// A refused `0xD5` changed nothing: one observer, the broker's one handle.
fn untouched(s: &State) -> bool {
    let e = m4::engine();
    holders(e, SESSION_OBSERVE) == ((1, 1), s.processes[COMP].pid)
        && e.process_usage(s.processes[ASSIST_SLOT].pid)
            .map(|usage| usage.handles)
            == Ok(1)
}

/// Every dispatched session call. Only the compositor's and the broker's
/// `0xD5` count; each case is judged from the kernel's own process table,
/// broker PID, key and observe handle, never from a startup word, and a wrong
/// outcome ends the run. A refusal must leave the record unwritten.
pub(super) fn seen(
    s: &State,
    slot: usize,
    number: u64,
    args: [u64; 6],
    rax: i64,
    record: [u64; 5],
) {
    if number != session::ASSIST_OF || slot != COMP && slot != ASSIST_SLOT {
        return;
    }
    let target = args[1];
    let live = s.processes[..s.amount]
        .iter()
        .any(|p| p.pid == target && p.status != Status::Dead);
    let refused = |code: Error| rax == code.code() && record == [0; 5] && untouched(s);
    let (case, ok) = if slot == ASSIST_SLOT {
        (6, args[0] == BROKER_HANDLE && refused(Error::Type))
    } else if args[3..] != [0; 3] {
        (4, rax == Error::Invalid.code())
    } else if args[0] != state().1 {
        // F5: only the one forged call (the next, never-issued generation).
        let forged = state().1.wrapping_add(1 << 32);
        (
            5,
            args[0] == forged
                && target == s.processes[ASSIST_SLOT].pid
                && refused(Error::BadHandle),
        )
    } else if target == s.processes[ASSIST_SLOT].pid {
        (
            0,
            rax == 0 && record[..3] == [ASSIST_READ, state().0, u64::from(SESSION_ACTIVE)],
        )
    } else if !live {
        (3, rax == Error::Closed.code())
    } else if target == s.processes[COMP].pid {
        (1, rax == Error::Type.code())
    } else if runtime().app_pids.contains(&target) {
        (2, rax == Error::Type.code())
    } else {
        fail(b"ASSIST_QUERY")
    };
    require(ok, b"ASSIST_OUTCOME");
    let all = (1 << CASES.len()) - 1;
    if state().2 != all {
        state().2 |= 1 << case;
        if state().2 == all {
            CASES.iter().for_each(|line| serial::write(line));
        }
    }
}

/// Shutdown, after INIT's exit: that exit retired the session (A03 rev 4), and
/// its retirement, not the kill list, ends the broker.
/// The compositor called 0xD0 and 0xD1 and the kernel refused every call.
fn confined() -> bool {
    let (calls, nosys) = session::calls();
    calls[COMP][0] >= 1 && calls[COMP][1] >= 1 && calls[COMP][..2] == nosys[COMP][..2]
}

pub(super) fn finish(s: &mut State) {
    session::reap(s);
    let e = m4::engine();
    let mut orphans = [0u64; MAX_PROCESSES];
    require(
        state().2 == (1 << CASES.len()) - 1
            && s.processes[ASSIST_SLOT].status == Status::Dead
            && session::retire_kills() == 1
            && e.live_sessions() == 0
            && e.session_orphans(&mut orphans) == 0
            && holders(e, ASSIST_READ).0 == (0, 0)
            && confined(),
        b"ASSIST_RETIRE",
    );
    serial::write(b"WINDOW:ASSIST:RETIRE:PASS\n");
}
