//! AUTH1 wire format, version 1 (FR-S02; interface proposal #564 c7552865463).
//!
//! Every message is exactly [`SIZE`] bytes: a 16-byte header
//! `op u8 | ver u8 | body_len u16 LE | request_id u64 LE | status i32 LE`,
//! then `body_len` body bytes, then zero padding. Requests carry status 0; a
//! reply uses `op | REPLY`. Every reply body starts with a 16-byte
//! [`Snapshot`], so the flags travel on every reply, including GRANTED.

use core::num::NonZeroU16;

pub const SIZE: usize = 256;
pub const HEADER: usize = 16;
pub const BODY: usize = SIZE - HEADER;
pub const VERSION: u8 = 1;
pub const REPLY: u8 = 0x80;

pub const STATUS: u8 = 1;
pub const VERIFY: u8 = 2;
pub const ACTIVATE: u8 = 3;
pub const LOCK: u8 = 4;
pub const CANCEL: u8 = 5;
/// First use, the first of two messages: name and password in, the text of the
/// recovery key out. Nothing is stored yet.
pub const ENROL: u8 = 6;
/// U change C3: account list, paged because 8 entries exceed one message.
pub const LIST: u8 = 7;
/// First use, the second message: the copy of the recovery key that the person typed.
/// `INVALID` carries the first group that differs, 1 to 8; `LOCKED` means that no
/// recovery key waits for a copy any more.
pub const CONFIRM: u8 = 8;
/// Extend the copy period of the specified ENROL request (little-endian u64).
/// GRANTED carries the count (u8) and the new deadline in ticks (little-endian u64).
pub const EXTEND: u8 = 9;
/// Only in a recovery start: the ticket of a `VERIFY` with the recovery key and the new
/// password. `GRANTED` means that the new password counts; no session opens.
pub const RENEW: u8 = 10;

/// Only in an ordinary start, while nobody is signed in: ask for one start of the recovery
/// environment. `GRANTED` means that the disk holds the request, not that the next start is
/// a recovery start. `BUSY`: ask again. It needs no secret and opens nothing.
pub const RECOVER: u8 = 11;

pub const GRANTED: i32 = 0;
pub const DENIED: i32 = -1;
pub const THROTTLED: i32 = -2;
pub const LOCKED: i32 = -3;
pub const UNAVAILABLE: i32 = -4;
pub const INVALID: i32 = -5;
pub const BUSY: i32 = -6;

/// Reply flag: the unwrap secret is not hardware-bound, so there is no O2 claim.
pub const TEST_SECRET: u8 = 1;
/// Reply flag: keys have not been erased by a confirmed LOCK.
pub const KEYS_LIVE: u8 = 2;
/// Reply flag: this start tries an update and nobody signed in yet. For the text at sign-in only; it permits nothing.
pub const UPDATE_TRIAL: u8 = 4;
/// Reply flag: the recovery copy runs because no installed copy can start. For the page
/// that says so; it permits nothing and refuses nothing.
pub const RECOVERY_COPY: u8 = 8;
/// Reply flag: this is a recovery start, in which the recovery key opens the way to a new
/// password. For the pages that ask for it; it permits nothing.
pub const RECOVERY_START: u8 = 16;
/// Reply flag: the TPM of this computer only has the older kind of key. For the advice at a
/// new password; it permits nothing.
pub const OLDER_CHIP: u8 = 32;

pub const MAX_SECRET: usize = 128;
pub const TICKET: usize = 32;
pub const SNAPSHOT: usize = 16;
pub const MAX_NAME: usize = keyring_core::o2::records::NAME_MAX;
pub const MIN_ENROL_SECRET: usize = 8;
pub const MAX_ACCOUNTS: usize = 8;
/// A recovery key in `VERIFY`: its symbols without spaces and hyphens.
pub const RECOVERY_SECRET: usize = keyring_core::o2::rk::SYMBOLS;
/// The longest typed copy in `CONFIRM`.
pub const MAX_COPY: usize = 64;
/// LIST entry: `account u64 | name_len u8 | name[32]`.
pub const ENTRY: usize = 8 + 1 + MAX_NAME;
/// Entries per LIST reply: (BODY - SNAPSHOT - 8) / ENTRY.
pub const LIST_PAGE: usize = 5;
const _: () = assert!(SNAPSHOT + 8 + LIST_PAGE * ENTRY <= BODY);
/// VERIFY body before the secret: `account u64 | method u8 | rsvd[5] | secret_len u16`.
const VERIFY_FIXED: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Password = 1,
    LocalPin = 2,
    /// The recovery key of the account; the TPM is not asked.
    Recovery = 3,
}

