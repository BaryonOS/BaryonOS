//! Fixed frames between the project service, its one client and the trusted shell. Little endian.
//! A frame never carries a key, key index, nonce, envelope or key record.
use nieuw_os_sdk_runtime::MAX_PAYLOAD;

pub const TAG: u64 = u64::from_le_bytes(*b"BYUFSV01");
pub const HEADER: usize = 48;
pub const DATA: usize = MAX_PAYLOAD - HEADER;

/// Requests. The fields that each one may use are listed in `fields`.
pub mod op {
    /// `object` -> `handle`, `revision`.
    pub const OPEN: u8 = 1;
    /// `object`, data = title -> `handle` for a project that is not stored yet.
    pub const NEW: u8 = 2;
    /// Stage one chunk of a part for the next SAVE.
    pub const PUT: u8 = 3;
    /// Store the staged parts -> new `handle`, new `revision`.
    pub const SAVE: u8 = 4;
    /// `part`, `offset` -> `total` and data. Start at offset 0.
    pub const READ: u8 = 5;
    /// data = exact term -> `total` is 1 when found, otherwise 0.
    pub const SEARCH: u8 = 6;
    /// `part`, `object` = free destination, data = name -> `version` = its
    /// revision. `handle` is 0 when the project could not be opened again.
    /// Needs a matching APPROVE_EXPORT.
    pub const EXPORT: u8 = 7;
    /// `version` = content revision the user chose -> new `handle`, `revision`.
    /// Needs a matching APPROVE_RESTORE.
    pub const RESTORE: u8 = 8;
    pub const CLOSE: u8 = 9;
    /// Close the key session. Only a new service instance can continue.
    pub const LOCK: u8 = 10;
    /// Shell only, after the user confirmed: `object`, its current `revision`
    /// and the `version` to restore. One attempt uses it up.
    pub const APPROVE_RESTORE: u8 = 11;
    /// Shell only, after the user confirmed: `object`, its current `revision`,
    /// `part`, `version` = destination object and data = destination name.
    pub const APPROVE_EXPORT: u8 = 12;
    /// RESTORE for a project that cannot be opened, because its current version
    /// is damaged or not authentic: `object`, its current `revision` and the
    /// `version` to restore -> `handle`, new `revision`. `Invalid` when the
    /// project does open. Needs a matching APPROVE_RESTORE directly before it,
    /// given while no project was open.
    pub const RECOVER: u8 = 13;
}
pub mod part {
    pub const MARKDOWN: u8 = 1;
    pub const PNG: u8 = 2;
    /// Can be stored, not read back.
    pub const INDEX: u8 = 3;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Status {
    Ok = 0,
    Invalid = 1,
    /// The handle or revision is not current.
    Stale = 2,
    /// Another project is open, the volume has an unfinished upload, or too
    /// many saves came at once. An open project stays open: try again.
    Busy = 3,
    /// The key service refused the key. Also when another program changed or
    /// copied the object, because its keys belong to one stored revision.
    Access = 4,
    Locked = 5,
    /// This system cannot keep project keys after a restart.
    NotDurable = 6,
    Missing = 7,
    TooLarge = 8,
    Full = 9,
    /// The stored bytes failed authentication or validation.
    Damaged = 10,
    /// A valid layout that this version does not support.
    Unsupported = 11,
    /// The save may or may not have been stored. Open the project to find out.
    Uncertain = 12,
    Unavailable = 13,
    /// The user has not confirmed exactly this request in the trusted shell.
    NotApproved = 14,
    /// The export destination already holds an object. The project stays open.
    Occupied = 15,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Header {
    pub op: u8,
    pub part: u8,
    /// `Status` in a reply, zero in a request.
    pub status: u8,
    /// Copied into the reply.
    pub request: u32,
    pub handle: u64,
    pub revision: u64,
    pub object: u64,
    pub total: u32,
    pub offset: u32,
    pub version: u64,
}

const HANDLE: u8 = 1;
const OBJECT: u8 = 2;
const PART: u8 = 4;
const RANGE: u8 = 8;
const VERSION: u8 = 16;
const BODY: u8 = 32;
const REVISION: u8 = 64;
fn fields(op: u8) -> Option<u8> {
    Some(match op {
        op::OPEN => OBJECT,
        op::NEW => OBJECT | BODY,
        op::PUT => HANDLE | PART | RANGE | BODY,
        op::SAVE | op::CLOSE => HANDLE,
        op::READ => HANDLE | PART | RANGE,
        op::SEARCH => HANDLE | BODY,
        op::EXPORT => HANDLE | PART | OBJECT | BODY,
        op::RESTORE => HANDLE | VERSION,
        op::LOCK => 0,
        op::APPROVE_RESTORE | op::RECOVER => OBJECT | REVISION | VERSION,
        op::APPROVE_EXPORT => OBJECT | REVISION | PART | VERSION | BODY,
        _ => return None,
    })
}

impl Header {
    pub fn encode(&self) -> [u8; HEADER] {
        let mut b = [0; HEADER];
        b[0] = self.op;
        b[1] = self.part;
        b[2] = self.status;
        b[4..8].copy_from_slice(&self.request.to_le_bytes());
        b[8..16].copy_from_slice(&self.handle.to_le_bytes());
        b[16..24].copy_from_slice(&self.revision.to_le_bytes());
        b[24..32].copy_from_slice(&self.object.to_le_bytes());
        b[32..36].copy_from_slice(&self.total.to_le_bytes());
        b[36..40].copy_from_slice(&self.offset.to_le_bytes());
        b[40..].copy_from_slice(&self.version.to_le_bytes());
        b
    }
    /// The frame's header and data. `None` when the frame is too short.
    pub fn decode(frame: &[u8]) -> Option<(Self, &[u8])> {
        let (h, data) = frame.split_first_chunk::<HEADER>()?;
        let u32at = |i: usize| u32::from_le_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]);
        let u64at = |i: usize| u64::from(u32at(i)) | u64::from(u32at(i + 4)) << 32;
        let header = Self {
            op: h[0],
            part: h[1],
            status: h[2],
            request: u32at(4),
            handle: u64at(8),
            revision: u64at(16),
            object: u64at(24),
            total: u32at(32),
            offset: u32at(36),
            version: u64at(40),
        };
        Some((header, data))
    }
    /// A known request in which every unused field is zero.
    pub(crate) fn is_request(&self, frame: &[u8]) -> bool {
        let Some(used) = fields(self.op) else {
            return false;
        };
        let allowed = |field: u8, zero: bool| used & field != 0 || zero;
        self.status == 0
            && frame[3] == 0
            && allowed(HANDLE, self.handle == 0)
            && allowed(HANDLE | REVISION, self.revision == 0)
            && allowed(OBJECT, self.object == 0)
            && allowed(PART, self.part == 0)
            && allowed(RANGE, self.total == 0 && self.offset == 0)
            && allowed(VERSION, self.version == 0)
            && allowed(BODY, frame.len() == HEADER)
    }
}
