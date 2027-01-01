//! Text follows the letter set that was chosen last. The choice holds for the whole
//! program, so this file has one test.
// A program with only the emergency set has other built-in letters; see src/emergency.rs.
#![cfg(not(feature = "compact-atlas"))]
use nieuw_os_graphics::{
    language::Resource,
    letters::Fault,
    text::{draw_built_in, draw_letters},
    Canvas, Font, Rect, Size, Weight,
};

const SETS: [(&str, &[u8]); 3] = [
    ("latin", include_bytes!("../assets/letters-latin.bnls")),
    ("greek", include_bytes!("../assets/letters-greek.bnls")),
    (
        "cyrillic",
        include_bytes!("../assets/letters-cyrillic.bnls"),
    ),
];

/// A resource as tools/language_resource.py writes it.
fn resource(sets: &[(&str, &[u8])]) -> &'static [u8] {
    let mut start = 16 + 20 * sets.len();
    let mut table = Vec::from(*b"BNLR\x01\0");
    table.extend((sets.len() as u16).to_le_bytes());
    let length = start + sets.iter().map(|(_, set)| set.len()).sum::<usize>();
    table.extend((length as u32).to_le_bytes());
    table.extend([0; 4]);
    for (name, set) in sets {
        let mut field = [0; 12];
        field[..name.len()].copy_from_slice(name.as_bytes());
        table.extend(field);
        table.extend((start as u32).to_le_bytes());
        table.extend((set.len() as u32).to_le_bytes());
        start += set.len();
    }
    let sum = table.iter().fold(0x811c_9dc5_u32, |sum, byte| {
        (sum ^ u32::from(*byte)).wrapping_mul(0x0100_0193)
    });
    table[12..16].copy_from_slice(&sum.to_le_bytes());
    for (_, set) in sets {
        table.extend(*set);
    }
    table.leak()
}

fn picture(text: &str, font: Font) -> (u32, u32, Vec<u32>) {
    let (width, height) = (font.measure(text), font.height());
    let mut pixels = vec![0; (width * height) as usize];
    let mut canvas = Canvas::new(Rect::new(0, 0, width, height), &mut pixels).unwrap();
    assert_eq!(canvas.text(0, 0, text, font, 0x00ff_ffff), width);
    (width, height, pixels)
}

#[test]
fn text_follows_the_chosen_letter_set() {
    let fonts = [
        Font::new(Size::Small, Weight::Regular, false),
        Font::new(Size::Body, Weight::Regular, false),
        Font::new(Size::Body, Weight::Semibold, true),
        Font::new(Size::Title, Weight::Semibold, false),
        Font::display(true),
        Font::clock(200),
        Font::name(28),
    ];
    let built_in = |text| fonts.map(|font| picture(text, font));
    let latin = "Bewaar 09:41 \u{e9}";
    let before = built_in(latin);

    let file = Resource::parse(resource(&SETS)).unwrap();
    for (name, own, other) in [
        ("latin", "Żółć", "Ж"),
        ("greek", "Άνοιγμα", "Ж"),
        ("cyrillic", "Запис", "Ω"),
    ] {
        draw_letters(&file, name).unwrap();
        for font in fonts {
            let fallback = picture("\u{fffd}", font);
            for letter in own.chars() {
                assert_ne!(
                    picture(&letter.to_string(), font),
                    fallback,
                    "{name} {letter}"
                );
            }
            assert_eq!(picture(other, font), fallback, "{name} {other}");
        }
        // The sets hold the records of the Inter atlas.
        assert_eq!(
            built_in(latin) == before,
            cfg!(feature = "inter-atlas"),
            "{name}"
        );
    }

    // A fault leaves the letters in use. A set that was checked before is not read again.
    let mut damaged = SETS[1].1.to_vec();
    damaged[5000] ^= 1;
    let damaged: &[u8] = damaged.leak();
    draw_letters(&file, "cyrillic").unwrap();
    let shown = built_in("Запис");
    let broken = Resource::parse(resource(&[("other", damaged), ("greek", damaged)])).unwrap();
    assert_eq!(draw_letters(&broken, "other"), Err(Fault::Checksum));
    assert_eq!(draw_letters(&broken, "none"), Err(Fault::Missing));
    assert!(built_in("Запис") == shown);
    draw_letters(&file, "greek").unwrap();
    let greek = built_in("Άνοιγμα");
    draw_letters(&file, "cyrillic").unwrap();
    assert_eq!(draw_letters(&broken, "greek"), Ok(()));
    assert!(built_in("Άνοιγμα") == greek);

    draw_built_in();
    assert!(built_in(latin) == before);
}