/// Why something cannot be done now: the byte after the snapshot of an `UNAVAILABLE` or
/// `LOCKED` reply, or no byte. It never depends on whether the secret was right, so
/// `DENIED` has none, and a failure that only the right secret can reach is `TpmSilent`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// The trial of an update. An account can be made after a start that follows its
    /// confirmation.
    TrialStart = 1,
    NoTpm = 2,
    TpmSilent = 3,
    /// Nobody approved the way in which the computer started.
    NotApproved = 4,
    /// The TPM takes no secret for now. Two more bytes: the minutes after which it
    /// takes one attempt again, at most, or zero when it did not say. Only for a text.
    TpmLockout = 5,
    /// The records are damaged, or do not belong to this TPM.
    Records = 6,
    /// The disk does not answer.
    Disk = 7,
    /// The computer does not give the random bytes that a key needs.
    NoRandom = 8,
    /// A newer version wrote the records or their disk.
    Newer = 9,
    /// An account was opened since the start, so another one can be made only after a restart.
    SignedIn = 10,
    /// The computer has too little memory to sign anybody in. The list says so from the start.
    LittleMemory = 11,
}
impl Cause {
    pub fn read(extra: &[u8]) -> Option<Self> {
        match extra {
            [1] => Some(Self::TrialStart),
            [2] => Some(Self::NoTpm),
            [3] => Some(Self::TpmSilent),
            [4] => Some(Self::NotApproved),
            [5, _, _] => Some(Self::TpmLockout),
            [6] => Some(Self::Records),
            [7] => Some(Self::Disk),
            [8] => Some(Self::NoRandom),
            [9] => Some(Self::Newer),
            [10] => Some(Self::SignedIn),
            [11] => Some(Self::LittleMemory),
            _ => None,
        }
    }
    /// The minutes of a [`Cause::TpmLockout`].
    pub fn minutes(extra: &[u8]) -> Option<NonZeroU16> {
        match *extra {
            [5, low, high] => NonZeroU16::new(u16::from_le_bytes([low, high])),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    User = 1,
    Idle = 2,
    Init = 3,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Request<'a> {
    Status,
    Recover,
    Verify {
        account: u64,
        method: Method,
        secret: &'a [u8],
    },
    Activate {
        ticket: &'a [u8; TICKET],
    },
    Renew {
        ticket: &'a [u8; TICKET],
        secret: &'a [u8],
    },
    Lock {
        reason: Reason,
    },
    Cancel,
    Enrol {
        name: &'a [u8],
        secret: &'a [u8],
    },
    List {
        start: u8,
    },
    Extend {
        enrol: u64,
    },
    Confirm {
        copy: &'a [u8],
    },
}

/// Service view carried at the start of every reply body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub state: u8,
    pub flags: u8,
    pub failures: u32,
    /// U change C1: milliseconds, independent of the kernel tick rate.
    pub retry_after_ms: u64,
}

/// Op and request id of any message, readable even when it is invalid.
pub fn ids(msg: &[u8; SIZE]) -> (u8, u64) {
    let mut id = [0u8; 8];
    id.copy_from_slice(&msg[4..12]);
    (msg[0], u64::from_le_bytes(id))
}

/// Strict request decoding: version 1, status 0, exact body length per op,
/// zero reserved bytes and zero padding. Anything else is `None` (INVALID).
pub fn parse(msg: &[u8; SIZE]) -> Option<Request<'_>> {
    let len = usize::from(u16::from_le_bytes([msg[2], msg[3]]));
    if msg[1] != VERSION
        || msg[12..16] != [0; 4]
        || len > BODY
        || msg[HEADER + len..].iter().any(|b| *b != 0)
    {
        return None;
    }
    let body = &msg[HEADER..HEADER + len];
    let zero = |r: &[u8]| r.iter().all(|b| *b == 0);
    match (msg[0], len) {
        (STATUS, 0) => Some(Request::Status),
        (CANCEL, 0) => Some(Request::Cancel),
        (RECOVER, 0) => Some(Request::Recover),
        (EXTEND, 8) => Some(Request::Extend {
            enrol: u64::from_le_bytes(body.try_into().ok()?),
        }),
        (ACTIVATE, TICKET) => Some(Request::Activate {
            ticket: body.try_into().ok()?,
        }),
        (LOCK, 8) if zero(&body[1..]) => Some(Request::Lock {
            reason: match body[0] {
                1 => Reason::User,
                2 => Reason::Idle,
                3 => Reason::Init,
                _ => return None,
            },
        }),
        (LIST, 8) if zero(&body[1..]) => Some(Request::List { start: body[0] }),
        // RENEW: `ticket[32] | secret_len u16 | secret (8..=128)`.
        (RENEW, n) if n > TICKET + 2 => {
            let (ticket, rest) = body.split_first_chunk()?;
            let (length, secret) = rest.split_first_chunk()?;
            let fits = usize::from(u16::from_le_bytes(*length)) == secret.len()
                && (MIN_ENROL_SECRET..=MAX_SECRET).contains(&secret.len());
            fits.then_some(Request::Renew { ticket, secret })
        }
        // CONFIRM: `len u8 | copy (0..=64)`.
        (CONFIRM, n) if (1..=1 + MAX_COPY).contains(&n) && n == 1 + usize::from(body[0]) => {
            Some(Request::Confirm { copy: &body[1..] })
        }
        // ENROL: `name_len u8 | rsvd[7] | name (1..=32, UTF-8) | secret_len u16 | secret (8..=128)`.
        (ENROL, n) if n > 10 && zero(&body[1..8]) => {
            let name_len = usize::from(body[0]);
            if name_len == 0 || name_len > MAX_NAME || n < 10 + name_len {
                return None;
            }
            let name = &body[8..8 + name_len];
            let at = 8 + name_len;
            let secret_len = usize::from(u16::from_le_bytes([body[at], body[at + 1]]));
            if !(MIN_ENROL_SECRET..=MAX_SECRET).contains(&secret_len)
                || n != at + 2 + secret_len
                || core::str::from_utf8(name).is_err()
            {
                return None;
            }
            Some(Request::Enrol {
                name,
                secret: &body[at + 2..],
            })
        }
        // n > VERIFY_FIXED together with the exact length check forces secret_len >= 1.
        (VERIFY, n) if n > VERIFY_FIXED && zero(&body[9..14]) => {
            let secret_len = usize::from(u16::from_le_bytes([body[14], body[15]]));
            if secret_len > MAX_SECRET || n != VERIFY_FIXED + secret_len {
                return None;
            }
            let method = match body[8] {
                1 => Method::Password,
                2 => Method::LocalPin,
                3 if secret_len == RECOVERY_SECRET => Method::Recovery,
                _ => return None,
            };
            let mut account = [0u8; 8];
            account.copy_from_slice(&body[..8]);
            Some(Request::Verify {
                account: u64::from_le_bytes(account),
                method,
                secret: &body[VERIFY_FIXED..],
            })
        }
        _ => None,
    }
}

