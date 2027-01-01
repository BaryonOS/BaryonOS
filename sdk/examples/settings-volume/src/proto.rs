//! SET1: the settings service wire protocol and its pure request handler.
//!
//! One request or reply is exactly `SIZE` bytes in the INP1 layout:
//! magic `SET1` [0..4], version u16 [4..6], op u16 [6..8] (reply = op | `REPLY`),
//! id u64 [8..16], epoch u64 [16..24], status u64 [24..32] (0 in requests),
//! value u64 [32..40]; all remaining bytes are zero, except four bytes of a reply.
//! Byte 40 is 1 when the volume may miss the last saved change (`change_lost`),
//! byte 41 is the correction of the clock in quarter hours (`correction`), byte 42
//! is the number of the keyboard layout (`keyboard`), and byte 43 of a `DEFAULTED` reply
//! is 1 when the store is not empty and cannot be read (`damaged`), or 2 when a later
//! version of the system wrote it and this one still knows the choices (`later`). `value` is
//! the `encode` report-word encoding of a full `Settings` record. In a CORRECT or
//! KEYBOARD request it is the new correction or number in its low byte.
//!
//! Only the configured compositor PID is served. Anything malformed or from
//! anyone else gets no reply and changes no state; the drop is only counted.

use nieuw_os_settings_core::{
    Correction, Error, Later, MediaError, Settings, SettingsMedia, SettingsStore, Theme,
};

use crate::encode;

pub const SIZE: usize = 96;
pub const TAG: u64 = 0x424f_5353_4554_0001;
pub const MAGIC: &[u8; 4] = b"SET1";
pub const VERSION: u16 = 1;
pub const REPLY: u16 = 0x8000;
pub const OP_GET: u16 = 1;
pub const OP_SET: u16 = 2;
/// Another correction of the clock; the settings stay the same.
pub const OP_CORRECT: u16 = 3;
/// Another keyboard layout; the settings stay the same.
pub const OP_KEYBOARD: u16 = 4;

/// `value` is the committed record.
pub const COMMITTED: u64 = 0;
/// No valid record exists (blank or corrupt store); `value` is the defaults, or what the
/// record of a later version tells.
pub const DEFAULTED: u64 = 1;
/// The medium could not be read; `value` is 0.
pub const UNAVAILABLE: u64 = 2;
/// The value of a SET, CORRECT or KEYBOARD failed strict decoding; nothing was written.
pub const REJECTED: u64 = 3;
/// The change was not confirmed durable; `value` is what is still reported.
pub const FAILED: u64 = 4;

/// Reduced motion is on by default everywhere (ADR-OWNER-BUILDER-20261216 item 2);
/// the shell's built-in fallback must match (pinned in window-session tests).
pub fn defaults() -> Settings {
    Settings::new(Theme::System, 100, true).unwrap_or_else(|_| unreachable!())
}

/// Strict inverse of `encode`: unknown enum values, an out-of-range scale or
/// any set unused bit is refused.
pub fn decode(value: u64) -> Option<Settings> {
    Settings::from_word(value)
}

/// A decoded, fully validated request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Request {
    pub op: u16,
    pub id: u64,
    pub epoch: u64,
    pub value: u64,
}

impl Request {
    pub fn encode(self) -> [u8; SIZE] {
        frame(self.op, self.id, self.epoch, 0, self.value)
    }
}

fn frame(op: u16, id: u64, epoch: u64, status: u64, value: u64) -> [u8; SIZE] {
    let mut out = [0; SIZE];
    out[..4].copy_from_slice(MAGIC);
    out[4..6].copy_from_slice(&VERSION.to_le_bytes());
    out[6..8].copy_from_slice(&op.to_le_bytes());
    out[8..16].copy_from_slice(&id.to_le_bytes());
    out[16..24].copy_from_slice(&epoch.to_le_bytes());
    out[24..32].copy_from_slice(&status.to_le_bytes());
    out[32..40].copy_from_slice(&value.to_le_bytes());
    out
}

fn word(bytes: &[u8], offset: usize) -> u64 {
    let mut buffer = [0; 8];
    buffer.copy_from_slice(&bytes[offset..offset + 8]);
    u64::from_le_bytes(buffer)
}

pub fn parse_request(bytes: &[u8]) -> Option<Request> {
    if bytes.len() != SIZE
        || &bytes[..4] != MAGIC
        || bytes[4..6] != VERSION.to_le_bytes()
        || word(bytes, 24) != 0
        || bytes[40..].iter().any(|byte| *byte != 0)
    {
        return None;
    }
    let op = u16::from_le_bytes([bytes[6], bytes[7]]);
    let value = word(bytes, 32);
    if !(matches!(op, OP_SET | OP_CORRECT | OP_KEYBOARD) || op == OP_GET && value == 0) {
        return None;
    }
    Some(Request {
        op,
        id: word(bytes, 8),
        epoch: word(bytes, 16),
        value,
    })
}

