//! The languages of the real language file, as `tools/language_resource.py` packs it.
//! One test, because the choice of a language holds for the whole program.
// With the emergency set only English is available before the file opens.
#![cfg(any(not(feature = "compact-atlas"), feature = "dutch-from-file"))]
use nieuw_os_graphics::text::labels::{
    dutch, languages, next_language, open_languages, set_language, ENGLISH, LANGUAGES, UI,
};
use nieuw_os_graphics::{Font, Size, Weight};
use std::process::Command;

/// The place of the content of a part, by its name in the table.
fn part(file: &[u8], name: &str) -> usize {
    let count = usize::from(file[6]);
    let entry = file[16..].chunks(20).take(count);
    let mut found =
        entry.filter(|entry| entry[..12].split(|b| *b == 0).next() == Some(name.as_bytes()));
    u32::from_le_bytes(found.next().unwrap()[12..16].try_into().unwrap()) as usize
}

#[test]
fn every_language_of_the_file_can_be_chosen_and_a_damaged_one_falls_back() {
    let out = std::env::temp_dir().join(format!("languages-{}.bnlr", std::process::id()));
    let tool = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/language_resource.py"
    );
    let status = Command::new("python3")
        .args(["-B", tool])
        .arg(&out)
        .status()
        .unwrap();
    assert!(status.success());
    let mut file = std::fs::read(&out).unwrap();
    std::fs::remove_file(&out).unwrap();
    // A second process can open a different file without resetting the global language.
    #[cfg(feature = "dutch-from-file")]
    if std::env::var_os("TEST_BROKEN_DUTCH").is_some() {
        let at = part(&file, "nl") + 100;
        file[at] ^= 1;
        open_languages(file.leak()).unwrap();
        assert_eq!(dutch().language_tag(), "en");
        assert!(!set_language(Some("nl")));
        let next = next_language();
        assert_eq!(next, languages().nth(2).unwrap());
        assert_eq!(UI.language_tag(), "en");
        assert!(set_language(Some(next)));
        assert_eq!(UI.language_tag(), next);
        return;
    } else {
        assert!(Command::new(std::env::current_exe().unwrap())
            .env("TEST_BROKEN_DUTCH", "1")
            .status()
            .unwrap()
            .success());
    }
    // Damage the words of one language and the letters of another.
    for at in [part(&file, "da") + 100, part(&file, "cyrillic") + 100] {
        file[at] ^= 1;
    }

    let own = UI.language_tag();
    let font = Font::new(Size::Body, Weight::Regular, false);
    assert!(!set_language(Some("el")));
    assert!(open_languages(file[1..].to_vec().leak()).is_err());
    assert_eq!(languages().count(), LANGUAGES.len());
    open_languages(file.leak()).unwrap();
    let all: Vec<_> = languages().collect();
    assert_eq!((all.len(), &all[..2]), (24, &["en", "nl"][..]));
    // Search reads Dutch in every language, also when the file has it.
    assert_eq!((dutch().language_tag(), UI.language_tag()), ("nl", own));

    // Twice, because the second time the language is already checked.
    for tag in all.iter().chain(&all) {
        set_language(Some(tag));
        if ["da", "bg"].contains(tag) {
            assert_eq!(UI.language_tag(), own, "{tag}");
        } else {
            assert_eq!(UI.language_tag(), *tag);
            assert_eq!(
                UI.editor_save() == ENGLISH.editor_save(),
                *tag == "en",
                "{tag}"
            );
        }
        // Letters without an omega draw the sign for an unknown character.
        let unknown = font.measure("Ω") == font.measure("\u{e000}");
        assert_eq!(unknown, *tag != "el", "{tag}");
        assert!(!set_language(Some(UI.language_tag())), "nothing changes");
    }
    set_language(Some("en"));
    assert_eq!(next_language(), "nl");
    // Walking the control must pass both damaged parts without switching fonts early.
    for &tag in all
        .iter()
        .skip(1)
        .filter(|&&tag| !["da", "bg"].contains(&tag))
    {
        let before = (UI.language_tag(), font.measure("Ω"));
        assert_eq!(next_language(), tag);
        assert_eq!((UI.language_tag(), font.measure("Ω")), before);
        assert!(set_language(Some(tag)));
    }
    assert_eq!(next_language(), "en");
    set_language(Some("sl"));
    assert_eq!(
        next_language(),
        all[all.iter().position(|t| *t == "sl").unwrap() + 1]
    );
    set_language(all.last().copied());
    assert_eq!(next_language(), "en");
    set_language(None);
    assert_eq!(UI.language_tag(), own);
}
