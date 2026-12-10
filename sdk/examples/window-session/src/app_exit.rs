//! Init's handling of apps that end on their own (app-close contract on #1041):
//! init tells the compositor once per compositor with CONTROL
//! `[APP_ENDED, slot, kind]` and stops waiting for that app.
use nieuw_os_sdk_runtime::process::ProcessStatus;

/// CONTROL opcode init sends the compositor for an ended app.
pub const APP_ENDED: u8 = 11;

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
    /// Send stop request `[5]` to this app.
    Ask(usize),
    /// The asked app has neither acknowledged nor ended yet.
    Wait,
    /// Every app acknowledged or ended: stop the compositor.
    Done,
}

/// Init stops apps one at a time in slot order. `done` holds the apps that
/// acknowledged `[3]` or ended, `asked` those already sent `[5]`.
pub fn next_stop(done: u8, asked: u8, apps: usize) -> Stop {
    match (0..apps).find(|i| done & 1 << i == 0) {
        None => Stop::Done,
        Some(i) if asked & 1 << i == 0 => Stop::Ask(i),
        Some(_) => Stop::Wait,
    }
}
