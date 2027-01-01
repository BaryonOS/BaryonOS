//! Fixed INP1 payload; no application-controlled field grants authority.
use crate::{CancelReason, Error, Event};

pub const SIZE: usize = 96;
pub const TAG: u64 = 0x4e49_4e50_5554_0001;
/// The late answer to `Operation::Wait`: a message without content. It is only a hint, so an
/// app may get one that it no longer needs.
pub const WAKE_TAG: u64 = 0x4e49_4e50_5554_0002;
pub const VERSION: u16 = 1;
/// Lines in one list of `Event::Documents`.
pub const MAX_DOCUMENTS: u8 = 6;
pub const REPLY: u16 = 0x8000;
/// SYNC: from here on only changes of USB devices. The PS/2 controller is still being reset.
pub const USB_PROFILE: u64 = 0;
pub const PS2_PROFILE: u64 = 1;

/// A change from a USB keyboard or mouse: the four bytes of kernel call 0x85.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// HID usage.
    Key(u8, bool),
    /// 0 to 2: left, right, middle.
    Button(u8, bool),
    /// Steps to the right and down.
    Move(i8, i8),
    /// Something was lost, so nothing is held any more.
    ReleaseAll,
}

impl Change {
    pub fn decode(value: u64) -> Option<Self> {
        match u32::try_from(value).ok()?.to_le_bytes() {
            [1, usage, down @ 0..=1, 0] if usage != 0 => Some(Self::Key(usage, down == 1)),
            [2, button @ 0..=2, down @ 0..=1, 0] => Some(Self::Button(button, down == 1)),
            [3, right, below, 0] => Some(Self::Move(right as i8, below as i8)),
            [4, 0, 0, 0] => Some(Self::ReleaseAll),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum Operation {
    Sync = 1,
    Sample = 2,
    Change = 3,
    Focus = 16,
    ClientDead = 32,
    SourceDead = 33,
    CompositorDead = 34,
    Peek = 48,
    Ack = 49,
    /// Opt-in WindowSession only. The standalone service rejects this opcode.
    PeekTheme = 50,
    /// WindowSession only. Includes text size and reduced motion.
    PeekLook = 51,
    /// WindowSession only. Like PeekLook, with visual keyboard focus in
    /// byte 40 (0 or 1) of an empty reply. No event or input authority.
    PeekLookFocus = 52,
    /// WindowSession only. Like PeekLookFocus, and a key has the text that it types on the
    /// chosen keyboard layout in `TEXT`.
    PeekText = 54,
    /// WindowSession, and the compositor itself towards the input service, always with
    /// `ANY_FOCUS`. The app is going to sleep; `arg0` is the keyboard focus it shows:
    /// 0, 1 or `ANY_FOCUS`. The answer comes only when input or another focus waits for the
    /// app. It carries no event: the app peeks as before.
    Wait = 53,
}
/// The place of the text in a reply with a key, filled up with zeros: UTF-8 of at most six
/// bytes, and only zeros for a key without text. The last two bytes stay zero.
pub const TEXT: core::ops::Range<usize> = 64..72;
/// The app does not show the keyboard focus, so a change of it is no reason to wake.
pub const ANY_FOCUS: u64 = 2;

/// How the system looks now, in the reply to `PeekLook`. An app gets it to draw itself;
/// it belongs in no request to the network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub light: bool,
    pub reduced_motion: bool,
    /// Two small letters of ISO 639-1, or zeros.
    pub language: [u8; 2],
    /// One of `TEXT_STEPS`.
    pub text_percent: u16,
}
pub const TEXT_STEPS: [u16; 4] = [100, 125, 150, 200];
impl Default for Look {
    fn default() -> Self {
        Self {
            light: false,
            reduced_motion: false,
            language: [0; 2],
            text_percent: 100,
        }
    }
}
impl Look {
    /// The place in a reply with an appearance.
    pub const AT: core::ops::Range<usize> = 64..72;
    pub const VERSION: u8 = 1;

    pub fn encode(self) -> [u8; 8] {
        let flags = u8::from(self.light) | u8::from(self.reduced_motion) << 1;
        let [a, b] = self.language;
        let [low, high] = self.text_percent.to_le_bytes();
        [Self::VERSION, 8, flags, 0, a, b, low, high]
    }
    /// An unsupported text size falls back to 100 percent.
    pub fn decode(bytes: [u8; 8]) -> Result<Self, Error> {
        let [version, length, flags, zero, a, b, low, high] = bytes;
        let language = [a, b];
        if (version, length, zero) != (Self::VERSION, 8, 0)
            || flags > 3
            || !(language == [0; 2] || language.iter().all(u8::is_ascii_lowercase))
        {
            return Err(Error::Malformed);
        }
        let percent = u16::from_le_bytes([low, high]);
        Ok(Self {
            light: flags & 1 != 0,
            reduced_motion: flags & 2 != 0,
            language,
            text_percent: if TEXT_STEPS.contains(&percent) {
                percent
            } else {
                100
            },
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    pub operation: Operation,
    pub id: u64,
    pub epoch: u64,
    pub arg0: u64,
    pub arg1: u64,
}

impl Operation {
    /// A peek that only a window compositor answers.
    pub const fn is_window(self) -> bool {
        matches!(
            self,
            Self::PeekTheme | Self::PeekLook | Self::PeekLookFocus | Self::PeekText
        )
    }
    pub const fn is_peek(self) -> bool {
        matches!(
            self,
            Self::Peek | Self::PeekTheme | Self::PeekLook | Self::PeekLookFocus | Self::PeekText
        )
    }
}

fn get64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}
fn put64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

impl Request {
    pub fn encode(self) -> [u8; SIZE] {
        let mut out = [0; SIZE];
        out[..4].copy_from_slice(b"INP1");
        out[4..6].copy_from_slice(&VERSION.to_le_bytes());
        out[6..8].copy_from_slice(&(self.operation as u16).to_le_bytes());
        put64(&mut out, 8, self.id);
        put64(&mut out, 16, self.epoch);
        put64(&mut out, 24, self.arg0);
        put64(&mut out, 32, self.arg1);
        out
    }

    pub fn decode(bytes: &[u8], epoch: u64) -> Result<Self, Error> {
        Self::decode_profile(bytes, epoch, false)
    }

    pub fn decode_window(bytes: &[u8], epoch: u64) -> Result<Self, Error> {
        Self::decode_profile(bytes, epoch, true)
    }

    fn decode_profile(bytes: &[u8], epoch: u64, window: bool) -> Result<Self, Error> {
        if bytes.len() != SIZE
            || &bytes[..4] != b"INP1"
            || u16::from_le_bytes([bytes[4], bytes[5]]) != VERSION
            || bytes[40..].iter().any(|b| *b != 0)
        {
            return Err(Error::Malformed);
        }
        let operation = match u16::from_le_bytes([bytes[6], bytes[7]]) {
            1 => Operation::Sync,
            2 => Operation::Sample,
            3 => Operation::Change,
            16 => Operation::Focus,
            32 => Operation::ClientDead,
            33 => Operation::SourceDead,
            34 => Operation::CompositorDead,
            48 => Operation::Peek,
            49 => Operation::Ack,
            50 if window => Operation::PeekTheme,
            51 if window => Operation::PeekLook,
            52 if window => Operation::PeekLookFocus,
            53 if window => Operation::Wait,
            54 if window => Operation::PeekText,
            _ => return Err(Error::Malformed),
        };
        let request = Self {
            operation,
            id: get64(bytes, 8),
            epoch: get64(bytes, 16),
            arg0: get64(bytes, 24),
            arg1: get64(bytes, 32),
        };
        if request.epoch != epoch {
            return Err(Error::WrongEpoch);
        }
        if request.id == 0 {
            return Err(Error::Malformed);
        }
        let valid = match operation {
            Operation::Sync => request.arg0 <= PS2_PROFILE && request.arg1 == 0,
            Operation::Sample => request.arg0 <= u8::MAX as u64 && request.arg1 <= u8::MAX as u64,
            Operation::Change => Change::decode(request.arg0).is_some() && request.arg1 == 0,
            Operation::Focus => request.arg1 == 0,
            Operation::Wait => request.arg0 <= ANY_FOCUS && request.arg1 == 0,
            Operation::ClientDead | Operation::Ack => request.arg0 != 0 && request.arg1 == 0,
            Operation::SourceDead
            | Operation::CompositorDead
            | Operation::Peek
            | Operation::PeekTheme
            | Operation::PeekLook
            | Operation::PeekLookFocus
            | Operation::PeekText => request.arg0 == 0 && request.arg1 == 0,
        };
        if !valid {
            return Err(Error::Malformed);
        }
        Ok(request)
    }
}

/// Canonical successful/empty response. A failed `handle` returns an Error;
/// the adapter must expose it as an error, never substitute a success reply.
pub fn response(request: Request, client: u64, event: Option<(u64, u64, Event)>) -> [u8; SIZE] {
    let mut bytes = request.encode();
    bytes[6..8].copy_from_slice(&((request.operation as u16) | REPLY).to_le_bytes());
    put64(
        &mut bytes,
        24,
        u64::from(request.operation.is_peek() && event.is_none()),
    );
    put64(&mut bytes, 32, client);
    if let Some((sequence, generation, event)) = event {
        put64(&mut bytes, 48, sequence);
        put64(&mut bytes, 56, generation);
        match event {
            Event::Key(key) => {
                bytes[40] = 1;
                bytes[41] = match key.action {
                    ui_core::KeyAction::Press => 1,
                    ui_core::KeyAction::Repeat => 2,
                    ui_core::KeyAction::Release => 3,
                    ui_core::KeyAction::Pulse => 4,
                };
                bytes[42] = key.key as u8;
                let m = key.modifiers;
                let flags = [
                    m.left_shift,
                    m.right_shift,
                    m.left_control,
                    m.right_control,
                    m.left_alt,
                    m.right_alt,
                    m.left_super,
                    m.right_super,
                    m.caps_lock,
                    m.num_lock,
                    m.scroll_lock,
                ];
                let mut bits = 0u16;
                for (index, enabled) in flags.iter().enumerate() {
                    bits |= u16::from(*enabled) << index;
                }
                bytes[44..46].copy_from_slice(&bits.to_le_bytes());
            }
            Event::Mouse { input, x, y } => {
                bytes[40] = 2;
                bytes[41] = u8::from(input.x_overflow) | (u8::from(input.y_overflow) << 1);
                bytes[42] = input.buttons.bits();
                bytes[43] = input.changed.bits();
                bytes[44..46].copy_from_slice(&input.dx.to_le_bytes());
                bytes[46..48].copy_from_slice(&input.dy.to_le_bytes());
                bytes[64..68].copy_from_slice(&x.to_le_bytes());
                bytes[68..72].copy_from_slice(&y.to_le_bytes());
            }
            Event::Cancel(reason) => {
                bytes[40] = 3;
                bytes[41] = match reason {
                    CancelReason::FocusLost => 1,
                    CancelReason::SourceLost => 2,
                    CancelReason::QueueFull => 3,
                    CancelReason::Resync => 4,
                    CancelReason::SourceDead => 5,
                    CancelReason::CompositorDead => 6,
                };
            }
            Event::PointerLeave => bytes[40] = 4,
            Event::Appearance { high_contrast } => {
                bytes[40] = 5;
                bytes[41] = u8::from(high_contrast);
            }
            Event::Documents { list, line } => {
                bytes[40] = 6;
                bytes[41] = line;
                put64(&mut bytes, 64, list);
            }
        }
    }
    bytes
}

pub fn failure(request: Request, client: u64, error: Error) -> [u8; SIZE] {
    let mut bytes = response(request, client, None);
    put64(&mut bytes, 24, u64::from(error as u16));
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wait_is_window_only_and_names_a_known_focus() {
        for (arg0, arg1, valid) in [
            (0, 0, true),
            (1, 0, true),
            (ANY_FOCUS, 0, true),
            (3, 0, false),
            (0, 1, false),
        ] {
            let request = Request {
                operation: Operation::Wait,
                id: 1,
                epoch: 7,
                arg0,
                arg1,
            };
            let raw = request.encode();
            assert_eq!(Request::decode_window(&raw, 7).is_ok(), valid);
            assert_eq!(Request::decode(&raw, 7), Err(Error::Malformed));
        }
    }

    #[test]
    fn focus_peek_is_window_only_epoch_bound_and_argument_free() {
        for (operation, code) in [(Operation::PeekLookFocus, 52), (Operation::PeekText, 54)] {
            let request = Request {
                operation,
                id: 1,
                epoch: 7,
                arg0: 0,
                arg1: 0,
            };
            let raw = request.encode();
            assert_eq!(&raw[6..8], &[code, 0]);
            assert_eq!(Request::decode_window(&raw, 7), Ok(request));
            assert_eq!(Request::decode(&raw, 7), Err(Error::Malformed));
            assert_eq!(Request::decode_window(&raw, 8), Err(Error::WrongEpoch));
            for offset in 24..SIZE {
                let mut bad = raw;
                bad[offset] = 1;
                assert_eq!(Request::decode_window(&bad, 7), Err(Error::Malformed));
            }
        }
    }
}
