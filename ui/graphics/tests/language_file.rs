//! The languages of the real language file, as `tools/language_resource.py` packs it.
//! One test, because the choice of a language holds for the whole program.
// A program with only the emergency set has other built-in letters; see src/emergency.rs.
#![cfg(not(feature = "compact-atlas"))]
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
