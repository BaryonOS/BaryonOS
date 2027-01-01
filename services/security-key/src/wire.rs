//! KEY1, version 1: messages of 256 bytes between sign-in and this process.
//!
//! `op u8 | version u8 | length u16 | request u64 | status i32`, then the body, then zeros. All numbers are
//! little-endian. This process only answers. Sign-in starts one question with [`PUT`] and reads how far it is
//! with [`POLL`], so it never waits here for a finger.

use crate::ask::MAX;
use ctap_core::message::Info;

pub const SIZE: usize = 256;
pub const HEADER: usize = 16;
pub const BODY: usize = SIZE - HEADER;
pub const VERSION: u8 = 1;
pub const REPLY: u8 = 0x80;

/// A part of a question: `key u64 | offset u16 | total u16`, then the bytes. The last part starts it.
pub const PUT: u8 = 1;
/// `offset u16`. The answer has a [`View`], and then the result from that offset.
pub const POLL: u8 = 2;
/// `key u64`. Ends the question that waits for a touch; [`POLL`] tells when it has ended.
pub const CANCEL: u8 = 3;
/// `key u64`. Leaves this key and takes the next one.
pub const NEXT: u8 = 4;
/// Eight fresh random bytes, once for each process. Before it no key is taken: they tell the answers to this
/// process from those to an earlier one, and this process has no random source.
pub const SEED: u8 = 5;

pub const OK: i32 = 0;
pub const UNAVAILABLE: i32 = -4;
pub const INVALID: i32 = -5;
pub const BUSY: i32 = -6;

pub const PUT_HEAD: usize = 12;
pub const PART: usize = BODY - PUT_HEAD;
pub const VIEW: usize = 16;
/// The part of a result in one answer to [`POLL`].
pub const PAGE: usize = BODY - VIEW;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    /// No key.
    Empty = 0,
    /// There is a key, and it is not known yet what it can do.
    Opening = 1,
    Ready = 2,
    Working = 3,
    Touch = 4,
    /// The result is an [`Answer`](crate::ask::Answer).
    Done = 5,
    /// The key said no; `code` is its reason.
    Refused = 6,
    /// This key is of no use; `code` is a [`Fault`].
    Broken = 7,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fault {
    /// It knows only the older protocol.
    Old = 1,
    Silent = 2,
    /// It breaks the protocol.
    Nonsense = 3,
}

/// What [`POLL`] tells.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct View {
    pub state: State,
    pub code: u8,
    /// Zero when there is no key. Never the same again for another key.
    pub key: u64,
    pub info: Info,
    /// The length of the whole result.
    pub total: usize,
}

impl View {
    pub fn write(&self) -> [u8; VIEW] {
        let mut out = [0; VIEW];
        out[0] = self.state as u8;
        out[1] = self.code;
        out[2..4].copy_from_slice(&pack(&self.info).to_le_bytes());
        out[4..6].copy_from_slice(&(self.total as u16).to_le_bytes());
        out[8..].copy_from_slice(&self.key.to_le_bytes());
        out
    }

    pub fn read(bytes: &[u8; VIEW]) -> Option<Self> {
        let state = match bytes[0] {
            0 => State::Empty,
            1 => State::Opening,
            2 => State::Ready,
            3 => State::Working,
            4 => State::Touch,
            5 => State::Done,
            6 => State::Refused,
            7 => State::Broken,
            _ => return None,
        };
        let total = usize::from(u16::from_le_bytes([bytes[4], bytes[5]]));
        if bytes[6..8] != [0; 2] || total > MAX || (total != 0) != (state == State::Done) {
            return None;
        }
        let (_, key) = bytes.split_last_chunk()?;
        Some(Self {
            state,
            code: bytes[1],
            key: u64::from_le_bytes(*key),
            info: unpack(u16::from_le_bytes([bytes[2], bytes[3]]))?,
            total,
        })
    }
}

fn pack(info: &Info) -> u16 {
    let bits = [
        info.ctap2,
        info.hmac_secret,
        info.cred_protect,
        info.client_pin.is_some(),
        info.client_pin == Some(true),
        info.pin_uv_auth_token,
        info.no_pin_for_credentials,
        info.pin_change_forced,
        info.protocol_one,
        info.protocol_two,
    ];
    (0..).zip(bits).map(|(n, bit)| u16::from(bit) << n).sum()
}

fn unpack(bits: u16) -> Option<Info> {
    let bit = |n: u16| bits >> n & 1 == 1;
    if bits >> 10 != 0 || (bit(4) && !bit(3)) {
        return None;
    }
    Some(Info {
        ctap2: bit(0),
        hmac_secret: bit(1),
        cred_protect: bit(2),
        client_pin: bit(3).then_some(bit(4)),
        pin_uv_auth_token: bit(5),
        no_pin_for_credentials: bit(6),
        pin_change_forced: bit(7),
        protocol_one: bit(8),
        protocol_two: bit(9),
    })
}

pub type Frame = [u8; SIZE];

pub struct Message<'a> {
    pub op: u8,
    pub request: u64,
    pub status: i32,
    pub body: &'a [u8],
}

/// Nothing when the body does not fit.
pub fn write(op: u8, request: u64, status: i32, parts: &[&[u8]]) -> Option<Frame> {
    let mut frame = [0; SIZE];
    let mut end = HEADER;
    for part in parts {
        let start = end;
        end += part.len();
        frame.get_mut(start..end)?.copy_from_slice(part);
    }
    frame[0] = op;
    frame[1] = VERSION;
    frame[2..4].copy_from_slice(&((end - HEADER) as u16).to_le_bytes());
    frame[4..12].copy_from_slice(&request.to_le_bytes());
    frame[12..16].copy_from_slice(&status.to_le_bytes());
    Some(frame)
}

pub fn read(frame: &Frame) -> Option<Message<'_>> {
    let (head, body) = frame.split_first_chunk::<HEADER>()?;
    let [op, version, l0, l1, r0, r1, r2, r3, r4, r5, r6, r7, s0, s1, s2, s3] = *head;
    let (body, rest) = body.split_at_checked(usize::from(u16::from_le_bytes([l0, l1])))?;
    if version != VERSION || rest.iter().any(|byte| *byte != 0) {
        return None;
    }
    Some(Message {
        op,
        request: u64::from_le_bytes([r0, r1, r2, r3, r4, r5, r6, r7]),
        status: i32::from_le_bytes([s0, s1, s2, s3]),
        body,
    })
}
