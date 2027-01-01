//! How an application hands the tree of its window to the compositor (slice S3 of
//! `docs/implementation/U04-ACCESSIBILITY-BROKER.md`, section 6). Pure data: nothing sends
//! these messages yet.
//!
//! One message is one piece of a tree, and every piece gets one answer, so an application
//! that waits for it has at most one message in the queue that it shares. [`Desk`] does not
//! see that queue: who receives the messages tells it what came out ([`Desk::received`]) and
//! which message was one too many ([`Desk::extra`]). The answers say nothing about a reader:
//! an application must not learn that somebody uses assistive technology.
//!
//! ```text
//!   off  size  field (little-endian)
//!    0    4    "SEM1"
//!    4    2    version, 1
//!    6    2    1 for a piece, 0x8001 for its answer
//!    8    8    0
//!   16    8    epoch of the surface, so that a tree belongs to one size of the window
//!   24    8    generation of the tree, newer for each tree of a process, never 0
//!   32    8    0
//!   40    4    offset of the piece
//!   44    4    bytes of the whole tree; in an answer a `Status`
//!   48         at most CHUNK bytes of the tree; nothing in an answer
//! ```
use super::{check, ensure, Assembler, Error, CHUNK};

pub const TAG: u64 = u64::from_le_bytes(*b"SEM1TREE");
pub const HEADER: usize = 48;
pub const MESSAGE: usize = HEADER + CHUNK;
/// The largest tree of an application. The fullest window of Spreadsheets in its tests
/// takes 37,969 bytes.
pub const ROOM: usize = 64 * 1024;
/// Time after any piece before another tree may begin, in ticks of 10 ms.
pub const PAUSE: u64 = 5;
/// A tree without its next piece ends this long after the last one, as a refused one does.
pub const STALL: u64 = 100;
/// Ten seconds from the first accepted piece, including replacement generations.
const DELIVERY: u64 = 1_000;
/// The most messages that one endpoint of the kernel holds; a test of Sheets compares them.
pub const QUEUE: u8 = 20;
const PIECE: u16 = 1;
const ANSWER: u16 = 1 | 1 << 15;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Status {
    Taken = 0,
    /// The window is not the active one, or has another size now. The application sends
    /// its tree again when it gets the focus or has drawn that size.
    Away = 1,
    /// Too early: within `PAUSE` of the piece before, or right after the window became the
    /// active one. This piece may come again after `PAUSE`.
    Soon = 2,
    /// This tree is over and nothing of it is left. A newer one may come after `PAUSE`.
    Refused = 3,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Header {
    epoch: u64,
    generation: u64,
    offset: u32,
    /// The bytes of the whole tree, or a status.
    last: u32,
}
impl Header {
    fn encode(self, operation: u16) -> [u8; HEADER] {
        let mut out = [0; HEADER];
        out[..4].copy_from_slice(b"SEM1");
        out[4..6].copy_from_slice(&1u16.to_le_bytes());
        out[6..8].copy_from_slice(&operation.to_le_bytes());
        out[16..24].copy_from_slice(&self.epoch.to_le_bytes());
        out[24..32].copy_from_slice(&self.generation.to_le_bytes());
        out[40..44].copy_from_slice(&self.offset.to_le_bytes());
        out[44..].copy_from_slice(&self.last.to_le_bytes());
        out
    }
    /// The header and what follows it. Every byte of a header has one valid value.
    fn decode(operation: u16, message: &[u8]) -> Option<(Self, &[u8])> {
        let (bytes, body) = message.split_first_chunk::<HEADER>()?;
        let word = |at: usize| u32::from_le_bytes([0, 1, 2, 3].map(|i| bytes[at + i]));
        let long = |at: usize| u64::from(word(at)) | u64::from(word(at + 4)) << 32;
        let header = Self {
            epoch: long(16),
            generation: long(24),
            offset: word(40),
            last: word(44),
        };
        (header.encode(operation) == *bytes).then_some((header, body))
    }
}

/// FNV-1a: finds a change, and is no protection. Of a short text it tells the text.
pub fn digest(tree: &[u8]) -> u64 {
    tree.iter().fold(0xcbf2_9ce4_8422_2325, |sum, &byte| {
        (sum ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    })
}

/// The side of the application: one tree on its way.
pub struct Sending<'b> {
    tree: &'b [u8],
    epoch: u64,
    generation: u64,
    offset: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// The next piece waits in [`Sending::message`]; after `Soon` the same one.
    Next,
    Soon,
    Whole,
    /// Over, without this tree.
    Away,
    Refused,
}
impl<'b> Sending<'b> {
    /// `tree` comes from [`super::encode`].
    pub fn new(tree: &'b [u8], epoch: u64, generation: u64) -> Result<Self, Error> {
        ensure((1..=ROOM).contains(&tree.len()), Error::Size)?;
        ensure(generation != 0, Error::Generation)?;
        Ok(Self {
            tree,
            epoch,
            generation,
            offset: 0,
        })
    }
    fn end(&self) -> usize {
        self.tree.len().min(self.offset + CHUNK)
    }
    /// The piece whose answer is awaited, and its length.
    pub fn message(&self) -> ([u8; MESSAGE], usize) {
        let piece = &self.tree[self.offset..self.end()];
        let header = Header {
            epoch: self.epoch,
            generation: self.generation,
            offset: self.offset as u32,
            last: self.tree.len() as u32,
        };
        let mut out = [0; MESSAGE];
        out[..HEADER].copy_from_slice(&header.encode(PIECE));
        let length = HEADER + piece.len();
        out[HEADER..length].copy_from_slice(piece);
        (out, length)
    }
    /// `None` for anything but the answer to this piece.
    pub fn answer(&mut self, message: &[u8]) -> Option<Progress> {
        let (answer, rest) = Header::decode(ANSWER, message)?;
        let asked = (self.epoch, self.generation, self.offset as u32);
        if !rest.is_empty() || (answer.epoch, answer.generation, answer.offset) != asked {
            return None;
        }
        Some(match answer.last {
            0 if self.end() == self.tree.len() => Progress::Whole,
            0 => {
                self.offset = self.end();
                Progress::Next
            }
            1 => Progress::Away,
            2 => Progress::Soon,
            3 => Progress::Refused,
            _ => return None,
        })
    }
}

/// The window whose tree the compositor takes: its process as the kernel names it, and
/// the epoch and size of its surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Active {
    pub process: u64,
    pub epoch: u64,
    pub size: (u32, u32),
}

