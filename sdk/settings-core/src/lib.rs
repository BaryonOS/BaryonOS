#![no_std]
#![forbid(unsafe_code)]

//! Typed appearance settings and an integrity-only A/B persistence model.
//! No permissions, authentication, encryption, rollback resistance or UI.

use sha2::{Digest, Sha256};

pub mod zones;

/// Newest supported schema. A record uses the oldest schema that can hold it.
pub const SCHEMA_VERSION: u32 = SCHEMA_V13;
/// Schema 1 has no contrast byte; it decodes as `Contrast::Standard`.
const SCHEMA_V1: u32 = 1;
/// Schema 2 has no pointer bytes; they decode as the defaults.
const SCHEMA_V2: u32 = 2;
/// Schema 3 defines only the keep-visible bit in the pointer flags.
const SCHEMA_V3: u32 = 3;
/// Schema 4 adds only the right-primary bit to those flags.
const SCHEMA_V4: u32 = 4;
/// Schema 5 adds the two timers to those flags.
const SCHEMA_V5: u32 = 5;
/// Schema 6 adds the language, in the low seven bits of the last byte.
const SCHEMA_V6: u32 = 6;
/// Schema 7 adds the sticky keys, in the high bit of the last byte.
const SCHEMA_V7: u32 = 7;
/// Schema 8 adds the time zone.
const SCHEMA_V8: u32 = 8;
/// Schema 9 assigns bit 7 of the second byte to no motion.
const SCHEMA_V9: u32 = 9;
/// Schema 10 adds places after the first five, with three more bits in the contrast byte.
const SCHEMA_V10: u32 = 10;
/// Schema 11 adds the correction of the clock, in byte 13 of the record.
const SCHEMA_V11: u32 = 11;
/// Schema 12 adds the keyboard layout, in byte 14 of the record. Every later schema keeps it
/// there: `later` reads it from a record that this version cannot read.
const SCHEMA_V12: u32 = 12;
/// Schema 13 adds the names of documents on the desktop, in the high bit of the contrast byte.
const SCHEMA_V13: u32 = 13;
/// The last place that schema 10 may hold. A longer table needs a new schema with a limit of its
/// own: an older system must see an unknown schema, not a damaged record that it writes over.
const LAST_PLACE_V10: u16 = 419;
const _: () = assert!(zones::COUNT == LAST_PLACE_V10 as usize);
// The same for these lists: a longer one needs a new schema.
const _: () = assert!(LANGUAGES.len() == 24 && LOCK_MINUTES.len() == 4 && BLANK_MINUTES.len() == 5);
pub const SLOT_LEN: usize = 96;
pub const MIN_TEXT_SCALE_PERCENT: u16 = 75;
pub const MAX_TEXT_SCALE_PERCENT: u16 = 300;
const BODY_LEN: usize = SLOT_LEN - 32;
const MAGIC: &[u8; 8] = b"BOSSET01";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Theme {
    System,
    Light,
    Dark,
}

/// A user setting on top of the theme, not a separate accessibility theme.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Contrast {
    #[default]
    Standard,
    High,
}

/// Pointer size on top of the display scale (CURSOR-SYSTEM.md section 3).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PointerSize {
    #[default]
    Standard,
    Large,
    ExtraLarge,
}

/// Selectable idle minutes before the session locks; the first is the default.
/// The longest is over ten times the default (ACCESSIBILITY-MATRIX.md, input timing).
pub const LOCK_MINUTES: [u8; 4] = [5, 15, 60, 1];
/// Selectable idle minutes before the screen goes black; 0 (the default) is never.
pub const BLANK_MINUTES: [u8; 5] = [0, 1, 5, 15, 60];

/// Languages that can be chosen, as ISO 639-1 codes. The position is stored, so
/// a new one goes at the end.
pub const LANGUAGES: [&str; 24] = [
    "bg", "cs", "da", "de", "el", "en", "es", "et", "fi", "fr", "ga", "hr", "hu", "it", "lt", "lv",
    "mt", "nl", "pl", "pt", "ro", "sk", "sl", "sv",
];

