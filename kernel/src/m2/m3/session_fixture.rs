//! TEST-only A03 session principal fixture (`test-session-principal`;
//! docs/implementation/A03-SESSION-KERNEL-FIXTURE.md). Four processes run the
//! same `session-probe` ELF: S (labelled TEST session service, holds
//! `SESSION_ISSUE`), O (observer, holds `SESSION_OBSERVE`), A (app bound to
//! session K) and H (unbound helper).
//!
//! FIXTURE: kernel bootstrap opens session K for user 7 on S's behalf. This
//! stands in for sign-in after authentication; no user is authenticated.
//!
//! `test-session-assist` (U04 S3b) also grants A a manifest-only
//! `ASSIST_READ` and lets O query it with `0xD5 assist_of`; DATA word 120 of
//! O and A carries the expected mask (0 in the plain profile, where `0xD5`
//! must answer `NoSys`), and word 128 of A its own ASSIST handle.
//! `test-session-assist-census` also gives S a second `SESSION_OBSERVE`;
//! O's word 136 is then 1 and every valid `0xD5` query must answer `Access`.
use super::*;
use capability_core::{RECV, SEND};

const PROCESS_COUNT: usize = 4;
const TIMEOUT_TICKS: u64 = 2400;
const SERVICE: usize = 0;
const OBSERVER: usize = 1;
const APP: usize = 2;
const HELPER: usize = 3;
const USER: u64 = 7;

#[derive(Clone, Copy)]
struct End {
    exited: bool,
    code: u64,
    passed: u64,
    step: u64,
}
const NONE: End = End {
    exited: false,
    code: 0,
    passed: 0,
    step: 0,
};
static mut ENDS: [End; PROCESS_COUNT] = [NONE; PROCESS_COUNT];

fn ends() -> &'static mut [End; PROCESS_COUNT] {
    // SAFETY: Single CPU with IF=0 in the kernel; each borrow ends before a
    // syscall or scheduling decision, like the other fixture evidence.
    unsafe { &mut *ptr::addr_of_mut!(ENDS) }
}
fn fail(reason: &[u8]) -> ! {
    serial::write(b"SESSION:FAIL:");
    serial::write(reason);
    serial::write(b"\n");
    serial::exit(0x11)
}
fn put(state: &State, slot: usize, offset: u64, value: u64) {
    write_word(state.processes[slot].physical(DATA + offset), value);
}
fn word(state: &State, slot: usize, offset: u64) -> u64 {
    read_word(state.processes[slot].physical(DATA + offset))
}
fn releasable_frames(state: &State) -> usize {
    let mut total = 0usize;
    for process in &state.processes[..state.amount] {
        if process.status == Status::Dead {
            continue;
        }
        let Some(paging) = process.paging.as_ref() else {
            fail(b"MISSING_ADDRESS_SPACE");
        };
        total = total
            .checked_add(process.count)
            .and_then(|value| value.checked_add(process.kernel_frames.len()))
            .and_then(|value| value.checked_add(paging.owned_table_count()))
            .unwrap_or_else(|| fail(b"FRAME_COUNT_OVERFLOW"));
    }
    total
}

/// Creates an endpoint owned by `owner`, gives each of `senders` (at most
/// two) a SEND handle and returns (owner's RECV handle, the SEND handles).
/// Takes the caller's engine borrow so no second `m4::engine()` borrow exists.
fn channel(engine: &mut capability_core::Engine, owner: u64, senders: &[u64]) -> (u64, [u64; 2]) {
    if senders.len() > 2 {
        fail(b"CHANNEL_SENDERS");
    }
    let root = engine
        .create_endpoint(owner)
        .unwrap_or_else(|_| fail(b"ENDPOINT"));
    let recv = engine
        .derive(owner, root, RECV)
        .unwrap_or_else(|_| fail(b"ENDPOINT_RECV"));
    let mut send = [0u64; 2];
    for (index, sender) in senders.iter().enumerate() {
        send[index] = engine
            .bootstrap_delegate(owner, root, *sender, SEND)
            .unwrap_or_else(|_| fail(b"ENDPOINT_SEND"));
    }
    engine
        .close(owner, root)
        .unwrap_or_else(|_| fail(b"ENDPOINT_ROOT_CLOSE"));
    (recv, send)
}

