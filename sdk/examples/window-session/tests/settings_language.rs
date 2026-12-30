//! Language selection is process-wide. Exercise the actual Settings search in isolation.
use nieuw_os_graphics::text::labels::{open_languages, set_language, UI};
use nieuw_os_window_session::settings::{Settings, CATEGORIES};
use nieuw_os_window_session::shell::{Command, Page, Shell};
use ui_core::{KeyAction, KeyboardEvent, PhysicalKey};

fn press(shell: &mut Shell, key: PhysicalKey) -> Command {
    let event = |action| KeyboardEvent {
        key,
        action,
        modifiers: Default::default(),
    };
    let command = shell.key(event(KeyAction::Press), 800, 500, 1).command;
    shell.key(event(KeyAction::Release), 800, 500, 1);
    command
}

fn search(keys: &[PhysicalKey], query: &str, label: &str, launch: Command) {
    let mut shell = Shell::new(false);
    let before = *shell.settings();
    assert_eq!(press(&mut shell, PhysicalKey::F3), Command::None);
    for &key in keys {
        assert_eq!(press(&mut shell, key), Command::None);
        assert_eq!(shell.page(), Page::Search);
        assert_eq!(*shell.settings(), before);
    }
    assert_eq!(shell.query(), query);
    let first = shell.controls(800, 500, 1)[1].unwrap();
    assert_eq!(first.label, label);
    assert!(first.bounds.width > 0 && first.bounds.height > 0);
    assert_eq!(press(&mut shell, PhysicalKey::Enter), launch);
    assert_eq!(
        shell.page(),
        if launch == Command::None {
            Page::Settings
        } else {
            Page::Desktop
        }
    );
}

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
    use PhysicalKey::*;
    let english = || {
        search(
            &[S, E, T, T, I, N, G, S],
            "settings",
            UI.settings(),
            Command::None,
        )
    };
    if UI.language_tag() != "en" {
        assert!(set_language(Some("en")));
    }
    english();
    assert!(set_language(Some("fr")));
    assert_eq!(UI.language_tag(), "fr");
    search(
        &[P, A, R, A, M, E, T, R, E, S],
        "parametres",
        UI.settings(),
        Command::None,
    );
    search(
        &[F, I, C, H, I, E, R, S],
        "fichiers",
        UI.files(),
        Command::Activate(0),
    );
    search(
        &[C, A, L, C, U, L, A, T, R, I, C, E],
        "calculatrice",
        UI.calculator(),
        Command::Activate(1),
    );
    // Reopening the same page from global Search must not toggle the compact list.
    let mut shell = Shell::new(false);
    for key in [
        F3, T, E, X, T, Space, S, I, Z, E, Enter, Enter, Enter, Enter, Escape,
    ] {
        assert_eq!(press(&mut shell, key), Command::None);
    }
    assert_eq!(shell.text_percent(), 200);
    set_language(Some("fr"));
    assert_eq!(UI.language_tag(), "fr");
    for key in [
        F3, R, E, D, U, I, R, E, Enter, Escape, F3, A, C, C, E, S, S, I, B, I, L, I, T, E, Enter,
    ] {
        assert_eq!(press(&mut shell, key), Command::None);
    }
    assert_eq!(shell.page(), Page::Settings, "query={}", shell.query());
    assert_eq!(shell.settings().category(), 8);
    assert!(shell
        .controls(800, 500, 1)
        .iter()
        .flatten()
        .any(|c| c.label == UI.reduce_on() && c.bounds.width > 0));
    assert_eq!(settings.first_match("accessibilite"), Some(8));
    assert_eq!(settings.first_match("reduire"), Some(8));
    assert_eq!(settings.first_match("affichage"), Some(3));
    assert_eq!(settings.first_match("pointeur"), Some(8));
    assert_eq!(settings.first_match("sombre"), Some(8));
    assert_eq!(settings.first_match("propos"), Some(CATEGORIES));
    assert_eq!(settings.first_match("display"), Some(3));
    assert_eq!(settings.first_match("beeldscherm"), Some(3));
    assert!(set_language(Some("de")));
    assert_eq!(settings.first_match("textgrosse"), Some(3));
    assert!(set_language(Some("pl")));
    assert_eq!(settings.first_match("jezyk"), Some(7));
    assert!(set_language(Some("en")));
    english();
    assert_eq!(settings.first_match("accessibilite"), None);
    assert_eq!(settings.first_match("reduire"), None);
    assert_eq!(settings.first_match("affichage"), None);
}
