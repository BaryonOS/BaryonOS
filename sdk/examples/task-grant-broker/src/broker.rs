#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! A03 ring-3 grant broker. Every request is authorized by the kernel-supplied
//! sender PID; the claimed actor field and object numbers never authenticate.
//!
//! Startup words (kernel bootstrap): 32 epoch, 56 request receive handle,
//! 64/72 reply send handles for the owner/helper, 176/184 owner/helper PID.
//! FIXTURE standing in for the trusted permission dialog: 96 present flag,
//! 104 PID, 112 object, 120 revision, 128 rights bits, 136 duration code.
//! FIXTURE: a second grant decision of the same form at 360..400, applied
//! after the owner's close.
//! A03-T2c-3 exit detection (owner option A, reply-endpoint closure): each
//! reply endpoint is owned by its client, so the kernel's capability lifecycle
//! revokes it no later than the client's exit. The broker probes the reply
//! handles with a non-consuming `ipc_wait` SEND condition and retires every
//! grant of a client whose handle reports Revoked or Closed (`client_gone`).
//! Detection is polled; no kernel-written notice and no new ABI.
//! Evidence (written before each reply): 40 status (1 done, 0x1xx error),
//! 144 fixtures applied, 152 client exits detected, 160 owner grants after the
//! forged retire, 192 read ok, 200 denied, 208 close ok, 216 claimed actor
//! differed from sender, 224 bad requests, 232/240/248 owner grants before
//! retirement, grants retired, owner grants after, 256.. decision log,
//! 440 retirements caused by a failed reply send, 448 kernel code that
//! revealed the exit (two's complement), 456 PID retired on that code, 464
//! probe results that showed a live client.
//! A03-T2c-2 volume mode (word 80 non-zero): 80 volume ingress send handle,
//! 88 volume reply receive handle, 408 volume service PID; the broker is the
//! sole domain-0 client. Evidence: 48 set after the startup STATs, then the
//! broker waits for the kernel to set 416; 424 volume calls during startup,
//! 432 volume calls in total, 520.. volume calls caused by each served request.
//! Both modes take the boot epoch from word 32 (the volume service reads the same word).
//! A03 slice 1: in volume mode word 472 is the domain owner's user ID and 480
//! the broker's `SESSION_OBSERVE` handle (both kernel-written). Every request
//! is decided by `handle_in_session` on the sender's kernel session record,
//! and the FIXTURE grant words commit through `trusted_grant_in_session`. The
//! unscoped fixture mode (word 80 zero) exists only under `fixture-profile`.
//! A03 slice 1 ask cases (word 488 non-zero): 488 dialog PID, 496 `PROMPT`
//! send handle, 504 `DECISION` receive handle (all kernel-written). `OP_ASK`
//! requests go through `ask_in_session` and the dialog route, outside the
//! fixed script: they are not counted in 256.. or 520..; 640 ask count, 648..
//! one entry per ask (sender, op, object, prompted flag at bit 8, status),
//! 624 dialog messages refused; 512 a TEST-only shortened prompt deadline
//! (timeout case; it can only shorten the product value).
//! A03 KS (`test-task-grant-volume-ks*` builds only, #536): a non-zero
//! kernel-written word 720 selects `serve_ks` instead of the fixed script.
//! The broker then also sweeps after each served request. Words: 728 step
//! flag, 736/744/752 grants retired at use, by the sweep and by
//! `retire_process`, 760/768 live grants after probe gates 1 and 2 (KS1) or
//! after steps (a) and (b) (KS3/KS4). KS5 word 776 records the actual
//! request's forged claimed actor without granting it authority. N5B word
//! 784 is a kernel-controlled gate before dequeuing a pre-retirement READ.

#[cfg(not(all(target_arch = "x86_64", target_os = "none")))]
compile_error!("task-grant-broker is only for the Baryon OS x86_64-unknown-none target");

mod session_probe;
mod support;

