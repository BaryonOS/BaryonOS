use nieuw_os_settings_core::{
    later, zones, Contrast, Correction, Error, Language, Later, MediaError, Motion, PointerSize,
    Settings, SettingsMedia, SettingsStore, Theme, Timers, Zone, BLANK_MINUTES, LANGUAGES,
    LOCK_MINUTES, MAX_TEXT_SCALE_PERCENT, MIN_TEXT_SCALE_PERCENT, SCHEMA_VERSION, SLOT_LEN,
};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, Eq, PartialEq)]
enum Event {
    Read(usize),
    Write(usize),
    Flush,
}

#[derive(Clone)]
struct Memory {
    slots: [[u8; SLOT_LEN]; 2],
    events: Vec<Event>,
    read_error: Option<usize>,
    write_error: Option<(usize, MediaError)>,
    fail_flush: bool,
    drop_write: bool,
    wrong_readback: bool,
}

impl Memory {
    fn blank() -> Self {
        Self {
            slots: [[0; SLOT_LEN]; 2],
            events: Vec::new(),
            read_error: None,
            write_error: None,
            fail_flush: false,
            drop_write: false,
            wrong_readback: false,
        }
    }
}

impl SettingsMedia for Memory {
    fn read(&mut self, slot: usize, output: &mut [u8; SLOT_LEN]) -> Result<(), MediaError> {
        self.events.push(Event::Read(slot));
        if self.read_error == Some(slot) {
            return Err(MediaError::Io);
        }
        *output = self.slots[slot];
        if self.wrong_readback {
            output[0] ^= 1;
        }
        Ok(())
    }
    fn write(&mut self, slot: usize, data: &[u8; SLOT_LEN]) -> Result<(), MediaError> {
        self.events.push(Event::Write(slot));
        if let Some((limit, error)) = self.write_error {
            let limit = limit.min(SLOT_LEN);
            self.slots[slot][..limit].copy_from_slice(&data[..limit]);
            return Err(error);
        }
        if !self.drop_write {
            self.slots[slot] = *data;
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<(), MediaError> {
        self.events.push(Event::Flush);
        if self.fail_flush {
            Err(MediaError::Io)
        } else {
            Ok(())
        }
    }
}

fn original() -> Settings {
    Settings::new(Theme::System, 100, false).unwrap()
}
fn changed() -> Settings {
    Settings::new(Theme::Dark, 150, true).unwrap()
}

fn initialized() -> (Memory, SettingsStore) {
    let mut media = Memory::blank();
    let mut store = SettingsStore::new();
    assert_eq!(store.initialize(&mut media, original()), Ok(1));
    media.events.clear();
    (media, store)
}

fn updated() -> (Memory, SettingsStore) {
    let (mut media, mut store) = initialized();
    assert_eq!(store.set(&mut media, changed()), Ok(2));
    media.events.clear();
    (media, store)
}

fn rechecksum(bytes: &mut [u8; SLOT_LEN]) {
    let digest = Sha256::digest(&bytes[..SLOT_LEN - 32]);
    bytes[SLOT_LEN - 32..].copy_from_slice(&digest);
}

fn unknown(store: &mut SettingsStore, media: &mut Memory) {
    assert_eq!(store.get(), Err(Error::RecoveryRequired));
    assert_eq!(store.generation(), Err(Error::RecoveryRequired));
    let events = media.events.len();
    assert_eq!(store.set(media, original()), Err(Error::RecoveryRequired));
    assert_eq!(store.revert(media), Err(Error::RecoveryRequired));
    assert_eq!(media.events.len(), events);
}

#[test]
fn typed_values_validate_the_declared_profile() {
    for scale in [
        0,
        MIN_TEXT_SCALE_PERCENT - 1,
        MAX_TEXT_SCALE_PERCENT + 1,
        u16::MAX,
    ] {
        assert_eq!(
            Settings::new(Theme::Light, scale, false),
            Err(Error::InvalidValue)
        );
    }
    for scale in [MIN_TEXT_SCALE_PERCENT, 100, MAX_TEXT_SCALE_PERCENT] {
        let settings = Settings::new(Theme::Light, scale, true).unwrap();
        assert_eq!(settings.theme(), Theme::Light);
        assert_eq!(settings.text_scale_percent(), scale);
        assert!(settings.reduced_motion());
    }
}

#[test]
fn explicit_initialization_requires_entirely_blank_storage() {
    let mut media = Memory::blank();
    let mut store = SettingsStore::new();
    unknown(&mut store, &mut media);
    assert_eq!(store.recover(&mut media), Err(Error::NotInitialized));
    assert_eq!(store.get(), Err(Error::RecoveryRequired));
    assert!(media
        .events
        .iter()
        .all(|event| matches!(event, Event::Read(_))));
    media.events.clear();
    assert_eq!(store.initialize(&mut media, original()), Ok(1));
    assert_eq!(
        media.events,
        [
            Event::Read(0),
            Event::Read(1),
            Event::Write(0),
            Event::Flush,
            Event::Read(0)
        ]
    );
    assert_eq!(store.get(), Ok(original()));
    let saved = media.slots;
    assert_eq!(
        store.initialize(&mut media, changed()),
        Err(Error::NotBlank)
    );
    assert_eq!(media.slots, saved);
    unknown(&mut store, &mut media);
    assert_eq!(store.recover(&mut media), Ok(1));
    let mut media = Memory::blank();
    media.slots[1][SLOT_LEN - 1] = 1; // Zero header is not sufficient to call storage blank.
    assert_eq!(
        store.initialize(&mut media, original()),
        Err(Error::NotBlank)
    );
    assert_eq!(store.recover(&mut media), Err(Error::Corrupt));
}

#[test]
fn canonical_slots_use_write_flush_readback_and_preserve_the_active_copy() {
    let (mut media, mut store) = initialized();
    let slot = media.slots[0];
    assert_eq!(&slot[..8], b"BOSSET01");
    assert_eq!(&slot[8..12], &3u32.to_le_bytes());
    assert_eq!(&slot[12..16], &[0; 4]);
    assert_eq!(&slot[16..24], &1u64.to_le_bytes());
    assert_eq!(&slot[24..32], &[0, 0, 100, 0, 0, 0, 0, 0]);
    assert!(slot[32..64].iter().all(|byte| *byte == 0));
    assert_eq!(&slot[64..], &Sha256::digest(&slot[..64])[..]);
    assert_eq!(store.set(&mut media, changed()), Ok(2));
    assert_eq!(
        media.events,
        [Event::Write(1), Event::Flush, Event::Read(1)]
    );
    assert_eq!(media.slots[0], slot);
    assert_eq!(&media.slots[1][24..32], &[2, 1, 150, 0, 0, 0, 0, 0]);
    assert_eq!(&media.slots[1][32..40], &slot[24..32]);
}

#[test]
fn reload_and_revert_always_produce_new_committed_generations() {
    let (mut media, _) = updated();
    let mut store = SettingsStore::new();
    assert_eq!(store.recover(&mut media), Ok(2));
    assert_eq!(store.get(), Ok(changed()));
    assert_eq!(store.revert(&mut media), Ok(3));
    assert_eq!(store.get(), Ok(original()));
    let mut reloaded = SettingsStore::new();
    assert_eq!(reloaded.recover(&mut media), Ok(3));
    assert_eq!(reloaded.get(), Ok(original()));
    assert_eq!(reloaded.revert(&mut media), Ok(4));
    assert_eq!(reloaded.get(), Ok(changed()));
    assert_eq!(reloaded.set(&mut media, changed()), Ok(5));
    assert_eq!(reloaded.revert(&mut media), Ok(6));
    assert_eq!(reloaded.get(), Ok(changed()));
}

#[test]
fn missing_previous_value_fails_without_mutation_or_current_state_claim() {
    let (mut media, mut store) = initialized();
    assert_eq!(store.revert(&mut media), Err(Error::NoPrevious));
    assert!(media.events.is_empty());
    unknown(&mut store, &mut media);
    assert_eq!(store.recover(&mut media), Ok(1));
}

#[test]
fn every_torn_write_and_complete_write_error_requires_recovery() {
    let (baseline, _) = updated();
    let mut complete = baseline.clone();
    let mut preview = SettingsStore::new();
    assert_eq!(preview.recover(&mut complete), Ok(2));
    assert_eq!(preview.set(&mut complete, original()), Ok(3));
    // Every partial prefix differs from the intended new record, including
    // when the old inactive slot already contains a checksum-valid record.
    assert_ne!(
        complete.slots[0][SLOT_LEN - 1],
        baseline.slots[0][SLOT_LEN - 1]
    );
    for cut in 0..=SLOT_LEN {
        let mut media = baseline.clone();
        let mut store = SettingsStore::new();
        assert_eq!(store.recover(&mut media), Ok(2));
        media.write_error = Some((cut, MediaError::Io));
        assert_eq!(
            store.set(&mut media, original()),
            Err(Error::Media(MediaError::Io)),
            "cut {cut}"
        );
        assert_eq!(media.slots[1], baseline.slots[1]);
        unknown(&mut store, &mut media);
        media.write_error = None;
        if cut == SLOT_LEN {
            assert_eq!(store.recover(&mut media), Ok(3));
            assert_eq!(store.get(), Ok(original()));
        } else {
            assert_eq!(store.recover(&mut media), Ok(2), "cut {cut}");
            assert_eq!(store.get(), Ok(changed()));
        }
    }
}

#[test]
fn initialization_errors_never_publish_defaults_or_silently_reformat() {
    for cut in [0, 20, SLOT_LEN] {
        let mut media = Memory::blank();
        let mut store = SettingsStore::new();
        media.write_error = Some((cut, MediaError::Full));
        assert_eq!(
            store.initialize(&mut media, changed()),
            Err(Error::Media(MediaError::Full))
        );
        unknown(&mut store, &mut media);
        media.write_error = None;
        match cut {
            0 => assert_eq!(store.recover(&mut media), Err(Error::NotInitialized)),
            SLOT_LEN => {
                assert_eq!(store.recover(&mut media), Ok(1));
                assert_eq!(store.get(), Ok(changed()));
            }
            _ => {
                assert_eq!(store.recover(&mut media), Err(Error::Corrupt));
                assert_eq!(
                    store.initialize(&mut media, original()),
                    Err(Error::NotBlank)
                );
            }
        }
    }
}

#[test]
fn full_flush_readback_and_missing_write_failures_never_acknowledge() {
    for mode in 0..5 {
        let (mut media, mut store) = initialized();
        let expected = match mode {
            0 => {
                media.write_error = Some((0, MediaError::Full));
                Error::Media(MediaError::Full)
            }
            1 => {
                media.fail_flush = true;
                Error::Media(MediaError::Io)
            }
            2 => {
                media.read_error = Some(1);
                Error::Media(MediaError::Io)
            }
            3 => {
                media.drop_write = true;
                Error::ReadbackMismatch
            }
            _ => {
                media.wrong_readback = true;
                Error::ReadbackMismatch
            }
        };
        assert_eq!(store.set(&mut media, changed()), Err(expected));
        unknown(&mut store, &mut media);
        media.write_error = None;
        media.fail_flush = false;
        media.read_error = None;
        media.drop_write = false;
        media.wrong_readback = false;
        let expected_generation = if mode == 0 || mode == 3 { 1 } else { 2 };
        assert_eq!(store.recover(&mut media), Ok(expected_generation));
        assert_eq!(
            store.get(),
            Ok(if expected_generation == 1 {
                original()
            } else {
                changed()
            })
        );
    }
}

#[test]
fn revert_failure_also_requires_recovery_without_replaying_old_ack() {
    let (mut media, mut store) = updated();
    media.write_error = Some((SLOT_LEN, MediaError::Full));
    assert_eq!(
        store.revert(&mut media),
        Err(Error::Media(MediaError::Full))
    );
    unknown(&mut store, &mut media);
    media.write_error = None;
    assert_eq!(store.recover(&mut media), Ok(3));
    assert_eq!(store.get(), Ok(original()));
    assert_eq!(store.revert(&mut media), Ok(4));
    assert_eq!(store.get(), Ok(changed()));
}

#[test]
fn corrupt_inactive_fallback_is_distinct_from_any_read_error() {
    let (mut media, mut store) = updated();
    media.slots[1][64] ^= 1;
    assert_eq!(store.recover(&mut media), Ok(1));
    assert_eq!(store.get(), Ok(original()));
    for slot in 0..2 {
        media.read_error = Some(slot);
        assert_eq!(store.recover(&mut media), Err(Error::Media(MediaError::Io)));
        unknown(&mut store, &mut media);
        media.read_error = None;
    }
    for slot in 0..2 {
        let mut blank = Memory::blank();
        blank.read_error = Some(slot);
        assert_eq!(
            store.initialize(&mut blank, original()),
            Err(Error::Media(MediaError::Io))
        );
        assert!(blank
            .events
            .iter()
            .all(|event| matches!(event, Event::Read(_))));
    }
}

#[test]
fn both_corrupt_and_equal_generation_copies_are_rejected() {
    let (mut media, mut store) = updated();
    for slot in &mut media.slots {
        slot[64] ^= 1;
    }
    assert_eq!(store.recover(&mut media), Err(Error::Corrupt));
    unknown(&mut store, &mut media);
    let saved = media.slots;
    assert_eq!(
        store.initialize(&mut media, original()),
        Err(Error::NotBlank)
    );
    assert_eq!(media.slots, saved);
    let (mut media, mut store) = initialized();
    media.slots[1] = media.slots[0];
    assert_eq!(store.recover(&mut media), Err(Error::Corrupt));
    unknown(&mut store, &mut media);
}

#[test]
fn a_correction_stays_outside_undo_and_uses_schema_11_only_when_set() {
    let (mut media, mut store) = updated();
    assert_eq!(store.correction(), Ok(Correction::NONE));
    for quarters in [4, -4, Correction::MAX, -Correction::MAX] {
        let correction = Correction::from_quarters(quarters).unwrap();
        store.set_correction(&mut media, correction).unwrap();
        let generation = store.generation().unwrap();
        assert_eq!(store.get(), Ok(changed()));
        let newest = usize::from(media.slots[1][16] > media.slots[0][16]);
        assert_eq!(media.slots[newest][8], 11);
        assert_eq!(media.slots[newest][13], quarters as u8);
        // Undo and a new setting change the settings only.
        store.revert(&mut media).unwrap();
        assert_eq!(store.get(), Ok(original()));
        store.set(&mut media, changed()).unwrap();
        let mut again = SettingsStore::new();
        assert_eq!(again.recover(&mut media), Ok(generation + 2));
        assert_eq!(again.correction(), Ok(correction));
        assert_eq!(again.get(), Ok(changed()));
    }
    // Back to zero: the record is one that an older system reads.
    store.set_correction(&mut media, Correction::NONE).unwrap();
    store.revert(&mut media).unwrap();
    assert!(media.slots.iter().all(|slot| slot[8] == 3 && slot[13] == 0));

    let events = media.events.len();
    let mut fresh = SettingsStore::new();
    assert_eq!(fresh.correction(), Err(Error::RecoveryRequired));
    assert_eq!(
        fresh.set_correction(&mut media, Correction::NONE),
        Err(Error::RecoveryRequired)
    );
    assert_eq!(media.events.len(), events);
}

#[test]
fn a_failed_correction_retires_the_store_and_keeps_the_old_record() {
    let (mut media, mut store) = updated();
    media.write_error = Some((40, MediaError::Io));
    let hour = Correction::from_quarters(4).unwrap();
    assert_eq!(
        store.set_correction(&mut media, hour),
        Err(Error::Media(MediaError::Io))
    );
    unknown(&mut store, &mut media);
    media.write_error = None;
    assert_eq!(store.recover(&mut media), Ok(2));
    assert_eq!(store.correction(), Ok(Correction::NONE));
}

#[test]
fn a_correction_out_of_range_or_in_an_older_schema_is_refused() {
    for (version, byte, good) in [
        (11u8, 56u8, true),
        (11, 200, true), // -56
        (11, 57, false),
        (11, 199, false),
        (11, 128, false),
        (10, 4, false),
        (3, 252, false),
    ] {
        let (mut media, mut store) = initialized();
        media.slots[0][8] = version;
        media.slots[0][13] = byte;
        rechecksum(&mut media.slots[0]);
        assert_eq!(store.recover(&mut media).is_ok(), good, "{version} {byte}");
    }
}

#[test]
fn a_keyboard_layout_stays_outside_undo_and_uses_schema_12_only_when_set() {
    let (mut media, mut store) = updated();
    assert_eq!(store.keyboard(), Ok(0));
    let hour = Correction::from_quarters(4).unwrap();
    store.set_correction(&mut media, hour).unwrap();
    // Also a number that no list has yet: it is kept, not damage.
    for keyboard in [5, 31, 32, u8::MAX] {
        store.set_keyboard(&mut media, keyboard).unwrap();
        let generation = store.generation().unwrap();
        assert_eq!(store.get(), Ok(changed()));
        let newest = usize::from(media.slots[1][16] > media.slots[0][16]);
        assert_eq!(media.slots[newest][8], 12);
        assert_eq!(media.slots[newest][13..16], [4, keyboard, 0]);
        // Undo and a new setting change the settings only.
        store.revert(&mut media).unwrap();
        assert_eq!(store.get(), Ok(original()));
        store.set(&mut media, changed()).unwrap();
        let mut again = SettingsStore::new();
        assert_eq!(again.recover(&mut media), Ok(generation + 2));
        assert_eq!(again.keyboard(), Ok(keyboard));
        assert_eq!(again.correction(), Ok(hour));
        assert_eq!(again.get(), Ok(changed()));
    }
    // Back to zero: the correction decides the schema again, then the settings.
    store.set_keyboard(&mut media, 0).unwrap();
    store.revert(&mut media).unwrap();
    assert!(media
        .slots
        .iter()
        .all(|slot| slot[8] == 11 && slot[14] == 0));
    store.set_correction(&mut media, Correction::NONE).unwrap();
    store.revert(&mut media).unwrap();
    assert!(media.slots.iter().all(|slot| slot[8] == 3));

    let events = media.events.len();
    let mut fresh = SettingsStore::new();
    assert_eq!(fresh.keyboard(), Err(Error::RecoveryRequired));
    assert_eq!(
        fresh.set_keyboard(&mut media, 5),
        Err(Error::RecoveryRequired)
    );
    assert_eq!(media.events.len(), events);
}

#[test]
fn a_failed_keyboard_layout_retires_the_store_and_keeps_the_old_record() {
    let (mut media, mut store) = updated();
    media.write_error = Some((40, MediaError::Io));
    assert_eq!(
        store.set_keyboard(&mut media, 5),
        Err(Error::Media(MediaError::Io))
    );
    unknown(&mut store, &mut media);
    media.write_error = None;
    assert_eq!(store.recover(&mut media), Ok(2));
    assert_eq!(store.keyboard(), Ok(0));
}

#[test]
fn a_keyboard_layout_in_an_older_schema_is_refused() {
    for (version, good) in [(12u8, true), (11, false), (10, false), (3, false)] {
        let (mut media, mut store) = initialized();
        media.slots[0][8] = version;
        media.slots[0][14] = 5;
        rechecksum(&mut media.slots[0]);
        assert_eq!(store.recover(&mut media).is_ok(), good, "{version}");
    }
}

#[test]
fn the_keyboard_layout_of_a_later_system_is_read_only_from_a_whole_record() {
    // (schema, generation, layout) of both slots, and what an older system answers.
    for (slots, layout) in [
        ([(14, 9, 5), (12, 8, 3)], 5),
        ([(12, 8, 3), (14, 9, 5)], 5),
        ([(14, 8, 5), (12, 9, 3)], 3),
        ([(14, 8, 5), (11, 9, 0)], 0),
        ([(14, 9, 5), (14, 9, 3)], 0),
        ([(14, 9, 255), (14, 8, 3)], 255),
        ([(14, 0, 5), (14, 0, 3)], 0),
    ] {
        let (mut media, mut store) = updated();
        for (slot, (schema, generation, layout)) in media.slots.iter_mut().zip(slots) {
            slot[8] = schema;
            slot[14] = layout;
            slot[16] = generation;
            slot[50] = u8::from(schema == 14); // A later schema may use the other bytes.
            rechecksum(slot);
        }
        assert_eq!(store.recover(&mut media), Err(Error::UnsupportedVersion));
        let keyboard = later(&mut media, original())
            .unwrap()
            .map_or(0, |later| later.keyboard);
        assert_eq!(keyboard, layout, "{slots:?}");
        // One wrong bit: that slot counts no more.
        for slot in &mut media.slots {
            slot[14] ^= 1;
        }
        assert_eq!(later(&mut media, original()), Ok(None));
    }
}

/// The record that `updated` left last, as a later schema would write it.
fn from_later(change: impl Fn(&mut [u8; SLOT_LEN])) -> Option<Later> {
    let (mut media, mut store) = updated();
    media.slots[1][8] = 14;
    media.slots[1][50] = 1;
    change(&mut media.slots[1]);
    rechecksum(&mut media.slots[1]);
    assert_eq!(store.recover(&mut media), Err(Error::UnsupportedVersion));
    let before = media.slots;
    let later = later(&mut media, original()).unwrap();
    assert_eq!(media.slots, before);
    later
}

#[test]
fn a_later_record_tells_every_choice_and_an_unknown_one_leaves_the_others_alone() {
    let usual = original();
    let chosen = Settings::new(Theme::Dark, 200, true)
        .unwrap()
        .with_motion(Motion::None)
        .with_contrast(Contrast::High)
        .with_pointer(PointerSize::ExtraLarge, true)
        .with_right_primary(true)
        .with_sticky_keys(true)
        .with_timers(Timers::from_bits(3 << 3 | 1).unwrap())
        .with_language(Language::from_code("nl").unwrap())
        .with_zone(Zone::from_number(419).unwrap())
        .with_hide_documents(true);
    let word = chosen.to_word().to_le_bytes();
    let read = |at: usize, byte: u8| {
        let later = from_later(|slot| {
            slot[24..32].copy_from_slice(&word);
            (slot[13], slot[14]) = (252, 8);
            slot[at] = byte;
        });
        later.unwrap()
    };
    let all = Later {
        settings: chosen,
        correction: Correction::from_quarters(-4).unwrap(),
        keyboard: 8,
    };
    assert_eq!(read(50, 7), all);
    let with = |settings| Later { settings, ..all };
    let size = |percent| {
        let settings = Settings::new(Theme::Dark, percent, true).unwrap();
        settings
            .with_motion(chosen.motion())
            .with_contrast(chosen.contrast())
            .with_pointer(chosen.pointer_size(), chosen.keep_pointer_visible())
            .with_right_primary(true)
            .with_sticky_keys(true)
            .with_timers(chosen.timers())
            .with_language(chosen.language())
            .with_zone(chosen.zone())
            .with_hide_documents(true)
    };
    assert_eq!(read(27, 9), with(size(usual.text_scale_percent())));
    assert_eq!(read(26, 74), with(size(usual.text_scale_percent())));
    assert_eq!(read(26, 76), with(size(76)));
    // The sign of the motion without its other bit; the zone stays.
    assert_eq!(
        read(25, word[1] & !1),
        with(chosen.with_motion(usual.motion()))
    );
    assert_eq!(read(28, word[4] | 0x7e), with(chosen.with_zone(Zone::Utc)));
    let pointer = chosen.with_pointer(usual.pointer_size(), true);
    assert_eq!(read(29, 3), with(pointer));
    // An unknown time for the lock or the dark screen, each without the other.
    let lock = chosen.with_timers(Timers::from_bits(1).unwrap());
    assert_eq!(read(30, word[6] | 0xe0), with(lock));
    let blank = chosen.with_timers(Timers::from_bits(3 << 3).unwrap());
    assert_eq!(read(30, word[6] | 0x1c), with(blank));
    assert_eq!(read(31, 0xff), with(chosen.with_language(Language::NONE)));
    let correction = Correction::NONE;
    assert_eq!(read(13, 100), Later { correction, ..all });
    assert_eq!(read(14, 255).keyboard, 255);
    assert_eq!(read(24, 9).settings.theme(), usual.theme());
}

/// Settings store positions in these lists, and an older version reads them from a record of
/// a later one. A new item goes at the end; what stands here never changes.
#[test]
fn the_lists_behind_stored_positions_only_grow_at_the_end() {
    assert_eq!(LOCK_MINUTES[..4], [5, 15, 60, 1]);
    assert_eq!(BLANK_MINUTES[..5], [0, 1, 5, 15, 60]);
    assert_eq!(
        LANGUAGES[..24].join(" "),
        "bg cs da de el en es et fi fr ga hr hu it lt lv mt nl pl pt ro sk sl sv"
    );
    // The places have this test in `zones.rs`, the keyboard layouts in `ui-core`.
}

#[test]
fn a_correction_is_the_nearest_quarter_hour_and_never_hides_a_wrong_date() {
    let quarters = |clock, right| Correction::between(clock, right).map(Correction::quarters);
    let now = 1_798_720_000;
    // A clock on the winter time of Berlin is one hour ahead of UTC.
    assert_eq!(quarters(now + 3600, now), Some(-4));
    assert_eq!(quarters(now + 3600 + 449, now), Some(-4));
    assert_eq!(quarters(now + 3600 - 449, now), Some(-4));
    assert_eq!(quarters(now, now + 449), Some(0));
    assert_eq!(quarters(now, now + 450), Some(1));
    assert_eq!(quarters(now, now - 451), Some(-1));
    assert_eq!(quarters(now, now + 14 * 3600), Some(56));
    assert_eq!(quarters(now, now - 14 * 3600), Some(-56));
    assert_eq!(quarters(now, now + 14 * 3600 + 450), None);
    assert_eq!(quarters(now, now - 86_400), None);
    // The difference of 64 hours is 256 quarters; it must not wrap to zero.
    assert_eq!(quarters(now, now + 256 * 900), None);
    assert_eq!(quarters(i64::MIN, i64::MAX), None);
    assert_eq!(quarters(0, i64::MAX), None);
    let hour = Correction::from_quarters(-4).unwrap();
    assert_eq!(now + 3600 + hour.seconds(), now);
}

#[test]
fn checksum_valid_unknown_versions_abort_even_with_another_good_slot() {
    for slot in 0..2 {
        for version in [0u32, SCHEMA_VERSION + 1, u32::MAX] {
            let (mut media, mut store) = updated();
            media.slots[slot][8..12].copy_from_slice(&version.to_le_bytes());
            rechecksum(&mut media.slots[slot]);
            assert_eq!(store.recover(&mut media), Err(Error::UnsupportedVersion));
            unknown(&mut store, &mut media);
        }
    }
    let (mut media, mut store) = updated();
    media.slots[1][8] = SCHEMA_VERSION as u8 + 1; // Without a valid checksum this remains a corrupt slot, not a trusted future schema.
    assert_eq!(store.recover(&mut media), Ok(1));
}

#[test]
fn rejects_checksum_valid_invalid_settings_flags_padding_and_generation() {
    let (baseline, _) = initialized();
    for (offset, value) in [
        (0, b'X'),
        (12, 2),
        (13, 1),
        (14, 1),
        (15, 1),
        (24, 3),
        (25, 2),
        (26, 74),
        (28, 2),
        (29, 3),
        (32, 1),
        (40, 1),
        (63, 1),
    ] {
        let mut bad = baseline.slots[0];
        bad[offset] = value;
        rechecksum(&mut bad);
        let mut media = baseline.clone();
        media.slots[0] = bad;
        assert_eq!(
            SettingsStore::new().recover(&mut media),
            Err(Error::Corrupt),
            "offset {offset}"
        );
    }
    let mut media = baseline;
    media.slots[0][16..24].fill(0);
    rechecksum(&mut media.slots[0]);
    assert_eq!(
        SettingsStore::new().recover(&mut media),
        Err(Error::Corrupt)
    );
    let (mut media, _) = updated();
    media.slots[1][8..12].copy_from_slice(&1u32.to_le_bytes());
    media.slots[1][36] = 1; // Contrast is reserved in schema 1, including for previous.
    rechecksum(&mut media.slots[1]);
    media.slots[0] = [0; SLOT_LEN];
    assert_eq!(
        SettingsStore::new().recover(&mut media),
        Err(Error::Corrupt)
    );
}

#[test]
fn generation_exhaustion_never_wraps_or_writes() {
    let (mut media, mut store) = updated();
    media.slots[1][16..24].copy_from_slice(&u64::MAX.to_le_bytes());
    rechecksum(&mut media.slots[1]);
    for revert in [false, true] {
        assert_eq!(store.recover(&mut media), Ok(u64::MAX));
        media.events.clear();
        let result = if revert {
            store.revert(&mut media)
        } else {
            store.set(&mut media, original())
        };
        assert_eq!(result, Err(Error::GenerationExhausted));
        assert!(media.events.is_empty());
        unknown(&mut store, &mut media);
    }
}

/// Separate volatile cache and durable image: writes reach only the cache and
/// a successful flush copies the cache to the durable image.
struct Cached {
    cache: [[u8; SLOT_LEN]; 2],
    durable: [[u8; SLOT_LEN]; 2],
    fail_flush: bool,
}

impl Cached {
    fn power_loss(&mut self) {
        self.cache = self.durable;
    }
}

impl SettingsMedia for Cached {
    fn read(&mut self, slot: usize, output: &mut [u8; SLOT_LEN]) -> Result<(), MediaError> {
        *output = self.cache[slot];
        Ok(())
    }
    fn write(&mut self, slot: usize, data: &[u8; SLOT_LEN]) -> Result<(), MediaError> {
        self.cache[slot] = *data;
        Ok(())
    }
    fn flush(&mut self) -> Result<(), MediaError> {
        if self.fail_flush {
            return Err(MediaError::Io);
        }
        self.durable = self.cache;
        Ok(())
    }
}

#[test]
fn recovery_requires_a_durability_barrier_before_publishing_a_cached_record() {
    let mut media = Cached {
        cache: [[0; SLOT_LEN]; 2],
        durable: [[0; SLOT_LEN]; 2],
        fail_flush: false,
    };
    let mut store = SettingsStore::new();
    assert_eq!(store.initialize(&mut media, original()), Ok(1));
    // Generation 2 reaches only the cache: readable, checksum-valid, not durable.
    media.fail_flush = true;
    assert_eq!(
        store.set(&mut media, changed()),
        Err(Error::Media(MediaError::Io))
    );
    let mut recovered = SettingsStore::new();
    assert_eq!(
        recovered.recover(&mut media),
        Err(Error::Media(MediaError::Io))
    );
    assert_eq!(recovered.get(), Err(Error::RecoveryRequired));
    assert_eq!(
        recovered.set(&mut media, original()),
        Err(Error::RecoveryRequired)
    );
    // Without the barrier the acknowledged generation 1 is still the durable copy.
    let durable = media.durable;
    media.power_loss();
    assert_eq!(media.cache, durable);
    assert_eq!(
        recovered.recover(&mut media),
        Err(Error::Media(MediaError::Io))
    );
    media.fail_flush = false;
    assert_eq!(recovered.recover(&mut media), Ok(1));
    assert_eq!(recovered.get(), Ok(original()));

    // Successful-flush control: a cached generation becomes durable on recovery.
    media.fail_flush = true;
    assert!(recovered.set(&mut media, changed()).is_err());
    media.fail_flush = false;
    let mut control = SettingsStore::new();
    assert_eq!(control.recover(&mut media), Ok(2));
    media.power_loss();
    let mut after = SettingsStore::new();
    assert_eq!(after.recover(&mut media), Ok(2));
    assert_eq!(after.get(), Ok(changed()));
}

fn high_contrast() -> Settings {
    changed().with_contrast(Contrast::High)
}

#[test]
fn contrast_defaults_to_standard_and_round_trips_through_commit_and_reload() {
    assert_eq!(original().contrast(), Contrast::Standard);
    let (mut media, mut store) = initialized();
    assert_eq!(store.set(&mut media, high_contrast()), Ok(2));
    assert_eq!(media.slots[1][28], 1);
    let mut reloaded = SettingsStore::new();
    assert_eq!(reloaded.recover(&mut media), Ok(2));
    assert_eq!(reloaded.get(), Ok(high_contrast()));
    assert_eq!(reloaded.get().unwrap().contrast(), Contrast::High);
}

#[test]
fn previous_schema_records_decode_with_standard_contrast_and_migrate_on_commit() {
    let (baseline, _) = updated();
    let mut media = baseline.clone();
    for slot in &mut media.slots {
        slot[8..12].copy_from_slice(&1u32.to_le_bytes());
        rechecksum(slot);
    }
    let mut store = SettingsStore::new();
    assert_eq!(store.recover(&mut media), Ok(2));
    assert_eq!(store.get(), Ok(changed()));
    assert_eq!(store.get().unwrap().contrast(), Contrast::Standard);
    // Neither value requires a schema newer than 3.
    assert_eq!(store.set(&mut media, high_contrast()), Ok(3));
    assert_eq!(&media.slots[0][8..12], &3u32.to_le_bytes());
    // A schema 1 record cannot carry a contrast value; its byte 4 is reserved.
    let mut bad = media.clone();
    bad.slots[0][8..12].copy_from_slice(&1u32.to_le_bytes());
    rechecksum(&mut bad.slots[0]);
    bad.slots[1] = [0; SLOT_LEN];
    assert_eq!(bad.slots[0][28], 1);
    assert_eq!(SettingsStore::new().recover(&mut bad), Err(Error::Corrupt));
}

#[test]
fn invalid_contrast_bytes_are_rejected() {
    for value in [2u8, 255] {
        let (mut media, _) = updated();
        media.slots[1][28] = value;
        rechecksum(&mut media.slots[1]);
        media.slots[0] = [0; SLOT_LEN];
        assert_eq!(
            SettingsStore::new().recover(&mut media),
            Err(Error::Corrupt)
        );
    }
    // Same check for the previous value of a present record.
    let (mut media, _) = updated();
    media.slots[1][36] = 2;
    rechecksum(&mut media.slots[1]);
    media.slots[0] = [0; SLOT_LEN];
    assert_eq!(
        SettingsStore::new().recover(&mut media),
        Err(Error::Corrupt)
    );
}

#[test]
fn revert_restores_the_previous_contrast() {
    let (mut media, mut store) = initialized();
    assert_eq!(store.set(&mut media, high_contrast()), Ok(2));
    assert_eq!(store.revert(&mut media), Ok(3));
    assert_eq!(store.get(), Ok(original()));
    assert_eq!(store.get().unwrap().contrast(), Contrast::Standard);
    assert_eq!(store.revert(&mut media), Ok(4));
    assert_eq!(store.get().unwrap().contrast(), Contrast::High);
}

fn large_pointer() -> Settings {
    changed().with_pointer(PointerSize::ExtraLarge, true)
}

#[test]
fn pointer_defaults_round_trip_and_older_schemas_read_the_defaults() {
    assert_eq!(original().pointer_size(), PointerSize::Standard);
    assert!(!original().keep_pointer_visible());
    let (mut media, mut store) = initialized();
    assert_eq!(store.set(&mut media, large_pointer()), Ok(2));
    assert_eq!((media.slots[1][29], media.slots[1][30]), (2, 1));
    let mut reloaded = SettingsStore::new();
    assert_eq!(reloaded.recover(&mut media), Ok(2));
    assert_eq!(reloaded.get(), Ok(large_pointer()));
    // A schema 2 record reads with the defaults and migrates on the next commit.
    let (mut old, _) = updated();
    for slot in &mut old.slots {
        slot[8..12].copy_from_slice(&2u32.to_le_bytes());
        rechecksum(slot);
    }
    let mut store = SettingsStore::new();
    assert_eq!(store.recover(&mut old), Ok(2));
    assert_eq!(store.get(), Ok(changed()));
    assert_eq!(store.set(&mut old, large_pointer()), Ok(3));
    assert_eq!(&old.slots[0][8..12], &3u32.to_le_bytes());
}

#[test]
fn primary_button_round_trips_independently_of_pointer_appearance_and_revert() {
    let left = large_pointer().with_contrast(Contrast::High);
    let (mut media, mut store) = initialized();
    assert_eq!(store.set(&mut media, left), Ok(2));
    assert_eq!(&media.slots[1][8..12], &3u32.to_le_bytes());
    assert_eq!(store.recover(&mut media), Ok(2));
    assert_eq!(store.get(), Ok(left));
    assert!(!left.right_primary());

    let right = left.with_right_primary(true);
    assert!(right
        .with_pointer(PointerSize::Standard, false)
        .right_primary());
    assert_eq!(right.with_right_primary(false), left);
    assert_eq!(store.set(&mut media, right), Ok(3));
    assert_eq!(&media.slots[0][8..12], &4u32.to_le_bytes());
    assert_eq!(&media.slots[0][28..32], &[1, 2, 3, 0]);
    let mut reloaded = SettingsStore::new();
    assert_eq!(reloaded.recover(&mut media), Ok(3));
    assert_eq!(reloaded.get(), Ok(right));

    // Restoring left still needs schema 4 for the previous value.
    assert_eq!(reloaded.revert(&mut media), Ok(4));
    assert_eq!(&media.slots[1][8..12], &4u32.to_le_bytes());
    assert_eq!(reloaded.recover(&mut media), Ok(4));
    assert_eq!(reloaded.get(), Ok(left));
    assert_eq!(reloaded.revert(&mut media), Ok(5));
    assert_eq!(reloaded.get(), Ok(right));
}

#[test]
fn timers_round_trip_independently_and_use_schema_5_only_when_needed() {
    let plain = large_pointer().with_right_primary(true);
    assert_eq!(plain.timers(), Timers::default());
    assert_eq!(plain.timers().lock_minutes(), 5);
    assert_eq!(plain.timers().blank_minutes(), 0);
    let blank = plain.with_timers(Timers::default().next_blank());
    assert_eq!(blank.timers().lock_minutes(), 5);
    assert_eq!(blank.timers().blank_minutes(), 1);
    let lock = plain.with_timers(Timers::default().next_lock());
    assert_eq!(lock.timers().lock_minutes(), 15);
    assert_eq!(lock.timers().blank_minutes(), 0);
    assert!(lock.with_pointer(PointerSize::Standard, false).timers() == lock.timers());

    let (mut media, mut store) = initialized();
    assert_eq!(store.set(&mut media, plain), Ok(2));
    assert_eq!(&media.slots[1][8..12], &4u32.to_le_bytes());
    assert_eq!(store.set(&mut media, blank), Ok(3));
    assert_eq!(&media.slots[0][8..12], &5u32.to_le_bytes());
    let mut reloaded = SettingsStore::new();
    assert_eq!(reloaded.recover(&mut media), Ok(3));
    assert_eq!(reloaded.get(), Ok(blank));
    // The previous value still needs schema 5; the next change does not.
    assert_eq!(reloaded.revert(&mut media), Ok(4));
    assert_eq!(&media.slots[1][8..12], &5u32.to_le_bytes());
    assert_eq!(reloaded.get(), Ok(plain));
    assert_eq!(reloaded.set(&mut media, changed()), Ok(5));
    assert_eq!(&media.slots[0][8..12], &4u32.to_le_bytes());

    // Every listed position is reachable and canonical; all others are refused.
    let valid = (0..=u8::MAX).filter_map(Timers::from_bits);
    assert_eq!(
        valid.clone().count(),
        LOCK_MINUTES.len() * BLANK_MINUTES.len()
    );
    assert!(valid
        .clone()
        .all(|timers| Timers::from_bits(timers.bits()) == Some(timers)));
    let (mut locks, mut blanks) = (Timers::default(), Timers::default());
    for _ in LOCK_MINUTES {
        locks = locks.next_lock();
    }
    for _ in BLANK_MINUTES {
        blanks = blanks.next_blank();
    }
    assert_eq!((locks, blanks), (Timers::default(), Timers::default()));
}

#[test]
fn a_language_round_trips_and_uses_schema_6_only_when_needed() {
    let plain = large_pointer();
    assert_eq!(plain.language().code(), None);
    let dutch = plain.with_language(Language::from_code("nl").unwrap());
    assert_eq!(dutch.language().code(), Some("nl"));
    assert_eq!(dutch.with_language(Language::default()), plain);

    let (mut media, mut store) = initialized();
    assert_eq!(store.set(&mut media, plain), Ok(2));
    assert_eq!(&media.slots[1][8..12], &3u32.to_le_bytes());
    assert_eq!(store.set(&mut media, dutch), Ok(3));
    assert_eq!(&media.slots[0][8..12], &6u32.to_le_bytes());
    let mut reloaded = SettingsStore::new();
    assert_eq!(reloaded.recover(&mut media), Ok(3));
    assert_eq!(reloaded.get(), Ok(dutch));
    // The previous value still needs schema 6; the next change does not.
    assert_eq!(reloaded.revert(&mut media), Ok(4));
    assert_eq!(&media.slots[1][8..12], &6u32.to_le_bytes());
    assert_eq!(reloaded.set(&mut media, changed()), Ok(5));
    assert_eq!(&media.slots[0][8..12], &3u32.to_le_bytes());

    // The stored number of a language never changes.
    let numbers = ["bg", "en", "nl", "sv"].map(|code| Language::from_code(code).unwrap().number());
    assert_eq!(numbers, [1, 6, 18, 24]);
    for (index, code) in LANGUAGES.into_iter().enumerate() {
        let language = Language::from_number(index as u8 + 1).unwrap();
        assert_eq!(
            (language.code(), Language::from_code(code)),
            (Some(code), Some(language))
        );
    }
    assert_eq!(Language::from_number(0), Some(Language::default()));
    assert_eq!(
        (Language::from_number(25), Language::from_code("xx")),
        (None, None)
    );
}

#[test]
fn sticky_keys_round_trip_and_use_schema_7_only_when_needed() {
    let dutch = large_pointer().with_language(Language::from_code("nl").unwrap());
    let sticky = dutch.with_sticky_keys(true);
    assert!(!dutch.sticky_keys() && sticky.sticky_keys());
    assert_eq!(sticky.with_sticky_keys(false), dutch);

    let (mut media, mut store) = initialized();
    assert_eq!(store.set(&mut media, dutch), Ok(2));
    assert_eq!(&media.slots[1][8..12], &6u32.to_le_bytes());
    assert_eq!(store.set(&mut media, sticky), Ok(3));
    assert_eq!(&media.slots[0][8..12], &7u32.to_le_bytes());
    let mut reloaded = SettingsStore::new();
    assert_eq!(reloaded.recover(&mut media), Ok(3));
    assert_eq!(reloaded.get(), Ok(sticky));
    // The previous value still needs schema 7; the next change does not.
    assert_eq!(reloaded.revert(&mut media), Ok(4));
    assert_eq!(&media.slots[1][8..12], &7u32.to_le_bytes());
    assert_eq!(reloaded.set(&mut media, changed()), Ok(5));
    assert_eq!(&media.slots[0][8..12], &6u32.to_le_bytes());
}

#[test]
fn invalid_pointer_bytes_are_rejected_and_reserved_in_older_schemas() {
    // (schema, byte offset in the slot, value): out-of-range values in the
    // current schema, and any pointer byte in a schema that predates it.
    let cases = [
        (SCHEMA_VERSION, 29, 3u8),
        (SCHEMA_VERSION, 30, 5 << 2),
        (SCHEMA_VERSION, 30, 4 << 5),
        (SCHEMA_VERSION, 31, 25),
        (SCHEMA_VERSION, 37, 3),
        (SCHEMA_VERSION, 38, 5 << 2),
        (SCHEMA_VERSION, 38, 4 << 5),
        (SCHEMA_VERSION, 39, 25),
        (SCHEMA_VERSION, 31, 0x80 | 25),
        (9, 25, 0x80),
        (9, 33, 0x80),
        (9, 25, 0x81 | 6 << 1),
        (8, 25, 0x81),
        (8, 33, 0x81),
        (9, 25, 6 << 1),
        (9, 33, 6 << 1),
        (9, 28, 1 << 1),
        (SCHEMA_VERSION, 28, 7 << 1),
        (SCHEMA_VERSION, 36, 7 << 1),
        (7, 25, 1 << 1),
        (7, 33, 1 << 1),
        (6, 31, 0x80),
        (6, 39, 0x80 | 18),
        (5, 31, 1),
        (5, 39, 1),
        (4, 30, 4),
        (4, 38, 4),
        (3, 29, 3),
        (3, 30, 2),
        (3, 31, 1),
        (3, 37, 3),
        (3, 38, 2),
        (2, 29, 1),
        (2, 30, 1),
        (2, 30, 2),
        (1, 29, 1),
        (1, 30, 2),
    ];
    for (schema, offset, value) in cases {
        let (mut media, _) = updated();
        media.slots[1][8..12].copy_from_slice(&schema.to_le_bytes());
        media.slots[1][offset] = value;
        rechecksum(&mut media.slots[1]);
        media.slots[0] = [0; SLOT_LEN];
        assert_eq!(
            SettingsStore::new().recover(&mut media),
            Err(Error::Corrupt),
            "schema {schema} offset {offset} value {value}"
        );
    }
}

#[test]
fn no_motion_survives_recovery_and_undo_until_both_values_use_older_profiles() {
    let (mut media, mut store) = initialized();
    assert_eq!(original().motion(), Motion::Normal);
    assert!(!original().reduced_motion());
    assert_eq!(changed().motion(), Motion::Reduced);
    assert!(changed().reduced_motion());
    let off = original()
        .with_motion(Motion::None)
        .with_zone(Zone::Eastern);
    assert!(off.reduced_motion());
    assert_eq!(store.set(&mut media, off), Ok(2));
    assert_eq!(&media.slots[1][8..12], &9u32.to_le_bytes());
    assert_eq!(media.slots[1][25], 0x81 | 5 << 1);
    let mut store = SettingsStore::new();
    assert_eq!(store.recover(&mut media), Ok(2));
    assert_eq!(store.get(), Ok(off));
    assert_eq!(store.revert(&mut media), Ok(3));
    assert_eq!(store.get(), Ok(original()));
    assert_eq!(&media.slots[0][8..12], &9u32.to_le_bytes());
    assert_eq!(media.slots[0][33], media.slots[1][25]);
    let mut store = SettingsStore::new();
    assert_eq!(store.recover(&mut media), Ok(3));
    assert_eq!(store.revert(&mut media), Ok(4));
    assert_eq!(store.get(), Ok(off));
    let reduced = off.with_motion(Motion::Reduced);
    assert_eq!(store.set(&mut media, reduced), Ok(5));
    assert_eq!(&media.slots[0][8..12], &9u32.to_le_bytes());
    assert_eq!(store.set(&mut media, original()), Ok(6));
    assert_eq!(&media.slots[1][8..12], &8u32.to_le_bytes());
}

#[test]
fn a_time_zone_round_trips_and_uses_schema_8_only_when_needed() {
    let sticky = large_pointer().with_sticky_keys(true);
    let (mut media, mut store) = initialized();
    assert_eq!(store.set(&mut media, sticky), Ok(2));
    assert_eq!(&media.slots[1][8..12], &7u32.to_le_bytes());
    for (at, zone) in (1..=5).map_while(Zone::from_number).enumerate() {
        let value = sticky.with_zone(zone);
        assert_eq!(store.set(&mut media, value), Ok(at as u64 + 3));
        assert_eq!(&media.slots[at % 2][8..12], &8u32.to_le_bytes());
        let mut reloaded = SettingsStore::new();
        assert_eq!(reloaded.recover(&mut media), Ok(at as u64 + 3));
        assert_eq!(reloaded.get(), Ok(value));
    }
}

#[test]
fn a_place_after_the_first_five_uses_schema_10_until_it_leaves_both_values() {
    let plain = original().with_contrast(Contrast::High);
    let (mut media, mut store) = initialized();
    let last = zones::COUNT as u16;
    // Around the edges of the low six bits, and both ends.
    for (at, number) in [6, 63, 64, 127, 256, last].into_iter().enumerate() {
        let value = plain.with_zone(Zone::from_number(number).unwrap());
        assert_eq!(store.set(&mut media, value), Ok(at as u64 + 2));
        let slot = (at + 1) % 2;
        assert_eq!(&media.slots[slot][8..12], &10u32.to_le_bytes());
        let mut reloaded = SettingsStore::new();
        assert_eq!(reloaded.recover(&mut media), Ok(at as u64 + 2));
        assert_eq!(reloaded.get(), Ok(value));
        assert_eq!(value.with_zone(Zone::None), plain);
    }
    assert_eq!(Zone::from_number(last + 1), None);
    let word = |number: u64| plain.to_word() | (number & 63) << 9 | (number >> 6) << 33;
    assert!(Settings::from_word(word(last.into())).is_some());
    for number in [u64::from(last) + 1, 511, 512, 8191] {
        assert_eq!(Settings::from_word(word(number)), None, "{number}");
    }
    // The value before the last change still needs it; after one more change nothing does.
    for schema in [10u32, 3] {
        store.set(&mut media, plain).unwrap();
        let newest = media.slots.iter().max_by_key(|slot| slot[16]).unwrap();
        assert_eq!(newest[8..12], schema.to_le_bytes());
    }
}

#[test]
fn summer_time_starts_and_ends_on_the_last_sundays() {
    // Reference values: `date -u -d "<day> 01:00" +%s`.
    for (start, end) in [
        (1_711_846_800, 1_729_990_800), // 31 March and 27 October 2024, a leap year
        (1_743_296_400, 1_761_440_400), // 30 March and 26 October 2025
        (1_774_746_000, 1_792_890_000), // 29 March and 25 October 2026
        (4_109_878_800, 4_128_627_600), // 28 March and 31 October 2100, no leap year
    ] {
        for (zone, winter) in [
            (Zone::Azores, -1),
            (Zone::Western, 0),
            (Zone::Central, 1),
            (Zone::Eastern, 2),
        ] {
            assert_eq!(zone.offset(start - 1), winter * 3600);
            assert_eq!(zone.offset(start), (winter + 1) * 3600);
            assert_eq!(zone.offset(end - 1), (winter + 1) * 3600);
            assert_eq!(zone.offset(end), winter * 3600);
        }
        assert_eq!(Zone::Utc.offset(start), 0);
    }
}

#[test]
fn without_a_choice_the_clock_shows_universal_time() {
    assert_eq!(Zone::None.offset(1_782_862_200), 0);
}

#[test]
fn hidden_document_names_use_schema_13_until_they_leave_both_values() {
    let plain = original().with_zone(Zone::from_number(zones::COUNT as u16).unwrap());
    let hidden = plain.with_hide_documents(true);
    assert!(hidden.hide_documents() && !plain.hide_documents());
    assert_eq!(hidden.to_word(), plain.to_word() | 1 << 39);
    assert_eq!(Settings::from_word(hidden.to_word()), Some(hidden));
    let (mut media, mut store) = initialized();
    for (value, schema) in [(hidden, 13u32), (plain, 13), (plain, 10)] {
        store.set(&mut media, value).unwrap();
        let newest = media.slots.iter().max_by_key(|slot| slot[16]).unwrap();
        assert_eq!(newest[8..12], schema.to_le_bytes());
        let mut reloaded = SettingsStore::new();
        reloaded.recover(&mut media).unwrap();
        assert_eq!(reloaded.get(), Ok(value));
    }
}

#[test]
fn hidden_document_names_and_the_keyboard_layout_leave_each_other_alone() {
    let (mut media, mut store) = initialized();
    for keyboard in [1, 5, u8::MAX] {
        store.set_keyboard(&mut media, keyboard).unwrap();
        for (hide, schema) in [(true, 13u32), (false, 13), (false, 12), (true, 13)] {
            let value = original().with_hide_documents(hide);
            store.set(&mut media, value).unwrap();
            let newest = media.slots.iter().max_by_key(|slot| slot[16]).unwrap();
            assert_eq!(newest[8..12], schema.to_le_bytes());
            assert_eq!(newest[14], keyboard);
            let mut reloaded = SettingsStore::new();
            reloaded.recover(&mut media).unwrap();
            assert_eq!(reloaded.get(), Ok(value));
            assert_eq!(reloaded.keyboard(), Ok(keyboard));
        }
    }
}
