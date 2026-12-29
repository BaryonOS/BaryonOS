//! A complete Search sentence can propose a screen timeout, never apply it.
use super::settings::Timers;

pub(super) fn proposed(query: &str, current: Timers) -> Option<Timers> {
    let (sentence, unit) = query.rsplit_once(' ')?;
    let (intent, number) = sentence.rsplit_once(' ')?;
    let minutes = number.parse::<u8>().ok()?;
    if minutes == 0 || number.starts_with(['+', '0']) {
        return None;
    }
    let word = if intent.eq_ignore_ascii_case("screen off after") {
        if minutes == 1 {
            "minute"
        } else {
            "minutes"
        }
    } else if intent.eq_ignore_ascii_case("scherm uit na") {
        if minutes == 1 {
            "minuut"
        } else {
            "minuten"
        }
    } else {
        return None;
    };
    if !unit.eq_ignore_ascii_case("min") && !unit.eq_ignore_ascii_case(word) {
        return None;
    }
    let mut next = current.next_blank();
    while next != current {
        if next.blank_minutes() == minutes {
            return Some(next);
        }
        next = next.next_blank();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_sentences_propose_a_different_timeout_and_preserve_the_lock() {
        let current = Timers::DEFAULT.next_lock();
        for (sentence, minutes) in [
            ("screen off after 1 minute", 1),
            ("Scherm uit na 1 minuut", 1),
            ("Screen off after 5 min", 5),
            ("scherm uit na 5 min", 5),
            ("SCREEN OFF AFTER 15 MINUTES", 15),
            ("SCHERM UIT NA 60 MINUTEN", 60),
        ] {
            let next = proposed(sentence, current).unwrap();
            assert_eq!(next.blank_minutes(), minutes);
            assert_eq!(next.lock_minutes(), current.lock_minutes());
            assert_eq!(proposed(sentence, next), None);
        }
        let five = current.next_blank().next_blank();
        assert_eq!(
            proposed("scherm uit na 1 min", five),
            Some(current.next_blank())
        );
    }

    #[test]
    fn incomplete_ambiguous_and_unsupported_sentences_propose_nothing() {
        for query in [
            "Screen off after 7 min",
            "scherm uit na 0 min",
            "screen off after 257 min",
            "scherm uit na 05 min",
            "screen off after +5 min",
            "screen off after 1 minutes",
            "scherm uit na 5 minuut",
            "screen off after 5 minuten",
            "screen off after 5",
            "scherm uit na 5 mi",
            "screen off after 5 min ",
            " scherm uit na 5 min",
            "screen off after  5 min",
            "screen off after 5 min or 15 min",
            "scherm uit na 5 min en vergrendel",
        ] {
            assert_eq!(
                proposed(
                    query,
                    Timers::DEFAULT.next_blank().next_blank().next_blank()
                ),
                None,
                "{query}"
            );
        }
    }
}
