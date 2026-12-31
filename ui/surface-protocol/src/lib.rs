//! SUR1: bounded assigned-surface transport. This crate owns no capabilities
//! and performs no device I/O. Sender PID must come from kernel IPC metadata.
#![no_std]
#![forbid(unsafe_code)]

#[cfg(feature = "client")]
pub mod client;

pub const TAG: u64 = 0x5355_5246_4143_0001;
pub const VERSION: u16 = 1;
/// Opt-in batched commit replies: `Commit.arg0 = 1` defers a tile's reply.
/// `Info` stays version 1 in both directions.
pub const BATCH_VERSION: u16 = 2;
/// Blit transactions per batch, the closing tile included.
pub const BATCH_MAX_TILES: usize = 4;
pub const HEADER: usize = 48;
pub const CHUNK: usize = 208;
pub const TILE_BYTES: usize = 1024;
pub const MAX_MESSAGE: usize = HEADER + CHUNK;
pub const REPLY: u16 = 0x8000;
/// Another window size starts a later epoch on the same endpoints, for the surface
/// and the input of one app. The kernel counts replaced displays in the low half.
pub const RESIZE_EPOCH: u64 = 1 << 32;
/// The CONTROL message for another size: init asks an app with it, and the app
/// answers with the same one when it has changed over.
pub const RESIZE_CONTROL: u8 = 19;
pub const MAX_RETAIN_TILES: u32 = 256;
pub const MAX_TILES: usize = 60 * 135;
const CHANGED_WORDS: usize = 128;
const _: () = assert!(MAX_TILES <= CHANGED_WORDS * 64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u16)]
pub enum Operation {
    Info = 1,
    Begin = 2,
    Chunk = 3,
    Commit = 4,
    Retain = 5,
    SolidBegin = 6,
    /// ADR-CURSOR-APP-ROLE-20261217: `arg0` is a cursor wire code.
    Cursor = 7,
    /// ADR-DESKTOP-RECENT-DOCUMENTS-20261230: `frame` is the number of the list that the
    /// compositor asked for, `arg0` the number of names and `arg1` the bytes of the body.
    Documents = 8,
    /// `frame` is the list, `tile` the line from 1, and `arg0` an `Opened` value.
    DocumentOpened = 9,
}
impl Operation {
    /// Outside every tile transaction: one message and one reply of `HEADER` bytes.
    fn stands_alone(self) -> bool {
        matches!(self, Self::Cursor | Self::Documents | Self::DocumentOpened)
    }
}
/// Names in one list.
pub const MAX_DOCUMENTS: usize = 6;
/// Bytes of one name, as in the volume service.
pub const MAX_DOCUMENT_NAME: usize = 32;
const DOCUMENTS_BODY: usize = MAX_DOCUMENTS * (1 + MAX_DOCUMENT_NAME);
const _: () = assert!(DOCUMENTS_BODY <= CHUNK);

/// At most six names of documents, and nothing else about them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Documents {
    count: usize,
    length: usize,
    /// For each name its length in one byte and then the name.
    body: [u8; DOCUMENTS_BODY],
}
impl Documents {
    pub const EMPTY: Self = Self {
        count: 0,
        length: 0,
        body: [0; DOCUMENTS_BODY],
    };
    /// False, and nothing changes, for a name that no list may hold and for a seventh one.
    pub fn push(&mut self, name: &str) -> bool {
        let end = self.length + 1 + name.len();
        if self.count == MAX_DOCUMENTS || !valid_name(name) {
            return false;
        }
        self.body[self.length] = name.len() as u8;
        self.body[self.length + 1..end].copy_from_slice(name.as_bytes());
        (self.count, self.length) = (self.count + 1, end);
        true
    }
    pub fn names(&self) -> impl Iterator<Item = &str> {
        let mut rest = &self.body[..self.length];
        core::iter::from_fn(move || {
            let (length, after) = rest.split_first()?;
            let (name, after) = after.split_at_checked(usize::from(*length))?;
            rest = after;
            core::str::from_utf8(name).ok()
        })
    }
    fn decode(count: u32, mut bytes: &[u8]) -> Option<Self> {
        let mut list = Self::EMPTY;
        while let Some((length, after)) = bytes.split_first() {
            let (name, after) = after.split_at_checked(usize::from(*length))?;
            if !list.push(core::str::from_utf8(name).ok()?) {
                return None;
            }
            bytes = after;
        }
        (list.count == count as usize).then_some(list)
    }
}
fn valid_name(name: &str) -> bool {
    // No line breaks, and nothing that turns the direction of the text around it.
    let changes = |c: char| {
        c.is_control()
            || matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    (1..=MAX_DOCUMENT_NAME).contains(&name.len()) && !name.contains(changes)
}

/// What Files did with the line that the person chose.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Opened {
    Opened = 0,
    /// Files shows why.
    Refused = 1,
    Gone = 2,
}
/// Cursor wire codes only the compositor may show (busy, background-progress).
pub const CURSOR_COMPOSITOR_OWNED: [u32; 2] = [14, 15];
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    Malformed = 1,
    Access = 2,
    Epoch = 3,
    Replay = 4,
    Busy = 5,
    Grid = 6,
    Length = 7,
    Pixels = 8,
    Timeout = 9,
    Clock = 10,
    Closed = 11,
    Token = 12,
    Blit = 13,
    Exhausted = 14,
}