/// The side of the compositor: one tree, of the active window. There is no second buffer, so
/// a new tree erases the one before, and a tree that breaks a rule leaves none.
pub struct Desk<'b> {
    active: Option<Active>,
    pieces: Assembler<'b>,
    whole: bool,
    /// Of the newest whole tree. Trees of any two windows have another number; an equal tree
    /// of the same window keeps it, so that typing in a field whose text is not in the tree is
    /// no change for a reader that has the tree.
    count: u64,
    /// Length and digest of the tree with that number, also while the next one of this window
    /// is on its way. They go when that one is refused or ends, and with the window.
    /// Zeros and no `Option`: `None` would leave the digest in memory.
    before: (usize, u64),
    /// No tree may begin before this tick.
    deadline: u64,
    rest: u64,
    /// So many messages may still come that waited before the window became the active one.
    old: u8,
}
impl<'b> Desk<'b> {
    pub fn new(room: &'b mut [u8; ROOM]) -> Self {
        Self {
            active: None,
            pieces: Assembler::new(room),
            whole: false,
            count: 0,
            before: (0, 0),
            deadline: 0,
            rest: 0,
            old: 0,
        }
    }
    /// Whether `active` is what [`Self::show`] got last.
    pub fn shows(&self, active: Option<Active>) -> bool {
        self.active == active
    }
    /// The active window, or `None` at a lock and while a page shows that no reader may
    /// see. Anything else than before erases the tree, also one that is on its way.
    pub fn show(&mut self, active: Option<Active>) {
        if self.active == active {
            return;
        }
        self.active = active;
        self.erase();
        // The next process counts its trees from the start.
        self.pieces.retired = 0;
        self.rest = 0;
        self.old = QUEUE + 1;
    }
    /// One message of any kind came out of the queue, or the queue was empty. Call this before
    /// [`Self::accept`]: no piece counts that was sent before the window became the active one,
    /// for example one from just before a lock.
    pub fn received(&mut self, empty: bool) {
        self.old = if empty { 0 } else { self.old.saturating_sub(1) };
    }
    /// A piece of `sender` that it sent without waiting for the answer to the one before. It
    /// gets no answer, and the tree is over.
    pub fn extra(&mut self, sender: u64, now: u64) {
        if self.active.is_some_and(|active| active.process == sender) {
            self.erase();
            self.rest = now.saturating_add(PAUSE);
        }
    }
    fn erase(&mut self) {
        self.pieces.discard();
        self.whole = false;
        self.before = (0, 0);
    }
    fn expired(&self, now: u64) -> bool {
        self.pieces.active != 0
            && (now >= self.deadline || now >= self.rest.saturating_add(STALL - PAUSE))
    }
    /// Call this in every turn: an application that stops halfway a tree leaves none.
    pub fn expire(&mut self, now: u64) {
        if self.expired(now) {
            self.erase();
        }
    }
    /// The tree, valid for the size of the active window; empty while there is none.
    pub fn tree(&self) -> &[u8] {
        let length = if self.whole { self.pieces.length } else { 0 };
        &self.pieces.buffer[..length]
    }
    /// The number of the tree in [`Self::tree`].
    pub fn count(&self) -> u64 {
        self.count
    }
    /// The number of the tree that a reader can get now, 0 for none, and `None` while the next
    /// one could still equal its predecessor. After a loss, another partial tree must
    /// not suppress the wake that tells the reader to discard its previous view.
    pub fn now(&self) -> Option<u64> {
        (self.pieces.active == 0 || self.before.0 == 0).then_some(if self.whole {
            self.count
        } else {
            0
        })
    }
    /// The answer to `message` from `sender`, the process that the kernel names, at tick
    /// `now`. What is not a piece gets none.
    pub fn accept(&mut self, sender: u64, now: u64, message: &[u8]) -> Option<[u8; HEADER]> {
        let (header, piece) = Header::decode(PIECE, message)?;
        let status = match self.active {
            Some(active) if (active.process, active.epoch) == (sender, header.epoch) => {
                if self.expired(now) {
                    self.extra(sender, now);
                    Status::Refused
                } else if self.old != 0 || header.offset == 0 && now < self.rest {
                    Status::Soon
                } else {
                    if self.pieces.active == 0 && header.offset == 0 {
                        self.deadline = now.saturating_add(DELIVERY);
                    }
                    self.rest = now.saturating_add(PAUSE);
                    if self.take(active.size, header, piece).is_ok() {
                        Status::Taken
                    } else {
                        self.erase();
                        Status::Refused
                    }
                }
            }
            _ => Status::Away,
        };
        let answer = Header {
            last: status as u32,
            ..header
        };
        Some(answer.encode(ANSWER))
    }
    fn take(&mut self, size: (u32, u32), header: Header, piece: &[u8]) -> Result<(), Error> {
        if header.offset == 0 {
            self.pieces.discard();
            self.whole = false;
            self.pieces.begin(header.generation, header.last)?;
        }
        ensure(header.last as usize == self.pieces.length, Error::Size)?;
        (self.pieces).chunk(header.generation, header.offset, piece)?;
        if self.pieces.received == self.pieces.length {
            let tree = self.pieces.commit(header.generation)?;
            check(tree, size)?;
            let this = (tree.len(), digest(tree));
            self.whole = true;
            self.count += u64::from(self.before != this);
            self.before = this;
        }
        Ok(())
    }
}