use nieuw_os_sdk_runtime::{
    native, Error as RuntimeError, Handle, Outgoing, ReceiveEndpoint, SendEndpoint, WaitCondition,
    IPC_WAIT_HORIZON_TICKS,
};
use nieuw_os_task_grant_broker_example::dialog::{
    encode_prompt, Decided, Denials, Dialog, Grant, Session, OP_ASK,
};
#[cfg(feature = "fixture-profile")]
use nieuw_os_task_grant_broker_example::FixtureVolume;
use nieuw_os_task_grant_broker_example::{
    client_gone, decode_request, encode_reply, Broker, DomainOwner, Request, DATA_MAX, OP_CLOSE,
    OP_READ, STATUS_BAD_REQUEST, STATUS_DENIED, STATUS_GO, STATUS_OK, STATUS_RESUME, TAG,
};
use volume_core::{client::Transport, wire, Status};

const REQUESTS: u64 = 12;
const LOG: u64 = 256;
const SEND_RETIRED: u64 = 440;
const EXIT_CODE: u64 = 448;
const EXIT_PID: u64 = 456;
const LIVE_PROBES: u64 = 464;
const VOLUME_CALLS: u64 = 432;
const VOLUME_LOG: u64 = 520;
const LIMIT: usize = 400_000;
/// Kernel-written: the domain owner's user ID and the `SESSION_OBSERVE` handle.
const OWNER_USER: u64 = 472;
const OBSERVE: u64 = 480;
/// Kernel-written in the ask cases only (0 elsewhere: the route stays closed).
const DIALOG_PID: u64 = 488;
const PROMPT_SEND: u64 = 496;
const DECISION_RECV: u64 = 504;
/// TEST timeout case only: a shortened prompt deadline (0: the product value).
const TEST_DEADLINE: u64 = 512;
const DIALOG_REFUSED: u64 = 624;
const ASK_LOG: u64 = 640;
/// KS words (K c7389702357 item 7); gate word 16 stays 0 in KS.
const KS_CASE: u64 = 720;
const KS_STEP: u64 = 728;
const KS_AT_USE: u64 = 736;
const KS_SWEPT: u64 = 744;
const KS_GONE: u64 = 752;
const KS_LIVE: u64 = 760;
const KS_CLAIM: u64 = 776;
const KS_N5B: u64 = 0x5b;
const KS_N15: u64 = 0x15;
const KS_I5: u64 = 0x1f;
const KS_GATE: u64 = 784;

/// A03-T2c-2: volume domain-0 transport over kernel IPC (settings-volume
/// pattern). Replies count only from the volume service PID; nothing is resent.
struct NativeVolume {
    send: SendEndpoint,
    receive: ReceiveEndpoint,
    service: u64,
}

impl Transport for NativeVolume {
    fn call(&mut self, request: &[u8; wire::SIZE]) -> Result<[u8; wire::SIZE], Status> {
        bump(VOLUME_CALLS);
        let message = Outgoing::new(wire::TAG, request).map_err(|_| Status::Protocol)?;
        let mut sent = false;
        for _ in 0..LIMIT {
            support::tick();
            match native::send(self.send, &message) {
                Ok(()) => {
                    sent = true;
                    break;
                }
                Err(error) if error.is_again() => {
                    let _ = native::yield_now();
                }
                Err(_) => return Err(Status::Protocol),
            }
        }
        if !sent {
            return Err(Status::Timeout);
        }
        for _ in 0..LIMIT {
            support::tick();
            match native::receive(self.receive) {
                Ok(reply) => {
                    let caps = reply.cap_count() != 0;
                    if caps {
                        let _ = native::close_received_caps(&reply);
                    }
                    if caps
                        || reply.sender() != self.service
                        || reply.tag() != wire::TAG
                        || reply.payload().len() != wire::SIZE
                    {
                        return Err(Status::Unknown);
                    }
                    let mut body = [0; wire::SIZE];
                    body.copy_from_slice(reply.payload());
                    return Ok(body);
                }
                Err(error) if error.is_again() => {
                    let _ = native::yield_now();
                }
                Err(_) => return Err(Status::Unknown),
            }
        }
        Err(Status::Unknown)
    }
}

