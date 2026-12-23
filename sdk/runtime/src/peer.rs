//! The other process of a link that can end and start again while this process
//! goes on (docs/implementation/VOLUME-ENDPOINT-BINDINGS.md, 5.3).
use crate::{Handle, ReceiveEndpoint, SendEndpoint};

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
    /// `word` reads the page as it is now.
    pub fn read(word: impl Fn(u64) -> u64) -> Self {
        let change = word(CHANGE);
        let [pid, send] = [PID, SEND].map(&word);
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

/// Four words. 992 names the language file, and the page ends at 1024.
const STORAGE: u64 = 960;

/// The same for the storage service of an app, with a fourth word for a new endpoint
/// for the replies: a client closes both of its endpoints after a failure, and an
/// answer of the ended service must not reach the next one's client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Storage {
    change: u64,
    pub there: Option<(u64, SendEndpoint, ReceiveEndpoint)>,
}
impl Storage {
    pub fn read(word: impl Fn(u64) -> u64) -> Self {
        let change = word(STORAGE);
        let [pid, send, receive] = [8, 16, 24].map(|at| word(STORAGE + at));
        let whole = change.is_multiple_of(2) && word(STORAGE) == change && pid != 0;
        let there = Handle::from_raw(send)
            .and_then(|send| Ok((send, Handle::from_raw(receive)?)))
            .ok()
            .filter(|(send, receive)| whole && send != receive);
        Self {
            change,
            there: there.map(|(send, receive)| {
                (
                    pid,
                    SendEndpoint::from_handle(send),
                    ReceiveEndpoint::from_handle(receive),
                )
            }),
        }
    }
    /// 1 for the service that the session started with. The kernel gives each service
    /// the same number, so a request for an older one is refused.
    pub fn epoch(&self) -> u64 {
        self.change / 2 + 1
    }
}
