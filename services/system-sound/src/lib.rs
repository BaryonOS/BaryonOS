//! Period source for already committed, accessible system results. No IPC, device
//! access or app-facing event API. One instance belongs to one trusted session.
//! The caller resolves operation identity, reversals, message coalescing and
//! threshold latches before admission. It must withdraw output on route loss,
//! mute, speech, Stop or lost authority and discard any outstanding staging.
#![no_std]
#![forbid(unsafe_code)]

include!(concat!(env!("OUT_DIR"), "/sounds.rs"));

pub type Period = [u8; 480 * 4];

enum Category {
    System,
    Interaction,
    Notifications,
}

enum DefaultSetting {
    Off,
    On,
    Background,
}

struct Entry {
    name: &'static str,
    category: Category,
    default: DefaultSetting,
    priority: u8,
    expiry_ms: u64,
    repeat_ms: u64,
    focus: bool,
    reduced: bool,
    /// Plays again from the start until the caller stops it.
    repeats: bool,
    pcm: &'static [u8],
}

impl SoundId {
    pub fn name(self) -> &'static str {
        ENTRIES[self as usize].name
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Profile {
    Silent,
    Reduced,
    Full,
}

/// Effective preferences from the trusted owner. Gains are integer percentages.
/// Missing preferences or an unavailable output route must be passed as None.
pub struct Output {
    pub profile: Profile,
    pub master: u8,
    pub system: u8,
    pub notifications: u8,
    pub interaction: u8,
    pub mono: bool,
    pub focus: bool,
    pub focus_exceptions: [bool; ALL.len()],
    pub enabled: [Option<bool>; ALL.len()],
}

impl Output {
    fn gain(&self, id: SoundId, background: bool) -> Option<i32> {
        let index = id as usize;
        let entry = &ENTRIES[index];
        let enabled = self.enabled[index].unwrap_or(match entry.default {
            DefaultSetting::On => true,
            DefaultSetting::Off => false,
            DefaultSetting::Background => background,
        });
        if !enabled || (self.focus && !(entry.focus && self.focus_exceptions[index])) {
            return None;
        }
        let category = match entry.category {
            Category::System => self.system,
            Category::Interaction => self.interaction,
            Category::Notifications => self.notifications,
        };
        if !(1..=100).contains(&self.master) || !(1..=100).contains(&category) {
            return None;
        }
        // Gain in 1/20000 units. Even the largest scaled i16 fits in i32.
        let scale = match self.profile {
            Profile::Full => 2,
            Profile::Reduced if entry.reduced => 1,
            _ => return None,
        };
        Some(i32::from(self.master) * i32::from(category) * scale)
    }
}

struct Playing {
    id: SoundId,
    background: bool,
    remaining: &'static [u8],
}

pub struct Session {
    playing: Option<Playing>,
    next_ms: [u64; ALL.len()],
    notices_ms: [u64; 3],
}

impl Default for Session {
    fn default() -> Self {
        Self {
            playing: None,
            next_ms: [0; ALL.len()],
            notices_ms: [0; 3],
        }
    }
}

/// Ten milliseconds down to silence, so that a replaced cue does not click.
fn fade_out(period: &mut Period) {
    for (index, sample) in period.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        let left = 479 - (index / 2) as i32;
        *sample = ((i32::from(i16::from_le_bytes(*sample)) * left / 480) as i16).to_le_bytes();
    }
}

impl Session {
    /// Stage the first period now or drop the result. No queue or replay.
    /// A cue with a higher priority replaces the current one: the first period
    /// then fades the old cue out and the new one follows. A replaced call or
    /// alarm does not resume by itself; its owner starts it again.
    /// Times are from the same monotonic clock. The caller must bound busy
    /// retries and retain the staged period until commit or cancellation.
    pub fn start(
        &mut self,
        id: SoundId,
        background: bool,
        committed_ms: u64,
        now_ms: u64,
        output: Option<&Output>,
        period: &mut Period,
    ) -> bool {
        period.fill(0);
        let entry = &ENTRIES[id as usize];
        let limited = matches!(entry.category, Category::Notifications) && entry.priority <= 2;
        if let Some(playing) = &self.playing {
            if output
                .and_then(|out| out.gain(playing.id, playing.background))
                .is_none()
            {
                // Nothing of the old cue is heard, so it holds nothing back.
                self.stop();
            } else if entry.priority <= ENTRIES[playing.id as usize].priority {
                return false;
            }
        }
        if now_ms
            .checked_sub(committed_ms)
            .is_none_or(|age| age >= entry.expiry_ms)
            || now_ms < self.next_ms[id as usize]
            || (limited && now_ms < self.notices_ms[0])
        {
            return false;
        }
        let Some(next) = now_ms.checked_add(entry.repeat_ms) else {
            return false;
        };
        if output.and_then(|out| out.gain(id, background)).is_none() {
            return false;
        }
        let replaces = self.next_period(output, period);
        if replaces {
            fade_out(period);
        }
        self.playing = Some(Playing {
            id,
            background,
            remaining: entry.pcm,
        });
        if !replaces && !self.next_period(output, period) {
            return false;
        }
        self.next_ms[id as usize] = next;
        if limited {
            self.notices_ms.rotate_left(1);
            self.notices_ms[2] = now_ms.saturating_add(30_000);
        }
        true
    }

    /// Call only after the previous commit. No output, end or a policy change
    /// that silences the cue clears staging and consumes the remainder.
    pub fn next_period(&mut self, output: Option<&Output>, period: &mut Period) -> bool {
        period.fill(0);
        let Some(mut playing) = self.playing.take() else {
            return false;
        };
        let Some(output) = output else {
            return false;
        };
        let Some(gain) = output.gain(playing.id, playing.background) else {
            return false;
        };
        let Some((source, rest)) = playing
            .remaining
            .split_first_chunk::<{ size_of::<Period>() }>()
        else {
            return false;
        };
        for (frame, dest) in source
            .as_chunks::<4>()
            .0
            .iter()
            .zip(period.as_chunks_mut::<4>().0)
        {
            let mut left = i32::from(i16::from_le_bytes([frame[0], frame[1]]));
            let mut right = i32::from(i16::from_le_bytes([frame[2], frame[3]]));
            if output.mono {
                left = (left + right) / 2;
                right = left;
            }
            dest[..2].copy_from_slice(&((left * gain / 20_000) as i16).to_le_bytes());
            dest[2..].copy_from_slice(&((right * gain / 20_000) as i16).to_le_bytes());
        }
        let entry = &ENTRIES[playing.id as usize];
        if !rest.is_empty() || entry.repeats {
            playing.remaining = if rest.is_empty() { entry.pcm } else { rest };
            self.playing = Some(playing);
        }
        true
    }

    pub fn stop(&mut self) {
        self.playing = None;
    }
}