pub fn manifest(state: &mut State) {
    if state.amount != 2 || state.fault || state.exited || state.unexpected {
        fail(b"MANIFEST_STATE");
    }
    state.amount = PROCESS_COUNT;
    state.spawn_process_from(APP, SDK_APP_ELF);
    state.spawn_process_from(HELPER, SDK_APP_ELF);
    state.audit();
    let pids = [0, 1, 2, 3].map(|slot| state.processes[slot].pid);
    let [service, observer, app, helper] = pids;
    if !(service < observer && observer < app && app < helper) {
        fail(b"PID_ORDER");
    }
    let engine = m4::engine();
    for pid in [service, observer] {
        engine.register(pid).unwrap_or_else(|_| fail(b"REGISTER"));
    }
    let issue = engine
        .create_session_issue(service)
        .unwrap_or_else(|_| fail(b"SESSION_ISSUE"));
    let observe = engine
        .create_session_observe(observer)
        .unwrap_or_else(|_| fail(b"SESSION_OBSERVE"));
    // FIXTURE: the "authenticated" event of a real session service.
    let key = engine
        .session_open(service, issue, USER)
        .unwrap_or_else(|_| fail(b"SESSION_OPEN"));
    engine
        .register_in_session(app, service, issue, key)
        .unwrap_or_else(|_| fail(b"REGISTER_APP"));
    engine
        .register(helper)
        .unwrap_or_else(|_| fail(b"REGISTER"));
    // U04 S3b: A's ASSIST_READ, as a product bootstrap would grant the broker.
    #[cfg(feature = "test-session-assist")]
    let assist_handle = {
        use capability_core::{Error, ASSIST_ACT, ASSIST_READ};
        let handle = engine
            .create_assist(app, ASSIST_READ)
            .unwrap_or_else(|_| fail(b"ASSIST_GRANT"));
        if engine
            .assist_of(observer, observe, app)
            .map(|(mask, r)| (mask, r.key))
            != Ok((ASSIST_READ, key))
            || engine.assist_of(observer, observe, helper).err() != Some(Error::Type)
            || engine.create_assist(helper, ASSIST_ACT).err() != Some(Error::Type)
        {
            fail(b"ASSIST_BINDINGS");
        }
        handle
    };
    #[cfg(not(feature = "test-session-assist"))]
    let assist_handle = 0;
    let census = u64::from(cfg!(feature = "test-session-assist-census"));
    let assist_mask = if cfg!(feature = "test-session-assist") {
        capability_core::ASSIST_READ
    } else {
        0
    };
    // Bindings as the kernel recorded them, before any probe runs.
    if engine.session_of(observer, observe, app).map(|r| r.key) != Ok(key)
        || engine.session_of(observer, observe, helper) != Err(capability_core::Error::Type)
        || engine.session_of(observer, observe, service) != Err(capability_core::Error::Type)
        || engine.session_of(observer, observe, observer) != Err(capability_core::Error::Type)
    {
        fail(b"BINDINGS");
    }

    let (s_recv, [o_to_s, a_to_s]) = channel(engine, service, &[observer, app]);
    let (o_recv, [s_to_o, _]) = channel(engine, observer, &[service]);
    let (a_recv, _) = channel(engine, app, &[]);
    let (h_recv, [o_to_h, _]) = channel(engine, helper, &[observer]);
    // U04 S3b census case: S holds a second SESSION_OBSERVE, so 0xD5 must
    // refuse every otherwise valid query (ADR item 5, B). S stays live through
    // all of O's 0xD5 checks (H may exit first); granted after the channels so
    // no existing handle slot moves. S never uses it.
    #[cfg(feature = "test-session-assist-census")]
    engine
        .create_session_observe(service)
        .unwrap_or_else(|_| fail(b"CENSUS_OBSERVE"));
    if !engine.check_invariants() || engine.stats().queued_messages != 0 {
        fail(b"MANIFEST_ENGINE");
    }

    for slot in 0..PROCESS_COUNT {
        for offset in (32..512).step_by(8) {
            put(state, slot, offset, 0);
        }
        put(state, slot, 0, slot as u64);
    }
    let rows: [(usize, [u64; 7]); 4] = [
        (SERVICE, [issue, key, app, s_to_o, s_recv, 0, 0]),
        (
            OBSERVER,
            [observe, key, app, o_to_s, o_recv, helper, observer],
        ),
        (APP, [0, 0, issue, a_to_s, a_recv, 0, 0]),
        (HELPER, [0, 0, issue, 0, h_recv, observer, 0]),
    ];
    for (slot, values) in rows {
        for (index, value) in values.into_iter().enumerate() {
            put(state, slot, 56 + index as u64 * 8, value);
        }
    }

    // O releases H after its step-3 checks (no exit race on H's binding).
    put(state, OBSERVER, 112, o_to_h);
    put(state, OBSERVER, 120, assist_mask);
    put(state, OBSERVER, 136, census);
    put(state, APP, 120, assist_mask);
    put(state, APP, 128, assist_handle);

    state.free_baseline = state
        .free_count()
        .checked_add(releasable_frames(state))
        .unwrap_or_else(|| fail(b"FRAME_BASELINE_OVERFLOW"));
    *ends() = [NONE; PROCESS_COUNT];
    serial::write(b"SESSION:MANIFEST:PASS\n");
}

