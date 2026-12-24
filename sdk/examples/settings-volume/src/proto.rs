//! SET1: the settings service wire protocol and its pure request handler.
//!
//! One request or reply is exactly `SIZE` bytes in the INP1 layout:
//! magic `SET1` [0..4], version u16 [4..6], op u16 [6..8] (reply = op | `REPLY`),
//! id u64 [8..16], epoch u64 [16..24], status u64 [24..32] (0 in requests),
//! value u64 [32..40]; all remaining bytes are zero. `value` is the
//! `encode` report-word encoding of a full `Settings` record.
//!
//! Only the configured compositor PID is served. Anything malformed or from
//! anyone else gets no reply and changes no state; the drop is only counted.

use nieuw_os_settings_core::{
    Contrast, Error, Language, MediaError, PointerSize, Settings, SettingsMedia, SettingsStore,
    Theme, Timers, Zone,
};

use crate::encode;

pub const SIZE: usize = 96;
pub const TAG: u64 = 0x424f_5353_4554_0001;
pub const MAGIC: &[u8; 4] = b"SET1";
pub const VERSION: u16 = 1;
pub const REPLY: u16 = 0x8000;
pub const OP_GET: u16 = 1;
pub const OP_SET: u16 = 2;

/// `value` is the committed record.
pub const COMMITTED: u64 = 0;
/// No valid record exists (blank or corrupt store); `value` is the defaults.
pub const DEFAULTED: u64 = 1;
/// The medium could not be read; `value` is 0.
pub const UNAVAILABLE: u64 = 2;
/// SET value failed strict decoding; nothing was written.
pub const REJECTED: u64 = 3;
/// SET was not confirmed durable; `value` is what is still reported.
pub const FAILED: u64 = 4;

const VALUE_MASK: u64 = 0xff | 0xff << 8 | 0xffff << 16 | 1 << 32 | 0xff << 40 | 0xffff << 48;

/// Reduced motion is on by default everywhere (ADR-OWNER-BUILDER-20261216 item 2);
/// the shell's built-in fallback must match (pinned in window-session tests).
pub fn defaults() -> Settings {
    Settings::new(Theme::System, 100, true).unwrap_or_else(|_| unreachable!())
}

/// Strict inverse of `encode`: unknown enum values, an out-of-range scale or
/// any set unused bit is refused.
pub fn decode(value: u64) -> Option<Settings> {
    if value & !VALUE_MASK != 0 {
        return None;
    }
    let theme = match value & 0xff {
        0 => Theme::System,
        1 => Theme::Light,
        2 => Theme::Dark,
        _ => return None,
    };
    let motion = value >> 8 & 1 != 0;
    let zone = Zone::from_number((value >> 9 & 0x7f) as u8)?;
    let contrast = if value >> 32 & 1 == 1 {
        Contrast::High
    } else {
        Contrast::Standard
    };
    let pointer_size = match value >> 40 & 0xff {
        0 => PointerSize::Standard,
        1 => PointerSize::Large,
        2 => PointerSize::ExtraLarge,
        _ => return None,
    };
    let timers = Timers::from_bits((value >> 50 & 0x3f) as u8)?;
    let language = Language::from_number((value >> 56 & 0x7f) as u8)?;
    Settings::new(theme, (value >> 16 & 0xffff) as u16, motion)
        .ok()
        .map(|settings| {
            settings
                .with_contrast(contrast)
                .with_pointer(pointer_size, value >> 48 & 1 != 0)
                .with_right_primary(value >> 49 & 1 != 0)
                .with_sticky_keys(value >> 63 != 0)
                .with_timers(timers)
                .with_language(language)
                .with_zone(zone)
        })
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
    if !(op == OP_SET || op == OP_GET && value == 0) {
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
        || bytes[40..].iter().any(|byte| *byte != 0)
    {
        return None;
    }
    let status = word(bytes, 24);
    let value = word(bytes, 32);
    (status <= FAILED && (status != UNAVAILABLE || value == 0)).then_some((status, value))
}

/// What GET reports; kept in step with the medium by `refresh`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum View {
    Committed(Settings),
    Defaulted,
    Unavailable,
}

pub struct Service<M: SettingsMedia> {
    media: M,
    store: SettingsStore,
    view: View,
    compositor: u64,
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
            Ok(_) => View::Committed(self.store.get().unwrap_or_else(|_| unreachable!())),
            // An uncertain medium is not the same as an invalid record.
            Err(Error::Media(MediaError::Io | MediaError::Full) | Error::ReadbackMismatch) => {
                View::Unavailable
            }
            Err(_) => View::Defaulted,
        };
    }

    fn report(&self) -> (u64, u64) {
        match self.view {
            View::Committed(settings) => (COMMITTED, encode(settings)),
            View::Defaulted => (DEFAULTED, encode(defaults())),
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
        match result {
            Ok(_) => {
                self.view = View::Committed(settings);
                (COMMITTED, encode(settings))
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
        let (status, value) = if request.op == OP_GET {
            self.report()
        } else {
            self.set(request.value)
        };
        self.served += 1;
        Some(frame(
            request.op | REPLY,
            request.id,
            request.epoch,
            status,
            value,
        ))
    }
}
