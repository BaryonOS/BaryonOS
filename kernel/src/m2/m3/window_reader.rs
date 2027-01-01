//! The process that reads the screen for assistive technology, in the product (#1309,
//! ADR-U04-ASSIST-RIGHTS-20261209 items 1 to 4). It runs in every session, so that nothing
//! shows who uses it, and holds one right: `ASSIST_READ` for the session it is bound to.
//!
//! It lives exactly as long as the opening of that session. A lock ends it and frees its
//! pages erased, and the next sign-in starts another, so nothing it knew passes a lock.
use super::*;
use capability_core::ASSIST_READ;

const ELF: &[u8] = include_bytes!(env!("NOS_WINDOW_ASSIST_ELF"));
const _: () = assert!(ASSIST_SLOT == SLOTS && ASSIST_SLOT < MAX);

/// Compositor words (`boot.rs`): its right to ask the kernel who holds `ASSIST_READ`, its
/// send handle to the reader, and where the reader asks. No word names the reader (C5).
const COMP_OBSERVE: u64 = 704;
const COMP_READER: u64 = 712;
const COMP_ASKED: u64 = 968;
/// Reader words (`assist.rs`): its send handle to the compositor, and its receive handle.
const ASK: u64 = 48;
const ANSWERS: u64 = 56;

/// The opening and the compositor for which a reader was started, also when that failed or
/// it ended since.
// shortcut: one start for each opening; give it the attempts of window_services.rs before
// somebody depends on its speech.
static mut STARTED: Option<(preferences::Principal, u64)> = None;
/// The send handle of that compositor to the reader, or 0.
static mut ANSWER: u64 = 0;
/// The right of the present compositor to let a reader send to it.
static mut GRANT: u64 = 0;

/// Every group construction: the new compositor is the only one that may ask the kernel. It
/// gets an endpoint on which only a reader sends, so that a reader that asks without end
/// does not fill the queue of the services.
pub(super) fn observer(s: &State, comp: u64) {
    let e = m4::engine();
    let observe = e.create_session_observe(comp).unwrap();
    // Counted in `GROUP_ENDPOINTS` and `GROUP_NODES`.
    let (asked, grant) = sign_in::ingress(e, comp).unwrap();
    // SAFETY: as in `follow`.
    unsafe { ptr::addr_of_mut!(GRANT).write(grant) };
    put(s, COMP, COMP_OBSERVE, observe);
    put(s, COMP, COMP_ASKED, asked);
}

/// After everything that can open, lock or end a session, before a new display group, and at
/// each tick. A reader belongs to one compositor: it ends with it.
pub(in crate::m2::m3) fn follow(s: &mut State) {
    let screen = &s.processes[COMP];
    let now = preferences::principal()
        .filter(|_| screen.status != Status::Dead)
        .map(|principal| (principal, screen.pid));
    // SAFETY: single CPU, IF=0 and KERNEL held; a plain copy.
    if unsafe { ptr::addr_of!(STARTED).read() } == now {
        #[cfg(feature = "test-window-session-sign-in")]
        seen(s);
        return;
    }
    // SAFETY: as above.
    unsafe { ptr::addr_of_mut!(STARTED).write(now) };
    end(s);
    if let Some((principal, _)) = now {
        let started = start(s, principal.record.key);
        #[cfg(feature = "test-window-session-sign-in")]
        require(started.is_ok(), b"READER_NOT_STARTED");
        // Without it the session goes on.
        let _ = started;
    }
}

/// The reader ended: nothing it sent is read after this, and the compositor loses its
/// handle to it.
pub(super) fn gone(s: &State, how: u8, code: u64) {
    let pid = s.processes[ASSIST_SLOT].pid;
    let e = m4::engine();
    // SAFETY: as in `follow`.
    let answer = unsafe { ptr::replace(ptr::addr_of_mut!(ANSWER), 0) };
    // A compositor that ended took its handles with it, and its successor has another number.
    if answer != 0 && s.processes[COMP].status != Status::Dead {
        put(s, COMP, COMP_READER, 0);
        close_recorded(e, s.processes[COMP].pid, answer);
    }
    e.process_died(pid, how, code);
    e.discard_queued_from(pid);
}

fn end(s: &mut State) {
    if s.processes[ASSIST_SLOT].status == Status::Dead {
        return;
    }
    gone(s, PROCESS_KILLED, 0);
    s.processes[ASSIST_SLOT].status = Status::Dying;
    s.cleanup(ASSIST_SLOT);
    #[cfg(feature = "test-window-session-sign-in")]
    {
        require(holders(ASSIST_READ) == ((0, 0), 0), b"READER_RIGHT_LEFT");
        serial::write(b"WINDOW:READER:ENDED\n");
    }
}

fn start(s: &mut State, key: u64) -> Result<(), Error> {
    let (init, issue) = preferences::issued();
    if m4::engine().issued_session_record(init, issue, key)?.state
        != capability_core::SESSION_ACTIVE
    {
        return Err(Error::Revoked);
    }
    let image = user::parse(ELF).unwrap_or_else(|_| fail(b"EMBEDDED_IMAGE"));
    if user::issue_pid(s.next_pid).is_err()
        || s.free_count() < image.pages + SPAWN_FRAME_MARGIN
        || m4::engine().available_processes() == 0
    {
        return Err(Error::Quota);
    }
    s.spawn_process_from(ASSIST_SLOT, ELF);
    let pid = s.processes[ASSIST_SLOT].pid;
    // Checked above, and nothing came in between.
    m4::engine()
        .register_in_session(pid, init, issue, key)
        .unwrap();
    match connect(s, pid) {
        Ok(_read) => {
            #[cfg(feature = "test-window-session-sign-in")]
            verify(s, pid, _read, key);
            Ok(())
        }
        Err(error) => {
            end(s);
            Err(error)
        }
    }
}

