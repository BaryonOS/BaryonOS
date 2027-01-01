//! The language, the place and the time in first use, in every language at every size.
//! Language selection is process-wide. Keep this check in its own test binary.
use nieuw_os_graphics::{
    probe,
    text::{
        labels::{languages, set_language, UI},
        Font, Size, Weight,
    },
    Canvas, Rect,
};
use nieuw_os_settings_volume_example::{encode, proto};
use nieuw_os_window_session::{
    scene::{Damage, Scene},
    shell::{Page, Shell},
};
use std::collections::BTreeSet;
use ui_core::{KeyAction, KeyboardEvent, PhysicalKey};

/// 31 December 2026, 13:30 UTC.
const NOW: i64 = 1_798_723_800;

fn press(shell: &mut Shell, key: PhysicalKey) {
    for action in [KeyAction::Press, KeyAction::Release] {
        let modifiers = Default::default();
        let event = KeyboardEvent {
            key,
            action,
            modifiers,
        };
        shell.key(event, 1280, 720, 1);
    }
}
fn controls(shell: &Shell, (w, h): (u32, u32)) -> Vec<(String, Rect)> {
    let all = shell.controls(w, h, 1).into_iter().flatten();
    all.map(|c| (c.label.to_owned(), c.bounds)).collect()
}
fn click(shell: &mut Shell, (w, h): (u32, u32), label: &str) {
    let all = controls(shell, (w, h));
    let (_, b) = all.iter().find(|c| c.0 == label).expect(label);
    let p = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
    shell.mouse(p, true, true, w, h, 1);
    shell.mouse(p, false, false, w, h, 1);
}
/// Everything on the page is whole, readable and in a place of its own.
fn check(shell: &Shell, (w, h): (u32, u32), at: &str) {
    let mut pixels = vec![0; (w * h) as usize];
    let drawn = probe::record(|| {
        let mut canvas = Canvas::new(Rect::new(0, 0, w, h), &mut pixels).unwrap();
        shell.render(&mut canvas, w, h, 1, 0);
    });
    let panel = shell.panel(w, h, 1);
    let own = |d: &&probe::Drawn| panel.intersects(d.ink);
    let drawn = drawn.iter().filter(own).cloned().collect::<Vec<_>>();
    assert_eq!(probe::faults(&drawn), Vec::<String>::new(), "{at}");
    assert_eq!(probe::overlaps(&drawn), Vec::<String>::new(), "{at}");
    // Only the panel is drawn again after a change of page.
    let edge = panel.x + panel.width as i32;
    let text = shell.detail();
    let out = |d: &&probe::Drawn| text.contains(&*d.text) && d.ink.x + d.ink.width as i32 > edge;
    let out = drawn.iter().find(out);
    assert!(out.is_none(), "{at}: {}", out.unwrap().text);
    // A button never loses the end of its text.
    let whole = |text: &str| drawn.iter().any(|d| d.text == text);
    let all = controls(shell, (w, h));
    let font = Font::new(Size::Body, Weight::Regular, false);
    for c in all.iter().flat_map(|c| c.0.chars()) {
        assert!(c == '\n' || font.supports(c), "{at}: no letter {c}");
    }
    for text in [
        UI.more_languages(),
        UI.setup_next(),
        UI.place_later(),
        UI.place_none(),
        UI.editor_back(),
        UI.editor_cancel(),
    ] {
        assert!(
            !all.iter().any(|c| c.0 == text) || whole(text),
            "{at}: {text}"
        );
    }
    let board = shell.keyboard(w, h, 1).map(|board| board.bounds().y);
    let end = board.unwrap_or(h as i32).min(panel.y + panel.height as i32);
    for (n, (label, b)) in all.iter().enumerate() {
        assert!(b.height >= 44 && b.width >= 44, "{at}: {label}");
        assert!(b.x >= panel.x && b.x + b.width as i32 <= panel.x + panel.width as i32);
        assert!(
            b.y >= panel.y && b.y + b.height as i32 <= end,
            "{at}: {label}"
        );
        assert!(
            !all[..n].iter().any(|(_, a)| a.intersects(*b)),
            "{at}: {label}"
        );
    }
}

/// The page of Settings with the place and the clock is whole.
fn rows(shell: &Shell, (w, h): (u32, u32), at: &str) {
    let mut pixels = vec![0; (w * h) as usize];
    let drawn = probe::record(|| {
        let mut canvas = Canvas::new(Rect::new(0, 0, w, h), &mut pixels).unwrap();
        shell.render(&mut canvas, w, h, 1, 0);
    });
    let panel = shell.panel(w, h, 1);
    let own = |d: &&probe::Drawn| panel.intersects(d.ink);
    let drawn = drawn.iter().filter(own).cloned().collect::<Vec<_>>();
    assert_eq!(probe::faults(&drawn), Vec::<String>::new(), "{at}");
    let row = &controls(shell, (w, h))[shell.focus()];
    assert!(row.1.height > 0, "{at}: {}", row.0);
    let font = Font::new(Size::Body, Weight::Regular, false);
    assert!(row.0.chars().all(|c| font.supports(c)), "{at}: {}", row.0);
}