fn bump(offset: u64) {
    support::put(offset, support::word(offset) + 1);
}

fn endpoint(offset: u64) -> Result<Handle, ()> {
    Handle::from_raw(support::word(offset)).map_err(|_| ())
}

/// The sender's kernel session record, `None` unless `Active`.
fn session(observe: u64, pid: u64) -> Option<Session> {
    native::session_of(observe, pid)
        .ok()
        .and_then(Session::from_record)
}

/// FIXTURE standing in for the trusted dialog: a kernel-written decision of
/// (present, PID, object, revision, rights, duration) words at `base`. With
/// an observe handle it commits like a dialog decision: owner scope on the
/// requester's `Active` session, the registered revision and no export.
fn apply_fixture<T: Transport>(
    broker: &mut Broker<T>,
    base: u64,
    observe: Option<u64>,
) -> Result<(), ()> {
    if support::word(base) != 1 {
        return Ok(());
    }
    let grant = Grant {
        requester: support::word(base + 8),
        object: support::word(base + 16),
        revision: support::word(base + 24),
        rights: support::word(base + 32),
        duration: support::word(base + 40),
    };
    match observe {
        Some(observe) => {
            let current = session(observe, grant.requester).ok_or(())?;
            broker
                .trusted_grant_in_session(current, &grant)
                .map_err(|_| ())?;
        }
        #[cfg(feature = "fixture-profile")]
        None => broker
            .trusted_grant(
                grant.requester,
                grant.object,
                grant.revision,
                grant.rights,
                grant.duration,
            )
            .map_err(|_| ())?,
        #[cfg(not(feature = "fixture-profile"))]
        None => return Err(()),
    }
    bump(144);
    Ok(())
}

/// One request: on the sender's session path when an observe handle exists,
/// otherwise (only under `fixture-profile`) unscoped. An OK is re-checked
/// against `session_query` of the same key immediately before the reply.
fn decide<T: Transport>(
    broker: &mut Broker<T>,
    observe: Option<u64>,
    sender: u64,
    request: Request,
) -> (u64, [u8; DATA_MAX], usize) {
    match observe {
        Some(observe) => {
            let current = session(observe, sender);
            broker.handle_in_session(sender, current, request, || {
                let key = current?.key;
                native::session_query(observe, key)
                    .ok()
                    .and_then(Session::from_record)
            })
        }
        #[cfg(feature = "fixture-profile")]
        None => broker.handle(sender, request),
        #[cfg(not(feature = "fixture-profile"))]
        None => (STATUS_DENIED, [0; DATA_MAX], 0),
    }
}

/// The dialog route of one broker incarnation: the state machine and the two
/// kernel-written endpoints. `None` unless the kernel wrote a dialog PID.
struct Route {
    dialog: Dialog,
    prompts: SendEndpoint,
    decisions: ReceiveEndpoint,
}

impl Route {
    fn from_startup(epoch: u64) -> Result<Option<Self>, ()> {
        let pin = support::word(DIALOG_PID);
        if pin == 0 {
            return Ok(None);
        }
        Ok(Some(Self {
            dialog: Dialog::new(epoch, pin).with_test_deadline(support::word(TEST_DEADLINE)),
            prompts: SendEndpoint::from_handle(endpoint(PROMPT_SEND)?),
            decisions: ReceiveEndpoint::from_handle(endpoint(DECISION_RECV)?),
        }))
    }
}