fn message(op: u8, request_id: u64, status: i32, parts: &[&[u8]]) -> Option<[u8; SIZE]> {
    let len: usize = parts.iter().map(|p| p.len()).sum();
    if len > BODY {
        return None;
    }
    let mut out = [0u8; SIZE];
    out[0] = op;
    out[1] = VERSION;
    out[2..4].copy_from_slice(&(len as u16).to_le_bytes());
    out[4..12].copy_from_slice(&request_id.to_le_bytes());
    out[12..16].copy_from_slice(&status.to_le_bytes());
    let mut at = HEADER;
    for part in parts {
        out[at..at + part.len()].copy_from_slice(part);
        at += part.len();
    }
    Some(out)
}

/// Client request with a raw body (STATUS, ACTIVATE, LOCK, CANCEL, RECOVER).
pub fn request(op: u8, request_id: u64, body: &[u8]) -> Option<[u8; SIZE]> {
    message(op, request_id, 0, &[body])
}

/// Client VERIFY request. The caller wipes its own copy of the secret.
pub fn verify(request_id: u64, account: u64, method: Method, secret: &[u8]) -> Option<[u8; SIZE]> {
    if secret.is_empty() || secret.len() > MAX_SECRET {
        return None;
    }
    let mut fixed = [0u8; VERIFY_FIXED];
    fixed[..8].copy_from_slice(&account.to_le_bytes());
    fixed[8] = method as u8;
    fixed[14..].copy_from_slice(&(secret.len() as u16).to_le_bytes());
    message(VERIFY, request_id, 0, &[&fixed, secret])
}

