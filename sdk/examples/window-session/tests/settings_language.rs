//! Language selection is process-wide. Exercise the actual Settings search in isolation.
use nieuw_os_graphics::text::labels::{open_languages, set_language, UI};
use nieuw_os_window_session::settings::{Settings, CATEGORIES};

#[test]
fn search_tracks_the_active_language_and_preserves_builtin_names() {
    let file = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("settings.bnlr");
    assert!(std::process::Command::new("python3")
        .arg("-B")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../tools/language_resource.py"
        ))
        .arg(&file)
        .status()
        .unwrap()
        .success());
    open_languages(std::fs::read(&file).unwrap().leak()).unwrap();
    std::fs::remove_file(file).unwrap();
    let settings = Settings::new();
    assert!(set_language(Some("fr")));
    assert_eq!(UI.language_tag, "fr");
    assert_eq!(settings.first_match("affichage"), Some(3));
    assert_eq!(settings.first_match("pointeur"), Some(8));
    assert_eq!(settings.first_match("sombre"), Some(8));
    assert_eq!(settings.first_match("propos"), Some(CATEGORIES));
    assert_eq!(settings.first_match("display"), Some(3));
    assert_eq!(settings.first_match("beeldscherm"), Some(3));
    assert!(set_language(Some("en")));
    assert_eq!(settings.first_match("affichage"), None);
}