/// `OP_ASK` (dialog spec section 5). Steps 1–4 and 5–7 answer at once with
/// zero prompts; a queued entry is driven here until it is decided, denied
/// or cancelled. Returns the status and whether the entry was queued.
/// shortcut: one ask is pumped inline while the request endpoint is not read,
/// so the native slice covers one requester at a time; D15/D16 (a second
/// requester queued behind a prompt) need the request and DECISION waits
/// merged into one loop.
fn ask<T: Transport>(
    broker: &mut Broker<T>,
    route: &mut Route,
    observe: u64,
    sender: u64,
    request: Request,
) -> Result<(u64, bool), ()> {
    let now = native::monotonic_ticks().map_err(|_| ())?;
    let current = session(observe, sender);
    let immediate = broker.ask_in_session(&mut route.dialog, sender, current, request, now, || {
        let key = current?.key;
        native::session_query(observe, key)
            .ok()
            .and_then(Session::from_record)
    });
    if let Some(status) = immediate {
        return Ok((status, false));
    }
    let records = |pid| session(observe, pid);
    let denied = |denials: Denials| denials.contains(&Some(sender));
    for _ in 0..100_000 {
        support::tick();
        let now = native::monotonic_ticks().map_err(|_| ())?;
        if let Some(prompt) = route.dialog.next_prompt() {
            let message = Outgoing::new(TAG, &encode_prompt(&prompt)).map_err(|_| ())?;
            match native::send(route.prompts, &message) {
                Ok(()) => route.dialog.sent(now),
                Err(error) => {
                    let gone = code(error).and_then(client_gone) == Some(true);
                    let denials = if gone {
                        route.dialog.dialog_closed(now)
                    } else {
                        let mut one: Denials = Default::default();
                        one[0] = route.dialog.send_failed(now);
                        one
                    };
                    if denied(denials) {
                        return Ok((STATUS_DENIED, true));
                    }
                }
            }
        }
        match native::receive(route.decisions) {
            Ok(message) => {
                if message.cap_count() != 0 || message.tag() != TAG {
                    let _ = native::close_received_caps(&message);
                    route.dialog.refused += 1;
                } else {
                    // Owner scope on a freshly queried session, immediately
                    // before the commit (spec section 5; B on #723).
                    let user = |pid| session(observe, pid).map(|s| s.user);
                    match route.dialog.decide(
                        message.sender(),
                        message.payload(),
                        now,
                        records,
                        |grant| user(grant.requester).is_some_and(|u| broker.commit_ok(u, grant)),
                    ) {
                        Decided::Refused => {}
                        Decided::Denied(pid) if pid == sender => return Ok((STATUS_DENIED, true)),
                        Decided::Denied(_) => {}
                        Decided::Grant(grant, decided) => {
                            // Same whole record as decided, immediately before
                            // the commit (spec section 5; B n1 on #841).
                            let committed = broker
                                .commit_decided(decided, session(observe, grant.requester), &grant)
                                .is_ok();
                            if !committed {
                                route.dialog.commit_failed(&grant, now);
                            }
                            let status = if committed { STATUS_OK } else { STATUS_DENIED };
                            return Ok((status, true));
                        }
                    }
                }
            }
            Err(error) if error.is_again() => {}
            Err(error) => {
                // The dialog's DECISION side is gone: every entry is denied.
                if code(error).and_then(client_gone) != Some(true) {
                    return Err(());
                }
                if denied(route.dialog.dialog_closed(now)) {
                    return Ok((STATUS_DENIED, true));
                }
            }
        }
        if denied(route.dialog.tick(now, records)) {
            return Ok((STATUS_DENIED, true));
        }
        // Sleep until a DECISION arrives, the prompt deadline or one PIT tick.
        let until = route
            .dialog
            .deadline()
            .map_or(now + 1, |d| d.min(now + 100));
        // A revoked DECISION endpoint is handled by the next round's receive.
        if let Err(error) = native::ipc_wait(
            &[WaitCondition::receive(route.decisions)],
            until.max(now + 1),
        ) {
            if code(error).and_then(client_gone) != Some(true) {
                return Err(());
            }
        }
    }
    Err(())
}

/// Kernel error code of a failed runtime call, if it is one.
fn code(error: RuntimeError) -> Option<i64> {
    match error {
        RuntimeError::Kernel(code) => Some(code.into()),
        _ => None,
    }
}