/// Exact reply check for a client: echo of op, id and epoch, zero padding and
/// a known status. Returns `(status, value)`.
pub fn parse_reply(bytes: &[u8], request: Request) -> Option<(u64, u64)> {
    if bytes.len() != SIZE
        || &bytes[..4] != MAGIC
        || bytes[4..6] != VERSION.to_le_bytes()
        || u16::from_le_bytes([bytes[6], bytes[7]]) != request.op | REPLY
        || word(bytes, 8) != request.id
        || word(bytes, 16) != request.epoch
        || bytes[40] > 1
        || Correction::from_quarters(bytes[41] as i8).is_none()
        || bytes[44..].iter().any(|byte| *byte != 0)
    {
        return None;
    }
    let status = word(bytes, 24);
    let value = word(bytes, 32);
    if bytes[43] > 2 * u8::from(status == DEFAULTED) {
        return None;
    }
    (status <= FAILED && (status != UNAVAILABLE || value == 0)).then_some((status, value))
}

/// Whether a reply that `parse_reply` accepted says that the volume may show an
/// older state than the last saved one.
pub fn change_lost(reply: &[u8]) -> bool {
    reply.get(40) == Some(&1)
}

/// Whether a `DEFAULTED` reply hides choices that a person did make but that cannot be read.
pub fn damaged(reply: &[u8]) -> bool {
    reply.get(43) == Some(&1)
}

/// Whether the choices of a `DEFAULTED` reply come from the record of a later version of the
/// system. They count, but this version changes nothing in that record.
pub fn later(reply: &[u8]) -> bool {
    reply.get(43) == Some(&2)
}

/// The correction of the clock in a reply that `parse_reply` accepted.
pub fn correction(reply: &[u8]) -> Correction {
    reply
        .get(41)
        .and_then(|byte| Correction::from_quarters(*byte as i8))
        .unwrap_or_default()
}

/// The number of the keyboard layout in a reply that `parse_reply` accepted. It may be one
/// that this system does not know. With DEFAULTED it is 0, or what the
/// record of a later system tells: the person then keeps the own keys after a step back.
pub fn keyboard(reply: &[u8]) -> u8 {
    reply.get(42).copied().unwrap_or_default()
}

/// What GET reports; kept in step with the medium by `refresh`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum View {
    Committed(Settings, Correction, u8),
    /// With what a record of a later system still tells.
    Defaulted {
        damaged: bool,
        later: Option<Later>,
    },
    Unavailable,
}

pub struct Service<M: SettingsMedia> {
    media: M,
    store: SettingsStore,
    view: View,
    compositor: u64,
    change_lost: bool,
    served: u64,
    dropped: u64,
}

impl<M: SettingsMedia> Service<M> {
    /// Recovers the store; an unreadable or invalid store is reported through
    /// GET status, never by refusing to start.
    pub fn new(media: M, compositor: u64) -> Self {
        let mut service = Self {
            media,
            store: SettingsStore::new(),
            view: View::Unavailable,
            compositor,
            change_lost: false,
            served: 0,
            dropped: 0,
        };
        service.refresh();
        service
    }

    /// Rebinds the one accepted sender after the kernel replaced the
    /// compositor; requests still queued from the old one are then dropped.
    pub fn set_compositor(&mut self, compositor: u64) {
        self.compositor = compositor;
    }

    /// The kernel replaced the volume service. The record on the disk counts, because a
    /// write that ran when the old service ended can have been stored or not.
    pub fn set_media(&mut self, media: M) {
        self.media = media;
        self.store = SettingsStore::new();
        self.refresh();
    }

    /// False when the medium did not answer: another question would only wait again.
    pub fn is_readable(&self) -> bool {
        self.view != View::Unavailable
    }

    /// What the volume says about its last saved change; every later reply has it.
    pub fn set_change_lost(&mut self, lost: bool) {
        self.change_lost = lost;
    }

    pub fn generation(&self) -> Result<u64, Error> {
        self.store.generation()
    }

    pub fn media_mut(&mut self) -> &mut M {
        &mut self.media
    }

    #[cfg(test)]
    pub(crate) fn into_media(self) -> M {
        self.media
    }

