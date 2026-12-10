//! A03-T2c-2 native acceptance: the task-grant broker is the sole client of a
//! read-only volume domain 0 and the only process that can cause a volume
//! READ. Four processes: broker (slot 0), owner app (slot 1), volume service
//! (slot 2, the unchanged volume-docs ELF) and a hostile helper (slot 3, same
//! client ELF as the owner). Apps hold endpoint rights only; the volume holds a
//! BLOCK_READ-only grant and runs with the read-only startup word set.
//!
//! FIXTURE, as in `task_grant.rs`: the bootstrap grant words in the broker's
//! DATA page stand in for the trusted permission dialog (omitted by
//! `test-task-grant-volume-denied`). Exit detection is the product path of
//! A03-T2c-3: the broker probes each client-owned reply endpoint and retires
//! on Revoked or Closed. Domain 1 of the volume names the helper's PID with its send
//! handle closed (the `nas.rs` pattern), so no process can reach it.
//! A03 slice K (#536, spec issuecomment-7378277262): in every volume case the
//! broker opens one session for the owner and one for the helper, closes its
//! `SESSION_ISSUE` handle before any ring-3 instruction and receives a
//! `SESSION_OBSERVE` handle at word 480. `test-task-grant-volume-session-observe`
//! adds the ring-3 probes and judges them from the kernel's own call log.
//! A03 slice 1 (#536): broker word 472 carries the owner's user ID in every
//! volume case. `test-task-grant-volume-ask` adds a fifth process (slot 4, the
//! client ELF as role-3 TEST dialog stub) with the `PROMPT` and `DECISION`
//! channels and its own `SESSION_OBSERVE` handle at word 72; it replaces the
//! bootstrap grant words.
//! A03 KS (`test-task-grant-volume-ks*`, #536; B I1-I8 on c7390334175): the
//! non-ask profile plus a labelled TEST session service in slot 5 (the client
//! ELF in role 4). It is the single `SESSION_ISSUE` holder and opens both
//! sessions; the broker holds `SESSION_OBSERVE` only. See `mod ks`.
//! This module replaces `system` via a path attribute in m3.rs.
use super::*;
#[cfg(feature = "test-task-grant-volume-ask")]
use capability_core::Message;
use capability_core::{
    BlockScope, Error, BLOCK_FLUSH, BLOCK_READ, BLOCK_WRITE, MAX_PROCESSES, RECV, SEND,
    SESSION_ACTIVE, SESSION_ISSUE, SESSION_OBSERVE,
};
#[cfg(feature = "test-task-grant-volume-ask")]
use core::sync::atomic::{AtomicU64, Ordering};

const BROKER: usize = 0;
const OWNER: usize = 1;
const VOLUME: usize = 2;
const HELPER: usize = 3;
const DIALOG: usize = 4;
/// KS only: the TEST session service (spawned second, see m3.rs).
#[cfg_attr(not(feature = "test-task-grant-volume-ks"), allow(dead_code))]
const SERVICE: usize = 5;
const TIMEOUT_TICKS: u64 = 20_000;
const DENIED: bool = cfg!(feature = "test-task-grant-volume-denied");
const OBSERVE_CASE: bool = cfg!(feature = "test-task-grant-volume-session-observe");
/// Both ask cases; `test-task-grant-volume-ask-denied` implies it.
const ASK: bool = cfg!(feature = "test-task-grant-volume-ask");
const ASK_DENIED: bool = cfg!(feature = "test-task-grant-volume-ask-denied");
/// D3: the stub never answers; the broker's deadline denies.
const ASK_TIMEOUT: bool = cfg!(feature = "test-task-grant-volume-ask-timeout");
/// N7a (B1, #536): the ask profile with no recorded domain owner. Only broker
/// word 472 differs; every owner ask is denied with zero prompts.
const UNOWNED: bool = cfg!(feature = "test-task-grant-volume-ask-unowned");
#[cfg(all(
    feature = "test-task-grant-volume-ask-unowned",
    any(
        feature = "test-task-grant-volume-ask-denied",
        feature = "test-task-grant-volume-ask-timeout"
    )
))]
compile_error!("choose exactly one task-grant volume ask case");
/// N9 (#536): the non-ask profile with the helper bound to the owner's
/// session. Same user, same session record, other PID: every helper request is
/// still denied, because a grant binds the kernel-supplied sender PID.
const SAME_SESSION: bool = cfg!(feature = "test-task-grant-volume-helper-same-session") || ASK_SAME;
/// N9 ask (B n1, #536): the ask profile with the helper in the owner's session.
const ASK_SAME: bool = cfg!(feature = "test-task-grant-volume-ask-helper-same-session");
#[cfg(all(
    feature = "test-task-grant-volume-ask-helper-same-session",
    any(
        feature = "test-task-grant-volume-denied",
        feature = "test-task-grant-volume-ask-denied",
        feature = "test-task-grant-volume-ask-timeout",
        feature = "test-task-grant-volume-ask-unowned",
        feature = "test-task-grant-volume-session-observe",
        feature = "test-task-grant-volume-ks"
    )
))]
compile_error!("N9 ask runs on the plain ask profile only");
#[cfg(all(
    feature = "test-task-grant-volume-helper-same-session",
    any(
        feature = "test-task-grant-volume-ask",
        feature = "test-task-grant-volume-denied",
        feature = "test-task-grant-volume-session-observe",
        feature = "test-task-grant-volume-ks"
    )
))]
compile_error!("N9 runs on the plain volume profile only");
/// Broker word 512, written only in the D3 profile: a TEST deadline of 300
/// ticks (about 3 s), never the 12 000-tick product value (spec section 6).
const TEST_DEADLINE_WORD: u64 = 512;
const TEST_DEADLINE: u64 = 300;
const PROCESSES: usize = if ASK { 5 } else { 4 };
/// Users of the two bootstrap sessions (spec §2).
const OWNER_USER: u64 = 1;
const HELPER_USER: u64 = 2;
/// Broker word of its `SESSION_OBSERVE` handle, in every volume case.
const OBSERVE_WORD: u64 = 480;
/// Broker words (A03 slice 1): the domain owner's user ID in every volume
/// case; in ask mode the dialog PID, `PROMPT` send and `DECISION` receive.
const OWNER_WORD: u64 = 472;
/// The manifest's domain owner: written once into `OWNER_WORD` and rechecked
/// against the same value by the kernel gate (M3). 0 means no recorded owner.
const DOMAIN_OWNER: u64 = if UNOWNED { 0 } else { OWNER_USER };
const DIALOG_PID: u64 = 488;
const PROMPT_SEND: u64 = 496;
const DECISION_RECV: u64 = 504;
/// Broker ask log, outside the zeroed 96..640 window: count, then entries.
const ASK_LOG: u64 = 640;
/// Dialog words: role 3, its `SESSION_OBSERVE` handle, the scripted verdict.
const DIALOG_ROLE: u64 = 3;
const DIALOG_OBSERVE: u64 = 72;
const VERDICT: u64 = 184;
/// Dialog evidence words (client.rs): prompts answered, the prompt log, and
/// prompts whose session check failed.
const PROMPTS: u64 = 192;
const PROMPT_LOG: u64 = 200;
const SESSION_MISMATCH: u64 = 272;
/// Client words in ask mode: the ask flag and `OP_ASK` statuses.
const ASK_FLAG: u64 = 80;
const ASK_STATUS: u64 = 344;
/// Kernel-counted broker `session_of` calls on the helper's manifest PID,
/// split by path (B n1 on #920). The request path is the first query after
/// each received helper message (one per request, `decide` or `ask`); every
/// other one is a dialog re-query (`Dialog::tick`, `decide`, the commit),
/// whose number depends on how many PIT ticks pass before the DECISION.
#[cfg(feature = "test-task-grant-volume-ask")]
static N7_HELPER_OF: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "test-task-grant-volume-ask")]
static N7_HELPER_DIALOG_OF: AtomicU64 = AtomicU64::new(0);
/// Sender PID of the broker's last kernel-delivered message, while no
/// helper query has followed it yet; 0 once one has.
#[cfg(feature = "test-task-grant-volume-ask")]
static N7_LAST_FROM: AtomicU64 = AtomicU64::new(0);

#[cfg(feature = "test-task-grant-volume-ask")]
pub(super) fn n7_received(slot: usize, message: &Message) {
    if slot == BROKER {
        N7_LAST_FROM.store(message.sender_pid, Ordering::Relaxed);
    }
}

#[cfg(feature = "test-task-grant-volume-ask")]
pub(super) fn n7_count(s: &State, slot: usize, number: u64, args: [u64; 6], rax: i64) {
    if slot == BROKER
        && number == session::SESSION_OF
        && args[1] == s.processes[HELPER].pid
        && rax == 0
    {
        if N7_LAST_FROM.swap(0, Ordering::Relaxed) == s.processes[HELPER].pid {
            &N7_HELPER_OF
        } else {
            &N7_HELPER_DIALOG_OF
        }
        .fetch_add(1, Ordering::Relaxed);
    }
}

/// Broker word: dialog messages the route refused.
const DIALOG_REFUSED: u64 = 624;
/// K case only, written by the kernel before start (layout agreed with A on
/// #536): broker 16 is the probe gate (1 run, 2 N3 acknowledged), broker 24
/// the probe's raw N3 code, helper 24 the planted forged handle and helper
/// 272..=304 the sentinel-filled N2 output buffer.
const PROBE_GATE: u64 = 16;
const N3_CODE: u64 = 24;
const FORGED: u64 = 24;
const N2_OUT: u64 = 272;
const SENTINEL: u64 = 0x5e55_10b5_e7ed_0000;

// Wire values shared with sdk/examples/task-grant-broker/src/lib.rs.
const OP_READ: u64 = 1;
const OP_WRITE: u64 = 2;
const OP_CLOSE: u64 = 3;
const OP_RETIRE: u64 = 4;
const OP_ASK: u64 = 5;
const RIGHT_READ: u64 = 1;
const OK: u64 = 1;
const NO: u64 = 2;
const GO: u64 = 4;
const RESUME: u64 = 5;
/// Startup STATs of objects 1 and 2 (object 2 is absent from the seed).
const STARTUP_CALLS: u64 = 2;
/// Broker words, see sdk/examples/task-grant-broker/src/broker.rs.
const BROKER_READY: u64 = 48;
const KERNEL_ACK: u64 = 416;
const VOLUME_LOG: u64 = 520;

#[derive(Clone, Copy)]
struct ClientEvidence {
    exited: bool,
    pid: u64,
    code: u64,
    statuses: [u64; 10],
    content: [u64; 2],
    /// The owner's `OP_ASK` statuses (ask cases; zero elsewhere).
    asks: [u64; 2],
    /// Words 272..=304, the N2 output buffer (zero outside the K case).
    n2_out: [u64; 5],
}
const NONE: ClientEvidence = ClientEvidence {
    exited: false,
    pid: 0,
    code: 0,
    statuses: [0; 10],
    content: [0; 2],
    asks: [0; 2],
    n2_out: [0; 5],
};
struct Evidence {
    clients: [ClientEvidence; 2],
    /// Volume read_sectors and rejected (its NotFound STAT of absent object 2)
    /// and the kernel block broker's completed reads when the broker finished
    /// its STATs.
    baseline: Option<(u64, u64, u64)>,
    kernel_tables: usize,
    /// The broker's observe handle and the owner's and helper's session keys.
    session: [u64; 3],
    /// The owner's and helper's PIDs, fixed at the manifest.
    #[cfg_attr(
        not(feature = "test-task-grant-volume-session-observe"),
        allow(dead_code)
    )]
    pids: [u64; 2],
}
static mut EVIDENCE: Evidence = Evidence {
    clients: [NONE; 2],
    baseline: None,
    kernel_tables: 0,
    session: [0; 3],
    pids: [0; 2],
};

