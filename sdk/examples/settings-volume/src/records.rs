//! The sign-in records of AUTH: one volume object per side in the system
//! domain, and the messages with which AUTH reads, writes and deletes a side.
//! The bytes of a side are opaque here (`keyring_core::o2::side` packs them)
//! and never logged.
//!
//! One request or reply is exactly `SIZE` bytes. The first 32 are laid out as
//! in `proto`, with magic `SIR1`: version, op (reply = op | `REPLY`), id,
//! epoch, status (0 in requests). Then revision u64 [32..40], total u64
//! [40..48], offset u64 [48..56], side u8 [56], data length u8 [57] and the
//! data [64..]; all remaining bytes are zero.
//!
//! A side does not fit in one message. The messages of one read or write have
//! the same id, side, revision and total, and each offset is the end of the
//! previous data; offset 0 starts over. A write names the revision that it
//! replaces and is stored as a whole with its last message. A read starts with
//! revision and total 0 and continues with those of the first reply.
//!
//! Only the configured AUTH PID is served. Anything malformed or from anyone
//! else gets no reply and changes no state; the drop is only counted.

use volume_core::{
    checksum_update, client::Transport, get64, put64, Status, CHUNK, FNV_OFFSET, SYSTEM_DOMAIN,
};

use crate::{proto::REPLY, VolumeMedia};

/// Slots 0 and 1 hold the settings, slot 2 is reserved for the incident log.
const SLOT: usize = 3;
/// Volume object names of sides A and B.
pub const NAMES: [&[u8]; 2] = [b"sign-in-a", b"sign-in-b"];
/// The largest side: one chunk of the small pool of the system domain.
pub const MAX: usize = CHUNK;

pub const SIZE: usize = 256;
const HEADER: usize = 64;
/// The most data in one message.
pub const DATA: usize = SIZE - HEADER;
pub const TAG: u64 = 0x5349_474e_494e_0001;
pub const MAGIC: &[u8; 4] = b"SIR1";
pub const VERSION: u16 = 1;
pub const OP_READ: u16 = 3;
pub const OP_WRITE: u16 = 4;
pub const OP_DELETE: u16 = 5;

/// Read: `revision`, `total` (0 when the side is absent) and data. Write and
/// delete: stored durably; `revision` is the new one.
pub const DONE: u64 = 0;
/// This part of a write was taken; nothing is stored yet.
pub const TAKEN: u64 = 1;
/// The side is not at the given revision, or absent for a delete. This request
/// changed nothing, but an earlier one can have: a write or delete that was
/// stored gets this answer when it is repeated. Read the side to know.
pub const STALE: u64 = 2;
/// The message does not continue the running read or write, which has ended.
/// This message changed nothing, but the write can be stored: its last part
/// gets this answer when it is repeated. Read the side to know.
pub const REJECTED: u64 = 3;
/// The side could not be read, or the change was certainly not stored.
pub const FAILED: u64 = 4;
/// The change may or may not be stored: read the side again. That read only
/// works when the transport skips the late answer to the change, which the
/// receive loop does from #1594 (`answers`) on.
pub const UNCERTAIN: u64 = 5;
/// Read only: the side is stored but its bytes are damaged. `revision` is the
/// one with which a write replaces it; `total` is 0.
pub const DAMAGED: u64 = 6;
/// Read only: initial storage is not published yet, or its read timed out.
/// No conclusion about either side can be drawn; retry with a new read identity.
pub const PENDING: u64 = 7;
/// Read only: a newer release wrote the volume or this side. Nothing is wrong with it,
/// and nothing replaces it.
pub const NEWER: u64 = 8;

/// Service turns after which an unfinished read or write is dropped; as many
/// as the service itself waits for an answer of the volume.
pub const TURNS: u32 = 400_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u64)]
pub enum Fault {
    Stale = STALE,
    Failed = FAILED,
    Uncertain = UNCERTAIN,
    Damaged = DAMAGED,
    Pending = PENDING,
    Newer = NEWER,
}

