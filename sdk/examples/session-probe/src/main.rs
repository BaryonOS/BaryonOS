#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! A03 session principal probe: one ELF, four processes (S service, O
//! observer, A app, H helper), role in DATA word 0. TEST fixture only; the
//! protocol and expected codes are docs/implementation/A03-SESSION-KERNEL-FIXTURE.md.
//! A failed check exits with its step number; success writes word 240 = last
//! step and 248 = 1, then exits 0. A never exits: `session_retire` ends it.

#[cfg(not(all(target_arch = "x86_64", target_os = "none")))]
compile_error!("session-probe is only for the Baryon OS x86_64-unknown-none target");

mod support;

use core::arch::{asm, global_asm};
use nieuw_os_sdk_runtime::{
    decode_return, native, Error, Handle, ReceiveEndpoint, Received, SendEndpoint,
};
use nieuw_os_session_probe::*;

global_asm!(
    r#"
.section .text.entry,"ax",@progbits
.global _start
_start:
    cld
    mov rax, rsp
    and eax, 15
    cmp eax, 8
    jne .Lsession_bad_alignment
    jmp session_probe_main
.Lsession_bad_alignment:
    ud2
"#
);

/// Bounded scheduling rounds for one send or receive (EAGAIN + yield).
const BUDGET: usize = 100_000;

fn enter(step: u64) {
    support::put(WORD_STEP, step);
}

fn fail() -> ! {
    native::exit(support::word(WORD_STEP).max(1))
}

fn check(condition: bool) {
    if !condition {
        fail();
    }
}

fn must<T>(value: Result<T, Error>) -> T {
    value.unwrap_or_else(|_| fail())
}

fn refused<T>(value: Result<T, Error>, code: i64) {
    check(matches!(value, Err(Error::Kernel(actual)) if actual == code));
}

/// A copied handle value of another process names nothing (`BadHandle`) or
/// one of the caller's own, unrelated objects (`Type`): both are refusals
/// that grant nothing. Which one depends on the caller's own slot layout.
fn forged_refused<T>(value: Result<T, Error>) {
    check(matches!(value, Err(Error::Kernel(actual)) if actual == BAD_HANDLE || actual == TYPE));
}

/// U04 S3b: the `0xD5` record of `pid`, or, with a second `SESSION_OBSERVE`
/// holder, the census refusal (ACCESS) with nothing written.
fn assist_seen(observe: u64, pid: u64, expected: [u64; 5]) {
    if support::word(WORD_CENSUS) == 0 {
        check(must(native::assist_of(observe, pid)) == expected);
        return;
    }
    let mut out = [u64::MAX; 5];
    refused(
        raw(0xD5, [observe, pid, out.as_mut_ptr() as u64, 0, 0, 0]),
        ACCESS,
    );
    check(out == [u64::MAX; 5]);
}

fn pass() -> ! {
    support::put(WORD_PASSED, 1);
    native::exit(0)
}

fn handle(offset: u64) -> Handle {
    must(Handle::from_raw(support::word(offset)))
}

fn nonzero(offset: u64) -> u64 {
    let value = support::word(offset);
    check(value != 0);
    value
}

// Kept local: the SDK exposes no raw syscall adapter. Only step 3 uses it, for
// the two malformed-argument refusals of 0xD0 that the typed wrapper cannot
// express. Same int80 register contract and `decode_return` as the SDK.
fn raw(number: u64, args: [u64; 6]) -> Result<u64, Error> {
    let mut primary = number;
    let mut secondary = args[2];
    // SAFETY: Same int80 register/memory contract as SDK `native::call`: the
    // kernel preserves every GPR except RAX/RDX. Pointers are passed to the
    // kernel as values and never dereferenced by Rust here.
    unsafe {
        asm!("int 0x80", inout("rax") primary,
            in("rdi") args[0], in("rsi") args[1], inout("rdx") secondary,
            in("r10") args[3], in("r8") args[4], in("r9") args[5],
            options(nostack));
    }
    decode_return(primary as i64, secondary)
}

fn send(to: SendEndpoint, tag: u64, word: Option<u64>) {
    let message = must(outgoing(tag, word));
    for _ in 0..BUDGET {
        match native::send(to, &message) {
            Ok(()) => return,
            Err(error) if error.is_again() => must(native::yield_now()),
            Err(_) => fail(),
        }
    }
    fail()
}

fn receive(from: ReceiveEndpoint) -> Received {
    for _ in 0..BUDGET {
        match native::receive(from) {
            Ok(message) => {
                if message.cap_count() != 0 {
                    let _ = native::close_received_caps(&message);
                    fail();
                }
                return message;
            }
            Err(error) if error.is_again() => must(native::yield_now()),
            Err(_) => fail(),
        }
    }
    fail()
}

/// One message with `tag` from exactly `sender`; returns its NEWKEY word.
fn expect(from: ReceiveEndpoint, sender: u64, tag: u64) -> Option<u64> {
    let message = receive(from);
    check(message.sender() == sender);
    must(incoming(&message, tag))
}