/// A choice from `LANGUAGES`. The default is that nobody chose one yet.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Language(u8);

impl Language {
    pub const NONE: Self = Self(0);

    pub fn from_code(code: &str) -> Option<Self> {
        let index = LANGUAGES.iter().position(|known| *known == code)?;
        Some(Self(index as u8 + 1))
    }

    pub fn code(self) -> Option<&'static str> {
        LANGUAGES.get(usize::from(self.0).wrapping_sub(1)).copied()
    }

    /// 0 for no choice, else the position plus one.
    pub const fn number(self) -> u8 {
        self.0
    }

    /// Strict inverse of `number`; an unknown language is refused.
    pub const fn from_number(number: u8) -> Option<Self> {
        if number as usize > LANGUAGES.len() {
            return None;
        }
        Some(Self(number))
    }
}

/// The place whose time the clock shows, by its number in `zones`; 0 is no choice.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Zone(u16);

#[allow(non_upper_case_globals)] // They were the variants of an enum.
impl Zone {
    /// Nobody chose one: the clock shows universal time.
    pub const None: Self = Self(0);
    pub const Utc: Self = Self(1);
    pub const Azores: Self = Self(2);
    /// Lisbon, Dublin and London.
    pub const Western: Self = Self(3);
    /// Berlin and Paris.
    pub const Central: Self = Self(4);
    /// Athens and Helsinki.
    pub const Eastern: Self = Self(5);

    pub const fn number(self) -> u16 {
        self.0
    }

    /// Strict inverse of `number`; an unknown place is refused.
    pub const fn from_number(number: u16) -> Option<Self> {
        if number as usize > zones::COUNT {
            return None;
        }
        Some(Self(number))
    }

    /// Seconds to add to `unix` for the time on the clock.
    pub fn offset(self, unix: i64) -> i64 {
        zones::offset(self.0, unix).unwrap_or(0)
    }
}

/// What to add to the hardware clock for the time that is shown, in quarter hours. It is for a
/// computer whose clock keeps local time. It describes the computer, so Undo leaves it alone.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Correction(i8);

impl Correction {
    pub const NONE: Self = Self(0);
    /// Fourteen hours: no time zone is further from UTC.
    pub const MAX: i8 = 14 * 4;

    pub const fn from_quarters(quarters: i8) -> Option<Self> {
        if quarters < -Self::MAX || quarters > Self::MAX {
            return None;
        }
        Some(Self(quarters))
    }

    pub const fn quarters(self) -> i8 {
        self.0
    }

    /// The nearest correction that turns `clock` into `right`. A larger difference is a wrong
    /// date, which a correction must not hide.
    pub fn between(clock: i64, right: i64) -> Option<Self> {
        let quarters = right.checked_sub(clock)?.checked_add(450)?.div_euclid(900);
        Self::from_quarters(i8::try_from(quarters).ok()?)
    }

    pub const fn seconds(self) -> i64 {
        self.0 as i64 * 900
    }
}

/// Two independent idle timers, stored as positions in the lists above.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Timers {
    lock: u8,
    blank: u8,
}

impl Timers {
    /// Lock after five minutes, never blank.
    pub const DEFAULT: Self = Self { lock: 0, blank: 0 };

    /// Canonical six bits: blank position in 0-2, lock position in 3-5.
    pub const fn bits(self) -> u8 {
        self.blank | self.lock << 3
    }

    /// Strict inverse of `bits`; an unknown position is refused.
    pub const fn from_bits(bits: u8) -> Option<Self> {
        let (blank, lock) = (bits & 7, bits >> 3);
        if blank as usize >= BLANK_MINUTES.len() || lock as usize >= LOCK_MINUTES.len() {
            return None;
        }
        Some(Self { lock, blank })
    }

    pub const fn lock_minutes(self) -> u8 {
        LOCK_MINUTES[self.lock as usize]
    }