fn evidence() -> &'static mut Evidence {
    // SAFETY: KERNEL held, IF=0; serialized kernel service-stack access and
    // the borrow ends before scheduling.
    unsafe { &mut *ptr::addr_of_mut!(EVIDENCE) }
}
fn fail(reason: &[u8]) -> ! {
    serial::write(b"TASKGRANT:FAIL:");
    serial::write(reason);
    serial::write(b"\n");
    serial::exit(0x11)
}
fn require(ok: bool, reason: &[u8]) {
    if !ok {
        fail(reason);
    }
}
fn put(s: &State, slot: usize, offset: u64, value: u64) {
    write_word(s.processes[slot].physical(DATA + offset), value);
}
fn word(s: &State, slot: usize, offset: u64) -> u64 {
    read_word(s.processes[slot].physical(DATA + offset))
}
pub(super) fn image_elf(_: u32) -> Option<&'static [u8]> {
    None
}
fn channel(e: &mut capability_core::Engine, owner: u64, sender: u64) -> (u64, u64) {
    let root = e
        .create_endpoint(owner)
        .unwrap_or_else(|_| fail(b"ENDPOINT"));
    let receive = e
        .derive(owner, root, RECV)
        .unwrap_or_else(|_| fail(b"ENDPOINT_RECV"));
    let send = e
        .bootstrap_delegate(owner, root, sender, SEND)
        .unwrap_or_else(|_| fail(b"ENDPOINT_SEND"));
    e.close(owner, root)
        .unwrap_or_else(|_| fail(b"ENDPOINT_ROOT"));
    (receive, send)
}
/// First 16 bytes of `volume_disk.fixture(1, 1, 300)` (seed object 1), as the
/// owner stores them: two little-endian words.
const fn content_words() -> [u64; 2] {
    let mut words = [0u64; 2];
    let mut i = 0;
    while i < 16 {
        let byte = ((31 + 7 + 13 * i + i / 251) & 0xff) as u64;
        words[i / 8] |= byte << ((i % 8) * 8);
        i += 1;
    }
    words
}

/// B condition 3 (#536): no process and no queued message holds
/// `SESSION_ISSUE`, and exactly `expected` hold `SESSION_OBSERVE` (the broker,
/// plus the dialog in ask mode; empty once they have ended).
fn holders_ok(expected: &[u64]) -> bool {
    let e = m4::engine();
    let mut pids = [0u64; MAX_PROCESSES];
    let issue = e.right_holders(SESSION_ISSUE, &mut pids);
    // B I2 (#536): under KS exactly one holder, the boot-placed service.
    #[cfg(feature = "test-task-grant-volume-ks")]
    let issue_ok = ks::issue_ok(e, issue, pids[0]);
    #[cfg(not(feature = "test-task-grant-volume-ks"))]
    let issue_ok = issue == (0, 0);
    let (holders, nodes) = e.right_holders(SESSION_OBSERVE, &mut pids);
    // A condition 3 (c7389876760): the service never holds OBSERVE.
    #[cfg(feature = "test-task-grant-volume-ks")]
    let issue_ok = issue_ok && !pids[..holders].contains(&ks::issuer());
    issue_ok
        && nodes == holders
        && holders == expected.len()
        && expected.iter().all(|pid| pids[..holders].contains(pid))
}
/// The live session observers: the broker, plus the dialog in ask mode.
fn observers(s: &State) -> [u64; 2] {
    [
        s.processes[BROKER].pid,
        if ASK { s.processes[DIALOG].pid } else { 0 },
    ]
}

pub(super) fn manifest(s: &mut State) {
    #[cfg(not(feature = "test-task-grant-volume-ks"))]
    require(
        s.amount == MAX
            && s.processes[..PROCESSES]
                .iter()
                .all(|p| p.status != Status::Dead)
            && s.processes[PROCESSES..]
                .iter()
                .all(|p| p.status == Status::Dead),
        b"MANIFEST_STATE",
    );
    // A condition 1 (c7389876760): exactly these slots live, slot 4 included
    // among the dead.
    #[cfg(feature = "test-task-grant-volume-ks")]
    require(
        s.amount == MAX
            && s.processes[..s.amount]
                .iter()
                .enumerate()
                .all(|(slot, p)| (p.status != Status::Dead) == ks::LIVE.contains(&slot)),
        b"MANIFEST_STATE",
    );
    let [broker, owner, volume, helper] =
        [BROKER, OWNER, VOLUME, HELPER].map(|i| s.processes[i].pid);
    let e = m4::engine();
    // Spec §2, B conditions 1, 2 and 4: BROKER is the only bootstrap issuer
    // and closes SESSION_ISSUE before any ring-3 instruction. Registration
    // keeps the rising PID order broker < owner < volume < helper.
    // KS: the unbound service is the issuer instead and keeps the handle
    // (broker < service < owner < volume < helper).
    e.register(broker).unwrap_or_else(|_| fail(b"REGISTER"));
    #[cfg(not(feature = "test-task-grant-volume-ks"))]
    let issuer = broker;
    #[cfg(feature = "test-task-grant-volume-ks")]
    let issuer = {
        let service = s.processes[SERVICE].pid;
        e.register(service).unwrap_or_else(|_| fail(b"REGISTER"));
        ks::set_issuer(service);
        service
    };
    let issue = e
        .create_session_issue(issuer)
        .unwrap_or_else(|_| fail(b"SESSION_ISSUE"));
    // B I6: the users come from this manifest, never from a request.
    let [key_o, key_h] = [OWNER_USER, HELPER_USER].map(|user| {
        e.session_open(issuer, issue, user)
            .unwrap_or_else(|_| fail(b"SESSION_OPEN"))
    });
    e.register_in_session(owner, issuer, issue, key_o)
        .unwrap_or_else(|_| fail(b"REGISTER"));
    e.register(volume).unwrap_or_else(|_| fail(b"REGISTER"));
    // N9: `key_h` stays open without members; the broker's exit retires it.
    let helper_key = if SAME_SESSION { key_o } else { key_h };
    e.register_in_session(helper, issuer, issue, helper_key)
        .unwrap_or_else(|_| fail(b"REGISTER"));
    // The dialog is a trusted service, bound to no session; it registers last.
    let dialog = if ASK {
        let dialog = s.processes[DIALOG].pid;
        e.register(dialog).unwrap_or_else(|_| fail(b"REGISTER"));
        dialog
    } else {
        0
    };
    // B I3: the closure pin holds in every non-KS case; under KS its
    // replacement is `holders_ok` (no broker ISSUE) and the I1 gate.
    #[cfg(not(feature = "test-task-grant-volume-ks"))]
    {
        e.close(broker, issue)
            .unwrap_or_else(|_| fail(b"SESSION_ISSUE_CLOSE"));
        // Both session slots are Active: a still-live handle would answer Quota,
        // so only BadHandle proves the closure.
        require(
            e.session_open(broker, issue, OWNER_USER) == Err(Error::BadHandle),
            b"SESSION_ISSUE_CLOSED",
        );
    }

    // One request endpoint owned by the broker; both clients may only send.
    let root = e
        .create_endpoint(broker)
        .unwrap_or_else(|_| fail(b"REQUEST_ENDPOINT"));
    let request_recv = e
        .derive(broker, root, RECV)
        .unwrap_or_else(|_| fail(b"REQUEST_RECV"));
    let request_send = [owner, helper].map(|client| {
        e.bootstrap_delegate(broker, root, client, SEND)
            .unwrap_or_else(|_| fail(b"REQUEST_SEND"))
    });
    e.close(broker, root)
        .unwrap_or_else(|_| fail(b"REQUEST_ROOT"));
    // One private reply endpoint per client; only the broker may send to it.
    let [(owner_reply, owner_reply_send), (helper_reply, helper_reply_send)] =
        [owner, helper].map(|client| channel(e, client, broker));

    // Volume domain 0: the broker alone. Domain 1: the helper's PID with its
    // send handle closed, so the second ingress stays unreachable.
    let (volume_ingress, broker_volume) = channel(e, volume, broker);
    let (broker_volume_reply, volume_reply_send) = channel(e, broker, volume);
    let (volume_other, unused_send) = channel(e, volume, helper);
    e.close(helper, unused_send)
        .unwrap_or_else(|_| fail(b"DOMAIN1_SEND"));
    let (unused_reply, volume_other_reply) = channel(e, helper, volume);
    e.close(helper, unused_reply)
        .unwrap_or_else(|_| fail(b"DOMAIN1_REPLY"));
    // Ask mode: PROMPT (the dialog receives, the broker sends) and DECISION
    // (the broker receives, the dialog sends).
    let [(prompt_recv, prompt_send), (decision_recv, decision_send)] = if ASK {
        [channel(e, dialog, broker), channel(e, broker, dialog)]
    } else {
        [(0, 0); 2]
    };
    let block = e
        .create_block_device_with_rights(
            volume,
            BlockScope {
                device: 0,
                first_sector: 4,
                sector_count: 580,
            },
            BLOCK_READ,
        )
        .unwrap_or_else(|_| fail(b"BLOCK_GRANT"));
    require(
        e.check_block(volume, block, BLOCK_READ).is_ok()
            && e.check_block(volume, block, BLOCK_WRITE).is_err()
            && e.check_block(volume, block, BLOCK_FLUSH).is_err(),
        b"VOLUME_READ_ONLY",
    );
    // Apps: exactly their request send and reply receive, nothing else.
    for (pid, send, reply) in [
        (owner, request_send[0], owner_reply),
        (helper, request_send[1], helper_reply),
    ] {
        require(
            e.process_usage(pid).map(|usage| usage.handles) == Ok(2)
                && e.check_endpoint(pid, send, SEND).is_ok()
                && e.check_endpoint(pid, send, RECV).is_err()
                && e.check_endpoint(pid, reply, RECV).is_ok()
                && e.check_endpoint(pid, reply, SEND).is_err(),
            b"CLIENT_RIGHTS",
        );
        for handle in [send, reply] {
            require(
                e.check_block(pid, handle, BLOCK_READ).is_err()
                    && e.check_entropy(pid, handle).is_err()
                    && e.check_launch(pid, handle).is_err()
                    && e.check_network(pid, handle).is_err(),
                b"CLIENT_AUTHORITY",
            );
        }
    }
    if ASK {
        // The dialog: exactly its PROMPT receive and DECISION send so far.
        require(
            e.process_usage(dialog).map(|usage| usage.handles) == Ok(2)
                && e.check_endpoint(dialog, prompt_recv, RECV).is_ok()
                && e.check_endpoint(dialog, prompt_recv, SEND).is_err()
                && e.check_endpoint(dialog, decision_send, SEND).is_ok()
                && e.check_endpoint(dialog, decision_send, RECV).is_err()
                && [prompt_recv, decision_send].iter().all(|&handle| {
                    e.check_block(dialog, handle, BLOCK_READ).is_err()
                        && e.check_entropy(dialog, handle).is_err()
                        && e.check_launch(dialog, handle).is_err()
                        && e.check_network(dialog, handle).is_err()
                }),
            b"DIALOG_RIGHTS",
        );
    }
    for handle in [
        request_recv,
        owner_reply_send,
        helper_reply_send,
        broker_volume,
        broker_volume_reply,
        prompt_send,
        decision_recv,
    ] {
        require(
            e.check_block(broker, handle, BLOCK_READ).is_err(),
            b"BROKER_AUTHORITY",
        );
    }
    require(e.check_invariants(), b"MANIFEST_ENGINE");

    for &slot in [BROKER, OWNER, HELPER, DIALOG].iter().take(PROCESSES - 1) {
        put(s, slot, 32, 1);
        put(s, slot, 40, 0);
        for offset in (96..640).step_by(8) {
            put(s, slot, offset, 0);
        }
    }
    for (offset, value) in [
        (0, 0),
        (BROKER_READY, 0),
        (56, request_recv),
        (64, owner_reply_send),
        (72, helper_reply_send),
        (80, broker_volume),
        (88, broker_volume_reply),
        (176, owner),
        (184, helper),
        (408, volume),
        (OWNER_WORD, DOMAIN_OWNER),
    ] {
        put(s, BROKER, offset, value);
    }
    if ASK {
        for (offset, value) in [
            (DIALOG_PID, dialog),
            (PROMPT_SEND, prompt_send),
            (DECISION_RECV, decision_recv),
        ] {
            put(s, BROKER, offset, value);
        }
        if ASK_TIMEOUT {
            put(s, BROKER, TEST_DEADLINE_WORD, TEST_DEADLINE);
        }
        // TEST dialog stub script: allow every prompt, or deny every prompt.
        // 0 is the silent stub of the timeout case.
        let verdict = if ASK_TIMEOUT {
            0
        } else if ASK_DENIED {
            2
        } else {
            1
        };
        for (offset, value) in [
            (0, DIALOG_ROLE),
            (56, prompt_recv),
            (64, decision_send),
            (176, broker),
            (VERDICT, verdict),
        ] {
            put(s, DIALOG, offset, value);
        }
        // The owner asks where the fixture grant words stood. N7 also asks
        // from the helper's different user session after the first GO.
        put(s, OWNER, ASK_FLAG, 1);
        put(s, HELPER, ASK_FLAG, 1);
    }
    if !DENIED && !ASK {
        // FIXTURE standing in for the trusted dialog: owner, object 1,
        // revision 1 (the seed's revision), READ only, until close; and the
        // same decision again, applied after the owner's close.
        for base in [96, 360] {
            for (index, value) in [1, owner, 1, 1, 1, 1].into_iter().enumerate() {
                put(s, BROKER, base + index as u64 * 8, value);
            }
        }
    }
    for (slot, role, reply, send) in [
        (OWNER, 1, owner_reply, request_send[0]),
        (HELPER, 2, helper_reply, request_send[1]),
    ] {
        put(s, slot, 0, role);
        put(s, slot, 56, reply);
        put(s, slot, 64, send);
        put(s, slot, 176, broker);
        // The value both clients put in the claimed actor field.
        put(s, slot, 184, owner);
    }
    for (offset, value) in [
        (32, 1),
        (48, block),
        (56, volume_ingress),
        (80, volume_other),
        (88, volume_reply_send),
        (72, volume_other_reply),
        (120, 1),
        (160, broker),
        (168, helper),
        (176, volume),
    ] {
        put(s, VOLUME, offset, value);
    }
    // After the 96..640 zeroing above, and strictly after the closure (B
    // condition 1): BROKER never holds both session rights at once.
    let observe = session::grant_observe(s, BROKER, OBSERVE_WORD)
        .unwrap_or_else(|_| fail(b"SESSION_OBSERVE"));
    if ASK {
        session::grant_observe(s, DIALOG, DIALOG_OBSERVE)
            .unwrap_or_else(|_| fail(b"SESSION_OBSERVE"));
    }
    let e = m4::engine();
    let record = |pid| {
        e.session_of(broker, observe, pid)
            .map(|r| (r.key, r.user, r.state, r.unlock_epoch, r.switch_epoch))
    };
    require(
        record(owner) == Ok((key_o, OWNER_USER, SESSION_ACTIVE, 0, 1))
            && record(helper)
                == if SAME_SESSION {
                    record(owner)
                } else {
                    Ok((key_h, HELPER_USER, SESSION_ACTIVE, 0, 0))
                }
            && record(volume) == Err(Error::Type)
            && (!ASK || record(dialog) == Err(Error::Type))
            // B condition 5: the planted value aliases no live helper slot,
            // which pins N2's code to BadHandle.
            && e.session_of(helper, observe, owner) == Err(Error::BadHandle)
            && holders_ok(&[broker, dialog][..PROCESSES - 3]),
        b"SESSION_BOOTSTRAP",
    );
    if OBSERVE_CASE {
        put(s, BROKER, PROBE_GATE, 1);
        put(s, HELPER, FORGED, observe);
        for index in 0..5 {
            put(s, HELPER, N2_OUT + index * 8, SENTINEL);
        }
    }
    #[cfg(feature = "test-task-grant-volume-ks")]
    ks::manifest(s, issue, [key_o, key_h]);
    #[cfg(not(feature = "test-task-grant-volume-ks"))]
    let live = &s.processes[..PROCESSES];
    #[cfg(feature = "test-task-grant-volume-ks")]
    let live = ks::LIVE.map(|slot| &s.processes[slot]);
    let releasable: usize = live
        .iter()
        .map(|p| {
            let paging = p.paging.as_ref().unwrap_or_else(|| fail(b"ADDRESS_SPACE"));
            p.count + p.kernel_frames.len() + paging.owned_table_count()
        })
        .sum();
    s.free_baseline = s
        .free_count()
        .checked_add(releasable)
        .unwrap_or_else(|| fail(b"FRAME_BASELINE"));
    *evidence() = Evidence {
        clients: [NONE; 2],
        baseline: None,
        kernel_tables: s.kernel.owned_table_count(),
        session: [observe, key_o, key_h],
        pids: [owner, helper],
    };
    serial::write(b"TASKGRANT:VOLUME_READ_ONLY:PASS\nTASKGRANT:NO_VOLUME_HANDLE:PASS\n");
    if OBSERVE_CASE {
        serial::write(b"TASKGRANT:SESSION_BOOTSTRAP:PASS\n");
    }
    serial::write(b"TASKGRANT:MANIFEST:PASS\n");
}

