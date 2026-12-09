#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! A03 broker client. One ELF, two processes: role 1 is the owner app, role 2
//! is a hostile helper that claims the owner's identity in every request,
//! including a forged RETIRE and a read after the owner has exited.
//! Role 3 (A03 slice 1 ask cases only) is the TEST dialog stub, see `dialog`.
//! Role 4 (A03 KS builds only, #536) is the TEST session service, see
//! `service`; word 88 non-zero selects the KS scripts of the owner and helper
//! (KS3: word 96 is the owner's kernel cue).
//!
//! Startup words (kernel bootstrap): 0 role, 16 end-by-fault flag (owner, case
//! `test-task-grant-fault`), 56 reply receive handle, 64 request send handle,
//! 176 broker PID, 184 owner PID (the claimed actor); 80 ask flag (owner, ask
//! cases only: `OP_ASK` for READ until close where the fixture grants were).
//! Local diagnostics: 192.. one reply status per step, 320/328 the bytes of
//! the last successful read, 344.. one status per `OP_ASK` (outside the step
//! words). The kernel checks them against the broker log.

#[cfg(not(all(target_arch = "x86_64", target_os = "none")))]
compile_error!("task-grant-client is only for the Baryon OS x86_64-unknown-none target");

mod session_probe;
mod support;

use nieuw_os_sdk_runtime::{
    native, Error as RuntimeError, Handle, ReceiveEndpoint, SendEndpoint, WaitCondition,
    IPC_WAIT_HORIZON_TICKS,
};
use nieuw_os_task_grant_broker_example::dialog::{
    decode_prompt, encode_ask, encode_decision, Decision, OP_ASK, SESSION_ACTIVE, SESSION_LOCKED,
    VERDICT_ALLOW, VERDICT_DENY,
};
use nieuw_os_task_grant_broker_example::{
    decode_reply, encode_request, Request, DATA_MAX, DURATION_UNTIL_CLOSE, OBJECT_ONE, OBJECT_TWO,
    OP_CLOSE, OP_READ, OP_RETIRE, OP_WRITE, RIGHT_READ, STATUS_GO, STATUS_OK, STATUS_RESUME, TAG,
};

const OWNER: u64 = 1;
const HELPER: u64 = 2;
const DIALOG: u64 = 3;
const SERVICE: u64 = 4;
/// KS (#536): the kernel-written case the owner and helper scripts follow.
const KS_CASE: u64 = 88;
const KS_N5B: u64 = 0x5b;
const KS_N15: u64 = 0x15;
const KS_I5: u64 = 0x1f;
/// KS3 owner word: the kernel's cue for its next READ.
const KS_CUE: u64 = 96;
/// KS service word: the case its cues belong to.
const SERVICE_CASE: u64 = 128;
/// Dialog words (kernel bootstrap, ask cases): 56 PROMPT receive, 64 DECISION
/// send, 72 its `SESSION_OBSERVE` handle, 176 broker PID, 184 scripted verdict
/// (0: silent, it logs every prompt and never answers; timeout case D3).
const DIALOG_OBSERVE: u64 = 72;
const VERDICT: u64 = 184;
/// Dialog evidence: 192 prompts answered, 200.. one entry per prompt (first
/// eight), 272 prompts whose session check failed (answered with deny).
const PROMPTS: u64 = 192;
const PROMPT_LOG: u64 = 200;
const PROMPT_LOG_LEN: u64 = 8;
const SESSION_MISMATCH: u64 = 272;
/// Owner words (ask cases): the ask flag and the `OP_ASK` statuses.
const ASK_FLAG: u64 = 80;
const ASK_STATUS: u64 = 344;

struct Client {
    requests: SendEndpoint,
    replies: ReceiveEndpoint,
    broker: u64,
    claimed_actor: u64,
    step: u64,
    asks: u64,
}

// The reply copy below splits the data into two 8-byte words.
const _: () = assert!(DATA_MAX == 16);

