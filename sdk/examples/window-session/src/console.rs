//! TEST only until the sign-in service stands behind the program of the sign-in page (#1717,
//! ADR-SECRET-ENTRY-20261231): what a process does that has the screen and the keyboard only
//! in turns. The kernel decides whose turn it is and refuses the rest by itself.
use core::sync::atomic::{AtomicU64, Ordering};
use nieuw_os_input_client::Transport;
use nieuw_os_sdk_runtime::{
    console::Console, native, Error, Handle, Outgoing, ReceiveEndpoint, Received, SendEndpoint,
    WaitCondition,
};

/// The number of the turn of this process, or 0. One thread.
static TURN: AtomicU64 = AtomicU64::new(0);

fn now() -> Option<Console> {
    native::console().ok()
}
/// The turn that began, and whether it is another one than in the last pass.
pub fn begin(entry: bool) -> Option<(u64, bool)> {
    let now = now().filter(|now| now.clean && now.entry == entry)?;
    let new = TURN.swap(now.number, Ordering::Relaxed) != now.number;
    Some((now.number, new))
}
/// The turn is over, so a refused call says nothing about a fault.
pub fn over() -> bool {
    let turn = TURN.load(Ordering::Relaxed);
    turn == 0 || now().is_none_or(|now| now.number != turn)
}
/// From the next pass on, `begin` calls the same turn new again.
#[allow(dead_code)] // The desktop needs it not.
pub fn lose() {
    TURN.store(0, Ordering::Relaxed);
}

/// `TRIED_MARK` and how often this side tried everything while it had no turn. The runner
/// looks for them in memory.
static TRIED: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
const TRIED_MARK: u64 = u64::from_le_bytes(*b"TRIEDALL");

/// TEST: while the other side has the console, also before that is clean, a side gets the same refusal for everything, also while someone
/// types a password on the other side. `Err`: which attempt gave something else.
pub fn powerless(
    display: Handle,
    send: &[SendEndpoint],
    receive: &[ReceiveEndpoint],
    entry: bool,
) -> Result<(), u64> {
    let before = now();
    // A side may already draw on its own blank screen while the policy still erases.
    let own = before.is_some_and(|now| now.entry == entry);
    if before.is_none_or(|now| own && now.clean) {
        return Ok(());
    }
    let mut count = 0;
    let mut wrong = None;
    let mut same = |same: bool| {
        count += 1;
        if !same && wrong.is_none() {
            wrong = Some(count);
        }
    };
    const NO: Error = Error::Kernel(-8);
    let message = Outgoing::new(0, &[0; 64]).unwrap();
    let mut info = [0; 32];
    if !own {
        same(native::display_info(display, &mut info) == Err(NO));
        same(native::display_begin_frame(display, 1) == Err(NO));
        same(native::display_blit(display, &[0; 32], &[0xff; 1024]) == Err(NO));
        same(native::display_stage_tile(display, &[0; 32], &[0xff; 1024]) == Err(NO));
        same(native::display_present_frame(display, 1, 1) == Err(NO));
        same(native::display_abort_frame(display, 1) == Err(NO));
    }
    // The wait is over at once and says nothing.
    for end in send {
        same(native::send(*end, &message) == Err(NO));
        same(native::ipc_wait(&[WaitCondition::send(*end)], 0) == Ok(0));
    }
    for end in receive {
        same(native::receive(*end).err() == Some(NO));
        same(native::ipc_wait(&[WaitCondition::receive(*end)], 0) == Ok(0));
    }
    TRIED[0].store(TRIED_MARK, Ordering::Relaxed);
    TRIED[1].fetch_add(1, Ordering::Relaxed);
    match wrong {
        // Its turn can begin in the middle.
        Some(attempt) if now() == before => Err(attempt),
        _ => Ok(()),
    }
}

/// The input channel for one turn. It stops waiting when the turn is over, and leaves the
/// two endpoints open for the next.
pub struct Channel;
fn waiting(error: Error) -> Error {
    if error.is_again() && over() {
        Error::Kernel(-9)
    } else {
        error
    }
}
impl Transport for Channel {
    fn send(&mut self, endpoint: SendEndpoint, message: &Outgoing) -> Result<(), Error> {
        native::send(endpoint, message).map_err(waiting)
    }
    fn receive(&mut self, endpoint: ReceiveEndpoint) -> Result<Received, Error> {
        native::receive(endpoint).map_err(waiting)
    }
    fn yield_now(&mut self) -> Result<(), Error> {
        native::yield_now()
    }
    fn close(&mut self, _: Handle) -> Result<(), Error> {
        Ok(())
    }
}