pub(super) fn observe_exit(s: &mut State, slot: usize, _counter: u64) {
    #[cfg(feature = "test-task-grant-volume-ks")]
    if slot == SERVICE {
        ks::issuer_exited(s);
    }
    let index = match slot {
        OWNER => 0,
        HELPER => 1,
        _ => {
            print_number(b"TASKGRANT:EXIT_SLOT:", slot as u64);
            print_number(b"TASKGRANT:EXIT_WORD40:", word(s, slot, 40));
            fail(b"UNEXPECTED_EXIT")
        }
    };
    require(!evidence().clients[index].exited, b"DUPLICATE_EXIT");
    if SAME_SESSION && slot == HELPER {
        same_session_exit(s);
    }
    let mut statuses = [0u64; 10];
    for (i, status) in statuses.iter_mut().enumerate() {
        *status = word(s, slot, 192 + i as u64 * 8);
    }
    evidence().clients[index] = ClientEvidence {
        exited: true,
        // Captured here: the slot's PID is cleared once exit cleanup runs.
        pid: s.processes[slot].pid,
        code: s.last_event.code,
        statuses,
        content: [word(s, slot, 320), word(s, slot, 328)],
        asks: [word(s, slot, ASK_STATUS), word(s, slot, ASK_STATUS + 8)],
        n2_out: [272, 280, 288, 296, 304].map(|offset| word(s, slot, offset)),
    };
    // A03-T2c-3: no lifecycle notice; the broker learns of the owner's end
    // only from its reply endpoint's revocation, which runs after this hook.
    require(
        slot != OWNER || word(s, BROKER, 152) == 0,
        b"RETIRED_BEFORE_END",
    );
}

/// N9 (B): the helper's exit, before its cleanup, leaves the shared session
/// Active. While the owner is still live it stays bound to `key_o` and the
/// broker has not yet retired its grant, so the helper's denials ran against a
/// target that a live owner grant covered.
fn same_session_exit(s: &State) {
    let [observe, key_o, _] = evidence().session;
    let e = m4::engine();
    let broker = s.processes[BROKER].pid;
    let active = |r: Result<capability_core::SessionRecord, Error>| {
        r.map(|r| (r.key, r.state)) == Ok((key_o, SESSION_ACTIVE))
    };
    let owner_live = !evidence().clients[0].exited;
    print_number(
        b"TASKGRANT:N9_OWNER_LIVE_AT_HELPER_EXIT:",
        owner_live as u64,
    );
    require(
        active(e.session_query(broker, observe, key_o))
            && active(e.session_of(broker, observe, s.processes[HELPER].pid))
            && (!owner_live
                || active(e.session_of(broker, observe, s.processes[OWNER].pid))
                    && word(s, BROKER, 152) == 0),
        b"N9_HELPER_EXIT",
    );
}

pub(super) fn observe_fault(_: &mut State, slot: usize, _: &[u64; 22], _: u64) {
    #[cfg(feature = "test-task-grant-volume-ks")]
    if slot == SERVICE {
        ks::issuer_ended();
    }
    print_number(b"TASKGRANT:FAULT_SLOT:", slot as u64);
    fail(b"PROCESS_FAULT")
}

fn entry(pid: u64, op: u64, object: u64, status: u64) -> u64 {
    (pid << 32) | (op << 24) | (object << 16) | status
}

/// Ask cases (dialog spec sections 5 and 8, D1/D2/D18 and N7 subset): the
/// owner's two asks surround one cross-user helper ask. The helper is denied
/// immediately without a prompt or volume call. The TEST dialog log and both
/// client status words are checked independently of the broker's ask log.
fn ask_evidence(s: &State, owner: ClientEvidence, helper: ClientEvidence) {
    // Explicit deny and timeout both start the cool-down: the second ask is
    // denied with zero prompts. Only the timeout's prompt log records no verdict.
    // N7a: with no recorded owner both owner asks are denied before any prompt.
    let (status, verdict, first, second) = if UNOWNED {
        (NO, 0, 0, 0)
    } else if ASK_TIMEOUT {
        (NO, 0, 1, 0)
    } else if ASK_DENIED {
        (NO, 2, 1, 0)
    } else {
        (OK, 1, 1, 1)
    };
    let asked = |prompted: u64| entry(owner.pid, OP_ASK, 1, status) | (prompted << 8);
    let prompt = if first == 1 {
        (owner.pid << 32) | (1 << 16) | (RIGHT_READ << 8) | verdict
    } else {
        0
    };
    // N9 ask (B n1): `covers` is keyed by the sender PID, so the helper's ask
    // in the owner's session is never answered from the owner's grant with
    // zero prompts. It is queued and prompted under its own PID; the stub grants.
    let helper_ask = if ASK_SAME {
        entry(helper.pid, OP_ASK, 1, OK) | (1 << 8)
    } else {
        entry(helper.pid, OP_ASK, 1, NO)
    };
    let helper_prompt = (helper.pid << 32) | (1 << 16) | (RIGHT_READ << 8) | verdict;
    let prompts = first + second + ASK_SAME as u64;
    let second_prompt = if second == 1 { prompt } else { 0 };
    let prompt_log: &[u64] = if ASK_SAME {
        &[prompt, helper_prompt, prompt]
    } else {
        &[prompt, second_prompt]
    };
    for (offset, value) in [
        (ASK_LOG, 3),
        (ASK_LOG + 8, asked(first)),
        (ASK_LOG + 16, helper_ask),
        (ASK_LOG + 24, asked(second)),
        (DIALOG_REFUSED, 0),
    ] {
        if word(s, BROKER, offset) != value {
            print_number(b"TASKGRANT:ASK_WORD:", offset);
            print_number(b"TASKGRANT:ASK_ACTUAL:", word(s, BROKER, offset));
            fail(b"ASK_LOG");
        }
    }
    require(
        word(s, DIALOG, PROMPTS) == prompts
            && (0..)
                .zip(prompt_log)
                .all(|(i, &v)| word(s, DIALOG, PROMPT_LOG + i * 8) == v)
            && word(s, DIALOG, SESSION_MISMATCH) == 0,
        b"ASK_DIALOG",
    );
    require(
        owner.asks == [status; 2] && helper.asks == [if ASK_SAME { OK } else { NO }, 0],
        b"ASK_STATUSES",
    );
    #[cfg(feature = "test-task-grant-volume-ask")]
    {
        // Four ordinary helper requests each query its binding; the cross-user
        // ask adds one. Counted in the kernel syscall path, not by ring 3.
        let helper_of = N7_HELPER_OF.load(Ordering::Relaxed);
        print_number(b"TASKGRANT:N7_HELPER_SESSION_OF:", helper_of);
        // N9 ask: `Dialog::tick`, the decision and the commit re-query the
        // helper's binding a tick-dependent number of times, counted apart.
        print_number(
            b"TASKGRANT:N7_HELPER_DIALOG_SESSION_OF:",
            N7_HELPER_DIALOG_OF.load(Ordering::Relaxed),
        );
        require(helper_of == 5, b"N7_SESSION_OF");
    }
}

