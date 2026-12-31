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

/// The opening for which a reader was started, also when that failed or it ended since.
// shortcut: one start for each opening; give it the attempts of window_services.rs before
// somebody depends on its speech.
static mut STARTED: Option<preferences::Principal> = None;

/// After everything that can open, lock or end a session, and at each tick.
pub(in crate::m2::m3) fn follow(s: &mut State) {
    let now = preferences::principal();
    // SAFETY: single CPU, IF=0 and KERNEL held; a plain copy.
    if unsafe { ptr::addr_of!(STARTED).read() } == now {
        return;
    }
    // SAFETY: as above.
    unsafe { ptr::addr_of_mut!(STARTED).write(now) };
    end(s);
    if let Some(principal) = now {
        let started = start(s, principal.record.key);
        #[cfg(feature = "test-window-session-sign-in")]
        require(started.is_ok(), b"READER_NOT_STARTED");
        // Without it the session goes on.
        let _ = started;
    }
}

fn end(s: &mut State) {
    if s.processes[ASSIST_SLOT].status == Status::Dead {
        return;
    }
    let pid = s.processes[ASSIST_SLOT].pid;
    m4::engine().process_died(pid, PROCESS_KILLED, 0);
    s.processes[ASSIST_SLOT].status = Status::Dying;
    s.cleanup(ASSIST_SLOT);
    m4::engine().discard_queued_from(pid);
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
    let e = m4::engine();
    // Checked above, and nothing came in between.
    e.register_in_session(pid, init, issue, key).unwrap();
    match e.create_assist(pid, ASSIST_READ) {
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

#[cfg(feature = "test-window-session-sign-in")]
fn holders(right: u64) -> ((usize, usize), u64) {
    let mut pids = [0; capability_core::MAX_PROCESSES];
    let count = m4::engine().right_holders(right, &mut pids);
    (count, pids[0])
}

/// TEST: the right goes to nobody else and is all that the reader has (N-A6, N-A10).
#[cfg(feature = "test-window-session-sign-in")]
fn verify(s: &State, pid: u64, read: u64, key: u64) {
    require(
        holders(ASSIST_READ) == ((1, 1), pid)
            && holders(capability_core::ASSIST_ACT).0 == (0, 0)
            && holders(capability_core::SESSION_OBSERVE).0 == (0, 0),
        b"READER_CENSUS",
    );
    let comp = s.processes[COMP].pid;
    let (init, issue) = preferences::issued();
    let e = m4::engine();
    require(
        e.process_usage(pid).map(|usage| usage.handles) == Ok(1)
            && e.derive(pid, read, ASSIST_READ) == Err(Error::Invalid)
            && e.bootstrap_delegate(pid, read, comp, ASSIST_READ) == Err(Error::Invalid)
            && e.create_assist(pid, ASSIST_READ) == Err(Error::Access)
            // No process of the display belongs to a session.
            && e.create_assist(comp, ASSIST_READ) == Err(Error::Type)
            && e.issued_session_record(init, issue, key)
                .is_ok_and(|record| record.state == capability_core::SESSION_ACTIVE),
        b"READER_RIGHT",
    );
    serial::write(b"WINDOW:READER:STARTED\n");
}
