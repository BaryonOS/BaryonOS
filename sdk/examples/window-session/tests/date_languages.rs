//! The date in the order of every language, on the lock screen and beside the clock.
//! Language selection is process-wide. Keep this check in its own test binary.
use nieuw_os_graphics::{
    probe,
    text::labels::{set_language, UI},
    Canvas, Rect,
};
use nieuw_os_window_session::shell::{Page, Shell};
use ui_core::{KeyAction, KeyboardEvent, PhysicalKey};

/// 20:00 on Friday 1 January 2027, a wide time in a year without a leap day.
const EVENING: i64 = 1_798_833_600;

fn word(list: &str, index: usize) -> &str {
    list.split(' ').nth(index).unwrap()
}

#[test]
fn every_date_is_whole_in_every_language() {
    probe::in_every_language(|tag| {
        for (w, h, percent, page) in [
            (800, 500, 200, Page::Lock),
            (1280, 720, 100, Page::Lock),
            (1024, 640, 100, Page::Desktop),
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
            // Every date of the year beside the clock, and the last of each month on the lock screen.
            let lengths = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
            let dates = lengths
                .iter()
                .enumerate()
                .flat_map(|(month, &length)| (1..=length).map(move |day| (month, day, length)));
            for (index, (month, day, length)) in dates.enumerate() {
                if page == Page::Lock && day != length {
                    continue;
                }
                shell.set_clock(Some(EVENING + index as i64 * 86_400));
                let weekday = (4 + index) % 7;
                let top = if page == Page::Lock { 0 } else { h - 60 };
                let mut pixels = vec![0; (w * (h - top)) as usize];
                let drawn = probe::record(|| {
                    let area = Rect::new(0, top as i32, w, h - top);
                    let mut canvas = Canvas::new(area, &mut pixels).unwrap();
                    shell.render(&mut canvas, w, h, 1, 0);
                });
                let (order, names, months) = if page == Page::Lock {
                    (UI.date_long(), UI.long_weekdays(), UI.long_months())
                } else {
                    (UI.date_short(), UI.short_weekdays(), UI.short_months())
                };
                let text = order
                    .replace("{weekday}", word(names, weekday))
                    .replace("{day}", &day.to_string())
                    .replace("{month}", word(months, month));
                let at = format!("{tag} {w} {percent} {text}");
                let date = drawn
                    .iter()
                    .find(|d| d.text == text)
                    .unwrap_or_else(|| panic!("no date: {at}"));
                assert_eq!(date.lost, 0, "{at}");
                assert!(probe::overlaps(&drawn).is_empty(), "{at}");
            }
        }
    });
}