    pub const fn blank_minutes(self) -> u8 {
        BLANK_MINUTES[self.blank as usize]
    }

    pub const fn next_lock(self) -> Self {
        Self {
            lock: (self.lock + 1) % LOCK_MINUTES.len() as u8,
            ..self
        }
    }

    pub const fn next_blank(self) -> Self {
        Self {
            blank: (self.blank + 1) % BLANK_MINUTES.len() as u8,
            ..self
        }
    }
}

/// Motion profiles from ADR-MOTION-PROFILES-20261222.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Motion {
    Normal,
    Reduced,
    None,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Settings {
    theme: Theme,
    text_scale_percent: u16,
    motion: Motion,
    contrast: Contrast,
    pointer_size: PointerSize,
    keep_pointer_visible: bool,
    right_primary: bool,
    sticky_keys: bool,
    timers: Timers,
    language: Language,
    zone: Zone,
    hide_documents: bool,
}

impl Settings {
    /// Appearance/accessibility values; contrast defaults to `Standard`.
    pub const fn new(
        theme: Theme,
        text_scale_percent: u16,
        reduced_motion: bool,
    ) -> Result<Self, Error> {
        if text_scale_percent < MIN_TEXT_SCALE_PERCENT
            || text_scale_percent > MAX_TEXT_SCALE_PERCENT
        {
            return Err(Error::InvalidValue);
        }
        Ok(Self {
            theme,
            text_scale_percent,
            motion: if reduced_motion {
                Motion::Reduced
            } else {
                Motion::Normal
            },
            contrast: Contrast::Standard,
            pointer_size: PointerSize::Standard,
            keep_pointer_visible: false,
            right_primary: false,
            sticky_keys: false,
            timers: Timers::DEFAULT,
            language: Language::NONE,
            zone: Zone::None,
            hide_documents: false,
        })
    }

    /// Pointer size and whether an app may hide the pointer in its own body
    /// (ADR-CURSOR-APP-ROLE-20261217 item 8); defaults `Standard`, `false`.
    pub const fn with_pointer(self, pointer_size: PointerSize, keep_pointer_visible: bool) -> Self {
        Self {
            pointer_size,
            keep_pointer_visible,
            ..self
        }
    }

    pub const fn pointer_size(self) -> PointerSize {
        self.pointer_size
    }

    pub const fn keep_pointer_visible(self) -> bool {
        self.keep_pointer_visible
    }

    pub const fn with_right_primary(self, right_primary: bool) -> Self {
        Self {
            right_primary,
            ..self
        }
    }

    pub const fn right_primary(self) -> bool {
        self.right_primary
    }

    /// Key combinations can be pressed one key at a time.
    pub const fn with_sticky_keys(self, sticky_keys: bool) -> Self {
        Self {
            sticky_keys,
            ..self
        }
    }

    pub const fn sticky_keys(self) -> bool {
        self.sticky_keys
    }

    /// The desktop shows no names of documents.
    pub const fn with_hide_documents(self, hide_documents: bool) -> Self {
        Self {
            hide_documents,
            ..self
        }
    }

    pub const fn hide_documents(self) -> bool {
        self.hide_documents
    }

    pub const fn with_timers(self, timers: Timers) -> Self {
        Self { timers, ..self }
    }

    pub const fn with_language(self, language: Language) -> Self {
        Self { language, ..self }
    }

    pub const fn language(self) -> Language {
        self.language
    }

    pub const fn with_zone(self, zone: Zone) -> Self {
        Self { zone, ..self }
    }

    pub const fn zone(self) -> Zone {
        self.zone
    }

    pub const fn timers(self) -> Timers {
        self.timers
    }

    pub const fn with_contrast(self, contrast: Contrast) -> Self {
        Self { contrast, ..self }
    }

    pub const fn contrast(self) -> Contrast {
        self.contrast
    }

    pub const fn theme(self) -> Theme {
        self.theme
    }