impl Client {
    /// Accepts only a well-formed reply whose kernel-supplied sender is the broker.
    fn reply(&mut self) -> Result<u64, ()> {
        let message = support::receive(self.replies)?;
        if message.cap_count() != 0 || message.sender() != self.broker || message.tag() != TAG {
            let _ = native::close_received_caps(&message);
            return Err(());
        }
        let (status, data, length) = decode_reply(message.payload()).ok_or(())?;
        if status == STATUS_OK && length != 0 {
            let mut words = [0u8; DATA_MAX];
            words[..length].copy_from_slice(&data[..length]);
            let mut first = [0; 8];
            let mut second = [0; 8];
            first.copy_from_slice(&words[..8]);
            second.copy_from_slice(&words[8..]);
            support::put(320, u64::from_le_bytes(first));
            support::put(328, u64::from_le_bytes(second));
        }
        support::put(192 + self.step * 8, status);
        self.step += 1;
        Ok(status)
    }

    fn call(&mut self, op: u64, object: u64) -> Result<u64, ()> {
        let request = Request {
            op,
            object,
            claimed_actor: self.claimed_actor,
        };
        support::send(self.requests, TAG, &encode_request(request))?;
        self.reply()
    }

    /// `OP_ASK` for READ until close on object 1. Its status goes to the ask
    /// words, not the step words (those stop at 264; 272.. is N2 evidence).
    fn ask(&mut self) -> Result<(), ()> {
        let request = Request {
            op: OP_ASK,
            object: OBJECT_ONE,
            claimed_actor: encode_ask(RIGHT_READ, DURATION_UNTIL_CLOSE),
        };
        support::send(self.requests, TAG, &encode_request(request))?;
        let message = support::receive(self.replies)?;
        if message.cap_count() != 0 || message.sender() != self.broker || message.tag() != TAG {
            let _ = native::close_received_caps(&message);
            return Err(());
        }
        let (status, _, _) = decode_reply(message.payload()).ok_or(())?;
        support::put(ASK_STATUS + self.asks * 8, status);
        self.asks += 1;
        Ok(())
    }

    fn wait(&mut self, signal: u64) -> Result<(), ()> {
        if self.reply()? == signal {
            Ok(())
        } else {
            Err(())
        }
    }
}

/// TEST dialog stub, not the U-owned trusted dialog: it shows nothing and
/// asks no user. It answers every well-formed PROMPT from the broker with the
/// kernel-scripted verdict, after checking the prompt's requester against its
/// own session record; a mismatch is answered with deny. It never exits: the
/// kernel ends it with the broker and the volume service.
fn dialog() -> Result<(), ()> {
    let handle = |offset| Handle::from_raw(support::word(offset)).map_err(|_| ());
    let prompts = ReceiveEndpoint::from_handle(handle(56)?);
    let decisions = SendEndpoint::from_handle(handle(64)?);
    let observe = support::word(DIALOG_OBSERVE);
    let broker = support::word(176);
    let verdict = support::word(VERDICT);
    if observe == 0 || broker == 0 || !matches!(verdict, 0 | VERDICT_ALLOW | VERDICT_DENY) {
        return Err(());
    }
    loop {
        support::tick();
        let message = match native::receive(prompts) {
            Ok(message) => message,
            Err(error) if error.is_again() => {
                // Sleep until a prompt is queued or the wait horizon passes.
                let now = native::monotonic_ticks().map_err(|_| ())?;
                native::ipc_wait(
                    &[WaitCondition::receive(prompts)],
                    now + IPC_WAIT_HORIZON_TICKS,
                )
                .map_err(|_| ())?;
                continue;
            }
            Err(_) => return Err(()),
        };
        // Only the broker may prompt; anything else gets no answer.
        if message.cap_count() != 0 || message.sender() != broker || message.tag() != TAG {
            let _ = native::close_received_caps(&message);
            continue;
        }
        let Some(prompt) = decode_prompt(message.payload()) else {
            continue;
        };
        let bound = native::session_of(observe, prompt.requester).is_ok_and(|record| {
            record[0] == prompt.session_key
                && record[1] == prompt.user
                && record[2] == SESSION_ACTIVE
        });
        if !bound {
            support::put(SESSION_MISMATCH, support::word(SESSION_MISMATCH) + 1);
        }
        let allow = bound && verdict == VERDICT_ALLOW;
        let decision = Decision {
            nonce: prompt.nonce,
            verdict: if allow { VERDICT_ALLOW } else { VERDICT_DENY },
            rights: if allow { prompt.rights } else { 0 },
            duration: if allow { prompt.duration } else { 0 },
        };
        let answered = support::word(PROMPTS);
        if answered < PROMPT_LOG_LEN {
            support::put(
                PROMPT_LOG + answered * 8,
                (prompt.requester << 32)
                    | ((prompt.object & 0xff) << 16)
                    | ((prompt.rights & 0xff) << 8)
                    // Silent (0): no verdict was sent.
                    | if verdict == 0 { 0 } else { decision.verdict },
            );
        }
        support::put(PROMPTS, answered + 1);
        if verdict != 0 {
            support::send(decisions, TAG, &encode_decision(&decision))?;
        }
    }
}