pub(super) fn poll(s: &mut State) -> Option<*const u64> {
    m5::broker_tick(s);
    require(!s.unexpected && !s.fault, b"UNEXPECTED_EVENT");
    require(
        holders_ok(&observers(s)[..PROCESSES - 3]),
        b"SESSION_HOLDERS",
    );
    // Delta 1: the owner word stays the manifest owner for the whole run.
    require(word(s, BROKER, OWNER_WORD) == DOMAIN_OWNER, b"OWNER_WORD");
    if s.ticks >= TIMEOUT_TICKS {
        #[cfg(not(feature = "test-task-grant-volume-ks"))]
        let live = 0..PROCESSES;
        #[cfg(feature = "test-task-grant-volume-ks")]
        let live = ks::LIVE.into_iter();
        for slot in live {
            print_number(b"TASKGRANT:TIMEOUT_WORD40:", word(s, slot, 40));
        }
        print_number(b"TASKGRANT:TIMEOUT_VOLUME192:", word(s, VOLUME, 192));
        fail(b"TIMEOUT");
    }
    require(word(s, VOLUME, 192) != 9, b"VOLUME_STARTUP");
    let done = word(s, BROKER, 40);
    if done > 1 {
        print_number(b"TASKGRANT:BROKER_ERROR:", done);
        fail(b"BROKER_ERROR");
    }
    // N3 (B condition 6): the probe reported its refused send. While it
    // waits, the kernel checks that nothing reached the owner and that the
    // broker's own handle still resolves, then acknowledges.
    if OBSERVE_CASE
        && word(s, BROKER, N3_CODE) != 0
        && word(s, BROKER, PROBE_GATE) == 1
        && helper_probed()
    {
        let e = m4::engine();
        let broker = s.processes[BROKER].pid;
        require(
            word(s, BROKER, N3_CODE) == Error::Invalid.code() as u64
                && e.process_usage(s.processes[OWNER].pid)
                    .map(|usage| (usage.handles, usage.queued_messages))
                    == Ok((2, 0))
                // An unbound target answers Type only through a valid handle.
                && e.session_of(broker, evidence().session[0], broker) == Err(Error::Type),
            b"SESSION_N3",
        );
        put(s, BROKER, PROBE_GATE, 2);
    }
    // The broker STATs first and serves no request before this snapshot.
    if word(s, BROKER, BROKER_READY) == 1 && evidence().baseline.is_none() {
        require(word(s, VOLUME, 192) == 1, b"VOLUME_NOT_SERVING");
        let (published, _, _) = m5::broker_summary();
        evidence().baseline = Some((word(s, VOLUME, 344), word(s, VOLUME, 352), published[0]));
        put(s, BROKER, KERNEL_ACK, 1);
    }
    #[cfg(feature = "test-task-grant-volume-ks")]
    return ks::poll(s, done);
    #[cfg_attr(feature = "test-task-grant-volume-ks", allow(unreachable_code))]
    let [owner_evidence, helper_evidence] = evidence().clients;
    if !owner_evidence.exited || !helper_evidence.exited || done != 1 {
        return None;
    }
    let Some((read_sectors, rejected, startup_reads)) = evidence().baseline else {
        fail(b"NO_BASELINE");
    };
    if ASK {
        ask_evidence(s, owner_evidence, helper_evidence);
    } else {
        // Condition (b): no ask was logged in the cases without a dialog.
        require(word(s, BROKER, ASK_LOG) == 0, b"ASK_LOG");
    }
    require(
        owner_evidence.code == 0 && helper_evidence.code == 0,
        b"CLIENT_EXIT_CODE",
    );

    let owner = owner_evidence.pid;
    let helper = helper_evidence.pid;
    // The dialog's deny leaves the owner exactly where no fixture grant does.
    let denied = DENIED || ASK_DENIED || ASK_TIMEOUT || UNOWNED;
    let granted = if denied { NO } else { OK };
    // N9 ask: the helper's own prompted grant serves its READ and CLOSE.
    let helper_own = if ASK_SAME { OK } else { NO };
    // The broker's own decision log, in serving order (see task_grant.rs).
    let expected = [
        entry(owner, OP_READ, 1, granted),
        entry(owner, OP_WRITE, 1, NO),
        entry(owner, OP_READ, 2, NO),
        entry(helper, OP_READ, 1, helper_own),
        entry(helper, OP_CLOSE, 1, helper_own),
        entry(owner, OP_READ, 1, granted),
        entry(owner, OP_CLOSE, 1, granted),
        entry(owner, OP_READ, 1, NO),
        entry(owner, OP_READ, 1, granted),
        entry(helper, OP_RETIRE, 1, NO),
        entry(owner, OP_READ, 1, granted),
        entry(helper, OP_READ, 1, NO),
    ];
    let mut calls = 0u64;
    for (index, value) in expected.into_iter().enumerate() {
        let actual = word(s, BROKER, 256 + index as u64 * 8);
        if actual != value {
            print_number(b"TASKGRANT:LOG_INDEX:", index as u64);
            print_number(b"TASKGRANT:LOG_ACTUAL:", actual);
            print_number(b"TASKGRANT:LOG_EXPECTED:", value);
            fail(b"BROKER_LOG");
        }
        // Volume calls caused by this decision: some only for an authorised
        // READ, none for any denial, CLOSE or WRITE.
        let caused = word(s, BROKER, VOLUME_LOG + index as u64 * 8);
        let read = (value >> 24) & 0xff == OP_READ && value & 0xffff == OK;
        if (caused != 0) != read {
            print_number(b"TASKGRANT:VOLUME_LOG_INDEX:", index as u64);
            print_number(b"TASKGRANT:VOLUME_LOG_CALLS:", caused);
            fail(b"VOLUME_REQUESTS");
        }
        calls += caused;
    }
    require(
        word(s, BROKER, 424) == STARTUP_CALLS
            && word(s, BROKER, 432) == STARTUP_CALLS + calls
            && (calls == 0) == denied,
        b"VOLUME_CALLS",
    );
    let (read_ok, denials, close_ok, fixtures, held) = if denied {
        (0, 12, 0, 0, 0)
    } else if ASK_SAME {
        (5, 5, 2, 2, 1)
    } else {
        (4, 7, 1, 2, 1)
    };
    // In ask mode no fixture word exists: the grants came from the dialog.
    let fixtures = if ASK { 0 } else { fixtures };
    require(
        word(s, BROKER, 192) == read_ok
            && word(s, BROKER, 200) == denials
            && word(s, BROKER, 208) == close_ok
            && word(s, BROKER, 216) == 4
            && word(s, BROKER, 224) == 0
            && word(s, BROKER, 144) == fixtures,
        b"BROKER_COUNTERS",
    );
    require(word(s, BROKER, 160) == held, b"FORGED_RETIRE");
    require(
        word(s, BROKER, 152) == 1
            && word(s, BROKER, 232) == held
            && word(s, BROKER, 240) == held
            && word(s, BROKER, 248) == 0
            // The owner's reply endpoint reported Revoked after its exit.
            && word(s, BROKER, 448) == -10i64 as u64
            && word(s, BROKER, 456) == owner
            && word(s, BROKER, 440) == 0
            // At least one probe saw the live helper, so the live branch ran.
            && word(s, BROKER, 464) != 0,
        b"EXIT_RETIREMENT",
    );
    require(
        owner_evidence.statuses
            == [
                granted, NO, NO, RESUME, granted, granted, NO, granted, RESUME, granted,
            ]
            && helper_evidence.statuses == [GO, helper_own, helper_own, GO, NO, GO, NO, 0, 0, 0],
        b"CLIENT_STATUSES",
    );
    let content = if denied { [0, 0] } else { content_words() };
    require(
        owner_evidence.content == content
            && helper_evidence.content == if ASK_SAME { content } else { [0, 0] },
        b"CONTENT",
    );
    #[cfg(feature = "test-task-grant-volume-session-observe")]
    probe_evidence(s, owner, helper, helper_evidence.n2_out);
    // A refused N2 writes nothing; outside the K case nothing is planted.
    require(
        owner_evidence.n2_out == [0; 5]
            && helper_evidence.n2_out == [if OBSERVE_CASE { SENTINEL } else { 0 }; 5],
        b"SESSION_N2",
    );

    // Volume-side evidence beyond the broker's own claims: the volume's
    // counters (ring 3) and the kernel block broker's own read count.
    let sectors = word(s, VOLUME, 344);
    print_number(b"TASKGRANT:VOLUME_STARTUP_READ_SECTORS:", read_sectors);
    print_number(b"TASKGRANT:VOLUME_READ_SECTORS:", sectors);
    print_number(b"TASKGRANT:VOLUME_CALLS:", word(s, BROKER, 432));
    print_number(b"TASKGRANT:VOLUME_REJECTED:", word(s, VOLUME, 352));
    // Printed before any verdict so a failing run still shows the kernel count.
    let (published, completed, block_idle) = m5::broker_summary();
    print_number(b"TASKGRANT:STARTUP_DISK_READS:", startup_reads);
    print_number(b"TASKGRANT:DISK_READS:", published[0]);
    require(
        word(s, VOLUME, 192) == 1
            && word(s, VOLUME, 376) == 0
            && word(s, VOLUME, 352) == rejected
            && word(s, VOLUME, 304) == 0
            && word(s, VOLUME, 328) == 0
            && word(s, VOLUME, 336) == 0
            && if denied {
                sectors == read_sectors
            } else {
                sectors > read_sectors
            },
        b"VOLUME_STATE",
    );
    require(
        block_idle && published == completed && startup_reads > 0 && published[1..] == [0, 0],
        b"BLOCK_READ_ONLY",
    );
    // Kernel-counted: no disk read at all after startup without a grant.
    require(
        if denied {
            published[0] == startup_reads
        } else {
            published[0] > startup_reads
        },
        b"DISK_READS_AFTER_STARTUP",
    );

    if denied {
        serial::write(b"TASKGRANT:DENIED:PASS\nTASKGRANT:HELPER_DENIED:PASS\n");
    } else if ASK_SAME {
        // N9 ask: the helper reads on its own prompted grant, so the
        // forged-actor and helper-denied claims are not made here.
        serial::write(
            b"TASKGRANT:VOLUME_READ_OK:PASS\nTASKGRANT:OWNER_READ:PASS\n\
TASKGRANT:OWNER_LIMITS:PASS\nTASKGRANT:UNKNOWN_OBJECT_DENIED:PASS\n\
TASKGRANT:CLOSE_REVOKES:PASS\nTASKGRANT:FORGED_RETIRE_DENIED:PASS\n\
TASKGRANT:EXIT_RETIRES:PASS\n",
        );
    } else {
        serial::write(
            b"TASKGRANT:VOLUME_READ_OK:PASS\nTASKGRANT:OWNER_READ:PASS\n\
TASKGRANT:OWNER_LIMITS:PASS\nTASKGRANT:UNKNOWN_OBJECT_DENIED:PASS\n\
TASKGRANT:FORGED_ACTOR_DENIED:PASS\nTASKGRANT:HELPER_DENIED:PASS\n\
TASKGRANT:CLOSE_REVOKES:PASS\nTASKGRANT:FORGED_RETIRE_DENIED:PASS\n\
TASKGRANT:EXIT_RETIRES:PASS\n",
        );
    }
    if ASK {
        serial::write(b"TASKGRANT:ASK_ROUTE:PASS\n");
    }
    if ASK && !ASK_SAME {
        serial::write(b"TASKGRANT:N7_OTHER_USER_ASK:PASS\n");
    }
    if UNOWNED {
        // Both routes denied (ask above, READ in the log) with zero prompts.
        serial::write(b"TASKGRANT:N7A_UNOWNED_DENIED:PASS\n");
    }
    if ASK_SAME {
        // B n1: the helper's ask was prompted under its own PID, not covered.
        serial::write(b"TASKGRANT:N9_ASK_HELPER_PROMPTED:PASS\n");
    } else if SAME_SESSION {
        // The unchanged log above: same session and user, other PID, denied.
        serial::write(b"TASKGRANT:N9_SAME_SESSION_HELPER_DENIED:PASS\n");
    }
    if ASK_TIMEOUT {
        // Labelled TEST value, not the product deadline (spec section 6).
        print_number(b"TASKGRANT:ASK_TEST_DEADLINE_TICKS:", TEST_DEADLINE);
    }
    serial::write(b"TASKGRANT:DENIED_NO_VOLUME_REQUEST:PASS\n");

    for &slot in [BROKER, VOLUME, DIALOG].iter().take(PROCESSES - 2) {
        s.processes[slot].status = Status::Dying;
        s.cleanup(slot);
    }
    let stats = m4::engine().stats();
    require(
        stats.processes == 0
            && stats.handles == 0
            && stats.nodes == 0
            && stats.endpoints == 0
            && stats.queued_messages == 0
            && stats.block_objects == 0
            && m4::engine().check_invariants()
            && m4::engine().session_orphans(&mut [0; MAX_PROCESSES]) == 0
            && m4::engine().live_sessions() == 0
            && holders_ok(&[]),
        b"ENGINE_CLEANUP",
    );
    if OBSERVE_CASE {
        serial::write(b"TASKGRANT:SESSION_ISSUE_ABSENT:PASS\n");
    }
    let grown = s
        .kernel
        .owned_table_count()
        .checked_sub(evidence().kernel_tables)
        .unwrap_or_else(|| fail(b"KERNEL_TABLES"));
    require(
        s.free_count().checked_add(grown) == Some(s.free_baseline),
        b"FRAME_CLEANUP",
    );
    serial::write(b"TASKGRANT:CLEANUP:PASS\n");
    serial::write(if ASK_SAME {
        b"TASKGRANT:CASE:VOLUME_ASK_HELPER_SAME_SESSION:PASS\n"
    } else if UNOWNED {
        b"TASKGRANT:CASE:VOLUME_ASK_UNOWNED:PASS\n"
    } else if ASK_TIMEOUT {
        b"TASKGRANT:CASE:VOLUME_ASK_TIMEOUT:PASS\n"
    } else if ASK_DENIED {
        b"TASKGRANT:CASE:VOLUME_ASK_DENIED:PASS\n"
    } else if ASK {
        b"TASKGRANT:CASE:VOLUME_ASK:PASS\n"
    } else if DENIED {
        b"TASKGRANT:CASE:VOLUME_DENIED:PASS\n"
    } else if SAME_SESSION {
        b"TASKGRANT:CASE:VOLUME_HELPER_SAME_SESSION:PASS\n"
    } else if OBSERVE_CASE {
        b"TASKGRANT:CASE:VOLUME_SESSION_OBSERVE:PASS\n"
    } else {
        b"TASKGRANT:CASE:VOLUME:PASS\n"
    });
    serial::write(b"TASKGRANT:PASS\nM1:PASS\n");
    serial::exit(0x10)
}

