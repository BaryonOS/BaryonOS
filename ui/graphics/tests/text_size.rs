//! Text sizes between the letter records, at both display scales. Host pixels only.
#![cfg(all(feature = "inter-atlas", feature = "text-scale"))]
use nieuw_os_graphics::{Canvas, Font, Rect, Size, Weight};

const PAPER: u32 = 0xff_ffff;
const ROLES: [(Size, Weight); 4] = [
    (Size::Small, Weight::Regular),
    (Size::Body, Weight::Regular),
    (Size::Body, Weight::Semibold),
    (Size::Title, Weight::Semibold),
];

/// The letters of the language file, which a program with only the emergency set draws with.
#[cfg(feature = "compact-atlas")]
fn letters() {
    use nieuw_os_graphics::{language::Resource, text::draw_letters};
    static READY: std::sync::Once = std::sync::Once::new();
    READY.call_once(|| {
        let set = include_bytes!("../assets/letters-latin.bnls");
        let mut file = Vec::from(*b"BNLR\x01\0\x01\0");
        file.extend((36 + set.len() as u32).to_le_bytes());
        file.extend([0; 4]);
        file.extend(*b"latin\0\0\0\0\0\0\0\x24\0\0\0");
        file.extend((set.len() as u32).to_le_bytes());
        let sum = file.iter().fold(0x811c_9dc5_u32, |sum, byte| {
            (sum ^ u32::from(*byte)).wrapping_mul(0x0100_0193)
        });
        file[12..16].copy_from_slice(&sum.to_le_bytes());
        file.extend(set);
        draw_letters(&Resource::parse(file.leak()).unwrap(), "latin").unwrap();
    });
}
#[cfg(not(feature = "compact-atlas"))]
fn letters() {}

fn draw(font: Font, text: &str) -> (Rect, Vec<u32>) {
    // Room for a whole line around the text.
    let edge = font.height();
    let area = Rect::new(0, 0, font.measure(text) + 2 * edge, 3 * edge);
    let mut pixels = vec![PAPER; (area.width * area.height) as usize];
    let mut canvas = Canvas::new(area, &mut pixels).unwrap();
    let width = canvas.text(edge as i32, edge as i32, text, font, 0);
    assert_eq!(width, font.measure(text));
    (area, pixels)
}

#[test]
fn every_step_is_larger_and_100_and_200_use_their_own_letters() {
    letters();
    for (size, weight) in ROLES {
        for double in [false, true] {
            let own = Font::new(size, weight, double);
            assert_eq!(own.percent(100), own);
            let steps = [100, 125, 150, 200].map(|percent| own.percent(percent));
            for (pair, percent) in steps.windows(2).zip([125, 150, 200]) {
                assert!(pair[0].em() < pair[1].em());
                assert!(pair[0].height() < pair[1].height());
                assert!(pair[0].measure("Notes 12:30") < pair[1].measure("Notes 12:30"));
                assert_eq!(pair[1].em(), (own.em() * percent + 50) / 100);
            }
            // Out of range is the nearest step, never nothing.
            assert_eq!(own.percent(0), own);
            assert_eq!(own.percent(u16::MAX), own.percent(200));
        }
        let double = Font::new(size, weight, true);
        assert_eq!(Font::new(size, weight, false).percent(200), double);
    }
}

#[test]
fn the_ink_of_a_line_stays_inside_the_line() {
    letters();
    let text = "ÀÉÑŐŮ gjpqy |@€ 0123 Žluťoučký";
    for (size, weight) in ROLES {
        for double in [false, true] {
            for percent in [125, 150, 200] {
                let font = Font::new(size, weight, double).percent(percent);
                let (area, pixels) = draw(font, text);
                let edge = font.height();
                let ink = |x: u32, y: u32| pixels[(y * area.width + x) as usize] != PAPER;
                let mut rows = (0..area.height).filter(|&y| (0..area.width).any(|x| ink(x, y)));
                let (top, bottom) = (rows.next().unwrap(), rows.next_back().unwrap());
                assert!(
                    top >= edge && bottom < 2 * edge,
                    "{size:?} {percent} at double {double}: {top}..{bottom} in {edge}"
                );
                let mut columns = (0..area.width).filter(|&x| (0..area.height).any(|y| ink(x, y)));
                let (left, right) = (columns.next().unwrap(), columns.next_back().unwrap());
                assert!(left + 2 >= edge && right <= edge + font.measure(text) + 1);
            }
        }
    }
}

#[test]
fn tiles_draw_what_one_canvas_draws() {
    letters();
    let font = Font::new(Size::Body, Weight::Regular, false).percent(150);
    let (area, whole) = draw(font, "Welcome, gjpqy");
    let edge = font.height() as i32;
    for y in (0..area.height as i32).step_by(8) {
        for x in (0..area.width as i32).step_by(32) {
            let mut tile = [PAPER; 256];
            let mut canvas = Canvas::new(Rect::new(x, y, 32, 8), &mut tile).unwrap();
            canvas.text(edge, edge, "Welcome, gjpqy", font, 0);
            for (at, &pixel) in tile.iter().enumerate() {
                let (px, py) = (x as u32 + at as u32 % 32, y as u32 + at as u32 / 32);
                if px < area.width && py < area.height {
                    assert_eq!(pixel, whole[(py * area.width + px) as usize]);
                }
            }
        }
    }
}

#[test]
fn scaled_body_preserves_left_bearings() {
    letters();
    let regular = Font::new(Size::Body, Weight::Regular, true).percent(125);
    for letter in ["j", "ï"] {
        let (area, pixels) = draw(regular, letter);
        assert!(
            pixels
                .chunks_exact(area.width as usize)
                .any(|row| row[..regular.height() as usize].iter().any(|&p| p != PAPER)),
            "{letter} lost its left bearing"
        );
    }
}

#[test]
fn enlarged_semibold_body_spaces_keep_the_corrected_advance() {
    letters();
    let body = Font::new(Size::Body, Weight::Semibold, true);
    for percent in [125, 150, 200] {
        let scaled = body.percent(percent);
        let expected = (body.advance_64(' ') * scaled.em() + body.em() / 2) / body.em();
        assert_eq!(scaled.advance_64(' '), expected);
    }
}

#[test]
fn single_weight_roles_keep_their_face_at_every_step() {
    letters();
    for size in [Size::Title, Size::Small] {
        for double in [false, true] {
            for percent in nieuw_os_graphics::scale::TEXT_STEPS {
                let sample = |weight| {
                    draw(
                        Font::new(size, weight, double).percent(percent),
                        "Monday 26 December",
                    )
                };
                assert!(
                    sample(Weight::Regular) == sample(Weight::Semibold),
                    "{size:?} {double} {percent}"
                );
            }
        }
    }
}