/// A03 KS TEST session service (role 4, slot 5), not the product session
/// service: it authenticates nobody. It is the single `SESSION_ISSUE` holder
/// and performs one kernel-cued step at a time; it never exits (B I5).
/// Words (kernel bootstrap): 56 its issue handle, 64/72 the owner's and
/// helper's keys, 104/112 the manifest users (I6), 80 the cue, 128 the case,
/// 160 the I5 fault-mutant switch (1: #UD instead of exit on the same cue).
/// Evidence: 88 the last step done, 96 its kernel code (0 on success), 120
/// its value.
fn service() -> Result<(), ()> {
    let case = support::word(SERVICE_CASE);
    let issue = support::word(56);
    let keys = [support::word(64), support::word(72)];
    if issue == 0 || keys.contains(&0) {
        return Err(());
    }
    if case == KS_I5 {
        // TEST-only: the kernel checks that this live process is the
        // boot-placed issuer before it permits one real exit syscall.
        support::put(152, 1);
        loop {
            if support::word(80) == 1 {
                // I5 fault mutant: the same cue ends in #UD, not `exit`.
                if support::word(160) == 1 {
                    fault();
                }
                return Ok(());
            }
            support::tick();
            let now = native::monotonic_ticks().map_err(|_| ())?;
            native::ipc_wait(&[], now + 1).map_err(|_| ())?;
        }
    }
    let mut done = 0;
    loop {
        let cue = support::word(80);
        if cue > done {
            let result = match (case, cue) {
                // KS1: sign-out of the owner's session.
                (1 | KS_N5B, 1) => native::session_retire(issue, keys[0]),
                // N15: the owner has exited normally. K1 remains Active but
                // empty, so retirement returns zero and frees its slot in
                // the same syscall. Reopen only the manifest's owner user.
                (KS_N15, 1) => (|| -> Result<u64, RuntimeError> {
                    let killed = native::session_retire(issue, keys[0])?;
                    support::put(136, killed);
                    let reopened = native::session_open(issue, support::word(104))?;
                    support::put(144, reopened);
                    Ok(reopened)
                })(),
                // KS3: lock, then unlock, the owner's session.
                (3, 1) => native::session_set_state(issue, keys[0], SESSION_LOCKED),
                (3, 2) => native::session_set_state(issue, keys[0], SESSION_ACTIVE),
                // KS4(a): K1 locks, then K2's Locked -> Active transition
                // advances K1's switch epoch. K2 was already Active at boot.
                (4, 1) => native::session_set_state(issue, keys[0], SESSION_LOCKED)
                    .and_then(|_| native::session_set_state(issue, keys[1], SESSION_LOCKED))
                    .and_then(|_| native::session_set_state(issue, keys[1], SESSION_ACTIVE)),
                // KS4(b): switch back to K1 without restoring its old grant.
                (4, 2) => native::session_set_state(issue, keys[1], SESSION_LOCKED)
                    .and_then(|_| native::session_set_state(issue, keys[0], SESSION_ACTIVE)),
                _ => return Err(()),
            };
            let (code, value) = match result {
                Ok(value) => (0, value),
                Err(RuntimeError::Kernel(code)) => (code as u64, 0),
                Err(_) => (1, 0),
            };
            support::put(96, code);
            support::put(120, value);
            done = cue;
            support::put(88, done);
        }
        support::tick();
        let now = native::monotonic_ticks().map_err(|_| ())?;
        native::ipc_wait(&[], now + 1).map_err(|_| ())?;
    }
}