/// Client ENROL request. The caller wipes its own copy of the secret.
pub fn enrol(request_id: u64, name: &[u8], secret: &[u8]) -> Option<[u8; SIZE]> {
    if name.is_empty()
        || name.len() > MAX_NAME
        || !(MIN_ENROL_SECRET..=MAX_SECRET).contains(&secret.len())
    {
        return None;
    }
    let mut head = [0u8; 8];
    head[0] = name.len() as u8;
    let len = (secret.len() as u16).to_le_bytes();
    message(ENROL, request_id, 0, &[&head, name, &len, secret])
}

/// Client RENEW request. The caller wipes its own copy of the secret.
pub fn renew(request_id: u64, ticket: &[u8; TICKET], secret: &[u8]) -> Option<[u8; SIZE]> {
    if !(MIN_ENROL_SECRET..=MAX_SECRET).contains(&secret.len()) {
        return None;
    }
    let len = (secret.len() as u16).to_le_bytes();
    message(RENEW, request_id, 0, &[ticket, &len, secret])
}

/// Client CONFIRM request. The caller wipes its own copy.
pub fn confirm(request_id: u64, copy: &[u8]) -> Option<[u8; SIZE]> {
    if copy.len() > MAX_COPY {
        return None;
    }
    message(CONFIRM, request_id, 0, &[&[copy.len() as u8], copy])
}

/// Service reply: snapshot, then the op-specific extra bytes.
pub fn reply(op: u8, request_id: u64, status: i32, snap: Snapshot, extra: &[u8]) -> [u8; SIZE] {
    let mut head = [0u8; SNAPSHOT];
    head[0] = snap.state;
    head[1] = snap.flags;
    head[4..8].copy_from_slice(&snap.failures.to_le_bytes());
    head[8..].copy_from_slice(&snap.retry_after_ms.to_le_bytes());
    message(op | REPLY, request_id, status, &[&head, extra])
        .expect("reply extras are bounded by construction")
}

/// Client-side reply decoding: `(op, request_id, status, snapshot, extra)`.
pub fn decode_reply(msg: &[u8; SIZE]) -> Option<(u8, u64, i32, Snapshot, &[u8])> {
    let len = usize::from(u16::from_le_bytes([msg[2], msg[3]]));
    if msg[0] & REPLY == 0
        || msg[1] != VERSION
        || !(SNAPSHOT..=BODY).contains(&len)
        || msg[HEADER + len..].iter().any(|b| *b != 0)
        || msg[HEADER + 2..HEADER + 4] != [0; 2]
    {
        return None;
    }
    let (op, id) = ids(msg);
    let word = |at: usize, n: usize| {
        let mut b = [0u8; 8];
        b[..n].copy_from_slice(&msg[at..at + n]);
        u64::from_le_bytes(b)
    };
    let snap = Snapshot {
        state: msg[HEADER],
        flags: msg[HEADER + 1],
        failures: word(HEADER + 4, 4) as u32,
        retry_after_ms: word(HEADER + 8, 8),
    };
    Some((
        op & !REPLY,
        id,
        word(12, 4) as u32 as i32,
        snap,
        &msg[HEADER + SNAPSHOT..HEADER + len],
    ))
}
