//! The date in the order of every language, on the lock screen and beside the clock.
//! Language selection is process-wide. Keep this check in its own test binary.
use nieuw_os_graphics::{
    probe,
    text::labels::{set_language, UI},
    Canvas, Rect,
};
use nieuw_os_window_session::shell::{Page, Shell};
use ui_core::{KeyAction, KeyboardEvent, PhysicalKey};

/// Noon on Friday 1 January 2027, a year without a leap day.
const NOON: i64 = 1_798_804_800;

fn word(list: &str, index: usize) -> &str {
    list.split(' ').nth(index).unwrap()
}

#[test]
fn every_date_is_whole_in_every_language() {
    probe::in_every_language(|tag| {
        for (w, h, percent, page) in [
            (800, 500, 200, Page::Lock),
            (1280, 720, 100, Page::Lock),
            (1280, 720, 100, Page::Desktop),
        ] {
            let mut shell = Shell::new(false);
            // The text size as a person sets it: found by its name, then changed.
            use PhysicalKey::{Enter, F3, M, O, Z};
            let mut press = |key| {
                for action in [KeyAction::Press, KeyAction::Release] {
                    let modifiers = Default::default();
                    let event = KeyboardEvent {
                        key,
                        action,
                        modifiers,
                    };
                    shell.key(event, 1280, 720, 1);
                }
                shell.text_percent()
            };
            for key in [F3, Z, O, O, M] {
                press(key);
            }
            assert!((0..5).any(|_| press(Enter) == percent));
            shell.open(page);
            // Settings chose its own language with the change.
            set_language(Some(tag));
            let mut days = 0;
            for (month, length) in [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
                .into_iter()
                .enumerate()
            {
                // The last day of the month: two digits, and most weekdays occur.
                days += length;
                shell.set_clock(Some(NOON + (days - 1) * 86_400));
                let weekday = (4 + days as usize - 1) % 7;
                let mut pixels = vec![0; (w * h) as usize];
                let drawn = probe::record(|| {
                    let mut canvas = Canvas::new(Rect::new(0, 0, w, h), &mut pixels).unwrap();
                    shell.render(&mut canvas, w, h, 1, 0);
                });
                let (names, months) = if page == Page::Lock {
                    (UI.long_weekdays(), UI.long_months())
                } else {
                    (UI.short_weekdays(), UI.short_months())
                };
                let parts = [
                    word(names, weekday),
                    &length.to_string(),
                    word(months, month),
                ];
                let at = format!("{tag} {w} {percent} {parts:?}");
                let date = drawn
                    .iter()
                    .find(|d| parts.iter().all(|part| d.text.contains(part)))
                    .unwrap_or_else(|| panic!("no date: {at}"));
                assert!(!date.text.contains(['{', '}']), "{at}");
                assert_eq!(date.lost, 0, "{at}");
                assert!(probe::overlaps(&drawn).is_empty(), "{at}");
            }
        }
    });
}