/// K delta-2 note (#536): gate 2 opens only after the helper's N2 is in the
/// log, so later serve calls can never push it past the log's capacity.
#[cfg(feature = "test-task-grant-volume-session-observe")]
fn helper_probed() -> bool {
    session::probe_log::of(HELPER).1 == 1
}
#[cfg(not(feature = "test-task-grant-volume-session-observe"))]
fn helper_probed() -> bool {
    false
}

/// Dispatch-time classifier for `probe_log` (K, #536 issuecomment-7384209504):
/// a broker call after the probe gate whose full answer is the owner's or the
/// helper's expected record, by PID (`SESSION_OF`) or by key (`SESSION_QUERY`).
/// Any other call, a foreign target or a different answer is not counted.
#[cfg(feature = "test-task-grant-volume-session-observe")]
pub(super) fn serve_call(
    s: &State,
    slot: usize,
    number: u64,
    args: [u64; 2],
    rax: i64,
    record: [u64; 5],
) -> bool {
    let [observe, key_o, key_h] = evidence().session;
    let [owner, helper] = evidence().pids;
    let active = u64::from(SESSION_ACTIVE);
    let owner_record = [key_o, OWNER_USER, active, 0, 1];
    let helper_record = [key_h, HELPER_USER, active, 0, 0];
    let expected = match (number, args[1]) {
        (session::SESSION_OF, pid) if pid == owner => owner_record,
        (session::SESSION_OF, pid) if pid == helper => helper_record,
        (session::SESSION_QUERY, key) if key == key_o => owner_record,
        (session::SESSION_QUERY, key) if key == key_h => helper_record,
        _ => return false,
    };
    slot == BROKER
        && word(s, BROKER, PROBE_GATE) == 2
        && args[0] == observe
        && rax == 0
        && record == expected
}

/// Spec §3: the probes' session calls exactly as the kernel answered them, per
/// slot and in order (P1-P5 in the broker, N2 in the helper), and the N3
/// acknowledgement. Nothing here trusts a value ring 3 reported about itself.
#[cfg(feature = "test-task-grant-volume-session-observe")]
fn probe_evidence(s: &State, owner: u64, helper: u64, n2_out: [u64; 5]) {
    use session::probe_log::{of, Call};
    let [observe, key_o, key_h] = evidence().session;
    let volume = s.processes[VOLUME].pid;
    let active = u64::from(SESSION_ACTIVE);
    let owner_record = [key_o, OWNER_USER, active, 0, 1];
    let helper_record = [key_h, HELPER_USER, active, 0, 0];
    let call = |slot, number, args, result: Result<[u64; 5], Error>| Call {
        slot,
        number,
        args,
        rax: result.map_or_else(Error::code, |_| 0),
        record: result.unwrap_or([0; 5]),
    };
    let broker_calls = [
        call(
            BROKER,
            session::SESSION_OF,
            [observe, owner],
            Ok(owner_record),
        ),
        call(
            BROKER,
            session::SESSION_OF,
            [observe, helper],
            Ok(helper_record),
        ),
        call(
            BROKER,
            session::SESSION_QUERY,
            [observe, key_h],
            Ok(helper_record),
        ),
        call(
            BROKER,
            session::SESSION_OF,
            [observe, volume],
            Err(Error::Type),
        ),
        call(BROKER, session::SESSION_OPEN, [0, 0], Err(Error::NoSys)),
    ];
    let n2 = call(
        HELPER,
        session::SESSION_OF,
        [observe, owner],
        Err(Error::BadHandle),
    );
    let (broker_log, broker_count, total) = of(BROKER);
    let (helper_log, helper_count, _) = of(HELPER);
    // K's delta-2 conditions: P1-P5 are the first five broker entries, and
    // every later call is a counted `serve` call (see `serve_call`).
    let serve_ok = session::probe_log::serve_ok();
    print_number(b"TASKGRANT:SESSION_SERVE_CALLS:", serve_ok as u64);
    require(
        broker_count >= 5
            && broker_log[..5] == broker_calls
            && serve_ok >= 1
            && serve_ok.checked_add(6) == Some(total),
        b"SESSION_OF",
    );
    require(
        helper_count == 1 && helper_log[0] == n2 && n2_out == [SENTINEL; 5],
        b"SESSION_N2",
    );
    require(
        word(s, BROKER, PROBE_GATE) == 2
            && word(s, BROKER, N3_CODE) == Error::Invalid.code() as u64,
        b"SESSION_N3",
    );
    serial::write(
        b"TASKGRANT:SESSION_OF:PASS\nTASKGRANT:SESSION_N2:PASS\nTASKGRANT:SESSION_N3:PASS\n",
    );
}

/// A03 KS session-end cases (#536; A's mapping c7389340632, K's pins
/// c7389702357, B I1-I8 c7390334175 with I1a-I1d/I4a-I4c c7390645991).
/// The TEST service in slot 5 is the single `SESSION_ISSUE` holder; the
/// kernel cues each of its steps from a broker step flag, counts every
/// session call per slot and judges the case from its own state.
#[cfg(feature = "test-task-grant-volume-ks")]
pub(super) mod ks {
    use super::*;
    use capability_core::{Engine, DERIVE, REVOKE, SESSION_LOCKED, TRANSFER};

    /// A condition 1 (c7389876760): the exact live slots; slot 4 stays dead.
    pub(in super::super) const LIVE: [usize; 5] = [BROKER, OWNER, VOLUME, HELPER, SERVICE];
    const CASE_N5B: u64 = 0x5b;
    const CASE_N15: u64 = 0x15;
    const CASE_I5: u64 = 0x1f;
    const CASE: u64 = if cfg!(feature = "test-task-grant-volume-ks-i5") {
        CASE_I5
    } else if cfg!(feature = "test-task-grant-volume-ks1-n15") {
        CASE_N15
    } else if cfg!(feature = "test-task-grant-volume-ks1-n5b") {
        CASE_N5B
    } else if cfg!(feature = "test-task-grant-volume-ks5") {
        5
    } else if cfg!(feature = "test-task-grant-volume-ks4") {
        4
    } else if cfg!(feature = "test-task-grant-volume-ks3") {
        3
    } else {
        1
    };
    /// Broker words (K c7389702357 item 7): case selector, step flag, grants
    /// retired at use, by the sweep and by `retire_process`, and the live
    /// grants after probe gates 1 and 2. Gate word 16 stays 0.
    const B_CASE: u64 = 720;
    const B_STEP: u64 = 728;
    const B_AT_USE: u64 = 736;
    const B_SWEPT: u64 = 744;
    const B_GONE: u64 = 752;
    const B_LIVE: u64 = 760;
    /// KS5: the claimed actor from the helper's actual received request.
    const B_CLAIM: u64 = 776;
    /// N5B: the broker cannot dequeue the second owner request until this opens.
    const B_GATE: u64 = 784;
    /// Owner and helper word: the KS case their scripts follow.
    const C_CASE: u64 = 88;
    /// KS3/KS4 owner word (zeroed at start): the kernel's cue for its next READ.
    const O_CUE: u64 = 96;
    /// N5B: the owner's second capless READ send completed before retirement.
    const O_QUEUED: u64 = 584;
    /// Service words (client ELF, role 4): 56 its `SESSION_ISSUE` handle,
    /// 64/72 the owner's and helper's keys, 104/112 the manifest users (I6),
    /// 80 the kernel's cue, 88 the last step done, 96 that step's kernel
    /// code (two's complement, 0 for success), 120 its value and 128 the KS
    /// case its cues belong to.
    const SERVICE_ROLE: u64 = 4;
    const S_CUE: u64 = 80;
    const S_DONE: u64 = 88;
    const S_CODE: u64 = 96;
    const S_VALUE: u64 = 120;
    const S_CASE: u64 = 128;
    /// I5 TEST service reports it reached the live issuer script before cue.
    const S_I5_READY: u64 = 152;
    /// I5 fault mutant: 1 makes the cued service raise #UD instead of exiting.
    /// The cue and every exit-witness precondition stay identical.
    const S_I5_FAULT: u64 = 160;
    /// Broker word: fixture decisions applied (the KS setup grant).
    const B_FIXTURE: u64 = 144;
    const SESSION_CALLS: [u64; 3] = [
        session::SESSION_OPEN,
        session::SESSION_SET_STATE,
        session::SESSION_RETIRE,
    ];

    /// The PID boot placed in the service slot; 0 before the manifest and
    /// after the kernel's own end-of-case cleanup.
    static mut ISSUER: u64 = 0;
    /// Per slot and call `0xD0..=0xD4`: dispatched calls and `NoSys` answers.
    static mut CALLS: [[u32; 5]; MAX] = [[0; 5]; MAX];
    static mut NOSYS: [[u32; 5]; MAX] = [[0; 5]; MAX];
    /// B I1c: the kernel-injected volume-slot negatives, kept apart.
    static mut INJECTED: [[u32; 5]; 2] = [[0; 5]; 2];
    static mut INJECTING: bool = false;
    /// The owner's received status and content, read before its reaping.
    static mut OWNER_SEEN: [u64; 3] = [0; 3];

    // SAFETY (all statics above): single CPU with IF=0 in the kernel; they are
    // written only on the serialised syscall, manifest and poll paths, which
    // never run concurrently, and every access is a plain copy.
    pub(in super::super) fn issuer() -> u64 {
        // SAFETY: See above.
        unsafe { ptr::addr_of!(ISSUER).read() }
    }
    pub(super) fn set_issuer(pid: u64) {
        // SAFETY: See above.
        unsafe { ptr::addr_of_mut!(ISSUER).write(pid) }
    }

    /// B I1: `0xD2`-`0xD4` pass the slot gate only for the live process that
    /// boot placed in the service slot, identified by its never-reused PID.
    pub(in super::super) fn issuer_slot(state: &State, slot: usize) -> bool {
        let issuer = issuer();
        slot == SERVICE
            && issuer != 0
            && state.processes[SERVICE].pid == issuer
            && state.processes[SERVICE].status != Status::Dead
    }