struct Peer {
    to: SendEndpoint,
    from: ReceiveEndpoint,
    pid: u64,
}

impl Peer {
    fn ack(&self) {
        check(expect(self.from, self.pid, ACK).is_none());
    }
}

/// S: the labelled TEST session service holding `SESSION_ISSUE`.
fn service() -> ! {
    enter(4);
    let issue = handle(WORD_AUTHORITY).raw();
    let key = nonzero(WORD_KEY);
    let app = nonzero(WORD_TARGET);
    let to = SendEndpoint::from_handle(handle(WORD_SEND));
    let from = ReceiveEndpoint::from_handle(handle(WORD_RECV));
    // A_READY and O_READY in any order; the observer is the other sender.
    let mut app_ready = false;
    let mut observer = 0;
    for _ in 0..2 {
        let message = receive(from);
        if message.tag() == A_READY && !app_ready {
            check(message.sender() == app);
            check(must(incoming(&message, A_READY)).is_none());
            app_ready = true;
        } else if message.tag() == O_READY && observer == 0 {
            check(unknown_peer(message.sender(), &[app]));
            check(must(incoming(&message, O_READY)).is_none());
            observer = message.sender();
        } else {
            fail();
        }
    }
    check(app_ready && observer != 0);
    let o = Peer {
        to,
        from,
        pid: observer,
    };
    refused(native::session_of(issue, app), TYPE);
    refused(native::session_open(issue, 0), INVALID);
    refused(native::session_set_state(issue, key, 9), INVALID);
    check(must(native::session_set_state(issue, key, STATE_LOCKED)) == 0);
    send(o.to, LOCKED, None);
    o.ack();

    enter(5);
    check(must(native::session_set_state(issue, key, STATE_ACTIVE)) == 1);
    send(o.to, UNLOCKED, None);
    o.ack();

    enter(6);
    check(must(native::session_retire(issue, key)) == 1);
    refused(native::session_retire(issue, key), REVOKED);
    send(o.to, RETIRED, None);
    o.ack();

    enter(7);
    let reopened = must(native::session_open(issue, USER));
    check(reopened == REOPENED_KEY);
    send(o.to, NEWKEY, Some(reopened));
    o.ack();
    pass()
}

/// O: the broker stand-in holding `SESSION_OBSERVE`.
fn observer() -> ! {
    enter(3);
    let observe = handle(WORD_AUTHORITY).raw();
    let key = nonzero(WORD_KEY);
    let app = nonzero(WORD_TARGET);
    let helper = nonzero(WORD_HELPER_PID);
    let own = nonzero(WORD_OWN_PID);
    let to = SendEndpoint::from_handle(handle(WORD_SEND));
    let from = ReceiveEndpoint::from_handle(handle(WORD_RECV));
    // H waits for O's release below, so it is live and unbound here.
    refused(native::session_of(observe, helper), TYPE);
    check(must(native::session_of(observe, app)) == record(key, STATE_ACTIVE, 0));
    check(must(native::session_query(observe, key)) == record(key, STATE_ACTIVE, 0));
    refused(native::session_of(observe, own), TYPE);
    refused(native::session_of(observe, ABSENT_PID), CLOSED);
    for stale in stale_keys(key) {
        refused(native::session_query(observe, stale), REVOKED);
    }
    refused(native::session_open(observe, USER), TYPE);
    // A refused call writes nothing: the sentinel buffer must stay intact.
    let mut out = [u64::MAX; 5];
    let pointer = out.as_mut_ptr() as u64;
    refused(raw(0xD0, [observe, app, pointer, 1, 0, 0]), INVALID);
    check(out == [u64::MAX; 5]);
    refused(raw(0xD0, [observe, app, 0, 0, 0, 0]), FAULT);
    // U04 S3b: 0xD5 exists only where the fixture granted an ASSIST right;
    // its refusals are exactly those of 0xD0 for the same inputs.
    let assist = support::word(WORD_ASSIST);
    if assist == 0 {
        // NoSys before argument validation, for malformed calls too.
        refused(native::assist_of(observe, app), NO_SYS);
        refused(raw(0xD5, [observe, app, pointer, 0, 1, 0]), NO_SYS);
        refused(raw(0xD5, [observe, app, 0, 0, 0, 0]), NO_SYS);
        check(out == [u64::MAX; 5]);
    } else {
        assist_seen(observe, app, assist_record(assist, key, STATE_ACTIVE, 0));
        refused(native::assist_of(observe, helper), TYPE);
        refused(native::assist_of(observe, own), TYPE);
        refused(native::assist_of(observe, ABSENT_PID), CLOSED);
        // Engine refusals also write nothing.
        refused(raw(0xD5, [observe, helper, pointer, 0, 0, 0]), TYPE);
        check(out == [u64::MAX; 5]);
        for unused in [[1, 0, 0], [0, 1, 0], [0, 0, 1]] {
            refused(
                raw(
                    0xD5,
                    [observe, app, pointer, unused[0], unused[1], unused[2]],
                ),
                INVALID,
            );
        }
        check(out == [u64::MAX; 5]);
        refused(raw(0xD5, [observe, app, 0, 0, 0, 0]), FAULT);
    }
    // H stays live (blocked on its endpoint) until this release, so its
    // unbound check above can only answer Type.
    send(
        SendEndpoint::from_handle(handle(WORD_HELPER_SEND)),
        ACK,
        None,
    );
    send(to, O_READY, None);

    enter(5);
    let message = receive(from);
    let service = message.sender();
    check(unknown_peer(service, &[own, app, helper]));
    check(must(incoming(&message, LOCKED)).is_none());
    let s = Peer {
        to,
        from,
        pid: service,
    };
    check(must(native::session_of(observe, app)) == record(key, STATE_LOCKED, 0));
    // LOCK is visible on every use; the mask itself does not change.
    if assist != 0 {
        assist_seen(observe, app, assist_record(assist, key, STATE_LOCKED, 0));
    }
    send(s.to, ACK, None);
    check(expect(s.from, s.pid, UNLOCKED).is_none());
    check(must(native::session_of(observe, app)) == record(key, STATE_ACTIVE, 1));
    // UNLOCK starts a new epoch, so anything read before the lock is stale.
    if assist != 0 {
        assist_seen(observe, app, assist_record(assist, key, STATE_ACTIVE, 1));
    }
    send(s.to, ACK, None);

    enter(6);
    check(expect(s.from, s.pid, RETIRED).is_none());
    refused(native::session_of(observe, app), CLOSED);
    if assist != 0 {
        refused(native::assist_of(observe, app), CLOSED);
    }
    refused(native::session_query(observe, key), REVOKED);
    send(s.to, ACK, None);

    enter(7);
    let reopened = expect(s.from, s.pid, NEWKEY).unwrap_or_else(|| fail());
    check(reopened != 0 && reopened != key);
    check(must(native::session_query(observe, reopened)) == record(reopened, STATE_ACTIVE, 0));
    refused(native::session_query(observe, key), REVOKED);
    send(s.to, ACK, None);
    pass()
}

