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
/// From Files: it waits for the disk, which can need longer than `CONTROL_TICKS` (#2498).
/// While a stop waits for Files, its time starts again.
/// The numbers 28 to 39 on this channel are for the questions of apps.
pub const DISK_BUSY: u8 = 40;

/// A one-byte report from the bound Files process, including the previous SDK.
/// App questions use a complete, longer message even though their range starts at 28.
pub fn disk_busy(op: u8) -> bool {
    matches!(op, DISK_BUSY | 28)
}

/// Reject future timestamps as well as requests init has given up.
pub fn current(sent: u64, now: u64) -> bool {
    now.checked_sub(sent).is_some_and(|age| age < CONTROL_TICKS)
}

/// A stop waits at most this long for the disk, whatever the disk or Files says: a minute
/// in the display before it passes the stop on, and a minute in init.
pub const STOP_LIMIT: u64 = 30 * CONTROL_TICKS;
/// Whether init still waits for the answer to a request. `from` and `told`: the first and
/// the last `DISK_BUSY` of a row without a gap of `CONTROL_TICKS`. A request that came
/// during such a wait is older than `CONTROL_TICKS` and still counts.
/// Init gives up at the latest one answer after `STOP_LIMIT`, so an older request is void.
pub fn waits(sent: u64, now: u64, from: u64, told: u64) -> bool {
    current(sent, now)
        || sent <= told
            && from < sent.saturating_add(CONTROL_TICKS)
            && current(told, now)
            && now - sent < STOP_LIMIT + CONTROL_TICKS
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_reports_keep_the_previous_sdk_opcode() {
        for op in 0..=u8::MAX {
            assert_eq!(disk_busy(op), op == 28 || op == DISK_BUSY);
        }
    }

    #[test]
    fn a_request_counts_as_long_as_init_waits_for_it() {
        // Without a wait for the disk.
        assert!(waits(1000, 1199, 0, 0));
        assert!(!waits(1000, 1200, 0, 0));
        // It came during a wait that began before it, or soon after it.
        assert!(waits(1000, 5000, 600, 4950));
        assert!(waits(1000, 5000, 1199, 4950));
        // Init gave up: before the first word about the disk, or after the last.
        assert!(!waits(1000, 5000, 1200, 4950));
        assert!(!waits(1000, 5000, 600, 4800));
        // A wait that ended before the request says nothing about it.
        assert!(!waits(1000, 1200, 600, 999));
        assert!(!waits(1000, 999, 600, 999));
        // The disk still writes, but init has called the stop off.
        let end = 1000 + STOP_LIMIT + CONTROL_TICKS;
        assert!(waits(1000, end - 1, 600, end - 10));
        assert!(!waits(1000, end, 600, end - 10));
    }
}