impl<T: Transport> VolumeMedia<T> {
    fn side(&self, side: usize) -> Result<u64, Fault> {
        // In another domain the object can be a document of the user.
        if self.domain == SYSTEM_DOMAIN && side < NAMES.len() {
            Ok(self.object(SLOT + side))
        } else {
            Err(Fault::Failed)
        }
    }

    /// The revision and length of a side; length 0 when it is absent. The
    /// revision of a fault is 0, except that of a damaged side.
    pub fn read_side(
        &mut self,
        side: usize,
        output: &mut [u8; MAX],
    ) -> Result<(u64, usize), (Fault, u64)> {
        let object = self.side(side).map_err(|fault| (fault, 0))?;
        let stat = match self.client.stat(object) {
            Ok(stat) => stat,
            Err((Status::NotFound, revision)) => return Ok((revision, 0)),
            Err((Status::Timeout, _)) => return Err((Fault::Pending, 0)),
            Err((Status::Newer, _)) => return Err((Fault::Newer, 0)),
            Err(_) => return Err((Fault::Failed, 0)),
        };
        let damaged = (Fault::Damaged, stat.revision);
        // Longer than any side of this version: a newer release can have stored
        // it, so it is not called damaged and nothing replaces it.
        let data = output.get_mut(..stat.length).ok_or((Fault::Newer, 0))?;
        let read = self
            .client
            .read(object, stat.revision, stat.length, |offset, bytes| {
                data[offset..offset + bytes.len()].copy_from_slice(bytes);
            });
        match read {
            Ok(_) if checksum_update(FNV_OFFSET, data) == stat.content_sum => {
                Ok((stat.revision, stat.length))
            }
            Ok(_) | Err(Status::Corrupt) => Err(damaged),
            Err(Status::Timeout) => Err((Fault::Pending, 0)),
            // Another attempt can still read the side, so it is not replaced.
            Err(_) => Err((Fault::Failed, 0)),
        }
    }

    /// Replaces a side that is at revision `expected`; returns the new one.
    pub fn write_side(&mut self, side: usize, expected: u64, data: &[u8]) -> Result<u64, Fault> {
        let object = self.side(side)?;
        if data.is_empty() || data.len() > MAX {
            return Err(Fault::Failed);
        }
        let begin = self.client.next_request_id();
        let mut begun = false;
        let result = self.client.write_reply(
            object,
            expected,
            NAMES[side],
            data.len(),
            |offset, buffer| {
                begun = true;
                buffer.copy_from_slice(&data[offset..offset + buffer.len()]);
            },
        );
        // As in `VolumeMedia::write`, only an `Io` in a COMMIT reply proves by
        // itself that nothing was stored; an `Io` of the transport does not.
        let status = match result {
            Ok(reply) => match Status::from_code(i64::from(reply.status)) {
                Status::Ok => return Ok(reply.revision),
                Status::Io => return Err(Fault::Failed),
                other => other,
            },
            Err(status) => status,
        };
        match status {
            Status::Stale => return Err(Fault::Stale),
            Status::Unknown => return Err(Fault::Uncertain),
            // `Quota` ends as `Failed`, with nothing stored. Only a volume from
            // before this domain lost its history can be full of settings, and
            // no release made one.
            _ => {}
        }
        // Without an accepted BEGIN no COMMIT was sent. After one, only a
        // confirmed ABORT shows that the upload was not committed.
        let aborted = self.client.abort(object, expected, begin).is_ok();
        Err(if aborted || !begun {
            Fault::Failed
        } else {
            Fault::Uncertain
        })
    }

    /// Deletes a side that is at revision `expected`; returns the new one.
    pub fn delete_side(&mut self, side: usize, expected: u64) -> Result<u64, Fault> {
        let object = self.side(side)?;
        self.client
            .delete(object, expected)
            .map_err(|(status, _)| match status {
                Status::Stale | Status::NotFound => Fault::Stale,
                // The client reports other refusals like a lost answer, and a
                // DELETE has no ABORT that could tell them apart.
                _ => Fault::Uncertain,
            })
    }
}