/// A: bound to session K, no session rights. It is never sent to, so it
/// stays in its receive loop until `session_retire` ends it in step 6.
fn app() -> ! {
    enter(1);
    let forged = handle(WORD_TARGET).raw();
    let to = SendEndpoint::from_handle(handle(WORD_SEND));
    let from = ReceiveEndpoint::from_handle(handle(WORD_RECV));
    forged_refused(native::session_open(forged, USER));
    // The fixture gives A no own-PID word (104 is zero for A); the forged
    // handle is refused before the PID is examined.
    forged_refused(native::session_of(forged, support::word(WORD_OWN_PID)));
    // The ASSIST holder cannot query anyone: a forged observe handle is
    // refused, and its own ASSIST handle is not SESSION_OBSERVE.
    if support::word(WORD_ASSIST) == 0 {
        refused(native::assist_of(forged, 0), NO_SYS);
    } else {
        forged_refused(native::assist_of(forged, 0));
        refused(native::assist_of(handle(WORD_ASSIST_HANDLE).raw(), 0), TYPE);
    }
    send(to, A_READY, None);
    loop {
        match native::receive(from) {
            Err(error) if error.is_again() => must(native::yield_now()),
            _ => fail(),
        }
    }
}

/// H: unbound, no session rights; presents only a forged copy of S's issue
/// handle value.
fn helper() -> ! {
    enter(2);
    let forged = handle(WORD_TARGET).raw();
    forged_refused(native::session_open(forged, USER));
    // H has no key word (64 is zero for H); the forged handle is refused first.
    forged_refused(native::session_query(forged, support::word(WORD_KEY)));
    // Stay live until O has checked that H is unbound (no scheduling race).
    let from = ReceiveEndpoint::from_handle(handle(WORD_RECV));
    check(expect(from, nonzero(WORD_OBSERVER_PID), ACK).is_none());
    pass()
}

#[no_mangle]
pub extern "C" fn session_probe_main() -> ! {
    support::put(WORD_STEP, 0);
    support::put(WORD_PASSED, 0);
    let role = support::word(WORD_ROLE);
    // The first step of each role, so a startup failure exits nonzero.
    enter(match role {
        ROLE_SERVICE => 4,
        ROLE_OBSERVER => 3,
        ROLE_APP => 1,
        ROLE_HELPER => 2,
        _ => 1,
    });
    must(native::check_abi());
    match role {
        ROLE_SERVICE => service(),
        ROLE_OBSERVER => observer(),
        ROLE_APP => app(),
        ROLE_HELPER => helper(),
        _ => fail(),
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    fail()
}
