//! Init's handling of apps that end on their own (app-close contract on #1041):
//! init tells the compositor once per compositor with CONTROL
//! `[APP_ENDED, slot, kind]` and stops waiting for that app.
use crate::{
    apps::MAX_APPS,
    boot::{Invalid, CONTROL},
    input::Queue,
};
use nieuw_os_sdk_runtime::{process::ProcessStatus, Error};

/// CONTROL opcode init sends the compositor for an ended app.
pub const APP_ENDED: u8 = 11;
/// A user close request, compositor -> init `[12, slot]`, init -> app `[12]`.
/// This request grants no authority and is not an app-end acknowledgement.
pub const APP_CLOSE_REQUEST: u8 = 12;
/// Init to compositor only. The session remains active: an app did not answer in
/// time, or with a second byte 1 it declined because it asks something first. With a second
/// byte 2 the stop goes on, but an app waits for the disk.
pub const STOP_REFUSED: u8 = 6;
/// With a stop of the compositor, `[9]` or `[10]`: the person was told that changes may be lost
/// and chose to go on. An app that does not close in time no longer keeps the computer on.
pub const ANYWAY: u8 = 0x80;
/// What init still has to tell the compositor about a stop that did not go through.
#[derive(Default)]
pub struct Refusal(Option<&'static [u8]>);
impl Refusal {
    pub fn timed_out(&mut self) {
        self.0 = Some(&[STOP_REFUSED]);
    }
    pub fn declined(&mut self) {
        self.0 = Some(&[STOP_REFUSED, 1]);
    }
    pub fn waits(&mut self) {
        self.0 = Some(&[STOP_REFUSED, 2]);
    }
    /// A new stop, a sign-in or a new display group: the old answer never shows.
    pub fn clear(&mut self) {
        self.0 = None;
    }
    /// A full queue keeps the answer for the next pass. True when nothing waits.
    pub fn send(&mut self, send: impl FnOnce(&[u8]) -> bool) -> bool {
        self.0.take_if(|message| send(message));
        self.0.is_none()
    }
}
/// Init to compositor only: the session is open. Without it a new display stays locked.
/// The last eight bytes are the number of the session; it is 0 without sign-in.
pub const SESSION_OPEN: [u8; 9] = [18, 0, 0, 0, 0, 0, 0, 0, 0];
/// The lock epoch in which init opened the session, from a [`SESSION_OPEN`] with sign-in.
pub fn session_opened(payload: &[u8]) -> Option<u64> {
    let (&[18], epoch) = payload.split_first_chunk::<1>()? else {
        return None;
    };
    let epoch = u64::from_le_bytes(epoch.try_into().ok()?);
    (epoch != 0).then_some(epoch)
}
/// Init to compositor only: a lock is complete, whoever asked for it.
pub const SESSION_LOCKED: [u8; 1] = [19];
/// `[25, slot]` from the compositor: a person wants this ended app again.
pub const OPEN_REQUEST: u8 = 25;
/// `[23, slot, outcome]` from init: 0 it runs, 1 it did not work, 2 too many starts.
pub const OPEN_ANSWER: u8 = 23;
/// Init to compositor only, `[SHOW_APP, slot]`: this app has something for the person, such
/// as a document from Files or a question before the end of the session.
pub const SHOW_APP: u8 = 24;
pub use nieuw_os_sdk_runtime::app_control::{
    stop_check, stop_request, CONTROL_TICKS, DISK_BUSY, STOP_ANSWERED, STOP_CHECK, STOP_LIMIT,
};

/// Decode only the current compositor's bounded request in an ordinary session.
/// The caller rejects transferred capabilities before dispatching any control.
pub fn close_request(
    sender_index: Option<usize>,
    tag: u64,
    payload: &[u8],
    app_count: usize,
    active: bool,
) -> Option<usize> {
    let &[APP_CLOSE_REQUEST, slot] = payload else {
        return None;
    };
    let index = usize::from(slot);
    (active
        && (2..=MAX_APPS).contains(&app_count)
        && sender_index == Some(app_count)
        && tag == CONTROL
        && index < app_count)
        .then_some(index)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Delivery {
    Deliver,
    Wait,
    Refuse,
}

/// Preserve input ordering across the separate app-input and init-control paths.
#[derive(Default)]
pub struct CloseRequests {
    pending: u8,
    waiting_since: Option<u64>,
    refused: bool,
}
impl CloseRequests {
    /// Whether to say that a session action was refused: until the focused app took
    /// its input. The notice covers nothing, so it costs the app no input either.
    pub fn app_is_busy(&mut self, input: &Queue, reply_pending: bool) -> bool {
        self.refused &= input.has_pending() || reply_pending;
        self.refused
    }
    /// Keep the original compositor offer unacknowledged until the last
    /// edit is delivered. A stalled client cannot hold later input forever.
    pub fn before_session_action(
        &mut self,
        now: u64,
        input: &Queue,
        reply_pending: bool,
    ) -> Delivery {
        if self
            .waiting_since
            .is_some_and(|start| now.saturating_sub(start) >= 20)
        {
            self.waiting_since = None;
            self.refused = true;
            return Delivery::Refuse;
        }
        if input.has_pending() || reply_pending {
            self.waiting_since.get_or_insert(now);
            return Delivery::Wait;
        }
        self.waiting_since = None;
        Delivery::Deliver
    }
    pub fn request(&mut self, slot: usize) -> Result<(), Invalid> {
        if slot >= MAX_APPS {
            return Err(Invalid);
        }
        self.pending |= 1 << slot;
        Ok(())
    }
    pub fn has_pending(&self) -> bool {
        self.pending != 0
    }
    pub fn take_ready(
        &mut self,
        slot: usize,
        input: &Queue,
        reply_pending: bool,
        live: bool,
    ) -> bool {
        if slot >= MAX_APPS || self.pending & (1 << slot) == 0 {
            return false;
        }
        if !live {
            self.pending &= !(1 << slot);
            return false;
        }
        if input.has_pending() || reply_pending {
            return false;
        }
        self.pending &= !(1 << slot);
        true
    }
}

/// `kind` for the compositor: 0 for a clean exit with code 0, 1 for any other
/// end (non-zero code, fault, kill). `None` while the app runs.
pub fn kind(status: ProcessStatus) -> Option<u8> {
    match status {
        ProcessStatus::Running => None,
        ProcessStatus::Exited(0) => Some(0),
        _ => Some(1),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// Ask Files whether anything is unsaved, before the first app ends.
    Check,
    /// Send a timed stop request to this app.
    Ask(usize),
    /// The requested app is still running within the response budget.
    Wait,
    /// Cancel an expired power request.
    Refuse,
    /// Every app ended: stop the compositor.
    Done,
}

/// A late [3] cannot be distinguished from a fresh acknowledgement.
/// Only observed exits advance a stop. Each stop request has its own deadline.
/// The apps in `first` go before the others: such an app can refuse for unsaved
/// work and may still need Files, the first of the others, which can refuse too.
/// `checked`: whether Files was asked and said that nothing is unsaved. Without that
/// answer no app ends, so a person who cancels at its question keeps every window.
pub fn next_stop(
    gone: u8,
    asked: u8,
    checked: Option<bool>,
    apps: usize,
    first: u8,
    elapsed: u64,
) -> Stop {
    if (asked != 0 || checking(gone, checked, apps) && checked.is_some())
        && elapsed >= CONTROL_TICKS
    {
        return Stop::Refuse;
    }
    if checking(gone, checked, apps) {
        return if checked.is_none() {
            Stop::Check
        } else {
            Stop::Wait
        };
    }
    match next_app(gone, checked, apps, first) {
        None => Stop::Done,
        Some(i) if asked & 1 << i == 0 => Stop::Ask(i),
        Some(_) => Stop::Wait,
    }
}
fn checking(gone: u8, checked: Option<bool>, apps: usize) -> bool {
    apps != 0 && checked != Some(true) && gone & 1 == 0
}
/// The app that a stop asks now, or waits for.
pub fn next_app(gone: u8, checked: Option<bool>, apps: usize, first: u8) -> Option<usize> {
    let live = |i: &usize| gone & 1 << i == 0;
    if checking(gone, checked, apps) {
        return Some(0);
    }
    let early = (0..apps).find(|i| first & 1 << i != 0 && live(i));
    early.or_else(|| (0..apps).find(live))
}

/// Only after all apps stopped, init may finish when the final compositor
/// message was delivered or the same child is known to have ended.
/// Observe after a failed send so an exit during the send is covered.
pub fn compositor_stop_complete(
    sent: bool,
    observe: impl FnOnce() -> Result<ProcessStatus, Error>,
) -> Result<bool, Error> {
    Ok(sent || kind(observe()?).is_some())
}

/// Allow a busy entropy broker to drain before shutdown. The same 200-tick
/// budget as the control send covers a device reply and a completed lease.
/// Each retry uses the original deadline, even after a long deschedule.
pub fn lock_for_shutdown(
    mut lock: impl FnMut() -> Result<(), Error>,
    mut ticks: impl FnMut() -> Result<u64, Error>,
    mut yield_now: impl FnMut() -> Result<(), Error>,
) -> Result<(), Error> {
    let start = ticks()?;
    loop {
        match lock() {
            Err(error) if error.is_again() => {
                yield_now()?;
                if ticks()?.wrapping_sub(start) >= 200 {
                    return Err(error);
                }
            }
            result => return result,
        }
    }
}
