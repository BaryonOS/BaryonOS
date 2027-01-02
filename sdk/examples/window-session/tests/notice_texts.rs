//! The texts of the notice line in every language, with those of the language file.
//! One test, because the choice of a language holds for the whole program.
use nieuw_os_graphics::text::labels::{languages, open_languages, set_language, UI};
use nieuw_os_graphics::{Font, Size, Weight};
use nieuw_os_window_session::shell::NOTICE;
use std::process::Command;

#[test]
fn notice_texts_fit_their_line_in_every_language() {
    let out = std::env::temp_dir().join(format!("notices-{}.bnlr", std::process::id()));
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
    let small = Font::new(Size::Small, Weight::Regular, false);
    let body = Font::new(Size::Body, Weight::Regular, false);
    let mut seen = 0;
    for tag in languages() {
        set_language(Some(tag));
        assert_eq!(UI.language_tag(), tag);
        seen += 1;
        // Two sentences on the session page, which wraps them.
        for why in [UI.app_stop_timeout(), UI.storage_busy()] {
            assert!(
                why.len() + 1 + UI.storage_unconfirmed().len() <= NOTICE,
                "{tag}"
            );
        }
        for text in [
            UI.sign_in_paused(),
            UI.sign_in_ready(),
            UI.sign_in_failed(),
            UI.sign_in_no_chip(),
            UI.sign_in_chip_removed(),
            UI.sign_in_chip_locked(),
            &format!("{}65535", UI.sign_in_chip_wait()),
            UI.sign_in_start_changed(),
            UI.sign_in_damaged(),
            UI.sign_in_newer(),
            UI.settings_newer(),
            UI.drive_silent(),
            UI.no_random(),
            UI.setup_after_restart(),
            UI.setup_restart_first(),
            UI.password_length(),
            UI.storage_unconfirmed(),
            UI.recovery_making(),
            UI.recovery_no_u(),
            UI.accounts_unread(),
            UI.little_memory(),
            UI.reset_typo(),
            UI.reset_wrong(),
            UI.reset_failed(),
            UI.reset_unknown(),
            UI.keyboard_not_ascii(),
            UI.doc_waits(),
            UI.keyboard_cleared(),
            &format!(
                "{}8{}",
                UI.recovery_wrong_prefix(),
                UI.recovery_wrong_suffix()
            ),
        ] {
            let width = small.measure(text);
            assert!(text.len() <= NOTICE && width <= 544 - 56, "{tag}");
        }
        // The desktop to try and a trial installation: the bar at double text size, where the network state starts at
        // 254, and the line below the sign-in page.
        let bar = Font::new(Size::Body, Weight::Semibold, true);
        for text in [UI.try_nothing_kept_short(), UI.trial_notice_short()] {
            assert!(bar.measure(text) <= 254 - 24 - 6, "{tag}");
        }
        assert!(small.measure(UI.try_nothing_kept()) <= 348, "{tag}");
        for text in [
            UI.recovery_key_why(),
            UI.recovery_key_once(),
            UI.recovery_copy_why(),
            UI.reset_key_why(),
            UI.older_chip(),
        ] {
            assert!(body.measure(text) <= 568 - 56, "{tag}");
        }
    }
    assert_eq!(seen, 24);
}