/// The right to read, and one handle each way. The compositor asks the kernel for the right
/// at every message, so a handle alone gives nothing.
fn connect(s: &State, pid: u64) -> Result<u64, Error> {
    let e = m4::engine();
    let read = e.create_assist(pid, ASSIST_READ)?;
    let (answers, grant) = sign_in::ingress(e, pid)?;
    let answer = e.bootstrap_delegate(pid, grant, s.processes[COMP].pid, SEND)?;
    // SAFETY: as in `follow`. First, so that `gone` closes it also after an error below.
    unsafe { ptr::addr_of_mut!(ANSWER).write(answer) };
    e.close(pid, grant)?;
    // SAFETY: as in `follow`.
    let grant = unsafe { ptr::addr_of!(GRANT).read() };
    let ask = e.bootstrap_delegate(s.processes[COMP].pid, grant, pid, SEND)?;
    put(s, ASSIST_SLOT, ASK, ask);
    put(s, ASSIST_SLOT, ANSWERS, answers);
    put(s, COMP, COMP_READER, answer);
    Ok(read)
}

#[cfg(feature = "test-window-session-sign-in")]
fn holders(right: u64) -> ((usize, usize), u64) {
    let mut pids = [0; capability_core::MAX_PROCESSES];
    let count = m4::engine().right_holders(right, &mut pids);
    (count, pids[0])
}

/// TEST: the runner asked for a reader without the right, once; and the reader has a view.
#[cfg(feature = "test-window-session-sign-in")]
static mut TRIAL: (bool, bool) = (false, false);
#[cfg(feature = "test-window-session-sign-in")]
pub(super) fn without_right() {
    // SAFETY: as in `follow`.
    unsafe { ptr::addr_of_mut!(TRIAL.0).write(true) };
}
/// TEST: that the reader got a whole view, and nothing about what is in it.
#[cfg(feature = "test-window-session-sign-in")]
fn seen(s: &State) {
    /// `assist.rs`.
    const READ: u64 = 64;
    let has = s.processes[ASSIST_SLOT].status != Status::Dead && word(s, ASSIST_SLOT, READ) == 1;
    // SAFETY: as in `follow`.
    if unsafe { ptr::replace(ptr::addr_of_mut!(TRIAL.1), has) } != has && has {
        serial::write(b"WINDOW:READER:VIEW\n");
    }
}

/// TEST: the right goes to nobody else, and the reader has only that and its two handles
/// for messages (N-A6, N-A10).
#[cfg(feature = "test-window-session-sign-in")]
fn verify(s: &mut State, pid: u64, read: u64, key: u64) {
    let comp = s.processes[COMP].pid;
    require(
        holders(ASSIST_READ) == ((1, 1), pid)
            && holders(capability_core::ASSIST_ACT).0 == (0, 0)
            && holders(capability_core::SESSION_OBSERVE) == ((1, 1), comp),
        b"READER_CENSUS",
    );
    let (init, issue) = preferences::issued();
    let e = m4::engine();
    let asks = e.endpoint_object(pid, word(s, ASSIST_SLOT, ASK));
    require(
        asks.is_ok()
            && asks == e.endpoint_object(comp, word(s, COMP, COMP_ASKED))
            && asks != Ok(sign_in::services()),
        b"READER_ENDPOINT",
    );
    require(
        e.process_usage(pid).map(|usage| usage.handles) == Ok(3)
            && e.derive(pid, read, ASSIST_READ) == Err(Error::Invalid)
            && e.bootstrap_delegate(pid, read, comp, ASSIST_READ) == Err(Error::Invalid)
            && e.create_assist(pid, ASSIST_READ) == Err(Error::Access)
            // No process of the display belongs to a session.
            && e.create_assist(comp, ASSIST_READ) == Err(Error::Type)
            && e.issued_session_record(init, issue, key)
                .is_ok_and(|record| record.state == capability_core::SESSION_ACTIVE),
        b"READER_RIGHT",
    );
    let observe = word(s, COMP, COMP_OBSERVE);
    let wrong_epoch = s.auth.epoch().wrapping_add(1);
    require(
        // The user of the session stays away from the compositor.
        session::told(s, COMP, session::SESSION_OF, [observe, pid, 0, 0, 0, 0])
            == Some(Error::NoSys)
            && session::told(s, COMP, session::SESSION_QUERY, [observe, key, 0, 0, 0, 0])
                == Some(Error::NoSys)
            // Only the issuer may learn whether it knows the epoch of the lock.
            && session::told(s, COMP, session::SESSION_OPEN, [observe, 1, wrong_epoch, 0, 0, 0])
                == Some(Error::BadHandle),
        b"READER_CALLS",
    );
    // SAFETY: as in `follow`.
    if unsafe { ptr::replace(ptr::addr_of_mut!(TRIAL), (false, false)) }.0 {
        m4::engine().close(pid, read).unwrap();
    }
    serial::write(b"WINDOW:READER:STARTED\n");
}