/// Probe the clients' reply endpoints until one reports its authority gone.
/// A zero deadline makes `ipc_wait` an immediate, non-consuming readiness
/// query: a live client (ready or full) sees no message, and nothing is
/// reserved. Returns the departed client's PID and the code that showed it.
fn wait_client_gone(clients: [(u64, SendEndpoint); 2]) -> Result<(u64, i64), ()> {
    for _ in 0..100_000 {
        support::tick();
        for (pid, reply) in clients {
            match native::ipc_wait(&[WaitCondition::send(reply)], 0) {
                // Ready or full (mask 0): the client is alive.
                Ok(_) => bump(LIVE_PROBES),
                Err(error) => {
                    match code(error).and_then(|c| client_gone(c).map(|gone| (c, gone))) {
                        Some((c, true)) => return Ok((pid, c)),
                        Some((_, false)) => {}
                        None => return Err(()),
                    }
                }
            }
        }
        // Sleep one PIT tick between rounds instead of spinning (a SEND
        // condition on a live client is always ready, so it cannot block).
        let now = native::monotonic_ticks().map_err(|_| ())?;
        native::ipc_wait(&[], now + 1).map_err(|_| ())?;
    }
    Err(())
}

/// Send to a client; a reply endpoint that reports the client gone retires
/// that client's grants (fail closed) instead of aborting the broker.
fn deliver<T: Transport>(
    broker: &mut Broker<T>,
    pid: u64,
    reply: SendEndpoint,
    payload: &[u8],
) -> Result<(), ()> {
    let message = Outgoing::new(TAG, payload).map_err(|_| ())?;
    for _ in 0..100_000 {
        support::tick();
        match native::send(reply, &message) {
            Ok(()) => return Ok(()),
            Err(error) if error.is_again() => native::yield_now().map_err(|_| ())?,
            Err(error) => {
                return match code(error).and_then(client_gone) {
                    Some(true) => {
                        broker.retire_process(pid).map_err(|_| ())?;
                        bump(SEND_RETIRED);
                        Ok(())
                    }
                    _ => Err(()),
                }
            }
        }
    }
    Err(())
}

fn run() -> Result<(), ()> {
    native::check_abi().map_err(|_| ())?;
    let owner = support::word(176);
    let helper = support::word(184);
    if support::word(32) == 0 || owner == 0 || helper == 0 || owner == helper {
        return Err(());
    }
    // Both modes use the kernel-supplied boot epoch, never the host-test constant.
    let epoch = support::word(32);
    if support::word(80) == 0 {
        // FIXTURE volume for `native-task-grant`; T2c-2 uses the real domain 0.
        #[cfg(feature = "fixture-profile")]
        return serve(
            Broker::new(FixtureVolume { epoch }, epoch),
            owner,
            helper,
            None,
        );
        #[cfg(not(feature = "fixture-profile"))]
        return Err(());
    }
    let observe = support::word(OBSERVE);
    if observe == 0 {
        return Err(());
    }
    let service = support::word(408);
    if service == 0 {
        return Err(());
    }
    let volume = NativeVolume {
        send: SendEndpoint::from_handle(endpoint(80)?),
        receive: ReceiveEndpoint::from_handle(endpoint(88)?),
        service,
    };
    // Copied once from the kernel-written word; no request can change it.
    let owner_user = DomainOwner::from_startup_word(support::word(OWNER_USER));
    let broker = Broker::with_owner(volume, epoch, owner_user);
    support::put(424, support::word(VOLUME_CALLS));
    support::put(48, 1);
    // The kernel snapshots the volume's own counters before any request.
    for _ in 0..100_000 {
        if support::word(416) == 1 {
            session_probe::broker()?;
            if support::word(KS_CASE) != 0 {
                return serve_ks(broker, owner, helper, observe);
            }
            return serve(broker, owner, helper, Some(observe));
        }
        support::tick();
        native::yield_now().map_err(|_| ())?;
    }
    Err(())
}

