//! Optional graphical app control protocol. The sender and receiver share the
//! monotonic clock. The app supplies its expected init, tag and notice shape.
use crate::Received;

pub const CONTROL_TICKS: u64 = 200;
/// Init to Files with the send tick, before the first app of a session stop ends: is
/// anything unsaved? Files returns the number alone, or refuses as it refuses a stop.
pub const STOP_CHECK: u8 = 26;
/// From an app that refused a stop: the person saved or discarded, so the stop can go on.
/// After "Cancel" or a failed save it sends nothing.
pub const STOP_ANSWERED: u8 = 27;

/// Reject future timestamps as well as requests init has given up.
pub fn current(sent: u64, now: u64) -> bool {
    now.checked_sub(sent).is_some_and(|age| age < CONTROL_TICKS)
}

pub fn sent(bytes: &[u8]) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.try_into().ok()?))
}

/// Window init to app only. The compositor retains its one-byte stop.
pub fn stop_request(sent: u64) -> [u8; 9] {
    timed(5, sent)
}

pub fn stop_check(sent: u64) -> [u8; 9] {
    timed(STOP_CHECK, sent)
}

fn timed(number: u8, sent: u64) -> [u8; 9] {
    let mut request = [number; 9];
    request[1..].copy_from_slice(&sent.to_le_bytes());
    request
}

/// Diagnostic steps used by the app adapters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u64)]
pub enum Fault {
    Capabilities = 93,
    Invalid = 94,
    Receive = 95,
    Clock = 96,
}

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
/// An app may also accept messages of these fixed sizes, such as a document notice.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub fn receive(
    from: crate::ReceiveEndpoint,
    init: u64,
    tag: u64,
    window_session: bool,
    sizes: &[usize],
) -> Result<Option<Command>, Fault> {
    use crate::native;
    let message = match native::receive(from) {
        Ok(message) => message,
        Err(e) if e.is_again() => return Ok(None),
        Err(_) => return Err(Fault::Receive),
    };
    if message.cap_count() != 0 {
        let _ = native::close_received_caps(&message);
        return Err(Fault::Capabilities);
    }
    if message.sender() != init || message.tag() != tag {
        return Err(Fault::Invalid);
    }
    let timed_stop = match message.payload() {
        [5, bytes @ ..] if window_session => {
            let at = sent(bytes).ok_or(Fault::Invalid)?;
            let now = native::monotonic_ticks().map_err(|_| Fault::Clock)?;
            if !current(at, now) {
                return Ok(None);
            }
            true
        }
        [_] => false,
        bytes if sizes.contains(&bytes.len()) => false,
        _ => return Err(Fault::Invalid),
    };
    Ok(Some(Command {
        message,
        timed_stop,
    }))
}
