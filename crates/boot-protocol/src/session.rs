//! What a session leaves in memory for the next start
//! (ADR-AUTOMATIC-RESET-20261222).
//!
//! One reserved page at a fixed physical address. A reset keeps it, a power cut
//! clears it, and the checksum only finds damage: the page is no evidence of
//! integrity. The kernel writes why a session ended and how long it ran. The
//! loader counts the automatic restarts of one image and hands the result to
//! the next kernel in the BootInfo page.
use crate::{KERNEL_LEN, KERNEL_START, PAGE_SIZE};

/// Directly after the kernel, where every supported boot already has memory.
pub const PAGE: u64 = KERNEL_START + KERNEL_LEN;
pub const RECORD_SIZE: usize = 64;
/// Seconds of the session and their complement, outside the checksum: the
/// kernel renews them every second and may fail between two writes.
pub const BEAT_OFFSET: usize = RECORD_SIZE;
pub const PAGE_USED: usize = BEAT_OFFSET + 8;
pub const CODE_SIZE: usize = 32;
/// Automatic restarts of one image in a row before another one is preferred.
pub const MAX_RESTARTS: u8 = 3;
/// Automatic restarts in a row, whichever images ran: two images that both fail
/// must not hand over to each other for ever.
pub const MAX_TOTAL: u8 = 7;
/// A session that ran this long does not count as part of a restart loop.
pub const STABLE_SECONDS: u32 = 600;

/// Byte offset within the BootInfo page, after the trial record.
pub const SESSION_OFFSET: u64 = crate::trial::TRIAL_OFFSET + crate::trial::TRIAL_SIZE as u64;
pub const SESSION_SIZE: usize = 64;
const MAGIC: [u8; 8] = *b"BARYSESS";
const VERSION: u8 = 1;
const _: () = assert!(SESSION_OFFSET + SESSION_SIZE as u64 <= PAGE_SIZE);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum State {
    /// No end was recorded: a hang, a watchdog or the reset button.
    Running = 1,
    /// The user shut down or restarted.
    Ordered,
    Failed,
}