fn serve<T: Transport>(
    mut broker: Broker<T>,
    owner: u64,
    helper: u64,
    observe: Option<u64>,
) -> Result<(), ()> {
    let requests = ReceiveEndpoint::from_handle(endpoint(56)?);
    let owner_reply = SendEndpoint::from_handle(endpoint(64)?);
    let helper_reply = SendEndpoint::from_handle(endpoint(72)?);
    apply_fixture(&mut broker, 96, observe)?;
    let mut route = Route::from_startup(support::word(32))?;

    let mut served = 0u64;
    while served < REQUESTS {
        let message = support::receive(requests)?;
        // Reply routing uses the kernel-supplied sender only.
        let sender = message.sender();
        let reply = if sender == owner {
            owner_reply
        } else if sender == helper {
            helper_reply
        } else {
            let _ = native::close_received_caps(&message);
            bump(224);
            continue;
        };
        let request = if message.cap_count() == 0 && message.tag() == TAG {
            decode_request(message.payload())
        } else {
            let _ = native::close_received_caps(&message);
            None
        };
        // Ask cases: OP_ASK is answered on the dialog route, outside the
        // fixed script (not served, not in the decision or volume logs).
        if let (Some(request), Some(route), Some(observe)) = (request, route.as_mut(), observe) {
            if request.op == OP_ASK {
                let (status, prompted) = ask(&mut broker, route, observe, sender, request)?;
                let asks = support::word(ASK_LOG);
                // Eight entries fit below the startup page end; later asks only count.
                if asks < 8 {
                    support::put(
                        ASK_LOG + 8 + asks * 8,
                        (sender << 32)
                            | (OP_ASK << 24)
                            | ((request.object & 0xff) << 16)
                            | (u64::from(prompted) << 8)
                            | status,
                    );
                }
                support::put(ASK_LOG, asks + 1);
                support::put(DIALOG_REFUSED, route.dialog.refused);
                deliver(&mut broker, sender, reply, &encode_reply(status, &[]))?;
                continue;
            }
        }
        let (status, data, length, op, object) = match request {
            Some(request) => {
                if request.claimed_actor != sender {
                    bump(216);
                }
                let calls = support::word(VOLUME_CALLS);
                let (status, data, length) = decide(&mut broker, observe, sender, request);
                support::put(VOLUME_LOG + served * 8, support::word(VOLUME_CALLS) - calls);
                (status, data, length, request.op, request.object & 0xff)
            }
            None => (STATUS_BAD_REQUEST, [0; DATA_MAX], 0, 0, 0),
        };
        match (status, op) {
            (STATUS_OK, OP_READ) => bump(192),
            (STATUS_OK, OP_CLOSE) => bump(208),
            (STATUS_DENIED, _) => bump(200),
            (STATUS_BAD_REQUEST, _) => bump(224),
            _ => {}
        }
        support::put(
            LOG + served * 8,
            (sender << 32) | (op << 24) | (object << 16) | status,
        );
        served += 1;
        deliver(
            &mut broker,
            sender,
            reply,
            &encode_reply(status, &data[..length]),
        )?;
        // Fixed script; the kernel checks the resulting log order exactly.
        match served {
            3 | 9 => deliver(
                &mut broker,
                helper,
                helper_reply,
                &encode_reply(STATUS_GO, &[]),
            )?,
            5 => deliver(
                &mut broker,
                owner,
                owner_reply,
                &encode_reply(STATUS_RESUME, &[]),
            )?,
            8 => apply_fixture(&mut broker, 360, observe)?,
            10 => {
                // After the helper's forged RETIRE: the owner's grant must survive.
                support::put(160, broker.live_grants(owner));
                deliver(
                    &mut broker,
                    owner,
                    owner_reply,
                    &encode_reply(STATUS_RESUME, &[]),
                )?;
            }
            11 => {
                // Both clients are probed, the still-live helper first, so the
                // live branch runs natively; the script expects the owner to end.
                let (exited, code) =
                    wait_client_gone([(helper, helper_reply), (owner, owner_reply)])?;
                if exited != owner {
                    return Err(());
                }
                support::put(EXIT_CODE, code as u64);
                support::put(EXIT_PID, exited);
                support::put(232, broker.live_grants(exited));
                support::put(240, broker.retire_process(exited).map_err(|_| ())?);
                support::put(248, broker.live_grants(exited));
                support::put(152, 1);
                deliver(
                    &mut broker,
                    helper,
                    helper_reply,
                    &encode_reply(STATUS_GO, &[]),
                )?;
            }
            _ => {}
        }
    }
    support::put(40, 1);
    Ok(())
}