/// A request or a reply. Not `Debug`: `data` must not reach a log.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct Message<'a> {
    pub op: u16,
    pub id: u64,
    pub epoch: u64,
    pub status: u64,
    pub side: usize,
    pub revision: u64,
    pub total: usize,
    pub offset: usize,
    /// At most `DATA` bytes.
    pub data: &'a [u8],
}

impl Message<'_> {
    pub fn encode(&self) -> [u8; SIZE] {
        let mut out = [0; SIZE];
        out[..4].copy_from_slice(MAGIC);
        out[4..6].copy_from_slice(&VERSION.to_le_bytes());
        out[6..8].copy_from_slice(&self.op.to_le_bytes());
        put64(&mut out, 8, self.id);
        put64(&mut out, 16, self.epoch);
        put64(&mut out, 24, self.status);
        put64(&mut out, 32, self.revision);
        put64(&mut out, 40, self.total as u64);
        put64(&mut out, 48, self.offset as u64);
        out[56] = self.side as u8;
        out[57] = self.data.len() as u8;
        out[HEADER..HEADER + self.data.len()].copy_from_slice(self.data);
        out
    }
}

fn parse(bytes: &[u8]) -> Option<Message<'_>> {
    if bytes.len() != SIZE || &bytes[..4] != MAGIC || bytes[4..6] != VERSION.to_le_bytes() {
        return None;
    }
    let (total, offset) = (get64(bytes, 40), get64(bytes, 48));
    let (side, length) = (usize::from(bytes[56]), usize::from(bytes[57]));
    if side >= NAMES.len()
        || length > DATA
        || total > MAX as u64
        || offset > total
        || offset + length as u64 > total
        || bytes[58..HEADER].iter().any(|byte| *byte != 0)
        || bytes[HEADER + length..].iter().any(|byte| *byte != 0)
    {
        return None;
    }
    Some(Message {
        op: u16::from_le_bytes([bytes[6], bytes[7]]),
        id: get64(bytes, 8),
        epoch: get64(bytes, 16),
        status: get64(bytes, 24),
        side,
        revision: get64(bytes, 32),
        total: total as usize,
        offset: offset as usize,
        data: &bytes[HEADER..HEADER + length],
    })
}

pub fn parse_request(bytes: &[u8]) -> Option<Message<'_>> {
    parse(bytes).filter(|request| {
        request.status == 0
            && match request.op {
                OP_READ if request.offset == 0 => request.revision == 0 && request.total == 0,
                OP_READ => request.data.is_empty() && request.offset < request.total,
                OP_WRITE => !request.data.is_empty(),
                OP_DELETE => request.total == 0,
                _ => false,
            }
    })
}

/// Exact reply check for a client: the echo of the request, and a status and
/// data that can answer it.
pub fn parse_reply<'a>(bytes: &'a [u8], request: &Message) -> Option<Message<'a>> {
    parse(bytes).filter(|reply| {
        let last = request.offset + request.data.len() == request.total;
        let same = (reply.revision, reply.total) == (request.revision, request.total);
        reply.op == request.op | REPLY
            && (reply.id, reply.epoch) == (request.id, request.epoch)
            && (reply.side, reply.offset) == (request.side, request.offset)
            && match (reply.status, request.op) {
                (DONE, OP_READ) => {
                    (same || request.offset == 0)
                        && reply.data.len() == DATA.min(reply.total - reply.offset)
                }
                (DONE, _) => {
                    last && reply.total == request.total
                        && request.revision.checked_add(1) == Some(reply.revision)
                        && reply.data.is_empty()
                }
                (TAKEN, OP_WRITE) => !last && same && reply.data.is_empty(),
                (STALE..=UNCERTAIN, _) => same && reply.data.is_empty(),
                (DAMAGED, OP_READ) => reply.total == 0,
                (PENDING | NEWER, OP_READ) => same && reply.data.is_empty(),
                _ => false,
            }
    })
}

/// An unfinished read or write; `at` is the offset of its next message.
struct Transfer {
    op: u16,
    id: u64,
    side: usize,
    revision: u64,
    total: usize,
    at: usize,
    turns: u32,
}