    pub const fn text_scale_percent(self) -> u16 {
        self.text_scale_percent
    }

    pub const fn motion(self) -> Motion {
        self.motion
    }

    pub const fn with_motion(mut self, motion: Motion) -> Self {
        self.motion = motion;
        self
    }

    /// Legacy consumers must never enable full motion for either restricted profile.
    pub const fn reduced_motion(self) -> bool {
        !matches!(self.motion, Motion::Normal)
    }

    /// The canonical eight-byte value shared by settings slots and SET1.
    pub fn to_word(self) -> u64 {
        u64::from_le_bytes(encode_settings(self))
    }

    pub fn from_word(word: u64) -> Option<Self> {
        decode_settings(&word.to_le_bytes(), SCHEMA_VERSION)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MediaError {
    Io,
    Full,
}

/// Exactly two fixed slots, owned exclusively by this settings owner.
/// Reads fill a complete slot or fail. Writes may be partial, or complete even
/// when returning an error. Successful flush promises prior writes are durable;
/// the actual adapter must establish that promise. Use the same medium for
/// recovery and mutation; caller identity, authorization and locking are external.
pub trait SettingsMedia {
    fn read(&mut self, slot: usize, output: &mut [u8; SLOT_LEN]) -> Result<(), MediaError>;
    fn write(&mut self, slot: usize, data: &[u8; SLOT_LEN]) -> Result<(), MediaError>;
    fn flush(&mut self) -> Result<(), MediaError>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    InvalidValue,
    RecoveryRequired,
    NotInitialized,
    NotBlank,
    Corrupt,
    UnsupportedVersion,
    NoPrevious,
    GenerationExhausted,
    Media(MediaError),
    ReadbackMismatch,
}

#[derive(Clone, Copy)]
struct Record {
    generation: u64,
    current: Settings,
    previous: Option<Settings>,
    correction: Correction,
    keyboard: u8,
}

#[derive(Clone, Copy)]
struct State {
    slot: usize,
    record: Record,
}

enum Probe {
    Blank,
    Bad,
    Good(Record),
}

/// No current value is available until explicit initialization or recovery.
/// Any failed initialize, recover, set, set_correction, set_keyboard or revert retires the
/// in-memory state.
/// Discard returned values after an error; they are historical observations,
/// not proof of what the medium currently contains.
#[derive(Default)]
pub struct SettingsStore {
    state: Option<State>,
}

impl SettingsStore {
    pub const fn new() -> Self {
        Self { state: None }
    }

    pub fn get(&self) -> Result<Settings, Error> {
        Ok(self.state.ok_or(Error::RecoveryRequired)?.record.current)
    }

    pub fn correction(&self) -> Result<Correction, Error> {
        Ok(self.state.ok_or(Error::RecoveryRequired)?.record.correction)
    }

    /// The number of the keyboard layout, 0 for the default. A number that this system does not
    /// know is no damage: it stays stored, and the reader of the number falls back.
    pub fn keyboard(&self) -> Result<u8, Error> {
        Ok(self.state.ok_or(Error::RecoveryRequired)?.record.keyboard)
    }

    pub fn generation(&self) -> Result<u64, Error> {
        Ok(self.state.ok_or(Error::RecoveryRequired)?.record.generation)
    }

    /// Explicit initialization is permitted only when both complete slots are
    /// zero. Corrupt or previously initialized storage is never reformatted.
    pub fn initialize<M: SettingsMedia>(
        &mut self,
        media: &mut M,
        value: Settings,
    ) -> Result<u64, Error> {
        self.initialize_with(media, value, Correction::NONE, 0)
    }

    /// `initialize` with a correction and a keyboard layout, in one write.
    pub fn initialize_with<M: SettingsMedia>(
        &mut self,
        media: &mut M,
        value: Settings,
        correction: Correction,
        keyboard: u8,
    ) -> Result<u64, Error> {
        self.state = None;
        let first = read_slot(media, 0)?;
        let second = read_slot(media, 1)?;
        if first.iter().chain(second.iter()).any(|byte| *byte != 0) {
            return Err(Error::NotBlank);
        }
        let record = Record {
            generation: 1,
            current: value,
            previous: None,
            correction,
            keyboard,
        };
        persist(media, 0, record)?;
        self.state = Some(State { slot: 0, record });
        Ok(1)
    }

    /// Selects the highest valid generation; read errors and checksum-valid
    /// unknown versions abort instead of silently choosing an older slot.
    /// The selected copy is published only after a successful flush.
    pub fn recover<M: SettingsMedia>(&mut self, media: &mut M) -> Result<u64, Error> {
        self.state = None;
        let first = probe(&read_slot(media, 0)?)?;
        let second = probe(&read_slot(media, 1)?)?;
        let (slot, record) = match (first, second) {
            (Probe::Blank, Probe::Blank) => return Err(Error::NotInitialized),
            (Probe::Good(a), Probe::Good(b)) => {
                if a.generation == b.generation {
                    return Err(Error::Corrupt);
                }
                if a.generation > b.generation {
                    (0, a)
                } else {
                    (1, b)
                }
            }
            (Probe::Good(a), _) => (0, a),
            (_, Probe::Good(b)) => (1, b),
            _ => return Err(Error::Corrupt),
        };
        // A selected record may only be cached after an earlier failed flush.
        // The next commit overwrites the other slot, so establish durability of
        // the selected copy first; on failure stay retired.
        let selected = read_slot(media, slot)?;
        media.flush().map_err(Error::Media)?;
        if read_slot(media, slot)? != selected {
            return Err(Error::ReadbackMismatch);
        }
        self.state = Some(State { slot, record });
        Ok(record.generation)
    }

    /// Always commits a new generation, even when the value is unchanged.
    pub fn set<M: SettingsMedia>(&mut self, media: &mut M, value: Settings) -> Result<u64, Error> {
        let state = self.state.take().ok_or(Error::RecoveryRequired)?;
        self.commit(media, state, value)
    }

    /// Commits another correction; the settings and what `revert` restores stay the same.
    pub fn set_correction<M: SettingsMedia>(
        &mut self,
        media: &mut M,
        correction: Correction,
    ) -> Result<u64, Error> {
        let state = self.state.take().ok_or(Error::RecoveryRequired)?;
        self.store(
            media,
            state,
            Record {
                correction,
                ..state.record
            },
        )
    }

    /// Commits another keyboard layout, in the same way.
    pub fn set_keyboard<M: SettingsMedia>(
        &mut self,
        media: &mut M,
        keyboard: u8,
    ) -> Result<u64, Error> {
        let state = self.state.take().ok_or(Error::RecoveryRequired)?;
        self.store(
            media,
            state,
            Record {
                keyboard,
                ..state.record
            },
        )
    }

    /// One-level revert persists the previous committed value at a NEW
    /// generation. Repeated revert toggles the last two committed values.
    pub fn revert<M: SettingsMedia>(&mut self, media: &mut M) -> Result<u64, Error> {
        let state = self.state.take().ok_or(Error::RecoveryRequired)?;
        let previous = state.record.previous.ok_or(Error::NoPrevious)?;
        self.commit(media, state, previous)
    }

    fn commit<M: SettingsMedia>(
        &mut self,
        media: &mut M,
        state: State,
        value: Settings,
    ) -> Result<u64, Error> {
        self.store(
            media,
            state,
            Record {
                current: value,
                previous: Some(state.record.current),
                ..state.record
            },
        )
    }

    fn store<M: SettingsMedia>(
        &mut self,
        media: &mut M,
        state: State,
        mut record: Record,
    ) -> Result<u64, Error> {
        let generation = state
            .record
            .generation
            .checked_add(1)
            .ok_or(Error::GenerationExhausted)?;
        record.generation = generation;
        let slot = 1 - state.slot;
        persist(media, slot, record)?;
        self.state = Some(State { slot, record });
        Ok(generation)
    }
}

fn read_slot<M: SettingsMedia>(media: &mut M, slot: usize) -> Result<[u8; SLOT_LEN], Error> {
    let mut bytes = [0; SLOT_LEN];
    media.read(slot, &mut bytes).map_err(Error::Media)?;
    Ok(bytes)
}

fn persist<M: SettingsMedia>(media: &mut M, slot: usize, record: Record) -> Result<(), Error> {
    let bytes = encode(record);
    media.write(slot, &bytes).map_err(Error::Media)?;
    media.flush().map_err(Error::Media)?;
    if read_slot(media, slot)? != bytes {
        return Err(Error::ReadbackMismatch);
    }
    Ok(())
}

fn encode_settings(settings: Settings) -> [u8; 8] {
    let mut bytes = [0; 8];
    bytes[0] = match settings.theme {
        Theme::System => 0,
        Theme::Light => 1,
        Theme::Dark => 2,
    };
    bytes[1] = u8::from(settings.reduced_motion())
        | (settings.zone.0 as u8 & 0x3f) << 1
        | u8::from(settings.motion == Motion::None) << 7;
    bytes[2..4].copy_from_slice(&settings.text_scale_percent.to_le_bytes());
    bytes[4] = match settings.contrast {
        Contrast::Standard => 0,
        Contrast::High => 1,
    } | ((settings.zone.0 >> 6) as u8) << 1
        | u8::from(settings.hide_documents) << 7;
    bytes[5] = match settings.pointer_size {
        PointerSize::Standard => 0,
        PointerSize::Large => 1,
        PointerSize::ExtraLarge => 2,
    };
    bytes[6] = u8::from(settings.keep_pointer_visible)
        | u8::from(settings.right_primary) << 1
        | settings.timers.bits() << 2;
    bytes[7] = settings.language.0 | u8::from(settings.sticky_keys) << 7;
    bytes
}

fn decode_settings(bytes: &[u8], version: u32) -> Option<Settings> {
    let theme = match bytes[0] {
        0 => Theme::System,
        1 => Theme::Light,
        2 => Theme::Dark,
        _ => return None,
    };
    // Older schemas reserved the later bytes, so they must be zero there and
    // mean the defaults.
    let zone = Zone(u16::from(bytes[1] >> 1 & 0x3f) | u16::from(bytes[4] >> 1 & 0x3f) << 6);
    let last = if version < SCHEMA_V10 {
        Zone::Eastern.0
    } else {
        LAST_PLACE_V10
    };
    if zone.0 > last {
        return None;
    }
    let hide_documents = bytes[4] >> 7 != 0;
    if hide_documents && version < SCHEMA_V13 {
        return None;
    }
    let contrast = match (version, bytes[4] & 1) {
        (_, 0) => Contrast::Standard,
        (SCHEMA_V2.., 1) => Contrast::High,
        _ => return None,
    };
    let pointer_size = match (version, bytes[5]) {
        (_, 0) => PointerSize::Standard,
        (SCHEMA_V3.., 1) => PointerSize::Large,
        (SCHEMA_V3.., 2) => PointerSize::ExtraLarge,
        _ => return None,
    };
    let allowed_flags = match version {
        SCHEMA_V5.. => 0xff,
        SCHEMA_V4 => 0b11,
        SCHEMA_V3 => 0b01,
        _ => 0,
    };
    if version < SCHEMA_V8 && bytes[1] > 1 || bytes[6] & !allowed_flags != 0 {
        return None;
    }
    let allowed = match version {
        SCHEMA_V7.. => 0xff,
        SCHEMA_V6 => 0x7f,
        _ => 0,
    };
    if bytes[7] & !allowed != 0 {
        return None;
    }
    let language = Language::from_number(bytes[7] & 0x7f)?;
    let timers = Timers::from_bits(bytes[6] >> 2)?;
    let motion = match bytes[1] & 0x81 {
        0 => Motion::Normal,
        1 => Motion::Reduced,
        0x81 if version >= SCHEMA_V9 => Motion::None,
        _ => return None,
    };
    Settings::new(theme, u16::from_le_bytes([bytes[2], bytes[3]]), false)
        .ok()
        .map(|settings| {
            settings
                .with_motion(motion)
                .with_contrast(contrast)
                .with_pointer(pointer_size, bytes[6] & 1 != 0)
                .with_right_primary(bytes[6] & 2 != 0)
                .with_sticky_keys(bytes[7] >> 7 != 0)
                .with_timers(timers)
                .with_language(language)
                .with_zone(zone)
                .with_hide_documents(hide_documents)
        })
}

fn encode(record: Record) -> [u8; SLOT_LEN] {
    let mut bytes = [0; SLOT_LEN];
    bytes[..8].copy_from_slice(MAGIC);
    // Older readers reject either slot with an unknown schema, even the inactive one.
    let needs =
        |test: fn(Settings) -> bool| test(record.current) || record.previous.is_some_and(test);
    let version = if needs(Settings::hide_documents) {
        SCHEMA_V13
    } else if record.keyboard != 0 {
        SCHEMA_V12
    } else if record.correction != Correction::NONE {
        SCHEMA_V11
    } else if needs(|settings| settings.zone.0 > Zone::Eastern.0) {
        SCHEMA_V10
    } else if needs(|settings| settings.motion == Motion::None) {
        SCHEMA_V9
    } else if needs(|settings| settings.zone != Zone::None) {
        SCHEMA_V8
    } else if needs(Settings::sticky_keys) {
        SCHEMA_V7
    } else if needs(|settings| settings.language != Language::default()) {
        SCHEMA_V6
    } else if needs(|settings| settings.timers != Timers::default()) {
        SCHEMA_V5
    } else if needs(Settings::right_primary) {
        SCHEMA_V4
    } else {
        SCHEMA_V3
    };
    bytes[8..12].copy_from_slice(&version.to_le_bytes());
    bytes[12] = u8::from(record.previous.is_some());
    bytes[13] = record.correction.0 as u8;
    bytes[14] = record.keyboard;
    bytes[16..24].copy_from_slice(&record.generation.to_le_bytes());
    bytes[24..32].copy_from_slice(&encode_settings(record.current));
    if let Some(previous) = record.previous {
        bytes[32..40].copy_from_slice(&encode_settings(previous));
    }
    let digest = Sha256::digest(&bytes[..BODY_LEN]);
    bytes[BODY_LEN..].copy_from_slice(&digest);
    bytes
}

/// What a record of a later version still tells this one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Later {
    pub settings: Settings,
    pub correction: Correction,
    pub keyboard: u8,
}

/// The choices after `recover` gave `UnsupportedVersion`: the computer went back to this version,
/// and the person keeps the own keys, text size and lock time. Only bytes with a fixed place are
/// used, from the last whole record; none when it is not clear which that is. Each value that
/// this version does not know becomes that of `defaults` and leaves the others alone; an unknown
/// place shows UTC and an unknown language is no choice, because a guess would be wrong.
pub fn later<M: SettingsMedia>(media: &mut M, defaults: Settings) -> Result<Option<Later>, Error> {
    let (mut last, mut found) = (0, None);
    for slot in 0..2 {
        let bytes = read_slot(media, slot)?;
        if !sealed(&bytes) {
            continue;
        }
        let word = |at: usize| u64::from_le_bytes(core::array::from_fn(|n| bytes[at + n]));
        let generation = word(16);
        if generation > last {
            last = generation;
            found = Some(Later {
                settings: known_settings(word(24).to_le_bytes(), defaults),
                correction: Correction::from_quarters(bytes[13] as i8).unwrap_or_default(),
                keyboard: bytes[14],
            });
        } else if generation == last {
            found = None;
        }
    }
    Ok(found)
}

/// `decode_settings` for a value of a later version, where every part stands on its own.
fn known_settings(bytes: [u8; 8], defaults: Settings) -> Settings {
    let theme = match bytes[0] {
        0 => Theme::System,
        1 => Theme::Light,
        2 => Theme::Dark,
        _ => defaults.theme,
    };
    let motion = match bytes[1] & 0x81 {
        0 => Motion::Normal,
        1 => Motion::Reduced,
        0x81 => Motion::None,
        _ => defaults.motion,
    };
    let number = u16::from(bytes[1] >> 1 & 0x3f) | u16::from(bytes[4] >> 1 & 0x3f) << 6;
    let zone = Zone::from_number(number).unwrap_or(Zone::Utc);
    let pointer_size = match bytes[5] {
        0 => PointerSize::Standard,
        1 => PointerSize::Large,
        2 => PointerSize::ExtraLarge,
        _ => defaults.pointer_size,
    };
    let known = |position: u8, list: &[u8], usual| {
        Some(position)
            .filter(|position| usize::from(*position) < list.len())
            .unwrap_or(usual)
    };
    let timers = Timers {
        blank: known(bytes[6] >> 2 & 7, &BLANK_MINUTES, defaults.timers.blank),
        lock: known(bytes[6] >> 5, &LOCK_MINUTES, defaults.timers.lock),
    };
    let size = u16::from_le_bytes([bytes[2], bytes[3]]);
    Settings::new(theme, size, false)
        .unwrap_or(Settings { theme, ..defaults })
        .with_motion(motion)
        .with_contrast(match bytes[4] & 1 {
            0 => Contrast::Standard,
            _ => Contrast::High,
        })
        .with_pointer(pointer_size, bytes[6] & 1 != 0)
        .with_right_primary(bytes[6] & 2 != 0)
        .with_sticky_keys(bytes[7] >> 7 != 0)
        .with_timers(timers)
        .with_language(Language::from_number(bytes[7] & 0x7f).unwrap_or_default())
        .with_zone(zone)
        .with_hide_documents(bytes[4] >> 7 != 0)
}

/// Whether the magic and the checksum of a slot are right, in any schema.
fn sealed(bytes: &[u8; SLOT_LEN]) -> bool {
    bytes[..8] == MAGIC[..] && bytes[BODY_LEN..] == Sha256::digest(&bytes[..BODY_LEN])[..]
}

fn probe(bytes: &[u8; SLOT_LEN]) -> Result<Probe, Error> {
    if bytes.iter().all(|byte| *byte == 0) {
        return Ok(Probe::Blank);
    }
    if !sealed(bytes) {
        return Ok(Probe::Bad);
    }
    let version = u32::from_le_bytes(bytes[8..12].try_into().map_err(|_| Error::Corrupt)?);
    if !matches!(version, SCHEMA_V1..=SCHEMA_VERSION) {
        return Err(Error::UnsupportedVersion);
    }
    let generation = u64::from_le_bytes(bytes[16..24].try_into().map_err(|_| Error::Corrupt)?);
    if generation == 0
        || bytes[12] > 1
        || version < SCHEMA_V11 && bytes[13] != 0
        || version < SCHEMA_V12 && bytes[14] != 0
        || bytes[15] != 0
        || bytes[40..BODY_LEN].iter().any(|byte| *byte != 0)
    {
        return Ok(Probe::Bad);
    }
    let Some(correction) = Correction::from_quarters(bytes[13] as i8) else {
        return Ok(Probe::Bad);
    };
    let Some(current) = decode_settings(&bytes[24..32], version) else {
        return Ok(Probe::Bad);
    };
    let previous = if bytes[12] == 1 {
        let Some(previous) = decode_settings(&bytes[32..40], version) else {
            return Ok(Probe::Bad);
        };
        Some(previous)
    } else {
        if bytes[32..40].iter().any(|byte| *byte != 0) {
            return Ok(Probe::Bad);
        }
        None
    };
    Ok(Probe::Good(Record {
        generation,
        current,
        previous,
        correction,
        keyboard: bytes[14],
    }))
}
