//! Host part of the `dest-export` stage (S09-DESTINATION-SERVICE.md 4.3, 7):
//! the dialog's BIND request and the test-only portal's upload of one archive
//! as CREATE, APPENDs of at most `DATA` bytes and SEAL on one operation lane.
//! It exists only with `test-dest-id`, like the dialog script.
//!
//! The upload is sans-I/O: the caller supplies the lane as a [`Lane`], which
//! sends one request body and returns the reply body. Every reply must echo
//! the request's operation, request ID, epoch and entry and answer `Ok`;
//! anything else ends the upload with that status (or `Protocol` for a
//! malformed echo), and the upload never resends a request.
use crate::TEST_ID;
use destination_core::{
    wire::{self, Header, DATA, SIZE},
    Status, ID,
};

/// The lane the dialog binds and transfers in `dest-export`.
pub const LANE: u32 = 1;
/// The grant generation of that BIND: above INFO's maximum 0 on a fresh boot.
pub const GENERATION: u64 = 1;

/// One request/reply exchange on an operation lane.
pub trait Lane {
    fn call(&mut self, request: &[u8; SIZE]) -> Result<[u8; SIZE], Status>;
}

/// The dialog's BIND of `lane` for an export under `generation` (2.3, 4.3);
/// on the control lane, epoch 0.
pub fn bind(request_id: u64, lane: u32, generation: u64) -> [u8; SIZE] {
    bind_request(request_id, lane, generation, wire::BIND_EXPORT, 0)
}

pub(crate) fn bind_request(
    request_id: u64,
    lane: u32,
    generation: u64,
    kind: u32,
    entry: u64,
) -> [u8; SIZE] {
    let mut header = Header::new(wire::BIND, request_id, 0, entry);
    header.count = lane;
    header.name_length = kind;
    header.aux = generation;
    header.length = ID as u32;
    wire::encode(&header, &TEST_ID)
}

/// `Ok` iff `body` is the `Ok` reply to [`bind`] with the same request ID.
pub fn bound(body: &[u8; SIZE], request_id: u64) -> Result<(), Status> {
    checked_reply(body, Header::new(wire::BIND, request_id, 0, 0)).map(|_| ())
}

pub(crate) fn checked_reply(body: &[u8; SIZE], request: Header) -> Result<Header, Status> {
    let h = wire::header(body);
    if u16::from_le_bytes([body[0], body[1]]) != wire::VERSION
        || body[4..8] != [0; 4]
        || h.operation != request.operation
        || h.request_id != request.request_id
        || h.epoch != request.epoch
        || (request.operation != wire::CREATE && h.entry != request.entry)
        || (request.operation == wire::BIND && h.status == 0 && h != request)
        || h.length as usize > DATA
        || body[SIZE - DATA + h.length as usize..]
            .iter()
            .any(|b| *b != 0)
    {
        return Err(Status::Protocol);
    }
    status(h.status).map(|()| h)
}

/// `Ok` for status 0; otherwise the service's own status, or `Protocol` for
/// a code the wire does not define.
fn status(code: i32) -> Result<(), Status> {
    if code == 0 {
        return Ok(());
    }
    Err([
        Status::Invalid,
        Status::NoSys,
        Status::Range,
        Status::Access,
        Status::Stale,
        Status::Io,
        Status::Timeout,
        Status::NoDevice,
        Status::Unknown,
        Status::Full,
        Status::Corrupt,
        Status::NotFound,
        Status::Protocol,
        Status::Busy,
    ]
    .into_iter()
    .find(|status| *status as i32 == code)
    .unwrap_or(Status::Protocol))
}

/// What SEAL reported for the sealed entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sealed {
    pub entry: u64,
    pub length: u64,
    /// The archive trailer FNV, the last eight bytes of the entry.
    pub trailer: u64,
}

/// One export entry being written on a bound lane.
pub struct Upload<L> {
    lane: L,
    epoch: u64,
    request_id: u64,
    entry: u64,
    sent: u64,
    buffer: [u8; DATA],
    fill: usize,
    failed: bool,
}

impl<L: Lane> Upload<L> {
    /// CREATE with `label` under the grant `epoch` (request ID 1). A label
    /// longer than one request's `DATA` bytes is refused `Invalid` before
    /// anything is encoded or sent.
    pub fn create(lane: L, epoch: u64, label: &[u8]) -> Result<Self, Status> {
        if label.len() > DATA {
            return Err(Status::Invalid);
        }
        let mut upload = Self {
            lane,
            epoch,
            request_id: 0,
            entry: 0,
            sent: 0,
            buffer: [0; DATA],
            fill: 0,
            failed: false,
        };
        let mut header = Header::new(wire::CREATE, 0, epoch, 0);
        header.length = label.len() as u32;
        header.name_length = label.len() as u32;
        let reply = upload.exchange(header, label)?;
        if reply.entry == 0 {
            return Err(Status::Protocol);
        }
        upload.entry = reply.entry;
        Ok(upload)
    }

    pub fn entry(&self) -> u64 {
        self.entry
    }

    /// Appends `bytes` in `DATA`-byte requests; a short rest stays buffered.
    pub fn put(&mut self, mut bytes: &[u8]) -> Result<(), Status> {
        while !bytes.is_empty() {
            let count = (DATA - self.fill).min(bytes.len());
            self.buffer[self.fill..self.fill + count].copy_from_slice(&bytes[..count]);
            self.fill += count;
            bytes = &bytes[count..];
            if self.fill == DATA {
                self.append()?;
            }
        }
        Ok(())
    }

    fn append(&mut self) -> Result<(), Status> {
        if self.fill == 0 {
            return Ok(());
        }
        let mut header = Header::new(wire::APPEND, 0, self.epoch, self.entry);
        header.offset = self.sent;
        header.length = self.fill as u32;
        let buffer = self.buffer;
        let reply = self.exchange(header, &buffer[..self.fill])?;
        let total = self.sent + self.fill as u64;
        if reply.offset != total {
            self.failed = true;
            return Err(Status::Protocol);
        }
        self.sent = total;
        self.fill = 0;
        Ok(())
    }

    /// Sends the buffered rest, then SEAL over every byte appended.
    pub fn seal(mut self) -> Result<Sealed, Status> {
        self.append()?;
        let mut header = Header::new(wire::SEAL, 0, self.epoch, self.entry);
        header.offset = self.sent;
        let reply = self.exchange(header, &[])?;
        if reply.offset != self.sent {
            return Err(Status::Protocol);
        }
        Ok(Sealed {
            entry: self.entry,
            length: self.sent,
            trailer: reply.aux,
        })
    }

    /// One exchange; the request ID rises by one for every request sent.
    fn exchange(&mut self, mut header: Header, data: &[u8]) -> Result<Header, Status> {
        if self.failed {
            return Err(Status::Protocol);
        }
        self.request_id += 1;
        header.request_id = self.request_id;
        let request = wire::encode(&header, data);
        let result = self
            .lane
            .call(&request)
            .and_then(|body| checked_reply(&body, header));
        // A failed exchange latches: no later request on this upload.
        self.failed = result.is_err();
        result
    }
}