impl Transfer {
    fn continues(&self, request: &Message) -> bool {
        (self.op, self.id, self.side) == (request.op, request.id, request.side)
            && (self.revision, self.total) == (request.revision, request.total)
            && self.at == request.offset
    }
}

/// The request handler. The kernel names AUTH at launch; PID 0 is no process.
pub struct Records {
    auth: u64,
    transfer: Option<Transfer>,
    pending: bool,
    /// The data of `transfer`.
    buffer: [u8; MAX],
    dropped: u64,
}

impl Records {
    pub fn new(auth: u64) -> Self {
        Self {
            auth,
            transfer: None,
            pending: false,
            buffer: [0; MAX],
            dropped: 0,
        }
    }

    /// AUTH ended (0) or was replaced; its unfinished transfer is dropped.
    pub fn set_auth(&mut self, auth: u64) {
        self.auth = auth;
        self.transfer = None;
    }

    /// Only a configured, unpublished initial storage descriptor sets this.
    /// It supplies no evidence that a record is absent and changes no write result.
    pub fn set_pending(&mut self, pending: bool) {
        self.pending = pending;
    }

    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Call once per turn of the service loop.
    pub fn turn(&mut self) {
        if let Some(transfer) = &mut self.transfer {
            transfer.turns += 1;
            if transfer.turns >= TURNS {
                self.transfer = None;
            }
        }
    }

    /// Validates one received message and returns the reply to send, if any.
    pub fn handle<T: Transport>(
        &mut self,
        media: &mut VolumeMedia<T>,
        sender: u64,
        cap_count: usize,
        tag: u64,
        payload: &[u8],
    ) -> Option<[u8; SIZE]> {
        match parse_request(payload) {
            Some(request) if sender == self.auth && sender != 0 && cap_count == 0 && tag == TAG => {
                Some(self.answer(media, request).encode())
            }
            _ => {
                self.dropped += 1;
                None
            }
        }
    }

    fn answer<'a, T: Transport>(
        &'a mut self,
        media: &mut VolumeMedia<T>,
        request: Message<'a>,
    ) -> Message<'a> {
        let reply = Message {
            op: request.op | REPLY,
            data: &[],
            ..request
        };
        let refuse = |status| Message { status, ..reply };
        if request.op == OP_READ && self.pending {
            self.transfer = None;
            return refuse(PENDING);
        }
        // Taken out here and put back only when more is to follow, so every
        // request that does not continue the transfer ends it.
        let mut transfer = match self.transfer.take() {
            _ if request.offset == 0 => Transfer {
                op: request.op,
                id: request.id,
                side: request.side,
                revision: request.revision,
                total: request.total,
                at: 0,
                turns: 0,
            },
            Some(running) if running.continues(&request) => running,
            _ => return refuse(REJECTED),
        };
        let result = match request.op {
            OP_READ => {
                if request.offset == 0 {
                    match media.read_side(request.side, &mut self.buffer) {
                        Ok((revision, total)) => {
                            transfer.revision = revision;
                            transfer.total = total;
                        }
                        Err((fault, revision)) => {
                            return Message {
                                revision,
                                ..refuse(fault as u64)
                            }
                        }
                    }
                }
                let (revision, total) = (transfer.revision, transfer.total);
                transfer.at = total.min(request.offset + DATA);
                let data = &self.buffer[request.offset..transfer.at];
                if transfer.at < total {
                    self.transfer = Some(transfer);
                }
                return Message {
                    revision,
                    total,
                    data,
                    ..reply
                };
            }
            OP_WRITE => {
                transfer.at += request.data.len();
                self.buffer[request.offset..transfer.at].copy_from_slice(request.data);
                if transfer.at < transfer.total {
                    self.transfer = Some(transfer);
                    return refuse(TAKEN);
                }
                media.write_side(
                    request.side,
                    request.revision,
                    &self.buffer[..request.total],
                )
            }
            _ => media.delete_side(request.side, request.revision),
        };
        match result {
            Ok(revision) => Message { revision, ..reply },
            Err(fault) => refuse(fault as u64),
        }
    }
}
