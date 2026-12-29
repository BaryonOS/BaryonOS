//! PPR1 personal preferences. Poll once per UI turn; no method waits for IPC.
use crate::{Handle, Outgoing, ReceiveEndpoint, SendEndpoint, SYSTEM_REPLY_TICKS};
use core::sync::atomic::{AtomicU64, Ordering};
use zeroize::{Zeroize, Zeroizing};
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
pub const TAG: u64 = 0x5050_5231_0000_0001;
pub const SIZE: usize = 256;
pub const HEADER: usize = 64;
pub const DATA: usize = 192;
pub const MAX_VALUE: usize = 480;
pub const READ: u8 = 1;
pub const BEGIN: u8 = 2;
pub const PART: u8 = 3;
pub const COMMIT: u8 = 4;
pub const OK: u8 = 0;
pub const STAGED: u8 = 1;
pub const STALE: u8 = 2;
pub const INVALID: u8 = 3;
pub const UNAVAILABLE: u8 = 4;
pub const UNKNOWN: u8 = 5;
pub const FULL: u8 = 6;
pub const BUSY: u8 = 7;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Unavailable,
    Unknown,
    Busy,
    Exhausted,
    Reply(u8),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame<'a> {
    pub op: u8,
    pub status: u8,
    pub id: u64,
    pub epoch: u64,
    pub expected: u64,
    pub revision: u64,
    pub total: u64,
    pub offset: u64,
    pub data: &'a [u8],
}
impl<'a> Frame<'a> {
    pub fn decode(b: &'a [u8]) -> Result<Self, Error> {
        if b.len() != SIZE
            || &b[..4] != b"PPR1"
            || b[4..6] != 1u16.to_le_bytes()
            || b[58..64].iter().any(|v| *v != 0)
        {
            return Err(Error::Invalid);
        }
        let len = usize::from(u16::from_le_bytes([b[56], b[57]]));
        if len > DATA || b[HEADER + len..].iter().any(|v| *v != 0) {
            return Err(Error::Invalid);
        }
        let word = |at| u64::from_le_bytes(b[at..at + 8].try_into().unwrap());
        let f = Self {
            op: b[6],
            status: b[7],
            id: word(8),
            epoch: word(16),
            expected: word(24),
            revision: word(32),
            total: word(40),
            offset: word(48),
            data: &b[HEADER..HEADER + len],
        };
        f.check()?;
        Ok(f)
    }
    fn check(&self) -> Result<(), Error> {
        if !(READ..=COMMIT).contains(&self.op)
            || self.status > BUSY
            || self.id == 0
            || self.epoch == 0
            || !self.epoch.is_multiple_of(2)
            || self.total > MAX_VALUE as u64
            || self.offset > self.total
            || self.data.len() > DATA
            || self.data.len() as u64 > self.total - self.offset
            || self.status != OK && !self.data.is_empty()
            || self.op == BEGIN && (self.offset != 0 || !self.data.is_empty())
            || self.op == COMMIT && (self.offset != self.total || !self.data.is_empty())
            || self.op == PART && self.status == OK && self.data.is_empty()
        {
            Err(Error::Invalid)
        } else {
            Ok(())
        }
    }
    pub fn encode(&self) -> Result<[u8; SIZE], Error> {
        self.check()?;
        let mut b = [0; SIZE];
        b[..4].copy_from_slice(b"PPR1");
        b[4..6].copy_from_slice(&1u16.to_le_bytes());
        b[6] = self.op;
        b[7] = self.status;
        for (at, v) in [
            (8, self.id),
            (16, self.epoch),
            (24, self.expected),
            (32, self.revision),
            (40, self.total),
            (48, self.offset),
        ] {
            b[at..at + 8].copy_from_slice(&v.to_le_bytes());
        }
        b[56..58].copy_from_slice(&(self.data.len() as u16).to_le_bytes());
        b[HEADER..HEADER + self.data.len()].copy_from_slice(self.data);
        Ok(b)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    pub sequence: u64,
    pub peer_pid: u64,
    pub send: SendEndpoint,
    pub receive: ReceiveEndpoint,
    pub user: u64,
    pub key: u64,
    pub packed: u64,
    pub auth_epoch: u64,
}
impl Binding {
    pub fn read_with(base: u64, mut word: impl FnMut(u64) -> u64) -> Option<Self> {
        if !base.is_multiple_of(8) || base > 1024 - 64 {
            return None;
        }
        let sequence = word(base);
        let [peer_pid, send, receive, user, key, packed, auth_epoch] =
            [8, 16, 24, 32, 40, 48, 56].map(|at| word(base + at));
        if sequence == 0
            || !sequence.is_multiple_of(2)
            || word(base) != sequence
            || peer_pid == 0
            || user == 0
            || key >> 32 == 0
            || auth_epoch == 0
        {
            return None;
        }
        let send = Handle::from_raw(send).ok()?;
        let receive = Handle::from_raw(receive).ok()?;
        if send == receive {
            return None;
        }
        Some(Self {
            sequence,
            peer_pid,
            send: SendEndpoint::from_handle(send),
            receive: ReceiveEndpoint::from_handle(receive),
            user,
            key,
            packed,
            auth_epoch,
        })
    }
}
/// Binding reads must inspect current kernel-written metadata, never a cached UI copy.
pub trait Transport: crate::Transport {
    fn binding(&mut self) -> Option<Binding>;
    fn now(&mut self) -> Result<u64, crate::Error>;
}
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub struct Native {
    pub word: fn(u64) -> u64,
}
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
impl crate::Transport for Native {
    fn send(&mut self, e: SendEndpoint, m: &Outgoing) -> Result<(), crate::Error> {
        crate::native::send(e, m)
    }
    fn receive(&mut self, e: ReceiveEndpoint) -> Result<crate::Received, crate::Error> {
        crate::native::receive(e)
    }
    fn yield_now(&mut self) -> Result<(), crate::Error> {
        crate::native::yield_now()
    }
    fn close(&mut self, h: Handle) -> Result<(), crate::Error> {
        crate::native::close(h)
    }
}
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
impl Transport for Native {
    fn binding(&mut self) -> Option<Binding> {
        if (self.word)(472) != 1 {
            None
        } else {
            Binding::read_with(560, self.word)
        }
    }
    fn now(&mut self) -> Result<u64, crate::Error> {
        crate::native::monotonic_ticks()
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Poll {
    Pending,
    Read { revision: u64, length: usize },
    Written { revision: u64 },
}
pub struct Client<T: Transport> {
    transport: T,
    binding: Option<Binding>,
    id: u64,
    op: u8,
    sent: bool,
    commit_sent: bool,
    uncertain: bool,
    deadline: u64,
    expected: u64,
    revision: u64,
    total: usize,
    offset: usize,
    buffer: [u8; MAX_VALUE],
    readable: bool,
}
impl<T: Transport> Client<T> {
    pub fn new(transport: T) -> Self {
        Self {
            transport,
            binding: None,
            id: 0,
            op: 0,
            sent: false,
            commit_sent: false,
            uncertain: false,
            deadline: 0,
            expected: 0,
            revision: 0,
            total: 0,
            offset: 0,
            buffer: [0; MAX_VALUE],
            readable: false,
        }
    }
    fn wipe(&mut self) {
        self.buffer.zeroize();
        self.readable = false;
        self.total = 0;
        self.offset = 0;
        self.expected = 0;
        self.revision = 0;
        self.op = 0;
        self.sent = false;
        self.binding = None;
    }
    fn abort(&mut self, error: Error) -> Error {
        let error = if self.commit_sent {
            self.uncertain = true;
            Error::Unknown
        } else {
            error
        };
        self.commit_sent = false;
        self.wipe();
        error
    }
    /// Clear a completed or partial operation. A queued COMMIT remains uncertain.
    pub fn cancel(&mut self) {
        let _ = self.abort(Error::Unavailable);
    }
    fn start(&mut self, op: u8) -> Result<(), Error> {
        if self.op != 0 {
            return Err(Error::Busy);
        }
        self.wipe();
        let binding = self.transport.binding().ok_or(Error::Unavailable)?;
        let id = NEXT_ID
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .map_err(|_| Error::Exhausted)?;
        self.deadline = self
            .transport
            .now()
            .map_err(|_| Error::Unavailable)?
            .saturating_add(SYSTEM_REPLY_TICKS);
        self.binding = Some(binding);
        self.id = id;
        self.op = op;
        Ok(())
    }
    pub fn read(&mut self) -> Result<(), Error> {
        self.start(READ)
    }
    pub fn write(&mut self, expected: u64, value: &[u8]) -> Result<(), Error> {
        if self.uncertain {
            return Err(Error::Unknown);
        }
        if value.len() > MAX_VALUE {
            return Err(Error::Invalid);
        }
        self.start(BEGIN)?;
        self.expected = expected;
        self.total = value.len();
        self.buffer[..value.len()].copy_from_slice(value);
        Ok(())
    }
    pub fn take_read(&mut self, out: &mut [u8]) -> Result<(u64, usize), Error> {
        if self.binding.is_none() || self.transport.binding() != self.binding {
            out.zeroize();
            return Err(self.abort(Error::Unavailable));
        }
        if !self.readable || out.len() < self.total {
            return Err(Error::Invalid);
        }
        let result = (self.revision, self.total);
        out.zeroize();
        out[..self.total].copy_from_slice(&self.buffer[..self.total]);
        self.wipe();
        Ok(result)
    }
    pub fn poll(&mut self) -> Result<Poll, Error> {
        if self.binding.is_none() || self.transport.binding() != self.binding {
            return Err(self.abort(Error::Unavailable));
        }
        if self.op == 0 {
            return Err(Error::Invalid);
        }
        let now = self
            .transport
            .now()
            .map_err(|_| self.abort(Error::Unavailable))?;
        if now >= self.deadline {
            return Err(self.abort(Error::Unavailable));
        }
        let binding = self.binding.unwrap();
        let length = if self.op == PART {
            (self.total - self.offset).min(DATA)
        } else {
            0
        };
        if !self.sent {
            let request = Frame {
                op: self.op,
                status: OK,
                id: self.id,
                epoch: binding.sequence,
                expected: self.expected,
                revision: 0,
                total: self.total as u64,
                offset: self.offset as u64,
                data: if self.op == PART {
                    &self.buffer[self.offset..self.offset + length]
                } else {
                    &[]
                },
            };
            let packet = Zeroizing::new(request.encode().map_err(|_| self.abort(Error::Invalid))?);
            let message =
                Outgoing::new(TAG, packet.as_ref()).map_err(|_| self.abort(Error::Invalid))?;
            match self.transport.send(binding.send, &message) {
                Ok(()) => {
                    self.sent = true;
                    if self.op == COMMIT {
                        self.commit_sent = true;
                    }
                }
                Err(e) if e.is_again() => {
                    let _ = self.transport.yield_now();
                }
                Err(_) => {
                    // Only EAGAIN proves that retrying COMMIT cannot duplicate admission.
                    self.commit_sent = self.op == COMMIT;
                    return Err(self.abort(Error::Unavailable));
                }
            }
            return Ok(Poll::Pending);
        }
        let reply = match self.transport.receive(binding.receive) {
            Ok(m) => m,
            Err(e) if e.is_again() => {
                let _ = self.transport.yield_now();
                return Ok(Poll::Pending);
            }
            Err(_) => return Err(self.abort(Error::Unavailable)),
        };
        for i in 0..reply.cap_count() {
            if let Some(cap) = reply.cap(i) {
                let _ = self.transport.close(cap.handle);
            }
        }
        let now = self
            .transport
            .now()
            .map_err(|_| self.abort(Error::Unavailable))?;
        if now >= self.deadline {
            return Err(self.abort(Error::Unavailable));
        }
        if self.transport.binding() != Some(binding) {
            return Err(self.abort(Error::Unavailable));
        }
        if reply.cap_count() != 0 || reply.sender() != binding.peer_pid || reply.tag() != TAG {
            return Err(self.abort(Error::Invalid));
        }
        let f = Frame::decode(reply.payload()).map_err(|_| self.abort(Error::Invalid))?;
        if f.id < self.id && f.epoch == binding.sequence {
            return Ok(Poll::Pending);
        }
        if (f.op, f.id, f.epoch, f.expected, f.offset)
            != (
                self.op,
                self.id,
                binding.sequence,
                self.expected,
                self.offset as u64,
            )
            || self.op != READ && f.total != self.total as u64
        {
            return Err(self.abort(Error::Invalid));
        }
        if f.status
            != if self.op == READ || self.op == COMMIT {
                OK
            } else {
                STAGED
            }
        {
            let error = match f.status {
                UNKNOWN => Error::Unknown,
                STALE | INVALID | UNAVAILABLE | FULL | BUSY => Error::Reply(f.status),
                _ => Error::Invalid,
            };
            if self.op == COMMIT && matches!(f.status, STALE | INVALID | UNAVAILABLE | FULL | BUSY)
            {
                self.commit_sent = false;
            }
            return Err(self.abort(error));
        }
        if self.op == READ {
            if f.total == 0 && (!f.data.is_empty() || f.offset != 0)
                || f.total > 0 && (f.data.is_empty() || f.revision == 0)
                || self.offset != 0 && (f.total != self.total as u64 || f.revision != self.revision)
            {
                return Err(self.abort(Error::Invalid));
            }
            self.total = f.total as usize;
            self.revision = f.revision;
            let end = self.offset + f.data.len();
            self.buffer[self.offset..end].copy_from_slice(f.data);
            self.offset = end;
            if end == self.total {
                self.op = 0;
                self.readable = true;
                // FIFO READ follows earlier COMMIT; an unsettled volume refuses READ.
                self.uncertain = false;
                return Ok(Poll::Read {
                    revision: self.revision,
                    length: self.total,
                });
            }
            self.expected = self.revision;
        } else if self.op == COMMIT {
            if self.expected.checked_add(1) != Some(f.revision) {
                return Err(self.abort(Error::Invalid));
            }
            let revision = f.revision;
            self.commit_sent = false;
            self.uncertain = false;
            self.wipe();
            return Ok(Poll::Written { revision });
        } else {
            if f.revision != 0 {
                return Err(self.abort(Error::Invalid));
            }
            self.offset += length;
            self.op = if self.offset == self.total {
                COMMIT
            } else {
                PART
            };
        }
        self.sent = false;
        Ok(Poll::Pending)
    }
}
impl<T: Transport> Drop for Client<T> {
    fn drop(&mut self) {
        self.buffer.zeroize();
    }
}
