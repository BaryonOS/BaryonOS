//! Requests to the sound process. One way, one message each, little-endian, and of
//! one exact length per kind. The sender follows from the endpoint and is not in
//! the message. Anything unexpected is refused as a whole. The first byte holds
//! `VERSION` in its high four bits and the kind in its low four.
//!
//! | Kind | Bytes after the first |
//! | --- | --- |
//! | 1 CUE | event, in background (0 or 1), `committed_ms` (8 bytes) |
//! | 2 STOP | event |
//! | 3 POLICY | profile, four percentages (master, system, notifications, interaction), flags (1 mono, 2 Focus, 4 locked), then per event: bits 0 and 1 the choice (0 none, 1 off, 2 on), bit 2 allowed in Focus |
use crate::{Output, Profile, SoundId, ALL};

/// Raise this when a message changes, or the order or meaning of an event number.
/// A receiver knows one version and refuses every other.
pub const VERSION: u8 = 1;
const KIND_CUE: u8 = VERSION << 4 | 1;
const KIND_STOP: u8 = VERSION << 4 | 2;
const KIND_POLICY: u8 = VERSION << 4 | 3;
const CUE: usize = 11;
const STOP: usize = 2;
pub const MESSAGE_MAX: usize = 7 + ALL.len();

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Message {
    /// Start this event, or keep it going when it repeats and plays already.
    /// `committed_ms` is when the sender last knew it to be true, so each renewal of
    /// a call or alarm carries a new time. An old one expires.
    Cue {
        id: SoundId,
        background: bool,
        committed_ms: u64,
    },
    /// See `Session::finish`.
    Stop(SoundId),
    /// Everything at once. Until the first one there is no output.
    Policy(Output),
}

impl Message {
    /// The bytes to send are the first `n` of the result. A percentage above 100 is
    /// silence, as in `Session`, so that no older policy stays in force.
    pub fn encode(&self) -> ([u8; MESSAGE_MAX], usize) {
        let mut out = [0; MESSAGE_MAX];
        let length = match self {
            Self::Cue {
                id,
                background,
                committed_ms,
            } => {
                out[..3].copy_from_slice(&[KIND_CUE, *id as u8, u8::from(*background)]);
                out[3..CUE].copy_from_slice(&committed_ms.to_le_bytes());
                CUE
            }
            Self::Stop(id) => {
                out[..STOP].copy_from_slice(&[KIND_STOP, *id as u8]);
                STOP
            }
            Self::Policy(policy) => {
                let percent = |value: u8| if value > 100 { 0 } else { value };
                out[..7].copy_from_slice(&[
                    KIND_POLICY,
                    policy.profile as u8,
                    percent(policy.master),
                    percent(policy.system),
                    percent(policy.notifications),
                    percent(policy.interaction),
                    u8::from(policy.mono)
                        | u8::from(policy.focus) << 1
                        | u8::from(policy.locked) << 2,
                ]);
                for (index, event) in out[7..].iter_mut().enumerate() {
                    *event = policy.enabled[index].map_or(0, |on| 1 + u8::from(on))
                        | u8::from(policy.focus_exceptions[index]) << 2;
                }
                MESSAGE_MAX
            }
        };
        (out, length)
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let event = |number: u8| ALL.get(usize::from(number)).copied();
        match *bytes {
            [KIND_CUE, id, background @ 0..=1, ref committed_ms @ ..] => Some(Self::Cue {
                id: event(id)?,
                background: background == 1,
                committed_ms: u64::from_le_bytes(committed_ms.try_into().ok()?),
            }),
            [KIND_STOP, id] => Some(Self::Stop(event(id)?)),
            [KIND_POLICY, profile, master @ 0..=100, system @ 0..=100, notifications @ 0..=100, interaction @ 0..=100, flags @ 0..=7, ref events @ ..] =>
            {
                let events: &[u8; ALL.len()] = events.try_into().ok()?;
                if events.iter().any(|&e| e > 7 || e & 3 == 3) {
                    return None;
                }
                Some(Self::Policy(Output {
                    profile: match profile {
                        0 => Profile::Silent,
                        1 => Profile::Reduced,
                        2 => Profile::Full,
                        _ => return None,
                    },
                    master,
                    system,
                    notifications,
                    interaction,
                    mono: flags & 1 != 0,
                    focus: flags & 2 != 0,
                    locked: flags & 4 != 0,
                    focus_exceptions: events.map(|e| e & 4 != 0),
                    enabled: events.map(|e| [None, Some(false), Some(true)][usize::from(e & 3)]),
                }))
            }
            _ => None,
        }
    }
}
