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
    /// Stage one chunk of a part for the next SAVE. The service makes the
    /// search index from the text, so the two always belong together.
    pub const PUT: u8 = 3;
    /// Store the staged parts -> new `handle`, new `revision`. data = a new
    /// title, or nothing to keep the name. With a title and no staged part it
    /// only renames: that version replaces the current one, and the older
    /// versions stay.
    pub const SAVE: u8 = 4;
    /// `part`, `offset` -> `total` and data. Start at offset 0. `version` = 0,
    /// or the content revision of an older version.
    pub const READ: u8 = 5;
    /// data = a piece of text -> `total` is 1 when the stored text contains it,
    /// compared in lower case, else 0. The project need not be open.
    pub const SEARCH: u8 = 6;
    /// `version` = content revision the user chose -> new `handle`, `revision`.
    /// Needs a matching ASK that the user allowed. Any attempt uses that up.
    pub const RESTORE: u8 = 8;
    pub const CLOSE: u8 = 9;
    /// Close the key session. Only a new service instance can continue.
    pub const LOCK: u8 = 10;
    /// RESTORE for a project that cannot be opened, because its current version
    /// is damaged or not authentic: `object`, its current `revision` and the
    /// `version` to restore -> `handle`, new `revision`. `Invalid` when the
    /// project does open. Needs a matching ASK that the user allowed, like
    /// RESTORE, and no open project.
    pub const RECOVER: u8 = 13;
    /// `object` -> `part` = its `state`, `revision`, `version`
    /// = content revision, `total` = stored bytes, data = `Listed` and the
    /// authenticated name. No name means that this project is damaged.
    /// When no object is `FREE`, emptying the trash makes room.
    pub const LIST: u8 = 14;
    /// `object`, `revision` -> new `revision`. Works for a damaged project too.
    /// This and PURGE never touch the open project: `Busy` when it is the same.
    pub const TRASH: u8 = 16;
    /// `object` in the trash, its `revision` -> new `revision`. Frees the space.
    /// The encrypted bytes stay on the disk until the space is used again.
    pub const PURGE: u8 = 17;
    /// `object` in the trash, its `revision` -> `handle`, new `revision`.
    pub const UNTRASH: u8 = 18;
    /// Have the trusted shell ask the user. `part` = one of `ask`, and
    /// `version` as in the request that follows, or 0 for an export. A restore
    /// or export names the open project by its `handle`, a recovery names
    /// `object` and `revision` -> `total` = number of the question. It does not
    /// wait. `Busy` while the last one has no answer, `NotApproved` without a
    /// shell. The shell limits how often a client can ask.
    pub const ASK: u8 = 19;
    /// `total` = number of the question -> `part` = its `outcome`. An allowed
    /// export is reported once.
    pub const ASKED: u8 = 20;
    /// Service to shell, without a reply: `part` = one of `ask`, or 0 when
    /// question `total` no longer stands. `object`, `revision`, `version` and
    /// `offset` = how many saves that version lies back. data = the
    /// authenticated name, or nothing when it could not be verified. The same
    /// number may come again and is the same question. The service sends no other
    /// one before the shell has confirmed this one.
    pub const QUESTION: u8 = 21;
    /// Shell to service, without a reply: `total` = number of the question,
    /// `part` = its `outcome`. `WAITING` only confirms that the shell has read
    /// one QUESTION, and is due for each of them.
    pub const ANSWER: u8 = 22;
}
/// What the user is asked to allow.
pub mod ask {
    pub const RESTORE: u8 = 1;
    pub const RECOVER: u8 = 2;
    /// A copy without encryption, which the client writes itself.
    pub const EXPORT: u8 = 3;
}
pub mod outcome {
    pub const WAITING: u8 = 0;
    pub const ALLOWED: u8 = 1;
    pub const REFUSED: u8 = 2;
    /// Not answered, already used, or no longer about the current version.
    pub const WITHDRAWN: u8 = 3;
    /// Refused without asking the user, after too many questions in a row.
    pub const LATER: u8 = 4;
}
/// What LIST found.
pub mod state {
    pub const FREE: u8 = 0;
    pub const STORED: u8 = 1;
    /// Open now, so this exact revision was authenticated.
    pub const OPEN: u8 = 2;
    pub const TRASH: u8 = 3;
}
pub mod part {
    pub const MARKDOWN: u8 = 1;
    pub const PNG: u8 = 2;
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
    /// The user has not allowed exactly this request in the trusted shell.
    NotApproved = 14,
    /// The object already holds a project, or one in the trash.
    Occupied = 15,
}

impl Status {
    pub fn from_code(code: u8) -> Option<Self> {
        use Status::*;
        let all = [
            Ok,
            Invalid,
            Stale,
            Busy,
            Access,
            Locked,
            NotDurable,
            Missing,
            TooLarge,
            Full,
            Damaged,
            Unsupported,
            Uncertain,
            Unavailable,
            NotApproved,
            Occupied,
        ];
        all.get(usize::from(code)).copied()
    }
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
/// `total` is a number and `offset` stays zero.
const NUMBER: u8 = 128;
fn fields(op: u8) -> Option<u8> {
    Some(match op {
        op::OPEN => OBJECT,
        op::NEW => OBJECT | BODY,
        op::PUT => HANDLE | PART | RANGE | BODY,
        op::SAVE => HANDLE | BODY,
        op::CLOSE => HANDLE,
        op::READ => HANDLE | PART | RANGE | VERSION,
        op::SEARCH => OBJECT | BODY,
        op::RESTORE => HANDLE | VERSION,
        op::LOCK => 0,
        op::RECOVER => OBJECT | REVISION | VERSION,
        op::LIST => OBJECT,
        op::TRASH | op::PURGE | op::UNTRASH => OBJECT | REVISION,
        op::ASK => PART | HANDLE | OBJECT | VERSION,
        op::ASKED => NUMBER,
        op::ANSWER => PART | NUMBER,
        _ => return None,
    })
}

/// The data of a LIST reply: this fixed part, then the name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Listed {
    /// Content revisions that RESTORE can bring back, newest first, or 0.
    pub retained: [u64; 2],
    /// Volume clock of the last change.
    pub modified: u64,
}
pub const LISTED: usize = 24;

impl Listed {
    pub fn encode(&self) -> [u8; LISTED] {
        let mut b = [0; LISTED];
        b[..8].copy_from_slice(&self.retained[0].to_le_bytes());
        b[8..16].copy_from_slice(&self.retained[1].to_le_bytes());
        b[16..].copy_from_slice(&self.modified.to_le_bytes());
        b
    }
    /// The fixed part and the name.
    pub fn decode(data: &[u8]) -> Option<(Self, &[u8])> {
        let (b, name) = data.split_first_chunk::<LISTED>()?;
        let at = |i: usize| {
            b[i..i + 8]
                .iter()
                .rev()
                .fold(0, |n, x| n << 8 | u64::from(*x))
        };
        let listed = Self {
            retained: [at(0), at(8)],
            modified: at(16),
        };
        Some((listed, name))
    }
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
    pub fn is_request(&self, frame: &[u8]) -> bool {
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
            && allowed(RANGE | NUMBER, self.total == 0)
            && allowed(RANGE, self.offset == 0)
            && allowed(VERSION, self.version == 0)
            && allowed(BODY, frame.len() == HEADER)
    }
}
