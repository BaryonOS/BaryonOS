//! Period source for already committed, accessible system results. No IPC, device
//! access or app-facing event API. One instance belongs to one trusted session.
//! The caller resolves operation identity, reversals, message coalescing and
//! threshold latches before admission. It must withdraw output on route loss,
//! mute, speech, Stop or lost authority and discard any outstanding staging.
#![no_std]
#![forbid(unsafe_code)]

include!(concat!(env!("OUT_DIR"), "/sounds.rs"));

mod wire;
pub use wire::{Message, MESSAGE_MAX};

pub type Period = [u8; 480 * 4];

/// How much longer a repeating cue goes on after each `renew`. An owner that ends
/// or hangs leaves no call ringing. An alarm clock is different: silence would let a
/// person sleep on, so it rings for its own longest time without any renewal.
pub const LEASE_MS: u64 = 3_000;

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
    locked: bool,
    reduced: bool,
    /// Plays again from the start until the caller stops it or its lease ends.
    repeats: bool,
    /// How long it repeats without `renew`, from the start.
    unattended_ms: u64,
    /// Written by `pack` in `build.rs`.
    packed: &'static [u8],
}

impl SoundId {
    pub fn name(self) -> &'static str {
        ENTRIES[self as usize].name
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Profile {
    Silent,
    Reduced,
    Full,
}

/// Effective preferences from the trusted owner. Gains are integer percentages.
/// Missing preferences or an unavailable output route must be passed as None.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Output {
    pub profile: Profile,
    pub master: u8,
    pub system: u8,
    pub notifications: u8,
    pub interaction: u8,
    pub mono: bool,
    pub focus: bool,
    /// The screen is locked. The owner says so before the cue that belongs to it.
    pub locked: bool,
    pub focus_exceptions: [bool; ALL.len()],
    pub enabled: [Option<bool>; ALL.len()],
}

impl Output {
    fn gain(&self, id: SoundId, background: bool) -> Option<i32> {
        let index = id as usize;
        let entry = &ENTRIES[index];
        if entry.packed.is_empty() {
            return None;
        }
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

    fn lock_allows(&self, id: SoundId) -> bool {
        !self.locked || ENTRIES[id as usize].locked
    }
}

struct Playing {
    id: SoundId,
    background: bool,
    remaining: &'static [u8],
    until_ms: u64,
    /// Fades out in its next period.
    ending: bool,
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

/// Takes one period from the front of `packed`; the format is at `pack` in
/// `build.rs`. An order 3 error of right minus left still fits in 20 bits.
fn unpack(packed: &mut &'static [u8], period: &mut Period) {
    let mut at = 0;
    let mut bit = || {
        let value = packed[at / 8] >> (7 - at % 8) & 1;
        at += 1;
        i32::from(value)
    };
    for right in [false, true] {
        let head = (0..8).fold(0, |sum, _| sum << 1 | bit());
        let (order, k) = (head >> 4, head & 15);
        let mut past = [0; 3];
        for frame in period.as_chunks_mut::<4>().0 {
            let mut code = 0;
            while code < 24 && bit() == 1 {
                code += 1;
            }
            let (high, low) = if code == 24 { (0, 20) } else { (code, k) };
            let code = (0..low).fold(high, |sum, _| sum << 1 | bit());
            let [a, b, c] = past;
            let predicted = match order {
                0 => 0,
                1 => a,
                2 => 2 * a - b,
                _ => 3 * (a - b) + c,
            };
            let value = predicted + (code >> 1 ^ -(code & 1));
            past = [value, a, b];
            if right {
                let left = i32::from(i16::from_le_bytes([frame[0], frame[1]]));
                frame[2..].copy_from_slice(&((left + value) as i16).to_le_bytes());
            } else {
                frame[..2].copy_from_slice(&(value as i16).to_le_bytes());
            }
        }
    }
    *packed = &packed[at.div_ceil(8)..];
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
    /// then fades the old cue out and the new one follows. So does any allowed cue
    /// when the screen was locked during one that is not. A replaced call or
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
            } else if !playing.ending
                && output.is_some_and(|out| out.lock_allows(playing.id))
                && entry.priority <= ENTRIES[playing.id as usize].priority
            {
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
        if output
            .filter(|out| out.lock_allows(id))
            .and_then(|out| out.gain(id, background))
            .is_none()
        {
            return false;
        }
        if let Some(old) = &mut self.playing {
            old.ending = true;
        }
        let replaces = self.next_period(now_ms, output, period);
        self.playing = Some(Playing {
            id,
            background,
            remaining: entry.packed,
            until_ms: now_ms.saturating_add(entry.unattended_ms),
            ending: false,
        });
        if !replaces && !self.next_period(now_ms, output, period) {
            return false;
        }
        self.next_ms[id as usize] = next;
        if limited {
            self.notices_ms.rotate_left(1);
            self.notices_ms[2] = now_ms.saturating_add(30_000);
        }
        true
    }

    /// Keep the repeating cue that plays now going for another lease. False when
    /// this cue does not play; its owner may then `start` it.
    pub fn renew(&mut self, id: SoundId, background: bool, now_ms: u64) -> bool {
        match &mut self.playing {
            Some(playing)
                if playing.id == id && !playing.ending && ENTRIES[id as usize].repeats =>
            {
                playing.background = background;
                playing.until_ms = playing.until_ms.max(now_ms.saturating_add(LEASE_MS));
                true
            }
            _ => false,
        }
    }

    /// Call only after the previous commit. No output, end or a policy change
    /// that silences the cue clears staging and consumes the remainder. A
    /// repeating cue whose lease has ended, or a cue that a locked screen does not
    /// allow, fades out in this period.
    pub fn next_period(
        &mut self,
        now_ms: u64,
        output: Option<&Output>,
        period: &mut Period,
    ) -> bool {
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
        if playing.remaining.is_empty() {
            return false;
        }
        unpack(&mut playing.remaining, period);
        for frame in period.as_chunks_mut::<4>().0 {
            let mut left = i32::from(i16::from_le_bytes([frame[0], frame[1]]));
            let mut right = i32::from(i16::from_le_bytes([frame[2], frame[3]]));
            if output.mono {
                left = (left + right) / 2;
                right = left;
            }
            frame[..2].copy_from_slice(&((left * gain / 20_000) as i16).to_le_bytes());
            frame[2..].copy_from_slice(&((right * gain / 20_000) as i16).to_le_bytes());
        }
        let entry = &ENTRIES[playing.id as usize];
        if playing.ending
            || !output.lock_allows(playing.id)
            || (entry.repeats && now_ms >= playing.until_ms)
        {
            fade_out(period);
            return true;
        }
        if entry.repeats && playing.remaining.is_empty() {
            playing.remaining = entry.packed;
        }
        if !playing.remaining.is_empty() {
            self.playing = Some(playing);
        }
        true
    }

    /// The owner of this cue ends it: it fades out in the next period, or under the
    /// cue that starts first. Another cue that replaced it goes on.
    pub fn finish(&mut self, id: SoundId) {
        if let Some(playing) = &mut self.playing {
            playing.ending |= playing.id == id;
        }
    }

    /// At once and without a fade: lost output or authority.
    pub fn stop(&mut self) {
        self.playing = None;
    }
}
