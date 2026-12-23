//! The other process of a link that can end and start again while this process
//! goes on (docs/implementation/VOLUME-ENDPOINT-BINDINGS.md, 5.3).
use crate::{Handle, SendEndpoint};

/// Startup-page words that only the kernel writes: the number of the change,
/// then the process and the handle to send to it. The number is odd while the
/// kernel writes. The endpoint on which this process receives never changes.
const CHANGE: u64 = 1000;
const PID: u64 = 1008;
const SEND: u64 = 1016;

/// Who is there. Another value than before means: first drop everything of the
/// old process, then work with this one. Look after a message was received and
/// before its sender is checked, so the first message of a new process counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Peer {
    change: u64,
    there: Option<(u64, SendEndpoint)>,
}
impl Peer {
    /// `start` is the process and the handle that the page names at the start,
    /// for a kernel that never fills the words above.
    pub fn read(word: impl Fn(u64) -> u64, start: [u64; 2]) -> Self {
        let change = word(CHANGE);
        let [pid, send] = match change {
            0 => start,
            _ => [word(PID), word(SEND)],
        };
        // Otherwise the words may not belong together. The next look finds
        // another number.
        let whole = change.is_multiple_of(2) && word(CHANGE) == change;
        let there = Handle::from_raw(send).ok().filter(|_| whole && pid != 0);
        Self {
            change,
            there: there.map(|send| (pid, SendEndpoint::from_handle(send))),
        }
    }
    /// 0, which no process has, when nobody is there.
    pub fn pid(&self) -> u64 {
        self.there.map_or(0, |(pid, _)| pid)
    }
    pub fn send(&self) -> Option<SendEndpoint> {
        self.there.map(|(_, send)| send)
    }
}