/// Grant-retirement note section 2 item 2: one `session_query` per live
/// session-bound grant; none when no grant is live.
fn sweep<T: Transport>(broker: &mut Broker<T>, observe: u64) {
    let retired = broker.sweep(|key| native::session_query(observe, key).ok());
    support::put(KS_SWEPT, support::word(KS_SWEPT) + retired);
}

/// One request from `expected` on the session path, logged at `index` like
/// `serve`, then the sweep. Grants retired at use are the sender's live
/// grants lost during the decision (KS sends READ requests only).
fn serve_one<T: Transport>(
    broker: &mut Broker<T>,
    observe: u64,
    requests: ReceiveEndpoint,
    (expected, reply): (u64, SendEndpoint),
    index: u64,
) -> Result<(), ()> {
    let message = support::receive(requests)?;
    let sender = message.sender();
    let request = if message.cap_count() == 0 && message.tag() == TAG {
        decode_request(message.payload())
    } else {
        let _ = native::close_received_caps(&message);
        None
    };
    let Some(request) = request.filter(|_| sender == expected) else {
        return Err(());
    };
    support::put(KS_CLAIM, request.claimed_actor);
    if request.claimed_actor != sender {
        bump(216);
    }
    let before = broker.live_grants(sender);
    let calls = support::word(VOLUME_CALLS);
    let (status, data, length) = decide(broker, Some(observe), sender, request);
    support::put(VOLUME_LOG + index * 8, support::word(VOLUME_CALLS) - calls);
    let lost = before.saturating_sub(broker.live_grants(sender));
    support::put(KS_AT_USE, support::word(KS_AT_USE) + lost);
    match (status, request.op) {
        (STATUS_OK, OP_READ) => bump(192),
        (STATUS_DENIED, _) => bump(200),
        _ => {}
    }
    support::put(
        LOG + index * 8,
        (sender << 32) | (request.op << 24) | ((request.object & 0xff) << 16) | status,
    );
    deliver(
        broker,
        sender,
        reply,
        &encode_reply(status, &data[..length]),
    )?;
    sweep(broker, observe);
    Ok(())
}

/// A03 KS script, selected by kernel word 720. KS1 sign-out (A c7389340632,
/// client-gone first per K c7389702357, exactly 4 broker session calls):
/// (a) the owner's READ on the setup grant, then the sweep; (b) the step flag
/// lets the kernel cue the TEST service's `session_retire(K1)`, which reaps
/// the owner. KS1 receives no message for (b). N5B holds a second capless
/// owner READ in the queue until after that reap and grant retirement.
fn serve_ks<T: Transport>(
    mut broker: Broker<T>,
    owner: u64,
    helper: u64,
    observe: u64,
) -> Result<(), ()> {
    let case = support::word(KS_CASE);
    if !matches!(case, 1 | 3 | 4 | 5 | KS_N5B | KS_N15 | KS_I5) {
        return Err(());
    }
    if case == KS_I5 {
        // The I5 TEST service exits on the kernel's cue. No request or
        // normal KS verdict is served in this expected-negative profile.
        loop {
            support::tick();
            native::yield_now().map_err(|_| ())?;
        }
    }
    let requests = ReceiveEndpoint::from_handle(endpoint(56)?);
    let owner_reply = SendEndpoint::from_handle(endpoint(64)?);
    let helper_reply = SendEndpoint::from_handle(endpoint(72)?);
    // B I1: the broker's own issuer calls; the kernel gate answers NoSys.
    let _ = native::session_open(0, 0);
    let _ = native::session_set_state(0, 0, 0);
    let _ = native::session_retire(0, 0);
    apply_fixture(&mut broker, 96, Some(observe))?;
    if matches!(case, 3 | 4) {
        return lock_unlock(
            broker,
            (owner, owner_reply),
            (helper, helper_reply),
            observe,
            requests,
        );
    }
    if case == 5 {
        return forged_identity(
            broker,
            (owner, owner_reply),
            (helper, helper_reply),
            observe,
            requests,
        );
    }
    serve_one(&mut broker, observe, requests, (owner, owner_reply), 0)?;
    support::put(KS_LIVE, broker.live_grants(owner));
    support::put(KS_STEP, 1);
    let (gone, code) = wait_client_gone([(helper, helper_reply), (owner, owner_reply)])?;
    if gone != owner {
        return Err(());
    }
    support::put(EXIT_CODE, code as u64);
    support::put(EXIT_PID, gone);
    support::put(KS_GONE, broker.retire_process(owner).map_err(|_| ())?);
    sweep(&mut broker, observe);
    support::put(KS_LIVE + 8, broker.live_grants(owner));
    if case == KS_N5B {
        // The kernel has pinned the queued owner request both before and
        // after session_retire, and opens this gate only after the owner has
        // been reaped. The capless request keeps its original sender PID.
        while support::word(KS_GATE) == 0 {
            support::tick();
            let now = native::monotonic_ticks().map_err(|_| ())?;
            native::ipc_wait(&[], now + 1).map_err(|_| ())?;
        }
        serve_one(&mut broker, observe, requests, (owner, owner_reply), 1)?;
        support::put(KS_STEP, 2);
    }
    deliver(
        &mut broker,
        helper,
        helper_reply,
        &encode_reply(STATUS_GO, &[]),
    )?;
    support::put(40, 1);
    Ok(())
}

