//! The time on the clock at a place, from the IANA Time Zone Database.
//! For display only: no lock, permission or certificate may use it.
//! shortcut: no history, a time before the release gets the rule of that release

#[rustfmt::skip]
#[path = "zone_table.rs"]
mod table;

struct Rule {
    /// Changes with a date of their own: until each moment, this many minutes from UTC.
    until: &'static [(i64, i16)],
    /// Minutes from UTC after those, outside `summer`.
    offset: i16,
    summer: Option<Summer>,
}

/// A second offset for a part of every year. South of the equator it passes New Year.
struct Summer {
    offset: i16,
    start: Change,
    end: Change,
}

/// A weekday (0 is Sunday) in a week of a month (5 is the last), and the seconds after
/// midnight on the clock before the change. They can fall outside that day.
struct Change {
    month: u8,
    week: u8,
    weekday: u8,
    second: i32,
}

/// How many places there are. Their numbers start at 1.
pub const COUNT: usize = table::PLACES.len();

/// The name of a place in the database, such as "Europe/Berlin". Not a text for the screen.
pub fn name(place: u16) -> Option<&'static str> {
    table::PLACES.get(index(place)?).copied()
}

/// How many countries there are. Their numbers start at 0.
pub const COUNTRIES: usize = table::COUNTRIES.len();

/// The number of the country of a place; UTC has none.
pub fn country(place: u16) -> Option<u8> {
    let number = *table::COUNTRY_OF.get(index(place)?)?;
    (usize::from(number) < COUNTRIES).then_some(number)
}

/// The ISO 3166 code of a country, and the place that comes first for it.
pub fn country_entry(number: u8) -> Option<(&'static str, u16)> {
    table::COUNTRIES.get(usize::from(number)).copied()
}

/// The names of all places and then the codes of all countries: the order of the texts
/// that `tools/gen_place_names.py` writes.
pub const NAMES: [&str; COUNT + COUNTRIES] = {
    let mut names = [""; COUNT + COUNTRIES];
    let mut at = 0;
    while at < names.len() {
        names[at] = if at < COUNT {
            table::PLACES[at]
        } else {
            table::COUNTRIES[at - COUNT].0
        };
        at += 1;
    }
    names
};

/// Seconds to add to `unix` for the time on the clock at `place`.
pub fn offset(place: u16, unix: i64) -> Option<i64> {
    let rule = &table::RULES[usize::from(*table::RULE_OF.get(index(place)?)?)];
    Some(60 * i64::from(rule.minutes(unix)))
}

fn index(place: u16) -> Option<usize> {
    usize::from(place).checked_sub(1)
}

impl Rule {
    fn minutes(&self, unix: i64) -> i16 {
        if let Some((_, minutes)) = self.until.iter().find(|(end, _)| unix < *end) {
            return *minutes;
        }
        let Some(summer) = &self.summer else {
            return self.offset;
        };
        // No change is near New Year, so either offset gives the right year.
        let year = year(unix.saturating_add(60 * i64::from(self.offset)));
        let start = summer.start.unix(year, self.offset);
        let end = summer.end.unix(year, summer.offset);
        let inside = if start < end {
            (start..end).contains(&unix)
        } else {
            !(end..start).contains(&unix)
        };
        if inside {
            summer.offset
        } else {
            self.offset
        }
    }
}

impl Change {
    fn unix(&self, year: i64, before: i16) -> i64 {
        let first = days(year, self.month.into());
        // 1 January 1970 was a Thursday.
        let ahead = (i64::from(self.weekday) - first - 4).rem_euclid(7);
        let mut day = first + ahead + 7 * (i64::from(self.week) - 1);
        if self.week == 5 && day >= days(year, i64::from(self.month) + 1) {
            day -= 7;
        }
        day * 86_400 + i64::from(self.second) - 60 * i64::from(before)
    }
}

/// Days from 1 January 1970 to the first of a month; month 13 is the next January.
fn days(year: i64, month: i64) -> i64 {
    // Years that start on 1 March have their leap day at the end.
    let (year, month) = (
        year + (month - 3).div_euclid(12),
        (month - 3).rem_euclid(12),
    );
    let leap = year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
    365 * year + leap + (153 * month + 2) / 5 - 719_468
}

fn year(unix: i64) -> i64 {
    let day = unix.div_euclid(86_400) + 719_468;
    let of_era = day.rem_euclid(146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let since_march = of_era - (365 * year + year / 4 - year / 100);
    400 * day.div_euclid(146_097) + year + i64::from(since_march >= 306)
}