    pub fn served(&self) -> u64 {
        self.served
    }

    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    fn refresh(&mut self) {
        self.view = match self.store.recover(&mut self.media) {
            Ok(_) => self.committed(),
            // An uncertain medium is not the same as an invalid record.
            Err(Error::Media(MediaError::Io | MediaError::Full) | Error::ReadbackMismatch) => {
                View::Unavailable
            }
            Err(Error::UnsupportedVersion) => {
                match nieuw_os_settings_core::later(&mut self.media, defaults()) {
                    Ok(later) => View::Defaulted {
                        damaged: later.is_none(),
                        later,
                    },
                    Err(_) => View::Unavailable,
                }
            }
            Err(error) => View::Defaulted {
                damaged: error != Error::NotInitialized,
                later: None,
            },
        };
    }

    /// Only after a success of the store, which then has a current record.
    fn committed(&self) -> View {
        match (
            self.store.get(),
            self.store.correction(),
            self.store.keyboard(),
        ) {
            (Ok(settings), Ok(correction), Ok(keyboard)) => {
                View::Committed(settings, correction, keyboard)
            }
            _ => unreachable!(),
        }
    }

    fn report(&self) -> (u64, u64) {
        match self.view {
            View::Committed(settings, ..) => (COMMITTED, encode(settings)),
            View::Defaulted { later, .. } => {
                let settings = later.map_or_else(defaults, |later| later.settings);
                (DEFAULTED, encode(settings))
            }
            View::Unavailable => (UNAVAILABLE, 0),
        }
    }

    fn set(&mut self, value: u64) -> (u64, u64) {
        let Some(settings) = decode(value) else {
            return (REJECTED, self.report().1);
        };
        // A blank store has no current record; initialize refuses anything
        // that is not blank, so corrupt storage is never reformatted.
        let result = if self.store.generation().is_ok() {
            self.store.set(&mut self.media, settings)
        } else {
            self.store.initialize(&mut self.media, settings)
        };
        self.answer(result)
    }

    fn correct(&mut self, value: u64) -> (u64, u64) {
        let Some(correction) = u8::try_from(value)
            .ok()
            .and_then(|byte| Correction::from_quarters(byte as i8))
        else {
            return (REJECTED, self.report().1);
        };
        let result = if self.store.generation().is_ok() {
            self.store.set_correction(&mut self.media, correction)
        } else {
            self.store
                .initialize_with(&mut self.media, defaults(), correction, 0)
        };
        self.answer(result)
    }

    fn set_keyboard(&mut self, value: u64) -> (u64, u64) {
        let Ok(keyboard) = u8::try_from(value) else {
            return (REJECTED, self.report().1);
        };
        let result = if self.store.generation().is_ok() {
            self.store.set_keyboard(&mut self.media, keyboard)
        } else {
            self.store
                .initialize_with(&mut self.media, defaults(), Correction::NONE, keyboard)
        };
        self.answer(result)
    }

    fn answer(&mut self, result: Result<u64, Error>) -> (u64, u64) {
        match result {
            Ok(_) => {
                self.view = self.committed();
                self.report()
            }
            Err(_) => {
                // A poisoned or failing medium cannot be re-read reliably; keep
                // reporting the last confirmed record rather than going dark.
                let confirmed = self.view;
                self.refresh();
                if self.view == View::Unavailable {
                    self.view = confirmed;
                }
                (FAILED, self.report().1)
            }
        }
    }

    /// Validates one received message and returns the reply to send, if any.
    pub fn handle(
        &mut self,
        sender: u64,
        cap_count: usize,
        tag: u64,
        payload: &[u8],
    ) -> Option<[u8; SIZE]> {
        let request = match parse_request(payload) {
            Some(request) if sender == self.compositor && cap_count == 0 && tag == TAG => request,
            _ => {
                self.dropped += 1;
                return None;
            }
        };
        let (status, value) = match request.op {
            OP_GET => self.report(),
            OP_CORRECT => self.correct(request.value),
            OP_KEYBOARD => self.set_keyboard(request.value),
            _ => self.set(request.value),
        };
        self.served += 1;
        let mut reply = frame(request.op | REPLY, request.id, request.epoch, status, value);
        reply[40] = u8::from(self.change_lost);
        match self.view {
            View::Committed(_, correction, keyboard) => {
                reply[41] = correction.quarters() as u8;
                reply[42] = keyboard;
            }
            View::Defaulted { damaged, later } => {
                if let Some(later) = later {
                    reply[41] = later.correction.quarters() as u8;
                    reply[42] = later.keyboard;
                }
                if status == DEFAULTED {
                    reply[43] = u8::from(damaged) | u8::from(later.is_some()) << 1;
                }
            }
            View::Unavailable => {}
        }
        Some(reply)
    }
}