/// KS3/KS4: the kernel cues each owner READ after verifying the service's
/// session transition. Each request is followed by a sweep before the next
/// cue. KS3 retains the Locked grant; KS4 retires it after a peer switch.
fn lock_unlock<T: Transport>(
    mut broker: Broker<T>,
    owner: (u64, SendEndpoint),
    (helper, helper_reply): (u64, SendEndpoint),
    observe: u64,
    requests: ReceiveEndpoint,
) -> Result<(), ()> {
    for step in 0..2 {
        // Each READ follows a kernel cue that takes ticks, longer than the
        // spin of `support::receive`: sleep until the request is queued.
        while native::ipc_wait(
            &[WaitCondition::receive(requests)],
            native::monotonic_ticks().map_err(|_| ())? + IPC_WAIT_HORIZON_TICKS,
        )
        .map_err(|_| ())?
            == 0
        {}
        serve_one(&mut broker, observe, requests, owner, step)?;
        support::put(KS_LIVE + step * 8, broker.live_grants(owner.0));
        support::put(KS_STEP, step + 1);
    }
    deliver(
        &mut broker,
        helper,
        helper_reply,
        &encode_reply(STATUS_GO, &[]),
    )?;
    support::put(40, 1);
    Ok(())
}

/// KS5: the helper's real sender PID and user-2 session remain authoritative
/// even though the request claims the owner PID. The owner grant survives.
fn forged_identity<T: Transport>(
    mut broker: Broker<T>,
    owner: (u64, SendEndpoint),
    helper: (u64, SendEndpoint),
    observe: u64,
    requests: ReceiveEndpoint,
) -> Result<(), ()> {
    while native::ipc_wait(
        &[WaitCondition::receive(requests)],
        native::monotonic_ticks().map_err(|_| ())? + IPC_WAIT_HORIZON_TICKS,
    )
    .map_err(|_| ())?
        == 0
    {}
    serve_one(&mut broker, observe, requests, helper, 0)?;
    support::put(KS_LIVE, broker.live_grants(owner.0));
    support::put(KS_STEP, 1);
    deliver(
        &mut broker,
        helper.0,
        helper.1,
        &encode_reply(STATUS_GO, &[]),
    )?;
    support::put(40, 1);
    Ok(())
}

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start() -> ! {
    if run().is_err() {
        support::put(40, 0x101);
    }
    loop {
        support::tick();
        let _ = native::yield_now();
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    support::put(40, 0x1ff);
    loop {
        let _ = native::yield_now();
    }
}