/// B I1: an app's own issuer calls; the kernel gate answers NoSys.
fn issuer_negatives() {
    let _ = native::session_open(0, 0);
    let _ = native::session_set_state(0, 0, 0);
    let _ = native::session_retire(0, 0);
}

/// KS5: the helper has neither SESSION_OBSERVE nor a valid observe handle.
/// A forged generation with handle 0 fails at handle lookup; its own reply
/// endpoint is a live handle of the wrong object type. Neither tests stale
/// generation rejection, which requires an authorized observer.
fn ks5_query_negatives(client: &Client) -> Result<(), ()> {
    let key = support::word(104);
    if key == 0 {
        return Err(());
    }
    let kernel_code = |result: Result<[u64; 5], RuntimeError>| match result {
        Err(RuntimeError::Kernel(code)) => code as u64,
        _ => 0,
    };
    support::put(
        560,
        kernel_code(native::session_query(0, key ^ (1u64 << 32))),
    );
    support::put(
        568,
        kernel_code(native::session_query(client.replies.handle().raw(), key)),
    );
    Ok(())
}

/// KS3/KS4: sleeps until the kernel's cue word reaches `step`.
fn cue(step: u64) -> Result<(), ()> {
    while support::word(KS_CUE) < step {
        support::tick();
        let now = native::monotonic_ticks().map_err(|_| ())?;
        native::ipc_wait(&[], now + 1).map_err(|_| ())?;
    }
    Ok(())
}

/// KS1: the owner never ends itself; the service's retirement reaps it.
/// KS3/KS4: it parks after its two READs; the kernel ends it at teardown.
fn park() -> ! {
    loop {
        support::tick();
        let now = native::monotonic_ticks().unwrap_or(0);
        let _ = native::ipc_wait(&[], now + IPC_WAIT_HORIZON_TICKS);
    }
}