    pub(in super::super) fn count(slot: usize, number: u64, rax: i64) {
        let Some(call) = number.checked_sub(0xd0).filter(|call| *call < 5) else {
            return;
        };
        let call = call as usize;
        let nosys = u32::from(rax == Error::NoSys.code());
        // SAFETY: See above.
        unsafe {
            if ptr::addr_of!(INJECTING).read() {
                let injected = &mut *ptr::addr_of_mut!(INJECTED);
                injected[0][call] += 1;
                injected[1][call] += nosys;
            } else if slot < MAX {
                (*ptr::addr_of_mut!(CALLS))[slot][call] += 1;
                (*ptr::addr_of_mut!(NOSYS))[slot][call] += nosys;
            }
        }
    }

    fn holds(e: &Engine, right: u64, pid: u64) -> bool {
        let mut pids = [0u64; MAX_PROCESSES];
        let (holders, _) = e.right_holders(right, &mut pids);
        pids[..holders].contains(&pid)
    }

    /// B I2 at every `holders_ok`: exactly one `SESSION_ISSUE` node, held by
    /// the issuer, without TRANSFER or DERIVE; none once the issuer is gone.
    pub(super) fn issue_ok(e: &Engine, issue: (usize, usize), first: u64) -> bool {
        let issuer = issuer();
        if issuer == 0 {
            return issue == (0, 0);
        }
        issue == (1, 1)
            && first == issuer
            && !holds(e, DERIVE, issuer)
            && !holds(e, TRANSFER, issuer)
    }

    /// B I5: only the armed, ready issuer's zero-code exit gets an exit
    /// witness. Faults and other exits retain the same terminal failure.
    pub(super) fn issuer_exited(_s: &State) -> ! {
        #[cfg(feature = "test-task-grant-volume-ks-i5")]
        if word(_s, SERVICE, S_I5_READY) == 1
            && word(_s, SERVICE, S_CUE) == 1
            && _s.last_event.pid == _s.processes[SERVICE].pid
            && _s.last_event.vector == 128
            && _s.last_event.code == 0
        {
            serial::write(b"TASKGRANT:KS_I5_ISSUER_EXIT:OBSERVED\n");
        }
        issuer_ended()
    }

    /// B I5: an issuer exit or fault before the case ends is terminal (raw 35).
    pub(super) fn issuer_ended() -> ! {
        set_issuer(0);
        fail(b"KS_ISSUER_ENDED")
    }

    pub(super) fn manifest(s: &mut State, issue: u64, keys: [u64; 2]) {
        let e = m4::engine();
        let service = issuer();
        let broker = s.processes[BROKER].pid;
        // B I2, per bit on the service's single handle (#840 D2 pattern).
        require(
            e.process_usage(service).map(|usage| usage.handles) == Ok(1)
                && holds(e, SESSION_ISSUE, service)
                && [
                    DERIVE,
                    TRANSFER,
                    REVOKE,
                    SEND,
                    RECV,
                    SESSION_OBSERVE,
                    BLOCK_READ,
                ]
                .into_iter()
                .all(|right| !holds(e, right, service))
                && !holds(e, SESSION_ISSUE, broker),
            b"KS_ISSUER_MASK",
        );
        for (offset, value) in [
            (0, SERVICE_ROLE),
            (56, issue),
            (64, keys[0]),
            (72, keys[1]),
            (104, OWNER_USER),
            (112, HELPER_USER),
            (S_CASE, CASE),
        ] {
            put(s, SERVICE, offset, value);
        }
        if CASE == CASE_I5 {
            put(s, SERVICE, S_I5_READY, 0);
            put(
                s,
                SERVICE,
                S_I5_FAULT,
                u64::from(cfg!(feature = "test-task-grant-volume-ks-i5-fault")),
            );
        }
        put(s, BROKER, B_CASE, CASE);
        for slot in [OWNER, HELPER] {
            put(s, slot, C_CASE, CASE);
        }
        if CASE == 5 {
            // A session key is an identifier, not authority. The helper uses
            // it only to probe D1 with absent and wrong-type observe handles.
            put(s, HELPER, 104, keys[1]);
        }
        // B I1a-I1c: the unchanged volume ELF cannot call 0xD2-0xD4 itself.
        // Capture its never-reused PID from the trusted boot roster, then
        // resolve the live volume role again before each kernel injection.
        // The real trap and this injector both enter session::syscall.
        #[cfg(not(feature = "test-task-grant-volume-ks-i1a-forged"))]
        let boot_volume_pid = s.processes[VOLUME].pid;
        // I1a mutant: forge the captured identity to the live issuer's PID,
        // the one process whose 0xD2-0xD4 calls pass the slot gate. The
        // recheck below must fail closed before any injected call.
        #[cfg(feature = "test-task-grant-volume-ks-i1a-forged")]
        let boot_volume_pid = s.processes[SERVICE].pid;
        require(boot_volume_pid != 0, b"KS_INJECTED_IDENTITY");
        // SAFETY: See above.
        unsafe { ptr::addr_of_mut!(INJECTING).write(true) };
        for number in SESSION_CALLS {
            let slot = s.processes[..s.amount]
                .iter()
                .position(|process| process.pid == boot_volume_pid)
                .unwrap_or_else(|| fail(b"KS_INJECTED_IDENTITY"));
            require(
                slot == VOLUME
                    && s.processes[slot].status == Status::Ready
                    && ptr::eq(process_elf(slot), VOLUME_SERVICE_ELF),
                b"KS_INJECTED_IDENTITY",
            );
            let (rax, _) = session::syscall(s, slot, number, [0; 6]);
            require(rax == Error::NoSys.code(), b"KS_INJECTED_NEGATIVE");
        }
        // SAFETY: See above.
        unsafe { ptr::addr_of_mut!(INJECTING).write(false) };
        serial::write(b"TASKGRANT:KS_INJECTED_IDENTITY:PASS\n");
    }

    pub(super) fn poll(s: &mut State, done: u64) -> Option<*const u64> {
        if CASE == CASE_I5 {
            return issuer_exit_mutant(s, done);
        }
        if CASE == CASE_N15 {
            return empty_retire(s, done);
        }
        if CASE == CASE_N5B {
            return queued_denial(s, done);
        }
        if CASE == 5 {
            return forged_identity(s, done);
        }
        if CASE == 4 {
            return switch_sessions(s, done);
        }
        if CASE == 3 {
            return lock_unlock(s, done);
        }
        // KS1 (b), client-gone first (K c7389702357 item 1): once the broker
        // has swept after (a) and the owner holds its reply, cue the service's
        // `session_retire(K1)`. The broker gets no message for (b).
        if word(s, BROKER, B_STEP) == 1 && word(s, SERVICE, S_CUE) == 0 && word(s, OWNER, 192) != 0
        {
            // SAFETY: See above.
            unsafe {
                ptr::addr_of_mut!(OWNER_SEEN).write([
                    word(s, OWNER, 192),
                    word(s, OWNER, 320),
                    word(s, OWNER, 328),
                ])
            };
            put(s, SERVICE, S_CUE, 1);
        }
        let helper = evidence().clients[1];
        if done != 1 || !helper.exited || word(s, SERVICE, S_DONE) != 1 {
            return None;
        }
        verdict(s, helper)
    }

    /// I5 negative fixture: confirm the live boot-placed sole issuer before
    /// allowing its ring-3 exit. The ordinary verdict and teardown stay out
    /// of this path; observe_exit must terminate with KS_ISSUER_ENDED.
    fn issuer_exit_mutant(s: &mut State, done: u64) -> Option<*const u64> {
        if word(s, SERVICE, S_I5_READY) == 0 || word(s, SERVICE, S_CUE) == 1 {
            return None;
        }
        let e = m4::engine();
        let issuer = issuer();
        let mut pids = [0; MAX_PROCESSES];
        let issue = e.right_holders(SESSION_ISSUE, &mut pids);
        require(
            done == 0
                && word(s, SERVICE, S_I5_READY) == 1
                && word(s, SERVICE, S_CUE) == 0
                && word(s, SERVICE, S_DONE) == 0
                && issuer_slot(s, SERVICE)
                && s.processes[SERVICE].status != Status::Dying
                && e.process_usage(issuer).map(|usage| usage.handles) == Ok(1)
                && issue == (1, 1)
                && pids[0] == issuer
                && session::retire_kills() == 0,
            b"KS_I5_READY",
        );
        serial::write(b"TASKGRANT:KS_I5_ISSUER_READY:PASS\n");
        put(s, SERVICE, S_CUE, 1);
        None
    }

    /// N15: the owner exits normally after its first READ, leaving K1 Active
    /// with no bound process. Only then may the service retire and reopen it.
    fn empty_retire(s: &mut State, done: u64) -> Option<*const u64> {
        let [observe, key_o, _] = evidence().session;
        let owner = evidence().pids[0];
        let broker = s.processes[BROKER].pid;
        if word(s, BROKER, B_STEP) == 1
            && word(s, BROKER, B_GONE) == 1
            && word(s, BROKER, B_LIVE + 8) == 0
            && word(s, SERVICE, S_CUE) == 0
        {
            let exited = evidence().clients[0];
            require(
                exited.exited
                    && exited.pid == owner
                    && exited.code == 0
                    && exited.statuses[0] == OK
                    && s.processes[OWNER].status == Status::Dead
                    && m4::engine().session_of(broker, observe, owner).err() == Some(Error::Closed)
                    && m4::engine()
                        .session_query(broker, observe, key_o)
                        .map(|r| r.state)
                        == Ok(SESSION_ACTIVE)
                    && m4::engine().queued_from(owner) == 0
                    && session::retire_kills() == 0,
                b"N15_EMPTY_PRECONDITION",
            );
            put(s, SERVICE, S_CUE, 1);
        }
        let helper = evidence().clients[1];
        if done != 1 || !helper.exited || word(s, SERVICE, S_DONE) != 1 {
            return None;
        }
        verdict(s, helper)
    }

    /// N5B: prove the second owner READ is queued before retirement, and is
    /// still queued after the service's synchronous reap. The broker's gate
    /// stays shut until both facts and the grant retirement have been pinned.
    fn queued_denial(s: &mut State, done: u64) -> Option<*const u64> {
        let [observe, key_o, _] = evidence().session;
        let owner = evidence().pids[0];
        if word(s, BROKER, B_STEP) == 1
            && word(s, SERVICE, S_CUE) == 0
            && word(s, OWNER, O_QUEUED) == 1
        {
            require(
                s.processes[OWNER].status != Status::Dead
                    && word(s, OWNER, 192) == OK
                    && m4::engine().queued_from(owner) == 1
                    && word(s, BROKER, B_GATE) == 0,
                b"N5B_QUEUED_BEFORE",
            );
            // SAFETY: See the KS-only single-CPU evidence state above.
            unsafe {
                ptr::addr_of_mut!(OWNER_SEEN).write([
                    word(s, OWNER, 192),
                    word(s, OWNER, 320),
                    word(s, OWNER, 328),
                ])
            };
            put(s, SERVICE, S_CUE, 1);
        }
        if word(s, SERVICE, S_DONE) == 1
            && word(s, BROKER, B_GONE) == 1
            && word(s, BROKER, B_LIVE + 8) == 0
            && word(s, BROKER, B_GATE) == 0
        {
            require(
                [S_CODE, S_VALUE].map(|offset| word(s, SERVICE, offset)) == [0, 1]
                    && session::retire_kills() == 1
                    && s.processes[OWNER].status == Status::Dead
                    && m4::engine()
                        .session_query(s.processes[BROKER].pid, observe, key_o)
                        .err()
                        == Some(Error::Revoked)
                    && m4::engine().queued_from(owner) == 1
                    && word(s, BROKER, B_GONE) == 1
                    && word(s, BROKER, B_LIVE + 8) == 0
                    && word(s, BROKER, B_STEP) == 1,
                b"N5B_QUEUED_AFTER",
            );
            put(s, BROKER, B_GATE, 1);
        }
        let helper = evidence().clients[1];
        if done != 1 || !helper.exited || word(s, BROKER, B_STEP) != 2 {
            return None;
        }
        verdict(s, helper)
    }

