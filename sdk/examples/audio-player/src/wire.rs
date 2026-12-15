//! Session audio broker wire (docs/implementation/AUDIO-BROKER-WIRE.md, H03).
//! Pure encode/decode: no IPC, no allocation. Every reply is checked for its
//! exact length and status; anything malformed is `Io`, never success.
use crate::Error;

/// `sdk/runtime` `MAX_PAYLOAD`: the largest request or reply.
pub const MAX_PAYLOAD: usize = 256;

pub const OP_OPEN: u8 = 0x01;
pub const OP_WRITE: u8 = 0x02;
pub const OP_COMMIT: u8 = 0x03;
pub const OP_DRAIN: u8 = 0x04;
pub const OP_CLOSE: u8 = 0x05;
pub const OP_STAT: u8 = 0x06;

pub const STATUS_OK: u8 = 0;
pub const STATUS_INVALID: u8 = 1;
pub const STATUS_BUSY: u8 = 2;
pub const STATUS_DENIED: u8 = 3;
pub const STATUS_REVOKED: u8 = 4;
pub const STATUS_IO: u8 = 5;
pub const STATUS_NOSYS: u8 = 6;

pub const RATE: u32 = 48_000;
pub const CHANNELS: u8 = 2;
pub const FORMAT_S16LE: u8 = 1;
pub const PERIOD_FRAMES: u16 = 480;
pub const PERIOD_BYTES: usize = 1_920;
pub const MAX_QUEUE_PERIODS: u8 = 4;
/// Largest WRITE data length; 8 WRITEs fill one period.
pub const MAX_WRITE: usize = 240;

/// The status byte as a result. An unknown status is `Io`.
pub fn status(byte: u8) -> Result<(), Error> {
    match byte {
        STATUS_OK => Ok(()),
        STATUS_INVALID => Err(Error::Invalid),
        STATUS_BUSY => Err(Error::Busy),
        STATUS_DENIED => Err(Error::Denied),
        STATUS_REVOKED => Err(Error::Revoked),
        STATUS_NOSYS => Err(Error::NoSys),
        _ => Err(Error::Io),
    }
}

/// Status first; an `Ok` reply carries exactly `ok_len` bytes, an error reply
/// none. Short, long or empty replies are `Io`.
fn body(reply: &[u8], ok_len: usize) -> Result<&[u8], Error> {
    let (&first, rest) = reply.split_first().ok_or(Error::Io)?;
    match status(first) {
        Ok(()) if rest.len() == ok_len => Ok(rest),
        Err(error) if rest.is_empty() => Err(error),
        _ => Err(Error::Io),
    }
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

pub fn open_request() -> [u8; 7] {
    let rate = RATE.to_le_bytes();
    [
        OP_OPEN,
        rate[0],
        rate[1],
        rate[2],
        rate[3],
        CHANNELS,
        FORMAT_S16LE,
    ]
}

/// COMMIT, DRAIN, CLOSE and STAT: opcode plus handle.
pub fn handle_request(op: u8, handle: u32) -> [u8; 5] {
    let h = handle.to_le_bytes();
    [op, h[0], h[1], h[2], h[3]]
}

/// WRITE into `out`; returns the request length. Lengths the broker would
/// refuse are refused here, before anything is sent.
pub fn write_request(
    handle: u32,
    offset: usize,
    data: &[u8],
    out: &mut [u8; MAX_PAYLOAD],
) -> Result<usize, Error> {
    let len = data.len();
    if len == 0 || len > MAX_WRITE || !len.is_multiple_of(4) || offset > PERIOD_BYTES - len {
        return Err(Error::Invalid);
    }
    out[0] = OP_WRITE;
    out[1..5].copy_from_slice(&handle.to_le_bytes());
    out[5..7].copy_from_slice(&(offset as u16).to_le_bytes());
    out[7..9].copy_from_slice(&(len as u16).to_le_bytes());
    out[9..9 + len].copy_from_slice(data);
    Ok(9 + len)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opened {
    pub handle: u32,
    pub queue_periods: u8,
}

/// OPEN reply. A period shape other than the fixed one, or a queue outside
/// 1..=4, is `Io`: the player cannot honour it.
pub fn decode_open(reply: &[u8]) -> Result<Opened, Error> {
    let b = body(reply, 9)?;
    let queue_periods = b[8];
    if u16_at(b, 4) != PERIOD_FRAMES
        || usize::from(u16_at(b, 6)) != PERIOD_BYTES
        || !(1..=MAX_QUEUE_PERIODS).contains(&queue_periods)
    {
        return Err(Error::Io);
    }
    Ok(Opened {
        handle: u32_at(b, 0),
        queue_periods,
    })
}

/// WRITE, DRAIN and CLOSE replies.
pub fn decode_empty(reply: &[u8]) -> Result<(), Error> {
    body(reply, 0).map(|_| ())
}

/// COMMIT reply: periods now queued, at most 4.
pub fn decode_commit(reply: &[u8]) -> Result<u8, Error> {
    let queued = body(reply, 1)?[0];
    if queued > MAX_QUEUE_PERIODS {
        return Err(Error::Io);
    }
    Ok(queued)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stat {
    pub queued: u8,
    pub submitted: u32,
    pub underruns: u32,
}

pub fn decode_stat(reply: &[u8]) -> Result<Stat, Error> {
    let b = body(reply, 9)?;
    if b[0] > MAX_QUEUE_PERIODS {
        return Err(Error::Io);
    }
    Ok(Stat {
        queued: b[0],
        submitted: u32_at(b, 1),
        underruns: u32_at(b, 5),
    })
}