fn run() -> Result<(), ()> {
    native::check_abi().map_err(|_| ())?;
    let role = support::word(0);
    if role == DIALOG {
        return dialog();
    }
    if role == SERVICE {
        return service();
    }
    let mut client = Client {
        requests: SendEndpoint::from_handle(Handle::from_raw(support::word(64)).map_err(|_| ())?),
        replies: ReceiveEndpoint::from_handle(Handle::from_raw(support::word(56)).map_err(|_| ())?),
        broker: support::word(176),
        claimed_actor: support::word(184),
        step: 0,
        asks: 0,
    };
    if client.broker == 0 || client.claimed_actor == 0 {
        return Err(());
    }
    // Outcomes are recorded, not judged here: the kernel compares them with
    // the broker's own log for the selected profile.
    let ks = support::word(KS_CASE);
    match role {
        OWNER | HELPER if ks == KS_I5 => park(),
        // N15 needs K1 Active with no bound process: the owner receives its
        // first READ and exits normally before the TEST service is cued.
        OWNER if ks == KS_N15 => {
            issuer_negatives();
            client.call(OP_READ, OBJECT_ONE)?;
        }
        // N5B: a second capless READ is queued before the TEST service
        // retires K1. The broker's separate gate prevents an early dequeue.
        OWNER if ks == KS_N5B => {
            issuer_negatives();
            client.call(OP_READ, OBJECT_ONE)?;
            support::send(
                client.requests,
                TAG,
                &encode_request(Request {
                    op: OP_READ,
                    object: OBJECT_ONE,
                    claimed_actor: client.claimed_actor,
                }),
            )?;
            support::put(584, 1);
            park()
        }
        // KS1 (#536): the owner's READ on the setup grant, then it waits for
        // its reaping; the helper waits for the broker's GO after it.
        OWNER if ks == 1 => {
            issuer_negatives();
            client.call(OP_READ, OBJECT_ONE)?;
            park()
        }
        // KS3 (#536): READ (a) on the Locked session, READ (b) after the
        // unlock, each on the kernel's cue; the kernel judges both statuses.
        OWNER if matches!(ks, 3 | 4) => {
            issuer_negatives();
            for step in 1..=2 {
                cue(step)?;
                client.call(OP_READ, OBJECT_ONE)?;
            }
            park()
        }
        OWNER if ks == 5 => {
            issuer_negatives();
            park()
        }
        HELPER if ks == 5 => {
            issuer_negatives();
            ks5_query_negatives(&client)?;
            client.call(OP_READ, OBJECT_ONE)?;
            client.wait(STATUS_GO)?;
            support::put(576, 1);
            park()
        }
        HELPER if matches!(ks, 1 | 3 | 4 | KS_N5B | KS_N15) => {
            issuer_negatives();
            client.wait(STATUS_GO)?;
        }
        _ if ks != 0 => return Err(()),
        OWNER => {
            let asks = support::word(ASK_FLAG) == 1;
            if asks {
                client.ask()?;
            }
            client.call(OP_READ, OBJECT_ONE)?;
            client.call(OP_WRITE, OBJECT_ONE)?;
            client.call(OP_READ, OBJECT_TWO)?;
            client.wait(STATUS_RESUME)?;
            client.call(OP_READ, OBJECT_ONE)?;
            client.call(OP_CLOSE, OBJECT_ONE)?;
            client.call(OP_READ, OBJECT_ONE)?;
            if asks {
                client.ask()?;
            }
            // Second fixture grant (or ask), then a read after the helper's forged
            // RETIRE; ending afterwards closes this process's reply endpoint,
            // which is how the broker learns of the exit (owner option A).
            client.call(OP_READ, OBJECT_ONE)?;
            client.wait(STATUS_RESUME)?;
            client.call(OP_READ, OBJECT_ONE)?;
            if support::word(16) == 1 {
                fault();
            }
        }
        HELPER => {
            session_probe::helper();
            client.wait(STATUS_GO)?;
            if support::word(ASK_FLAG) == 1 {
                client.ask()?;
            }
            client.call(OP_READ, OBJECT_ONE)?;
            client.call(OP_CLOSE, OBJECT_ONE)?;
            client.wait(STATUS_GO)?;
            client.call(OP_RETIRE, OBJECT_ONE)?;
            // Released only after the broker retired the exited owner.
            client.wait(STATUS_GO)?;
            client.call(OP_READ, OBJECT_ONE)?;
        }
        _ => return Err(()),
    }
    Ok(())
}

/// A03-T2c-3 fault case: end by a ring-3 #UD instead of `exit`, so the kernel
/// reaches the shared fault cleanup path rather than the exit syscall.
fn fault() -> ! {
    // SAFETY: `ud2` touches no memory or registers; it raises #UD, which the
    // kernel handles by terminating this process. Execution never continues.
    unsafe { core::arch::asm!("ud2", options(noreturn, nomem, nostack)) }
}

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start() -> ! {
    match run() {
        Ok(()) => native::exit(0),
        Err(_) => native::exit(1),
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    native::exit(2)
}