fn u16at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}
fn u32at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}
fn u64at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Header {
    pub operation: Operation,
    pub request: u64,
    pub epoch: u64,
    pub frame: u64,
    pub tile: u64,
    pub arg0: u32,
    pub arg1: u32,
}
impl Header {
    pub fn encode(self) -> [u8; HEADER] {
        self.encode_version(VERSION)
    }
    pub fn encode_version(self, version: u16) -> [u8; HEADER] {
        let mut bytes = [0; HEADER];
        bytes[..4].copy_from_slice(b"SUR1");
        bytes[4..6].copy_from_slice(&version.to_le_bytes());
        bytes[6..8].copy_from_slice(&(self.operation as u16).to_le_bytes());
        for (at, value) in [
            (8, self.request),
            (16, self.epoch),
            (24, self.frame),
            (32, self.tile),
        ] {
            bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
        }
        bytes[40..44].copy_from_slice(&self.arg0.to_le_bytes());
        bytes[44..48].copy_from_slice(&self.arg1.to_le_bytes());
        bytes
    }
    /// Version 1 only, as before batching.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        Self::decode_inner(bytes, VERSION).map(|(header, _)| header)
    }
    /// Version 1 or 2 with the message's version. Version 2 refuses `Info`
    /// and leaves `Commit.arg0` to the receiver's batch rules.
    pub fn decode_versioned(bytes: &[u8]) -> Result<(Self, u16), Error> {
        Self::decode_inner(bytes, BATCH_VERSION)
    }
    fn decode_inner(bytes: &[u8], max_version: u16) -> Result<(Self, u16), Error> {
        if bytes.len() < HEADER || bytes.len() > MAX_MESSAGE || &bytes[..4] != b"SUR1" {
            return Err(Error::Malformed);
        }
        let version = u16at(bytes, 4);
        if !(VERSION..=max_version).contains(&version) {
            return Err(Error::Malformed);
        }
        let operation = match u16at(bytes, 6) {
            1 => Operation::Info,
            2 => Operation::Begin,
            3 => Operation::Chunk,
            4 => Operation::Commit,
            5 => Operation::Retain,
            6 => Operation::SolidBegin,
            7 => Operation::Cursor,
            8 => Operation::Documents,
            9 => Operation::DocumentOpened,
            _ => return Err(Error::Malformed),
        };
        let header = Self {
            operation,
            request: u64at(bytes, 8),
            epoch: u64at(bytes, 16),
            frame: u64at(bytes, 24),
            tile: u64at(bytes, 32),
            arg0: u32at(bytes, 40),
            arg1: u32at(bytes, 44),
        };
        if header.request == 0 || header.epoch == 0 {
            return Err(Error::Malformed);
        }
        let valid = match operation {
            Operation::Info => {
                version == VERSION
                    && bytes.len() == HEADER
                    && header.frame == 0
                    && header.tile == 0
                    && header.arg0 == 0
                    && header.arg1 == 0
            }
            Operation::Begin => bytes.len() == HEADER + 8 && header.frame != 0,
            Operation::SolidBegin => bytes.len() == HEADER + 12 && header.frame != 0,
            Operation::Retain => {
                bytes.len() == HEADER + 8
                    && header.frame != 0
                    && header.arg0 != 0
                    && header.arg0 <= MAX_RETAIN_TILES
                    && header.arg1 == 0
                    && u64at(bytes, HEADER) != 0
            }
            Operation::Chunk => {
                header.frame != 0
                    && header.arg1 != 0
                    && header.arg1 as usize <= CHUNK
                    && bytes.len() == HEADER + header.arg1 as usize
            }
            Operation::Cursor => {
                bytes.len() == HEADER && header.frame == 0 && header.tile == 0 && header.arg1 == 0
            }
            // The body is checked where it is read.
            Operation::Documents => {
                header.frame != 0
                    && header.tile == 0
                    && header.arg0 as usize <= MAX_DOCUMENTS
                    && header.arg1 as usize <= DOCUMENTS_BODY
                    && bytes.len() == HEADER + header.arg1 as usize
            }
            Operation::DocumentOpened => {
                bytes.len() == HEADER
                    && header.frame != 0
                    && (1..=MAX_DOCUMENTS as u64).contains(&header.tile)
                    && header.arg0 <= Opened::Gone as u32
                    && header.arg1 == 0
            }
            Operation::Commit => {
                bytes.len() == HEADER
                    && header.frame != 0
                    && (header.arg0 == 0 || version == BATCH_VERSION)
                    && header.arg1 == 0
            }
        };
        if !valid {
            return Err(Error::Malformed);
        }
        Ok((header, version))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rectangle {
    pub x: u32,
    pub y: u32,
    pub width: u16,
    pub height: u16,
}
impl Rectangle {
    pub fn bytes(self) -> usize {
        self.width as usize * self.height as usize * 4
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Geometry {
    pub width: u32,
    pub height: u32,
    pub assigned: Rectangle,
    pub epoch: u64,
}
impl Geometry {
    pub fn validate(self) -> Result<(), Error> {
        let r = self.assigned;
        if self.width == 0
            || self.height == 0
            || self.width > 1920
            || self.height > 1080
            || self.epoch == 0
            || r.width == 0
            || r.height == 0
            || u64::from(r.x) + u64::from(r.width) > u64::from(self.width)
            || u64::from(r.y) + u64::from(r.height) > u64::from(self.height)
            || self.tiles() > MAX_TILES as u64
        {
            return Err(Error::Grid);
        }
        Ok(())
    }
    pub fn columns(self) -> u64 {
        u64::from(self.assigned.width).div_ceil(32)
    }
    pub fn tiles(self) -> u64 {
        self.columns() * u64::from(self.assigned.height).div_ceil(8)
    }
    pub fn rectangle(self, index: u64) -> Result<Rectangle, Error> {
        self.validate()?;
        if index >= self.tiles() {
            return Err(Error::Grid);
        }
        let x = (index % self.columns()) as u32 * 32;
        let y = (index / self.columns()) as u32 * 8;
        Ok(Rectangle {
            x,
            y,
            width: 32.min(u32::from(self.assigned.width) - x) as u16,
            height: 8.min(u32::from(self.assigned.height) - y) as u16,
        })
    }
    fn body(self) -> [u8; 32] {
        let mut out = [0; 32];
        for (at, value) in [
            (0, self.width),
            (4, self.height),
            (8, self.assigned.x),
            (12, self.assigned.y),
            (16, u32::from(self.assigned.width)),
            (20, u32::from(self.assigned.height)),
        ] {
            out[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        out[24..26].copy_from_slice(&32u16.to_le_bytes());
        out[26..28].copy_from_slice(&8u16.to_le_bytes());
        out[28..32].copy_from_slice(&1u32.to_le_bytes());
        out
    }
}

/// Received bytes only; native callers must separately authenticate the IPC
/// sender/tag/no-caps and bind expected request/epoch/frame/tile before use.
pub struct Reply {
    bytes: [u8; 80],
    length: usize,
}
impl Reply {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes[..self.length]
    }
    pub fn decode(bytes: &[u8], expected: Header) -> Result<Self, Error> {
        Self::decode_version(bytes, expected, VERSION)
    }
    /// Requires `version` at bytes 4..6, except an `Info` reply, which is
    /// always version 1.
    pub fn decode_version(bytes: &[u8], expected: Header, version: u16) -> Result<Self, Error> {
        if !matches!(
            expected.operation,
            Operation::Info | Operation::Commit | Operation::Retain
        ) && !expected.operation.stands_alone()
        {
            return Err(Error::Malformed);
        }
        let (length, version) = if expected.operation == Operation::Info {
            (80, VERSION)
        } else {
            (HEADER, version)
        };
        if bytes.len() != length
            || &bytes[..4] != b"SUR1"
            || u16at(bytes, 4) != version
            || u16at(bytes, 6) != (expected.operation as u16 | REPLY)
            || u64at(bytes, 8) != expected.request
            || u64at(bytes, 16) != expected.epoch
            || u64at(bytes, 24) != expected.frame
            || u64at(bytes, 32) != expected.tile
        {
            return Err(Error::Malformed);
        }
        let status = u32at(bytes, 40);
        if status > 14 || (expected.operation.stands_alone() && u32at(bytes, 44) != 0) {
            return Err(Error::Malformed);
        }
        if status != 0 && (u32at(bytes, 44) != 0 || bytes[HEADER..].iter().any(|b| *b != 0)) {
            return Err(Error::Malformed);
        }
        if expected.operation == Operation::Retain
            && (expected.arg0 == 0
                || expected.arg0 > MAX_RETAIN_TILES
                || expected.arg1 != 0
                || (status == 0 && u32at(bytes, 44) != expected.arg0))
        {
            return Err(Error::Malformed);
        }
        let mut out = [0; 80];
        out[..bytes.len()].copy_from_slice(bytes);
        Ok(Self {
            bytes: out,
            length: bytes.len(),
        })
    }
    pub fn status(&self) -> Result<(), Error> {
        match u32at(&self.bytes, 40) {
            0 => Ok(()),
            1 => Err(Error::Malformed),
            2 => Err(Error::Access),
            3 => Err(Error::Epoch),
            4 => Err(Error::Replay),
            5 => Err(Error::Busy),
            6 => Err(Error::Grid),
            7 => Err(Error::Length),
            8 => Err(Error::Pixels),
            9 => Err(Error::Timeout),
            10 => Err(Error::Clock),
            11 => Err(Error::Closed),
            12 => Err(Error::Token),
            13 => Err(Error::Blit),
            _ => Err(Error::Exhausted),
        }
    }
    pub fn pixels(&self) -> u32 {
        if u16at(&self.bytes, 6) == (Operation::Commit as u16 | REPLY) {
            u32at(&self.bytes, 44)
        } else {
            0
        }
    }
    /// Retained tile coverage, never a count of newly written pixels.
    pub fn retained_tiles(&self) -> u32 {
        if u16at(&self.bytes, 6) == (Operation::Retain as u16 | REPLY) {
            u32at(&self.bytes, 44)
        } else {
            0
        }
    }
    pub fn geometry(&self) -> Result<Geometry, Error> {
        self.status()?;
        if self.length != 80
            || u16at(&self.bytes, 6) != (Operation::Info as u16 | REPLY)
            || u32at(&self.bytes, 44) != 0
            || u16at(&self.bytes, 72) != 32
            || u16at(&self.bytes, 74) != 8
            || u32at(&self.bytes, 76) != 1
        {
            return Err(Error::Malformed);
        }
        let width = u32at(&self.bytes, 64);
        let height = u32at(&self.bytes, 68);
        if width > u16::MAX as u32 || height > u16::MAX as u32 {
            return Err(Error::Grid);
        }
        let geometry = Geometry {
            width: u32at(&self.bytes, 48),
            height: u32at(&self.bytes, 52),
            assigned: Rectangle {
                x: u32at(&self.bytes, 56),
                y: u32at(&self.bytes, 60),
                width: width as u16,
                height: height as u16,
            },
            epoch: u64at(&self.bytes, 16),
        };
        geometry.validate()?;
        Ok(geometry)
    }
}

fn reply(
    header: Header,
    version: u16,
    result: Result<u32, Error>,
    geometry: Option<Geometry>,
) -> Reply {
    let version = if header.operation == Operation::Info {
        VERSION
    } else {
        version
    };
    let mut bytes = [0; 80];
    bytes[..HEADER].copy_from_slice(&header.encode_version(version));
    bytes[6..8].copy_from_slice(&(header.operation as u16 | REPLY).to_le_bytes());
    let (status, pixels) = match result {
        Ok(pixels) => (0, pixels),
        Err(e) => (e as u32, 0),
    };
    bytes[40..44].copy_from_slice(&status.to_le_bytes());
    bytes[44..48].copy_from_slice(&pixels.to_le_bytes());
    let length = if header.operation == Operation::Info {
        80
    } else {
        HEADER
    };
    if status == 0 {
        if let Some(g) = geometry {
            bytes[48..80].copy_from_slice(&g.body());
        }
    }
    Reply { bytes, length }
}

#[derive(Clone, Copy)]
struct Stage {
    header: Header,
    rectangle: Rectangle,
    length: usize,
    received: usize,
    deadline: u64,
    ready: bool,
}
/// Opaque single-use completion ticket. No public success-response constructor.
pub struct CommitReady {
    request: u64,
    epoch: u64,
    frame: u64,
    tile: u64,
    /// Decided from the validated header in `accept`, never re-derived.
    deferred: bool,
}
// One at a time, on the stack of the receiver.
#[allow(clippy::large_enum_variant)]
pub enum Action {
    Staged,
    Info(Reply),
    Commit(CommitReady),
    /// Confirms unchanged private backing coverage, not a new display write.
    Retain(Reply),
    /// An accepted cursor wire code (never compositor-owned) and its reply.
    /// The compositor stores it; what it means and when it shows is its policy.
    Cursor(u32, Reply),
    /// The number of the list that these names answer. Whether it is still wanted is for
    /// the compositor to say.
    Documents(u64, Documents, Reply),
    /// List, line from 1, and what Files did.
    DocumentOpened(u64, usize, Opened, Reply),
}
pub struct Receiver {
    peer: u64,
    geometry: Geometry,
    timeout: u64,
    last_tick: u64,
    last_request: u64,
    last_rejected: u64,
    frame: u64,
    next_tile: u64,
    /// At least one frame of this epoch had every canonical tile committed.
    /// Only then may later frames omit tiles the client has not changed.
    complete: bool,
    stage: Option<Stage>,
    pixels: [u8; TILE_BYTES],
    closed: bool,
    retained: bool,
    retained_base: u64,
    changed_since_base: [u64; CHANGED_WORDS],
    full_sync_required: bool,
    full_sync_after: u64,
    frame_has_retain: bool,
    /// Accepts version 2; only batch-capable adapters construct this.
    batch: bool,
    /// Accepts `Cursor` (ADR-CURSOR-APP-ROLE-20261217); off by default.
    cursor: bool,
    /// Accepts `Documents` and `DocumentOpened`; off by default, and only on for Files.
    documents: bool,
    /// The epoch's version, fixed by the first accepted Begin/SolidBegin/Retain; 0 = open.
    version: u16,
    /// Deferred tiles of the open batch (at most `BATCH_MAX_TILES - 1`).
    deferred: u32,
    /// Pixels of the deferred tiles (at most 768).
    batch_pixels: u32,
}
impl Receiver {
    pub fn new(peer: u64, geometry: Geometry, timeout: u64) -> Result<Self, Error> {
        geometry.validate()?;
        if peer == 0 || timeout == 0 || timeout > 10000 {
            return Err(Error::Malformed);
        }
        Ok(Self {
            peer,
            geometry,
            timeout,
            last_tick: 0,
            last_request: 0,
            last_rejected: 0,
            frame: 0,
            next_tile: 0,
            complete: false,
            stage: None,
            pixels: [0; TILE_BYTES],
            closed: false,
            retained: false,
            retained_base: 0,
            changed_since_base: [0; CHANGED_WORDS],
            full_sync_required: true,
            full_sync_after: 0,
            frame_has_retain: false,
            batch: false,
            cursor: false,
            documents: false,
            version: 0,
            deferred: 0,
            batch_pixels: 0,
        })
    }
    /// Opt in only when the adapter preserves this peer's private backing
    /// between callbacks and retires/rebinds the receiver whenever it resets.
    pub fn new_retained(peer: u64, geometry: Geometry, timeout: u64) -> Result<Self, Error> {
        let mut receiver = Self::new(peer, geometry, timeout)?;
        receiver.retained = true;
        Ok(receiver)
    }
    /// `new_retained` that also accepts SUR1 version 2 (batched commit
    /// replies). The version is fixed per epoch; version-1 peers are unchanged.
    pub fn new_retained_batched(
        peer: u64,
        geometry: Geometry,
        timeout: u64,
    ) -> Result<Self, Error> {
        let mut receiver = Self::new_retained(peer, geometry, timeout)?;
        receiver.batch = true;
        Ok(receiver)
    }
    /// Receiver-side opt-in to `Cursor`. Without it operation 7 stays
    /// undecodable: no reply and no state change, as at an older receiver.
    pub fn enable_cursor(&mut self) {
        self.cursor = true;
    }
    /// As `enable_cursor`, for the names of documents.
    pub fn enable_documents(&mut self) {
        self.documents = true;
    }
    pub fn is_closed(&self) -> bool {
        self.closed
    }
    /// A version-2 message in a version-1 epoch is undecodable, as at a
    /// receiver that is not batch-capable.
    fn decode(&self, bytes: &[u8]) -> Result<(Header, u16), Error> {
        let (header, version) =
            Header::decode_inner(bytes, if self.batch { BATCH_VERSION } else { VERSION })?;
        if (self.version == VERSION && version == BATCH_VERSION)
            || (header.operation == Operation::Cursor && !self.cursor)
            || (matches!(
                header.operation,
                Operation::Documents | Operation::DocumentOpened
            ) && !self.documents)
        {
            return Err(Error::Malformed);
        }
        Ok((header, version))
    }
    /// The first error reply of a version-2 epoch ends it (I3).
    fn retire_batched(&mut self) {
        if self.version == BATCH_VERSION {
            self.retire();
        }
    }
    pub fn retained_base(&self) -> Option<u64> {
        (self.retained && !self.closed && self.retained_base != 0).then_some(self.retained_base)
    }
    fn invalidate_retained(&mut self) {
        if self.retained {
            self.retained_base = 0;
            self.full_sync_required = true;
            self.full_sync_after = self.frame;
        }
    }
    fn position(&self, header: Header) -> Result<(), Error> {
        self.geometry.rectangle(header.tile)?;
        // Until one full frame exists, tiles are dense from tile 0.
        // Afterwards a frame may skip unchanged tiles but stays
        // strictly increasing; skipped tiles keep this app's own
        // previously committed pixels. The last tile completes a frame.
        // A retained receiver awaiting a full sync stays dense, and RETAIN
        // keeps its explicit sequential coverage.
        let sparse = self.complete
            && header.operation != Operation::Retain
            && !(self.retained && self.full_sync_required);
        if header.frame < self.frame
            || (header.frame == self.frame
                && if sparse {
                    header.tile < self.next_tile
                } else {
                    header.tile != self.next_tile
                })
            || (header.frame > self.frame && !sparse && header.tile != 0)
            || (self.retained && self.full_sync_required && header.frame <= self.full_sync_after)
        {
            return Err(Error::Grid);
        }
        Ok(())
    }
    fn start_frame(&mut self, frame: u64) {
        if frame > self.frame {
            self.frame = frame;
            self.next_tile = 0;
            self.frame_has_retain = false;
        }
    }
    fn finish_frame(&mut self) {
        self.complete |= self.next_tile == self.geometry.tiles();
        if self.retained && self.next_tile == self.geometry.tiles() {
            // A failed transaction requires a NEW frame with only real
            // callbacks. Earlier retained coverage cannot repair that proof.
            if !self.full_sync_required || !self.frame_has_retain {
                self.retained_base = self.frame;
                self.changed_since_base.fill(0);
                self.full_sync_required = false;
            }
        }
    }
    fn clear(&mut self) {
        self.stage = None;
        self.pixels.fill(0);
    }
    pub fn retire(&mut self) {
        self.invalidate_retained();
        self.clear();
        self.deferred = 0;
        self.batch_pixels = 0;
        self.closed = true;
    }
    /// The newest frame that the app began, whole or not.
    pub fn frame(&self) -> u64 {
        self.frame
    }
    pub fn completed_frame(&self) -> Option<u64> {
        if !self.closed
            && (!self.retained || !self.full_sync_required)
            && self.next_tile == self.geometry.tiles()
        {
            Some(self.frame)
        } else {
            None
        }
    }
    fn clock(&mut self, now: u64) -> Result<(), Error> {
        if now < self.last_tick {
            self.retire();
            return Err(Error::Clock);
        }
        self.last_tick = now;
        Ok(())
    }
    /// Expiry never creates a positive tile acknowledgement.
    pub fn expire(&mut self, now: u64) -> Result<Option<Reply>, Error> {
        self.clock(now)?;
        if let Some(stage) = self.stage {
            if now >= stage.deadline {
                self.invalidate_retained();
                self.last_rejected = stage.header.request;
                self.clear();
                let timeout = reply(
                    Header {
                        operation: Operation::Commit,
                        arg0: 0,
                        arg1: 0,
                        ..stage.header
                    },
                    self.version,
                    Err(Error::Timeout),
                    None,
                );
                self.retire_batched();
                return Ok(Some(timeout));
            }
        }
        Ok(None)
    }
    /// Bounded negative response only to the configured actor and a canonical
    /// current-epoch transaction. Retire its staging and suppress error storms
    /// from already queued fragments. There is deliberately no public positive
    /// response builder; successful tiles go through commit_with's callback.
    pub fn reject(&mut self, sender: u64, bytes: &[u8], error: Error) -> Option<Reply> {
        if sender != self.peer || self.closed {
            return None;
        }
        let (mut header, version) = self.decode(bytes).ok()?;
        if header.epoch != self.geometry.epoch || header.request <= self.last_rejected {
            return None;
        }
        if self.stage.is_none() && header.request <= self.last_request {
            return None;
        }
        // Never part of a tile transaction (ADR-CURSOR-APP-ROLE, item 2).
        if self.stage.is_some_and(|stage| {
            header.operation.stands_alone() || stage.header.request != header.request
        }) {
            return None;
        }
        self.last_rejected = header.request;
        self.last_request = self.last_request.max(header.request);
        self.invalidate_retained();
        self.clear();
        if !matches!(header.operation, Operation::Info | Operation::Retain)
            && !header.operation.stands_alone()
        {
            header.operation = Operation::Commit;
            header.arg0 = 0;
            header.arg1 = 0;
        }
        // Before the version is fixed, the refused message's version.
        let version = if self.version == 0 {
            version
        } else {
            self.version
        };
        let refusal = reply(header, version, Err(error), None);
        self.retire_batched();
        Some(refusal)
    }
    pub fn accept(&mut self, sender: u64, now: u64, bytes: &[u8]) -> Result<Action, Error> {
        let result = self.accept_inner(sender, now, bytes);
        if result.is_err() && sender == self.peer && !self.closed {
            if let Ok((header, _)) = self.decode(bytes) {
                // Such a busy request receives no reply during staging and
                // has no effect on the in-flight tile or its retained base.
                let ignored = header.operation.stands_alone()
                    && self.stage.is_some()
                    && matches!(result, Err(Error::Busy));
                if header.epoch == self.geometry.epoch && !ignored {
                    self.invalidate_retained();
                }
            }
        }
        result
    }
    fn accept_inner(&mut self, sender: u64, now: u64, bytes: &[u8]) -> Result<Action, Error> {
        if sender != self.peer {
            return Err(Error::Access);
        }
        if self.closed {
            return Err(Error::Closed);
        }
        self.clock(now)?;
        // Expiry precedes decoding: even malformed traffic must not preserve
        // a token whose deadline is now known to have elapsed.
        if self.stage.is_some_and(|s| now >= s.deadline) {
            self.invalidate_retained();
            self.clear();
            return Err(Error::Timeout);
        }
        let (header, version) = self.decode(bytes)?;
        if header.epoch != self.geometry.epoch {
            return Err(Error::Epoch);
        }
        if header.operation != Operation::Info
            && self.version == BATCH_VERSION
            && version == VERSION
        {
            return Err(Error::Malformed);
        }
        match header.operation {
            Operation::Cursor | Operation::Documents | Operation::DocumentOpened => {
                // Like Info: never inside a staged tile or an open batch, and it
                // does not fix the epoch's version.
                if self.stage.is_some() || self.deferred != 0 {
                    return Err(Error::Busy);
                }
                if header.request <= self.last_request {
                    return Err(Error::Replay);
                }
                if header.operation == Operation::Cursor
                    && CURSOR_COMPOSITOR_OWNED.contains(&header.arg0)
                {
                    return Err(Error::Access);
                }
                let names = match header.operation {
                    Operation::Documents => {
                        Documents::decode(header.arg0, &bytes[HEADER..]).ok_or(Error::Malformed)?
                    }
                    _ => Documents::EMPTY,
                };
                self.last_request = header.request;
                let version = if self.version == 0 {
                    version
                } else {
                    self.version
                };
                let reply = reply(header, version, Ok(0), None);
                Ok(match header.operation {
                    Operation::Documents => Action::Documents(header.frame, names, reply),
                    Operation::DocumentOpened => {
                        let opened = match header.arg0 {
                            0 => Opened::Opened,
                            1 => Opened::Refused,
                            _ => Opened::Gone,
                        };
                        Action::DocumentOpened(header.frame, header.tile as usize, opened, reply)
                    }
                    _ => Action::Cursor(header.arg0, reply),
                })
            }
            Operation::Info | Operation::Begin | Operation::SolidBegin | Operation::Retain => {
                if self.stage.is_some() {
                    return Err(Error::Busy);
                }
                // A batch never spans frames and admits only blit transactions.
                if self.deferred != 0 {
                    if matches!(header.operation, Operation::Info | Operation::Retain) {
                        return Err(Error::Busy);
                    }
                    if header.frame != self.frame {
                        return Err(Error::Grid);
                    }
                }
                if header.request <= self.last_request {
                    return Err(Error::Replay);
                }
                if header.operation == Operation::Info {
                    self.last_request = header.request;
                    return Ok(Action::Info(reply(
                        header,
                        VERSION,
                        Ok(0),
                        Some(self.geometry),
                    )));
                }
                self.position(header)?;
                if header.operation == Operation::Retain {
                    if !self.retained || self.full_sync_required || self.retained_base == 0 {
                        return Err(Error::Access);
                    }
                    if u64at(bytes, HEADER) != self.retained_base {
                        return Err(Error::Replay);
                    }
                    let end = header
                        .tile
                        .checked_add(u64::from(header.arg0))
                        .filter(|end| *end <= self.geometry.tiles())
                        .ok_or(Error::Grid)?;
                    for tile in header.tile..end {
                        if self.changed_since_base[tile as usize / 64] & (1u64 << (tile % 64)) != 0
                        {
                            return Err(Error::Grid);
                        }
                    }
                    now.checked_add(self.timeout).ok_or(Error::Clock)?;
                    self.start_frame(header.frame);
                    self.last_request = header.request;
                    self.next_tile = end;
                    self.frame_has_retain = true;
                    self.finish_frame();
                    if self.version == 0 {
                        self.version = version;
                    }
                    return Ok(Action::Retain(reply(
                        header,
                        self.version,
                        Ok(header.arg0),
                        None,
                    )));
                }
                if header.operation == Operation::SolidBegin && !self.retained {
                    return Err(Error::Access);
                }
                let rectangle = self.geometry.rectangle(header.tile)?;
                if header.arg0 != rectangle.x
                    || header.arg1 != rectangle.y
                    || u16at(bytes, 48) != rectangle.width
                    || u16at(bytes, 50) != rectangle.height
                    || u32at(bytes, 52) as usize != rectangle.bytes()
                {
                    return Err(Error::Grid);
                }
                if header.operation == Operation::SolidBegin && u32at(bytes, 56) >> 24 != 0 {
                    return Err(Error::Pixels);
                }
                let deadline = now.checked_add(self.timeout).ok_or(Error::Clock)?;
                self.start_frame(header.frame);
                let solid = header.operation == Operation::SolidBegin;
                if solid {
                    for pixel in self.pixels[..rectangle.bytes()].as_chunks_mut::<4>().0 {
                        pixel.copy_from_slice(&bytes[56..60]);
                    }
                }
                self.last_request = header.request;
                if self.version == 0 {
                    self.version = version;
                }
                self.stage = Some(Stage {
                    header,
                    rectangle,
                    length: rectangle.bytes(),
                    received: if solid { rectangle.bytes() } else { 0 },
                    deadline,
                    ready: false,
                });
                Ok(Action::Staged)
            }
            Operation::Chunk | Operation::Commit => {
                let stage = self.stage.as_mut().ok_or(Error::Token)?;
                if header.request != stage.header.request
                    || header.frame != stage.header.frame
                    || header.tile != stage.header.tile
                    || stage.ready
                {
                    return Err(Error::Token);
                }
                if header.operation == Operation::Chunk {
                    if stage.header.operation == Operation::SolidBegin {
                        return Err(Error::Length);
                    }
                    let count = header.arg1 as usize;
                    if header.arg0 as usize != stage.received
                        || count != (stage.length - stage.received).min(CHUNK)
                    {
                        return Err(Error::Length);
                    }
                    self.pixels[stage.received..stage.received + count]
                        .copy_from_slice(&bytes[HEADER..]);
                    stage.received += count;
                    return Ok(Action::Staged);
                }
                // Batch checks precede the token, so a refused deferred
                // Commit never reaches the blit callback.
                let deferred = match header.arg0 {
                    0 => false,
                    1 if self.version != BATCH_VERSION => return Err(Error::Malformed),
                    1 if header.tile + 1 == self.geometry.tiles() => return Err(Error::Grid),
                    1 if self.deferred as usize >= BATCH_MAX_TILES - 1 => {
                        return Err(Error::Length)
                    }
                    1 => true,
                    _ => return Err(Error::Malformed),
                };
                if stage.received != stage.length {
                    return Err(Error::Length);
                }
                if self.pixels[..stage.length]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|pixel| pixel[3] != 0)
                {
                    return Err(Error::Pixels);
                }
                stage.ready = true;
                Ok(Action::Commit(CommitReady {
                    request: header.request,
                    epoch: header.epoch,
                    frame: header.frame,
                    tile: header.tile,
                    deferred,
                }))
            }
        }
    }
    /// Root's compositor supplies the real DisplayClient::blit callback. The
    /// callback is mandatory and receives only a validated global rectangle
    /// and complete canonical tile. A failed callback cannot encode success.
    /// This is sequencing support, not proof that an arbitrary callback is I/O.
    pub fn commit_with<E>(
        &mut self,
        token: CommitReady,
        now: u64,
        blit: impl FnOnce(Rectangle, &[u8]) -> Result<(), E>,
    ) -> Result<Reply, Error> {
        // A deferred tile has no reply; only `commit_batched` may complete it.
        if token.deferred {
            self.invalidate_retained();
            return Err(Error::Token);
        }
        self.commit_batched(token, now, blit)?.ok_or(Error::Token)
    }
    /// `commit_with` for batch-capable adapters. `Ok(None)` means a deferred
    /// tile was blitted and counted; the adapter sends nothing for it. Every
    /// error reply of a version-2 epoch retires the receiver.
    pub fn commit_batched<E>(
        &mut self,
        token: CommitReady,
        now: u64,
        blit: impl FnOnce(Rectangle, &[u8]) -> Result<(), E>,
    ) -> Result<Option<Reply>, Error> {
        let result = self.commit_inner(token, now, blit);
        if result.is_err() {
            self.invalidate_retained();
        }
        result
    }
    fn commit_inner<E>(
        &mut self,
        token: CommitReady,
        now: u64,
        blit: impl FnOnce(Rectangle, &[u8]) -> Result<(), E>,
    ) -> Result<Option<Reply>, Error> {
        if self.closed {
            return Err(Error::Closed);
        }
        self.clock(now)?;
        let stage = self.stage.ok_or(Error::Token)?;
        if !stage.ready
            || stage.header.request != token.request
            || stage.header.epoch != token.epoch
            || stage.header.frame != token.frame
            || stage.header.tile != token.tile
        {
            return Err(Error::Token);
        }
        // Fresh native monotone time is required from the trusted adapter at
        // admission, before the first blit. This is not a vsync/deadline promise
        // across later preemption, and does not undo already written pixels.
        if now >= stage.deadline {
            self.invalidate_retained();
            self.last_rejected = stage.header.request;
            let header = Header {
                operation: Operation::Commit,
                arg0: 0,
                arg1: 0,
                ..stage.header
            };
            self.clear();
            let timeout = reply(header, self.version, Err(Error::Timeout), None);
            self.retire_batched();
            return Ok(Some(timeout));
        }
        if self.retained && self.full_sync_required && stage.header.frame <= self.full_sync_after {
            self.clear();
            let grid = reply(
                Header {
                    operation: Operation::Commit,
                    arg0: 0,
                    arg1: 0,
                    ..stage.header
                },
                self.version,
                Err(Error::Grid),
                None,
            );
            self.retire_batched();
            return Ok(Some(grid));
        }
        // Checked before the blit; both grow only after it returned Ok.
        let pixels = stage.length as u32 / 4;
        let batch_pixels = self
            .batch_pixels
            .checked_add(pixels)
            .ok_or(Error::Exhausted)?;
        let deferred = self.deferred.checked_add(1).ok_or(Error::Exhausted)?;
        let global = Rectangle {
            x: self.geometry.assigned.x + stage.rectangle.x,
            y: self.geometry.assigned.y + stage.rectangle.y,
            ..stage.rectangle
        };
        if self.retained {
            let tile = stage.header.tile as usize;
            self.changed_since_base[tile / 64] |= 1u64 << (tile % 64);
        }
        let result = blit(global, &self.pixels[..stage.length])
            .map(|()| batch_pixels)
            .map_err(|_| Error::Blit);
        if result.is_ok() {
            self.frame = stage.header.frame;
            self.next_tile = stage.header.tile.checked_add(1).ok_or(Error::Exhausted)?;
            self.finish_frame();
            if token.deferred {
                self.deferred = deferred;
                self.batch_pixels = batch_pixels;
                self.clear();
                return Ok(None);
            }
            self.deferred = 0;
            self.batch_pixels = 0;
        } else {
            self.invalidate_retained();
        }
        let header = Header {
            operation: Operation::Commit,
            arg0: 0,
            arg1: 0,
            ..stage.header
        };
        self.clear();
        let response = reply(header, self.version, result, None);
        if result.is_err() {
            self.retire_batched();
        }
        Ok(Some(response))
    }
}