    /// KS5 has no issuer transition: wait for the broker's completed helper
    /// request and the still-live helper's acknowledgement. Its startup page
    /// must remain mapped until the kernel has read the syscall evidence.
    fn forged_identity(s: &mut State, done: u64) -> Option<*const u64> {
        if done != 1 || word(s, BROKER, B_FIXTURE) != 1 || word(s, BROKER, B_STEP) != 1 {
            return None;
        }
        require(
            s.processes[HELPER].status != Status::Dead,
            b"KS5_HELPER_EXIT",
        );
        if word(s, HELPER, 576) != 1 {
            return None;
        }
        verdict(s, evidence().clients[1])
    }

    /// KS3 conductor (A c7389340632, B's review on #841). Each cue waits for
    /// the previous step's evidence, so (a) runs only on a Locked K1 and the
    /// unlock only after the broker has swept with K1 still Locked.
    fn lock_unlock(s: &mut State, done: u64) -> Option<*const u64> {
        let [observe, key_o, _] = evidence().session;
        let broker = s.processes[BROKER].pid;
        let k1 = || {
            m4::engine()
                .session_query(broker, observe, key_o)
                .map(|r| (r.state, r.unlock_epoch))
        };
        // The setup grant needs an Active `session_of`: lock only after it.
        if word(s, BROKER, B_FIXTURE) == 1 && word(s, SERVICE, S_CUE) == 0 {
            put(s, SERVICE, S_CUE, 1);
        }
        if word(s, SERVICE, S_DONE) == 1 && word(s, OWNER, O_CUE) == 0 {
            require(
                [S_CODE, S_VALUE].map(|offset| word(s, SERVICE, offset)) == [0, 0]
                    && k1() == Ok((SESSION_LOCKED, 0)),
                b"KS3_LOCK",
            );
            put(s, OWNER, O_CUE, 1);
        }
        // The broker's step flag follows its sweep and R/L words of (a).
        if word(s, BROKER, B_STEP) == 1 && word(s, SERVICE, S_CUE) == 1 {
            put(s, SERVICE, S_CUE, 2);
        }
        // `unlock_epoch` 1: exactly one `Locked -> Active`.
        if word(s, SERVICE, S_DONE) == 2 && word(s, OWNER, O_CUE) == 1 {
            require(
                [S_CODE, S_VALUE].map(|offset| word(s, SERVICE, offset)) == [0, 1]
                    && k1() == Ok((SESSION_ACTIVE, 1)),
                b"KS3_UNLOCK",
            );
            put(s, OWNER, O_CUE, 2);
        }
        let helper = evidence().clients[1];
        if done != 1 || !helper.exited || word(s, OWNER, 200) == 0 {
            return None;
        }
        verdict(s, helper)
    }

    /// KS4: after the setup grant, K1 is Locked and a Locked -> Active K2
    /// advances K1's switch epoch. The first READ is denied; its subsequent
    /// sweep retires the grant. After K2 locks and K1 unlocks, the second
    /// READ remains denied because the retired grant cannot revive.
    fn switch_sessions(s: &mut State, done: u64) -> Option<*const u64> {
        let [observe, key_o, key_h] = evidence().session;
        let broker = s.processes[BROKER].pid;
        let records = || {
            [key_o, key_h].map(|key| {
                m4::engine()
                    .session_query(broker, observe, key)
                    .map(|r| (r.state, r.unlock_epoch, r.switch_epoch))
            })
        };
        // The fixture binds the grant to K1's initial switch epoch (1): K2
        // was opened Active after K1 in the manifest. Do not switch earlier.
        if word(s, BROKER, B_FIXTURE) == 1 && word(s, SERVICE, S_CUE) == 0 {
            require(
                records() == [Ok((SESSION_ACTIVE, 0, 1)), Ok((SESSION_ACTIVE, 0, 0))],
                b"KS4_SETUP",
            );
            put(s, SERVICE, S_CUE, 1);
        }
        if word(s, SERVICE, S_DONE) == 1 && word(s, OWNER, O_CUE) == 0 {
            require(
                [S_CODE, S_VALUE].map(|offset| word(s, SERVICE, offset)) == [0, 1]
                    && records() == [Ok((SESSION_LOCKED, 0, 2)), Ok((SESSION_ACTIVE, 1, 0))],
                b"KS4_SWITCH",
            );
            put(s, OWNER, O_CUE, 1);
        }
        // B_STEP is written only after serve_one has handled (a) and swept.
        if word(s, BROKER, B_STEP) == 1 && word(s, SERVICE, S_CUE) == 1 {
            require(
                [B_AT_USE, B_SWEPT, B_GONE, B_LIVE].map(|offset| word(s, BROKER, offset))
                    == [0, 1, 0, 0],
                b"KS4_SWEEP",
            );
            put(s, SERVICE, S_CUE, 2);
        }
        if word(s, SERVICE, S_DONE) == 2 && word(s, OWNER, O_CUE) == 1 {
            require(
                [S_CODE, S_VALUE].map(|offset| word(s, SERVICE, offset)) == [0, 1]
                    && records() == [Ok((SESSION_ACTIVE, 1, 2)), Ok((SESSION_LOCKED, 1, 1))],
                b"KS4_RETURN",
            );
            put(s, OWNER, O_CUE, 2);
        }
        let helper = evidence().clients[1];
        if done != 1 || !helper.exited || word(s, OWNER, 200) == 0 {
            return None;
        }
        verdict(s, helper)
    }

    fn line(label: &[u8], counts: [[u32; 5]; 2]) {
        let mut text = [0u8; 20];
        for (index, &value) in counts.iter().flatten().enumerate() {
            require(value < 10, b"KS_COUNT_RANGE");
            text[index * 2] = b'0' + value as u8;
            text[index * 2 + 1] = if index == 4 { b':' } else { b',' };
        }
        text[19] = b'\n';
        serial::write(label);
        serial::write(&text);
    }