/// `[A-Z0-9_]`, zero padded. A longer code is cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Code([u8; CODE_SIZE]);
impl Code {
    pub const NONE: Self = Self([0; CODE_SIZE]);
    pub fn new(text: &[u8]) -> Self {
        let mut code = [0; CODE_SIZE];
        for (to, from) in code.iter_mut().zip(text) {
            *to = match from {
                b'A'..=b'Z' | b'0'..=b'9' => *from,
                _ => b'_',
            };
        }
        Self(code)
    }
    pub fn as_bytes(&self) -> &[u8] {
        let end = self.0.iter().position(|b| *b == 0).unwrap_or(CODE_SIZE);
        &self.0[..end]
    }
    pub fn as_words(&self) -> [u64; CODE_SIZE / 8] {
        let mut words = [0; CODE_SIZE / 8];
        for (word, bytes) in words.iter_mut().zip(self.0.as_chunks::<8>().0) {
            *word = u64::from_le_bytes(*bytes);
        }
        words
    }
    fn from_bytes(bytes: [u8; CODE_SIZE]) -> Option<Self> {
        let code = Self(bytes);
        (Self::new(code.as_bytes()) == code).then_some(code)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Record {
    pub state: State,
    /// Automatic restarts in a row of this image, and of any image.
    pub restarts: u8,
    pub total: u8,
    /// Names the started image; 0 without a signed store.
    pub image: u64,
    pub code: Code,
}
impl Record {
    /// A failure now must leave the machine stopped: the loader had nothing
    /// better than an image that keeps failing, or every image fails.
    pub fn exhausted(&self) -> bool {
        self.restarts > MAX_RESTARTS || self.total >= MAX_TOTAL
    }
    /// The restarts of this image and of all images that still count after
    /// `seconds` of the session: a stable session ends the series.
    pub fn counts(&self, seconds: u32) -> (u8, u8) {
        if seconds >= STABLE_SECONDS {
            (0, 0)
        } else {
            (self.restarts, self.total)
        }
    }
    pub fn encode(&self) -> [u8; RECORD_SIZE] {
        let mut b = [0; RECORD_SIZE];
        b[..8].copy_from_slice(&MAGIC);
        b[8] = VERSION;
        b[9] = self.state as u8;
        b[10] = self.restarts;
        b[11] = self.total;
        b[12..20].copy_from_slice(&self.image.to_le_bytes());
        b[20..52].copy_from_slice(&self.code.0);
        let sum = checksum(&b[..56]);
        b[56..].copy_from_slice(&sum.to_le_bytes());
        b
    }
    fn decode(b: &[u8; RECORD_SIZE]) -> Option<Self> {
        let record = Self {
            state: match b[9] {
                1 => State::Running,
                2 => State::Ordered,
                3 => State::Failed,
                _ => return None,
            },
            restarts: b[10],
            total: b[11],
            image: u64::from_le_bytes(b[12..20].try_into().ok()?),
            code: Code::from_bytes(b[20..52].try_into().ok()?)?,
        };
        (record.encode() == *b).then_some(record)
    }
}

pub fn beat(seconds: u32) -> [u8; 8] {
    (u64::from(seconds) | u64::from(!seconds) << 32).to_le_bytes()
}

/// The previous session, as the page shows it at the next start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Previous {
    pub record: Record,
    pub seconds: u32,
}
impl Previous {
    /// `None` after a power cut, in a first start and for a damaged record.
    pub fn read(page: &[u8; PAGE_USED]) -> Option<Self> {
        let record = Record::decode(page[..RECORD_SIZE].try_into().ok()?)?;
        let beats = u64::from_le_bytes(page[BEAT_OFFSET..].try_into().ok()?);
        let seconds = beats as u32;
        Some(Self {
            record,
            // Torn: a short session is the careful reading.
            seconds: if beat(seconds) == beats.to_le_bytes() {
                seconds
            } else {
                0
            },
        })
    }
}

/// The name of a verified image in the record. A recovery image can be the same
/// binary as a release: it gets another name, so that its failures never count
/// for that release.
pub fn image_name(sha256: &[u8; 32], recovery: bool) -> u64 {
    let [a, b, c, d, e, f, g, h, ..] = *sha256;
    let name = u64::from_le_bytes([a, b, c, d, e, f, g, h]);
    if recovery {
        !name
    } else {
        name
    }
}

/// The record of a start of `image`. Without a previous record a person or the
/// mains started the machine, so no loop is running.
pub fn start(previous: Option<&Previous>, image: u64) -> Record {
    let mut record = Record {
        state: State::Running,
        restarts: 0,
        total: 0,
        image,
        code: Code::NONE,
    };
    if let Some(Previous {
        record: last,
        seconds,
    }) = previous
    {
        if last.state != State::Ordered {
            // A failure after a stable session can still be the first of a loop.
            let (same, total) = last.counts(*seconds);
            record.total = total.saturating_add(1);
            if last.image == image {
                record.restarts = same.saturating_add(1);
            }
        }
    }
    record
}

/// The loader's message to the kernel. Absent, all zero, when the page could
/// not be reserved: the kernel then never resets the machine by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handoff {
    pub current: Record,
    /// State, seconds and code of the previous session.
    pub previous: Option<(State, u32, Code)>,
    /// First port of a stopped ICH9 TCO timer that may reset the machine, or 0.
    pub watchdog: u16,
}
impl Handoff {
    pub fn new(previous: Option<&Previous>, image: u64) -> Self {
        Self {
            current: start(previous, image),
            previous: previous.map(|p| (p.record.state, p.seconds, p.record.code)),
            watchdog: 0,
        }
    }
    pub fn encode(&self) -> [u8; SESSION_SIZE] {
        let mut b = [0; SESSION_SIZE];
        b[..8].copy_from_slice(&MAGIC);
        b[8] = VERSION;
        b[9] = self.current.restarts;
        b[11] = self.current.total;
        b[12..20].copy_from_slice(&self.current.image.to_le_bytes());
        if let Some((state, seconds, code)) = self.previous {
            b[10] = state as u8;
            b[20..24].copy_from_slice(&seconds.to_le_bytes());
            b[24..56].copy_from_slice(&code.0);
        }
        b[56..58].copy_from_slice(&self.watchdog.to_le_bytes());
        b
    }
    pub fn decode(b: &[u8; SESSION_SIZE]) -> Option<Self> {
        let state = match b[10] {
            0 => None,
            1 => Some(State::Running),
            2 => Some(State::Ordered),
            3 => Some(State::Failed),
            _ => return None,
        };
        let seconds = u32::from_le_bytes(b[20..24].try_into().ok()?);
        let code = Code::from_bytes(b[24..56].try_into().ok()?)?;
        let handoff = Self {
            current: Record {
                state: State::Running,
                restarts: b[9],
                total: b[11],
                image: u64::from_le_bytes(b[12..20].try_into().ok()?),
                code: Code::NONE,
            },
            previous: state.map(|state| (state, seconds, code)),
            watchdog: u16::from_le_bytes([b[56], b[57]]),
        };
        (handoff.encode() == *b).then_some(handoff)
    }
}

/// FNV-1a.
fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |sum, byte| {
        (sum ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}