#[test]
fn the_first_choices_fit_in_every_language_at_every_size() {
    let mut seen = BTreeSet::new();
    probe::in_every_language(|tag| {
        for size in [(800, 500), (1280, 720)] {
            for percent in [100, 150, 200] {
                let mut shell = Shell::new(true);
                shell.set_clock(Some(NOW));
                shell.open(Page::Desktop);
                // The text size as a person sets it: found by its name, then changed.
                use PhysicalKey::{Enter, F3, M, O, Z};
                for key in [F3, Z, O, O, M, Enter] {
                    press(&mut shell, key);
                }
                for _ in 0..4 {
                    if shell.text_percent() != percent {
                        press(&mut shell, Enter);
                    }
                }
                assert_eq!(shell.text_percent(), percent);
                set_language(Some(tag));
                let at = |page: &str| format!("{tag}-{}-{percent}-{page}", size.0);

                shell.open(Page::Language);
                let mut offered = BTreeSet::new();
                for turn in 0..24 {
                    check(&shell, size, &at(&format!("language{turn}")));
                    let all = controls(&shell, size);
                    let before = offered.len();
                    offered.extend(all.iter().map(|c| c.0.clone()));
                    let more = all.iter().any(|c| c.0 == UI.more_languages());
                    if !more || before == offered.len() {
                        break;
                    }
                    click(&mut shell, size, UI.more_languages());
                }
                for text in [
                    UI.more_languages(),
                    UI.setup_next(),
                    UI.editor_back(),
                    UI.editor_cancel(),
                ] {
                    offered.remove(text);
                }
                assert_eq!(offered.len(), languages().count(), "{}", at("languages"));
                let own = UI.language_name().to_lowercase();
                assert!(offered.iter().any(|c| c.to_lowercase() == own), "{tag}");
                seen.insert(own);

                // The proposal of the system has the focus: Enter goes on.
                shell.open(Page::Language);
                press(&mut shell, Enter);
                assert_eq!((shell.page(), UI.language_tag()), (Page::Place, tag));
                check(&shell, size, &at("place"));
                click(&mut shell, size, UI.on_screen_keyboard());
                check(&shell, size, &at("place-board"));
                press(&mut shell, PhysicalKey::Escape);
                for key in [PhysicalKey::B, PhysicalKey::R, PhysicalKey::U] {
                    press(&mut shell, key);
                }
                assert!(controls(&shell, size).len() >= 5, "{}", at("found"));
                check(&shell, size, &at("place-found"));
                for _ in 0..3 {
                    press(&mut shell, PhysicalKey::Backspace);
                }
                // Polish letters that the image itself does not have.
                for key in [PhysicalKey::W, PhysicalKey::R, PhysicalKey::O] {
                    press(&mut shell, key);
                }
                let polish =
                    |c: &(String, Rect)| c.0.starts_with("Wrocław") || c.0.starts_with("Wroclaw");
                assert!(controls(&shell, size).iter().any(polish), "{}", at("wro"));
                check(&shell, size, &at("place-wro"));
                press(&mut shell, PhysicalKey::Q);
                assert_eq!(shell.notice(), UI.place_unknown());
                check(&shell, size, &at("place-nothing"));

                click(&mut shell, size, UI.place_later());
                assert_eq!(shell.page(), Page::Check);
                check(&shell, size, &at("check-none"));
                // A computer that lost its clock.
                let focused = |shell: &Shell| controls(shell, size)[shell.focus()].0.clone();
                let place = focused(&shell);
                shell.set_clock(None);
                check(&shell, size, &at("check-no-clock"));
                assert_eq!(focused(&shell), place);
                shell.set_clock(Some(NOW));
                assert_eq!(focused(&shell), place);
                let place = controls(&shell, size)[1].0.clone();
                assert_eq!(place, UI.place_none());
                click(&mut shell, size, &place);
                for key in "brussel".bytes() {
                    press(&mut shell, letter(key));
                }
                press(&mut shell, Enter);
                press(&mut shell, Enter);
                assert_eq!(shell.page(), Page::Check);
                check(&shell, size, &at("check"));

                press(&mut shell, Enter);
                assert_eq!(shell.page(), Page::Time);
                // Thirteen hours further is tomorrow, or eleven hours back.
                for key in [
                    PhysicalKey::Digit0,
                    PhysicalKey::Digit3,
                    PhysicalKey::Digit3,
                    PhysicalKey::Digit0,
                ] {
                    press(&mut shell, key);
                }
                check(&shell, size, &at("time"));

                // The same two pages from Settings.
                shell.open(Page::Desktop);
                for key in [F3, Z, O, PhysicalKey::N, PhysicalKey::E, Enter] {
                    press(&mut shell, key);
                }
                assert_eq!(shell.page(), Page::Settings, "{}", at("search"));
                press(&mut shell, Enter);
                assert_eq!(shell.page(), Page::Place);
                check(&shell, size, &at("settings-place"));
                for key in "brussel".bytes() {
                    press(&mut shell, letter(key));
                }
                check(&shell, size, &at("settings-found"));
                press(&mut shell, Enter);
                press(&mut shell, Enter);
                assert_eq!(shell.page(), Page::Settings);
                // The choice of a place brings back the language of the settings: English.
                set_language(Some(tag));
                press(&mut shell, Enter);
                press(&mut shell, PhysicalKey::Escape);
                rows(&shell, size, &at("settings"));
                press(&mut shell, PhysicalKey::Down);
                let row = &controls(&shell, size)[shell.focus()];
                assert_eq!(row.0, UI.set_clock());
                rows(&shell, size, &at("settings-clock"));
                press(&mut shell, Enter);
                assert_eq!(shell.page(), Page::Time);
                check(&shell, size, &at("settings-time"));
                // The letters of Chișinău come from the language file, as on the page itself.
                press(&mut shell, PhysicalKey::Escape);
                press(&mut shell, PhysicalKey::Up);
                press(&mut shell, Enter);
                use PhysicalKey::{C, H, I, N, S};
                for key in [C, H, I, S, I, N, Enter, Enter] {
                    press(&mut shell, key);
                }
                assert_eq!(shell.page(), Page::Settings);
                // The choice of a place brings back the language of the settings: English.
                set_language(Some(tag));
                press(&mut shell, Enter);
                press(&mut shell, PhysicalKey::Escape);
                rows(&shell, size, &at("settings-letters"));
                let row = &controls(&shell, size)[shell.focus()].0;
                assert!(tag != "en" || row.ends_with("Chișinău"), "{row}");
            }
        }
    });
    assert_eq!(seen.len(), 24);
    // The answer to an earlier request comes while the page is open: its letters stay.
    set_language(Some("en"));
    let mut shell = Shell::new(true);
    shell.set_clock(Some(NOW));
    shell.connect_settings(77, 1, 100, 0);
    shell.open(Page::Desktop);
    use PhysicalKey::{Enter, E, F3, N, O, R, W, Z};
    for key in [F3, Z, O, N, E, Enter, Enter, W, R, O] {
        press(&mut shell, key);
    }
    assert_eq!(shell.page(), Page::Place);
    let mut frame = shell.take_settings_request().expect("the first read");
    let op = u16::from_le_bytes([frame[6], frame[7]]) | proto::REPLY;
    frame[6..8].copy_from_slice(&op.to_le_bytes());
    frame[24..32].copy_from_slice(&proto::DEFAULTED.to_le_bytes());
    frame[32..40].copy_from_slice(&encode(proto::defaults()).to_le_bytes());
    assert!(shell.settings_reply(77, 0, proto::TAG, &frame));
    let all = controls(&shell, (1280, 720));
    assert!(all.iter().any(|c| c.0.starts_with("Wrocław")));
    check(&shell, (1280, 720), "answered");
    // That record says that the keyboard is French: è is a key there, and Q is the key of A.
    let mut shell = Shell::new(true);
    shell.connect_settings(77, 1, 100, 0);
    let mut frame = shell.take_settings_request().expect("the first read");
    frame[6..8].copy_from_slice(&op.to_le_bytes());
    frame[24..32].copy_from_slice(&proto::COMMITTED.to_le_bytes());
    frame[32..40].copy_from_slice(&encode(proto::defaults()).to_le_bytes());
    frame[42] = 5;
    assert!(shell.settings_reply(77, 0, proto::TAG, &frame));
    shell.open(Page::Place);
    for key in [PhysicalKey::G, E, N, PhysicalKey::Digit7, PhysicalKey::V] {
        press(&mut shell, key);
    }
    let all = controls(&shell, (1280, 720));
    assert!(all.iter().any(|c| c.0.starts_with("Gen")), "{all:?}");
    // The clock at the top follows a choice, and follows again when it is taken back.
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    for page in [Page::Check, Page::Users] {
        scene.shell.open(page);
        let mut damage = Damage::new(1280, 720).unwrap();
        let panel = scene.shell_bounds();
        scene.mark_shell_damage((true, scene.shell.hidden, panel), &mut damage);
        let mut tiles = std::iter::from_fn(|| damage.next_tile());
        assert!(tiles.any(|tile| tile.contains(1170, 20)), "{page:?}");
    }
}
fn letter(byte: u8) -> PhysicalKey {
    use PhysicalKey::{B, E, L, R, S, U};
    match byte {
        b'b' => B,
        b'r' => R,
        b'u' => U,
        b's' => S,
        b'e' => E,
        _ => L,
    }
}