    fn verdict(s: &mut State, helper: ClientEvidence) -> ! {
        let [owner, helper_pid] = evidence().pids;
        let [observe, key_o, key_h] = evidence().session;
        let broker = s.processes[BROKER].pid;
        let e = m4::engine();
        let volume_calls = word(s, BROKER, VOLUME_LOG);
        let (pass, broker_calls, service_calls, alive): (&[u8], _, _, &[usize]) = if CASE == 1
            || CASE == CASE_N5B
        {
            let n5b = CASE == CASE_N5B;
            // (b): the service's retirement ended exactly the owner, by reaping.
            require(
                word(s, SERVICE, S_CODE) == 0
                    && word(s, SERVICE, S_VALUE) == 1
                    && session::retire_kills() == 1
                    && s.processes[OWNER].status == Status::Dead
                    && !evidence().clients[0].exited,
                b"KS1_RETIRE",
            );
            require(
                e.session_query(broker, observe, key_o).err() == Some(Error::Revoked)
                    && e.session_query(broker, observe, key_h).map(|r| r.state)
                        == Ok(SESSION_ACTIVE),
                b"KS1_SESSIONS",
            );
            // (a): one served READ, granted from the setup fixture.
            let second = if n5b { entry(owner, OP_READ, 1, NO) } else { 0 };
            let decisions = if n5b { [1, 1, 1, 0] } else { [1, 1, 0, 0] };
            require(
                word(s, BROKER, 256) == entry(owner, OP_READ, 1, OK)
                    && word(s, BROKER, 264) == second
                    && volume_calls != 0
                    && word(s, BROKER, 424) == STARTUP_CALLS
                    && word(s, BROKER, 432) == STARTUP_CALLS + volume_calls
                    && [144, 192, 200, 224].map(|offset| word(s, BROKER, offset)) == decisions,
                b"KS1_BROKER_LOG",
            );
            // SAFETY: See above.
            let seen = unsafe { ptr::addr_of!(OWNER_SEEN).read() };
            let content = content_words();
            require(seen == [OK, content[0], content[1]], b"KS1_OWNER_READ");
            // A's R/L (c7389340632): (a) 0/1; (b) 1/0 via `retire_process`.
            require(
                [B_AT_USE, B_SWEPT, B_GONE, B_LIVE, B_LIVE + 8]
                    .map(|offset| word(s, BROKER, offset))
                    == [0, 0, 1, 1, 0]
                    && word(s, BROKER, 448) == Error::Revoked.code() as u64
                    && word(s, BROKER, 456) == owner,
                b"KS1_RETIREMENT",
            );
            require(
                helper.pid == helper_pid
                    && helper.code == 0
                    && helper.statuses == [GO, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                b"KS1_HELPER",
            );
            if n5b {
                require(
                    word(s, BROKER, B_GATE) == 1
                        && word(s, BROKER, B_STEP) == 2
                        && word(s, BROKER, VOLUME_LOG + 8) == 0
                        && word(s, BROKER, 440) == 1
                        && e.queued_from(owner) == 0
                        && e.session_of(broker, observe, owner).err() == Some(Error::Closed),
                    b"N5B_QUEUED_DENIAL",
                );
            }
            (
                if n5b {
                    b"TASKGRANT:KS1_SIGN_OUT:PASS\nTASKGRANT:N5B_QUEUED_DENIED:PASS\n"
                } else {
                    b"TASKGRANT:KS1_SIGN_OUT:PASS\n"
                },
                if n5b {
                    [3, 2, 1, 1, 1]
                } else {
                    [2, 2, 1, 1, 1]
                },
                [0, 0, 0, 0, 1],
                &[BROKER, VOLUME, SERVICE],
            )
        } else if CASE == CASE_N15 {
            let owner_exit = evidence().clients[0];
            let reopened = word(s, SERVICE, 144);
            let next_generation = (key_o >> 32).checked_add(1);
            require(
                [S_DONE, S_CODE, S_VALUE].map(|offset| word(s, SERVICE, offset))
                    == [1, 0, reopened]
                    && [104, 112].map(|offset| word(s, SERVICE, offset))
                        == [OWNER_USER, HELPER_USER]
                    && word(s, SERVICE, 136) == 0
                    && reopened != 0
                    && session::retire_kills() == 0
                    && owner_exit.exited
                    && owner_exit.pid == owner
                    && owner_exit.code == 0
                    && s.processes[OWNER].status == Status::Dead,
                b"N15_SERVICE",
            );
            require(
                (reopened as u32) == (key_o as u32)
                    && Some(reopened >> 32) == next_generation
                    && e.session_query(broker, observe, key_o).err() == Some(Error::Revoked)
                    && e.session_query(broker, observe, reopened)
                        .map(|r| (r.user, r.state, r.unlock_epoch, r.switch_epoch))
                        == Ok((OWNER_USER, SESSION_ACTIVE, 0, 0))
                    && e.session_query(broker, observe, key_h)
                        .map(|r| (r.user, r.state, r.switch_epoch))
                        == Ok((HELPER_USER, SESSION_ACTIVE, 1))
                    && e.live_sessions() == 2,
                b"N15_GENERATION",
            );
            let content = content_words();
            require(
                word(s, BROKER, 256) == entry(owner, OP_READ, 1, OK)
                    && word(s, BROKER, 264) == 0
                    && volume_calls != 0
                    && word(s, BROKER, 424) == STARTUP_CALLS
                    && word(s, BROKER, 432) == STARTUP_CALLS + volume_calls
                    && [144, 192, 200, 224].map(|offset| word(s, BROKER, offset)) == [1, 1, 0, 0]
                    && owner_exit.statuses == [OK, 0, 0, 0, 0, 0, 0, 0, 0, 0]
                    && owner_exit.content == content,
                b"N15_OWNER_READ",
            );
            require(
                [B_AT_USE, B_SWEPT, B_GONE, B_LIVE, B_LIVE + 8]
                    .map(|offset| word(s, BROKER, offset))
                    == [0, 0, 1, 1, 0]
                    && word(s, BROKER, B_STEP) == 1
                    && word(s, BROKER, 448) == Error::Revoked.code() as u64
                    && word(s, BROKER, 456) == owner
                    && word(s, BROKER, 440) == 0
                    && helper.pid == helper_pid
                    && helper.code == 0
                    && helper.statuses == [GO, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                b"N15_BROKER_AND_HELPER",
            );
            (
                b"TASKGRANT:N15_EMPTY_RETIRE:PASS\n" as &[u8],
                [2, 2, 1, 1, 1],
                [0, 0, 1, 0, 1],
                &[BROKER, VOLUME, SERVICE],
            )
        } else if CASE == 3 {
            // KS3: K1 ends Active after one lock and one unlock; nothing was
            // retired or reaped.
            require(
                [S_DONE, S_CODE, S_VALUE].map(|offset| word(s, SERVICE, offset)) == [2, 0, 1]
                    && session::retire_kills() == 0
                    && s.processes[OWNER].status != Status::Dead
                    && !evidence().clients[0].exited,
                b"KS3_SERVICE",
            );
            require(
                e.session_query(broker, observe, key_o)
                    .map(|r| (r.state, r.unlock_epoch))
                    == Ok((SESSION_ACTIVE, 1))
                    && e.session_query(broker, observe, key_h).map(|r| r.state)
                        == Ok(SESSION_ACTIVE),
                b"KS3_SESSIONS",
            );
            // (a) Locked: denied before any volume call; (b) Active: served.
            let read = word(s, BROKER, VOLUME_LOG + 8);
            require(
                word(s, BROKER, 256) == entry(owner, OP_READ, 1, NO)
                    && word(s, BROKER, 264) == entry(owner, OP_READ, 1, OK)
                    && word(s, BROKER, 272) == 0
                    && volume_calls == 0
                    && read != 0
                    && word(s, BROKER, 424) == STARTUP_CALLS
                    && word(s, BROKER, 432) == STARTUP_CALLS + read
                    && [144, 192, 200, 224].map(|offset| word(s, BROKER, offset)) == [1, 1, 1, 0],
                b"KS3_BROKER_LOG",
            );
            let content = content_words();
            require(
                [192, 200, 208, 320, 328].map(|offset| word(s, OWNER, offset))
                    == [NO, OK, 0, content[0], content[1]],
                b"KS3_OWNER_READS",
            );
            // A's R/L (c7389340632): (a) 0/1, the sweep keeps the Locked
            // grant; (b) 0/1. No client-gone was seen.
            require(
                [B_AT_USE, B_SWEPT, B_GONE, B_LIVE, B_LIVE + 8, 448, 456]
                    .map(|offset| word(s, BROKER, offset))
                    == [0, 0, 0, 1, 1, 0, 0]
                    && word(s, BROKER, B_STEP) == 2,
                b"KS3_RETIREMENT",
            );
            require(
                helper.pid == helper_pid
                    && helper.code == 0
                    && helper.statuses == [GO, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                b"KS3_HELPER",
            );
            (
                b"TASKGRANT:KS3_LOCK_UNLOCK:PASS\n",
                [3, 3, 1, 1, 1],
                [0, 0, 0, 2, 0],
                // The parked owner ends before its session's issuer.
                &[BROKER, OWNER, VOLUME, SERVICE],
            )
        } else if CASE == 4 {
            // KS4: the first denial keeps the grant until the sweep retires
            // it for the changed switch epoch. Returning to K1 cannot revive
            // it; neither READ reaches the volume or prompts a user.
            require(
                [S_DONE, S_CODE, S_VALUE].map(|offset| word(s, SERVICE, offset)) == [2, 0, 1]
                    && session::retire_kills() == 0
                    && s.processes[OWNER].status != Status::Dead
                    && !evidence().clients[0].exited
                    && e.session_query(broker, observe, key_o)
                        .map(|r| (r.state, r.unlock_epoch, r.switch_epoch))
                        == Ok((SESSION_ACTIVE, 1, 2))
                    && e.session_query(broker, observe, key_h)
                        .map(|r| (r.state, r.unlock_epoch, r.switch_epoch))
                        == Ok((SESSION_LOCKED, 1, 1)),
                b"KS4_SESSIONS",
            );
            require(
                [256, 264].map(|offset| word(s, BROKER, offset))
                    == [entry(owner, OP_READ, 1, NO); 2]
                    && word(s, BROKER, 272) == 0
                    && volume_calls == 0
                    && word(s, BROKER, VOLUME_LOG + 8) == 0
                    && word(s, BROKER, 424) == STARTUP_CALLS
                    && word(s, BROKER, 432) == STARTUP_CALLS
                    && [144, 192, 200, 224].map(|offset| word(s, BROKER, offset)) == [1, 0, 2, 0],
                b"KS4_BROKER_LOG",
            );
            require(
                [192, 200, 208, 320, 328].map(|offset| word(s, OWNER, offset)) == [NO, NO, 0, 0, 0]
                    && [B_AT_USE, B_SWEPT, B_GONE, B_LIVE, B_LIVE + 8]
                        .map(|offset| word(s, BROKER, offset))
                        == [0, 1, 0, 0, 0]
                    && word(s, BROKER, B_STEP) == 2,
                b"KS4_RETIREMENT",
            );
            require(
                helper.pid == helper_pid
                    && helper.code == 0
                    && helper.statuses == [GO, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                b"KS4_HELPER",
            );
            (
                b"TASKGRANT:N8A_SWITCH:PASS\nTASKGRANT:N8B_RETURN:PASS\nTASKGRANT:KS4_SWITCH:PASS\n",
                [3, 1, 1, 1, 1],
                [0, 0, 0, 5, 0],
                &[BROKER, OWNER, VOLUME, SERVICE],
            )
        } else {
            // KS5: a helper in user 2 claims the owner PID, but the kernel
            // sender and helper session are authoritative. Owner scope denies
            // before object/grant lookup, volume access or prompt creation.
            require(
                s.processes[OWNER].status != Status::Dead
                    && session::retire_kills() == 0
                    && key_o >> 32 == 1
                    && key_h >> 32 == 1
                    && e.session_query(broker, observe, key_o)
                        .map(|r| (r.state, r.switch_epoch))
                        == Ok((SESSION_ACTIVE, 1))
                    && e.session_query(broker, observe, key_h)
                        .map(|r| (r.state, r.switch_epoch))
                        == Ok((SESSION_ACTIVE, 0)),
                b"KS5_SESSIONS",
            );
            require(
                word(s, BROKER, B_CLAIM) == owner
                    && word(s, BROKER, 216) == 1
                    && word(s, BROKER, 256) == entry(helper_pid, OP_READ, 1, NO)
                    && word(s, BROKER, 264) == 0
                    && volume_calls == 0
                    && word(s, BROKER, 424) == STARTUP_CALLS
                    && word(s, BROKER, 432) == STARTUP_CALLS
                    && [144, 192, 200, 224].map(|offset| word(s, BROKER, offset)) == [1, 0, 1, 0],
                b"KS5_BROKER_LOG",
            );
            require(
                [B_AT_USE, B_SWEPT, B_GONE, B_LIVE, B_LIVE + 8]
                    .map(|offset| word(s, BROKER, offset))
                    == [0, 0, 0, 1, 0]
                    && [192, 200, 208].map(|offset| word(s, OWNER, offset)) == [0, 0, 0]
                    && s.processes[HELPER].pid == helper_pid
                    && s.processes[HELPER].status != Status::Dead
                    && [192, 200, 208, 576].map(|offset| word(s, HELPER, offset)) == [NO, GO, 0, 1],
                b"KS5_RETIREMENT",
            );
            // The helper has no OBSERVE authority. D1 validates its handle
            // before a forged key, so these prove BadHandle/Type, not stale
            // generation rejection. Both calls are actual ring-3 syscalls.
            require(
                [560, 568].map(|offset| word(s, HELPER, offset))
                    == [Error::BadHandle.code() as u64, Error::Type.code() as u64],
                b"KS5_QUERY_NEGATIVES",
            );
            (
                b"TASKGRANT:KS5_QUERY_NEGATIVES:PASS\nTASKGRANT:KS5_FORGED_IDENTITY:PASS\n",
                [2, 1, 1, 1, 1],
                [0; 5],
                &[BROKER, OWNER, VOLUME, HELPER, SERVICE],
            )
        };
        // B I1 and the pinned totals (KS1 = exactly 4 broker session calls,
        // client-gone first; KS3 = 6: setup 1, (a) 1 + sweep 1, (b) 1 +
        // recheck 1 + sweep 1): exact counts per slot, printed for the runner.
        // SAFETY: See above.
        let (calls, nosys, injected) = unsafe {
            (
                ptr::addr_of!(CALLS).read(),
                ptr::addr_of!(NOSYS).read(),
                ptr::addr_of!(INJECTED).read(),
            )
        };
        let negative = [0, 0, 1, 1, 1];
        let helper_calls = if CASE == 5 { [0, 2, 1, 1, 1] } else { negative };
        let expected: [([u32; 5], [u32; 5]); 6] = [
            (broker_calls, negative),
            (negative, negative),
            ([0; 5], [0; 5]),
            (helper_calls, negative),
            ([0; 5], [0; 5]),
            (service_calls, [0; 5]),
        ];
        for (slot, label) in [
            (BROKER, b"TASKGRANT:KS_CALLS:0:" as &[u8]),
            (OWNER, b"TASKGRANT:KS_CALLS:1:"),
            (VOLUME, b"TASKGRANT:KS_CALLS:2:"),
            (HELPER, b"TASKGRANT:KS_CALLS:3:"),
            (SERVICE, b"TASKGRANT:KS_CALLS:5:"),
        ] {
            line(label, [calls[slot], nosys[slot]]);
        }
        line(b"TASKGRANT:KS_INJECTED:2:", injected);
        require(
            (0..MAX).all(|slot| {
                let want = expected.get(slot).copied().unwrap_or(([0; 5], [0; 5]));
                (calls[slot], nosys[slot]) == want
            }) && injected == [negative, negative],
            b"KS_CALL_COUNTS",
        );

        let Some((_, _, startup_reads)) = evidence().baseline else {
            fail(b"NO_BASELINE");
        };
        let (published, completed, block_idle) = m5::broker_summary();
        // KS4/KS5 deny every READ before the volume; KS1/KS3 serve one READ
        // and must advance the disk counter.
        let disk_reads_ok = if matches!(CASE, 4 | 5) {
            published[0] == startup_reads
        } else {
            published[0] > startup_reads
        };
        print_number(b"TASKGRANT:STARTUP_DISK_READS:", startup_reads);
        print_number(b"TASKGRANT:DISK_READS:", published[0]);
        require(
            block_idle && published == completed && disk_reads_ok && published[1..] == [0, 0],
            b"BLOCK_READ_ONLY",
        );
        serial::write(pass);
        serial::write(
            b"TASKGRANT:KS_ISSUER_GATE:PASS\n\
TASKGRANT:KS_ISSUER_HOLDER:PASS\nTASKGRANT:KS_INJECTED_NEGATIVE:PASS\n\
TASKGRANT:KS_DIALOG_NEGATIVE:NOT_RUN:SLOT4_NEVER_SPAWNED\n",
        );

        // The kernel's own teardown; the issuer is cleared first, so this is
        // not an I5 issuer end.
        set_issuer(0);
        for &slot in alive {
            s.processes[slot].status = Status::Dying;
            s.cleanup(slot);
        }
        let stats = m4::engine().stats();
        require(
            stats.processes == 0
                && stats.handles == 0
                && stats.nodes == 0
                && stats.endpoints == 0
                && stats.queued_messages == 0
                && stats.block_objects == 0
                && m4::engine().check_invariants()
                && m4::engine().session_orphans(&mut [0; MAX_PROCESSES]) == 0
                && m4::engine().live_sessions() == 0
                && holders_ok(&[]),
            b"ENGINE_CLEANUP",
        );
        let grown = s
            .kernel
            .owned_table_count()
            .checked_sub(evidence().kernel_tables)
            .unwrap_or_else(|| fail(b"KERNEL_TABLES"));
        require(
            s.free_count().checked_add(grown) == Some(s.free_baseline),
            b"FRAME_CLEANUP",
        );
        serial::write(b"TASKGRANT:CLEANUP:PASS\n");
        serial::write(match CASE {
            1 => b"TASKGRANT:CASE:VOLUME_KS1:PASS\n",
            CASE_N5B => b"TASKGRANT:CASE:VOLUME_KS1_N5B:PASS\n",
            CASE_N15 => b"TASKGRANT:CASE:VOLUME_KS1_N15:PASS\n",
            3 => b"TASKGRANT:CASE:VOLUME_KS3:PASS\n",
            4 => b"TASKGRANT:CASE:VOLUME_KS4:PASS\n",
            _ => b"TASKGRANT:CASE:VOLUME_KS5:PASS\n",
        });
        serial::write(b"TASKGRANT:PASS\nM1:PASS\n");
        serial::exit(0x10)
    }
}