pub fn observe_exit(state: &mut State, slot: usize, _counter: u64) {
    // A never ends on its own: only `session_retire` may end it.
    if !matches!(slot, SERVICE | OBSERVER | HELPER) || ends()[slot].exited {
        print_number(b"SESSION:EXIT_SLOT:", slot as u64);
        fail(b"UNEXPECTED_EXIT");
    }
    ends()[slot] = End {
        exited: true,
        code: state.last_event.code,
        passed: word(state, slot, 248),
        step: word(state, slot, 240),
    };
}

pub fn observe_fault(_state: &mut State, slot: usize, _context: &[u64; 22], _counter: u64) {
    print_number(b"SESSION:FAULT_SLOT:", slot as u64);
    fail(b"UNEXPECTED_FAULT");
}

pub fn poll(state: &mut State) -> Option<*const u64> {
    // Rev 4: an ended issuer's sessions retire; end their processes first.
    session::reap(state);
    if state.ticks >= TIMEOUT_TICKS || state.fault || state.unexpected {
        fail(b"TIMEOUT_OR_FAULT");
    }
    let finished = ends();
    if ![SERVICE, OBSERVER, HELPER]
        .iter()
        .all(|slot| finished[*slot].exited)
    {
        return None;
    }
    for slot in [SERVICE, OBSERVER, HELPER] {
        let end = finished[slot];
        if end.code != 0 || end.passed != 1 {
            print_number(b"SESSION:ROLE:", slot as u64);
            print_number(b"SESSION:CODE:", end.code);
            print_number(b"SESSION:STEP:", end.step);
            fail(b"ROLE_RESULT");
        }
    }
    if session::retire_kills() != 1
        || state.processes[APP].status != Status::Dead
        || finished[APP].exited
    {
        fail(b"RETIRE_KILL");
    }
    serial::write(b"SESSION:RETIRE:KILLED=1\n");
    if state.processes[..PROCESS_COUNT]
        .iter()
        .any(|process| process.status != Status::Dead)
    {
        fail(b"LIFECYCLE");
    }
    let engine = m4::engine();
    let stats = engine.stats();
    if !engine.check_invariants()
        || state.free_count() != state.free_baseline
        || stats.processes != 0
        || stats.handles != 0
        || stats.nodes != 0
        || stats.endpoints != 0
        || stats.queued_messages != 0
    {
        fail(b"CLEANUP");
    }
    // Every role passed, so O's 0xD5 checks held; A's ASSIST object ended
    // with A (nodes == 0 above).
    #[cfg(all(
        feature = "test-session-assist",
        not(feature = "test-session-assist-census")
    ))]
    serial::write(b"SESSION:ASSIST:PASS\n");
    #[cfg(feature = "test-session-assist-census")]
    serial::write(b"SESSION:CENSUS:PASS\n");
    serial::write(b"SESSION:CLEANUP:PASS\nSESSION:PRINCIPAL:PASS\nM1:PASS\n");
    serial::exit(0x10)
}
