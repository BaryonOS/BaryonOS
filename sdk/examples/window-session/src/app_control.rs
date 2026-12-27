//! Shared receiver for the graphical apps. Only init can direct an app to stop.
use super::{fail, support, TAG};
use nieuw_os_sdk_runtime::{native, ReceiveEndpoint, Received};

#[path = "app_stop.rs"]
pub mod stop;

pub struct Command {
    message: Received,
    timed_stop: bool,
}

impl Command {
    pub fn payload(&self) -> &[u8] {
        if self.timed_stop {
            &[5]
        } else {
            self.message.payload()
        }
    }
}

/// A session stop carries its send tick. Standalone supervisors still send [5].
/// An app may also accept a document notice of its own fixed size.
pub fn receive(from: ReceiveEndpoint, init: u64, notice_size: Option<usize>) -> Option<Command> {
    let message = match native::receive(from) {
        Ok(message) => message,
        Err(e) if e.is_again() => return None,
        Err(_) => fail(95),
    };
    if message.cap_count() != 0 {
        let _ = native::close_received_caps(&message);
        fail(93)
    }
    if message.sender() != init || message.tag() != TAG {
        fail(94)
    }
    let timed_stop = match message.payload() {
        [5, bytes @ ..] if support::word(656) == 1 => {
            let at = stop::sent(bytes).unwrap_or_else(|| fail(94));
            let now = native::monotonic_ticks().unwrap_or_else(|_| fail(96));
            if !stop::current(at, now) {
                return None;
            }
            true
        }
        [_] => false,
        bytes if Some(bytes.len()) == notice_size => false,
        _ => fail(94),
    };
    Some(Command {
        message,
        timed_stop,
    })
}
