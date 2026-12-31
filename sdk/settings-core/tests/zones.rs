//! Clock times at places. Reference values: `TZ=<name> date -d @<unix>` with tzdata 2026f.
use nieuw_os_settings_core::{zones, Zone};
use sha2::{Digest, Sha256};

fn place(name: &str) -> u16 {
    (1..=zones::COUNT as u16)
        .find(|place| zones::name(*place) == Some(name))
        .expect("a known place")
}

/// The last second before a change, in minutes from UTC, and the first one after it.
fn changes(name: &str, at: i64, before: i64, after: i64) {
    let place = place(name);
    let minutes = |unix| zones::offset(place, unix).unwrap() / 60;
    assert_eq!(
        (minutes(at - 1), minutes(at)),
        (before, after),
        "{name} at {at}"
    );
}

#[test]
fn the_numbers_in_stored_settings_keep_their_place() {
    for (number, zone, name) in [
        (1, Zone::Utc, "Etc/UTC"),
        (2, Zone::Azores, "Atlantic/Azores"),
        (3, Zone::Western, "Europe/Lisbon"),
        (4, Zone::Central, "Europe/Berlin"),
        (5, Zone::Eastern, "Europe/Athens"),
    ] {
        assert_eq!(u16::from(zone.number()), number);
        assert_eq!(zones::name(number), Some(name));
    }
    // The first 419 names in order. New places go after them: leave this as it is.
    let mut names = Sha256::new();
    for place in 1..=419 {
        names.update(zones::name(place).unwrap());
        names.update("\n");
    }
    assert_eq!(
        format!("{:x}", names.finalize()),
        "78fca2410ae62f25f6762a2bb8cede09d9704760c4fb7ecd2c30b3002bde212d"
    );
    for unknown in [0, zones::COUNT as u16 + 1, u16::MAX] {
        assert_eq!(zones::name(unknown), None);
        assert_eq!(zones::offset(unknown, 0), None);
    }
}

#[test]
fn places_change_their_clock_at_the_right_second() {
    changes("Europe/Amsterdam", 1_806_195_600, 60, 120);
    changes("America/New_York", 1_805_007_600, -300, -240);
    // South of the equator summer time passes New Year.
    changes("Australia/Sydney", 1_806_768_000, 660, 600);
    changes("Australia/Sydney", 1_822_492_800, 600, 660);
    // Half an hour of summer time.
    changes("Australia/Lord_Howe", 1_806_764_400, 660, 630);
    changes("Pacific/Chatham", 1_806_760_800, 825, 765);
    // The change falls on the day before in local time.
    changes("America/Nuuk", 1_806_195_600, -120, -60);
    // Cuba skips one winter, and then follows its rule again.
    changes("America/Havana", 1_793_509_200, -240, -240);
    changes("America/Havana", 1_825_563_600, -240, -300);
    // No rule but dates: the pause of Ramadan.
    changes("Asia/Gaza", 1_806_105_600, 120, 180);
}

#[test]
fn every_place_has_a_whole_quarter_and_no_time_overflows() {
    for place in 1..=zones::COUNT as u16 {
        for unix in [i64::MIN, -1, 0, 253_402_300_799, i64::MAX] {
            let offset = zones::offset(place, unix).unwrap();
            assert!(offset % 900 == 0 && (-12 * 3600..=14 * 3600).contains(&offset));
        }
    }
}

/// `python3 -B tools/gen_time_zones.py <archive> --reference > <file>`, then this test with
/// `BARYON_OS_ZONE_REFERENCE=<file>`: every change at every place until 2100.
#[test]
#[ignore = "needs the reference file"]
fn the_table_equals_an_independent_reader() {
    let path = std::env::var("BARYON_OS_ZONE_REFERENCE").expect("the reference file");
    let text = std::fs::read_to_string(path).unwrap();
    let mut count = 0;
    for line in text.lines() {
        let mut fields = line.split(' ').map(|field| field.parse::<i64>().unwrap());
        let mut next = || fields.next().unwrap();
        let (place, unix, offset) = (next(), next(), next());
        let got = zones::offset(place as u16, unix);
        assert_eq!(got, Some(offset), "place {place} at {unix}");
        count += 1;
    }
    assert!(count > 10_000, "only {count} times");
}
