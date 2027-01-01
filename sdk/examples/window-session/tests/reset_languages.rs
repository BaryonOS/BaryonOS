//! The proposal of "Restore defaults" in every language: no line is cut off, and the
//! keyboard brings each row whole into view.
use nieuw_os_graphics::text::labels::{languages, open_languages, UI};
use nieuw_os_settings_core::{
    Contrast, Language, Motion, PointerSize, Settings as Record, Theme, Timers,
};
use nieuw_os_settings_volume_example::{
    encode,
    proto::{self, COMMITTED},
};
use nieuw_os_window_session::shell::{Page, Shell};
use std::process::Command;
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

#[test]
fn every_row_of_the_reset_is_whole_in_every_language() {
    let out = std::env::temp_dir().join(format!("reset-{}.bnlr", std::process::id()));
    let tool = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tools/language_resource.py"
    );
    let status = Command::new("python3")
        .args(["-B", tool])
        .arg(&out)
        .status();
    assert!(status.unwrap().success());
    let file = std::fs::read(&out).unwrap();
    std::fs::remove_file(&out).unwrap();
    open_languages(file.leak()).unwrap();
    let mut seen = 0;
    for tag in languages() {
        seen += 1;
        // Every setting away from its default.
        let stored = Record::new(Theme::Light, 200, false)
            .unwrap()
            .with_contrast(Contrast::High)
            .with_motion(Motion::None)
            .with_pointer(PointerSize::ExtraLarge, true)
            .with_right_primary(true)
            .with_sticky_keys(true)
            .with_timers(Timers::DEFAULT.next_blank().next_lock())
            .with_language(Language::from_code(tag).unwrap());
        for d in [(1920, 1080, 1), (800, 500, 1), (1280, 720, 2)] {
            let press = |shell: &mut Shell, key| {
                let event = KeyboardEvent {
                    key,
                    action: KeyAction::Press,
                    modifiers: KeyboardModifiers::default(),
                };
                shell.key(event, d.0, d.1, d.2);
            };
            let go = |shell: &mut Shell, label: &str| {
                for _ in 0..64 {
                    let row = shell.controls(d.0, d.1, d.2)[shell.focus()].unwrap();
                    assert!(row.bounds.width > 0, "{tag} {d:?}: hidden {}", row.label);
                    if row.label == label {
                        let b = row.bounds;
                        let whole = b.y >= 0 && b.y as u32 + b.height <= d.1;
                        assert!(whole, "{tag} {d:?} {label}");
                        return;
                    }
                    press(shell, PhysicalKey::Tab);
                }
                panic!("{tag} {d:?}: no {label}");
            };
            let mut shell = Shell::new(false);
            shell.open(Page::Settings);
            shell.connect_settings(77, 9, 300, 0);
            let mut frame = shell.take_settings_request().unwrap();
            let op = u16::from_le_bytes([frame[6], frame[7]]) | proto::REPLY;
            frame[6..8].copy_from_slice(&op.to_le_bytes());
            frame[24..32].copy_from_slice(&COMMITTED.to_le_bytes());
            frame[32..40].copy_from_slice(&encode(stored).to_le_bytes());
            assert!(shell.settings_reply(77, 0, proto::TAG, &frame));
            assert_eq!(UI.language_tag(), tag);
            // Without room beside the page, the button with its name opens the list.
            let nav = shell.controls(d.0, d.1, d.2);
            if !(nav.iter().flatten()).any(|c| c.label == UI.accessibility() && c.bounds.width > 0)
            {
                let page = shell.settings().heading("");
                go(&mut shell, page);
                press(&mut shell, PhysicalKey::Enter);
            }
            go(&mut shell, UI.accessibility());
            press(&mut shell, PhysicalKey::Enter);
            go(&mut shell, UI.reset_settings());
            press(&mut shell, PhysicalKey::Enter);
            assert_eq!(shell.settings().heading(""), UI.reset_settings());
            for (now, usual) in [
                (UI.contrast(), UI.dark()),
                (UI.text_size_200(), UI.text_size_100()),
                (UI.reduce_stopped(), UI.reduce_on()),
                (UI.pointer_extra_large(), UI.pointer_standard()),
                (UI.keep_pointer_on(), UI.keep_pointer()),
                (UI.primary_right(), UI.primary_left()),
                (UI.sticky_keys_on(), UI.sticky_keys()),
                (UI.blank_1(), UI.blank_never()),
                (UI.lock_15(), UI.lock_5()),
            ] {
                let value = usual.rsplit_once(" · ").expect("a name and a value").1;
                let line = UI.reset_becomes().replace("{now}", now);
                go(&mut shell, &line.replace("{new}", value));
            }
            // The last line in the shared room of these texts.
            go(&mut shell, UI.reset_settings());
            // Every row but the last stays as it is.
            for (now, usual) in [
                (UI.contrast(), UI.dark()),
                (UI.text_size_200(), UI.text_size_100()),
                (UI.reduce_stopped(), UI.reduce_on()),
                (UI.pointer_extra_large(), UI.pointer_standard()),
                (UI.keep_pointer_on(), UI.keep_pointer()),
                (UI.primary_right(), UI.primary_left()),
                (UI.sticky_keys_on(), UI.sticky_keys()),
                (UI.blank_1(), UI.blank_never()),
            ] {
                let value = usual.rsplit_once(" · ").unwrap().1;
                let line = UI.reset_becomes().replace("{now}", now);
                go(&mut shell, &line.replace("{new}", value));
                press(&mut shell, PhysicalKey::Enter);
                go(&mut shell, &UI.reset_stays().replace("{now}", now));
            }
            let some = UI.reset_some().replace("{chosen}", "1");
            go(&mut shell, &some.replace("{all}", "9"));
            go(&mut shell, UI.editor_cancel());
        }
    }
    assert_eq!(seen, 24);
}
