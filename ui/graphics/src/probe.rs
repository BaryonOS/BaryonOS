//! Host tests only: what a frame draws as text, and whether it can be read.
//! The feature `text-probe` is a development dependency; no image enables it.
extern crate std;
use crate::{text::labels, Canvas, Font, Rect};
use std::{cell::RefCell, string::String, vec, vec::Vec};

/// One drawn text, measured before its own ink is on the frame.
#[derive(Clone, Debug)]
pub struct Drawn {
    pub text: String,
    pub font: Font,
    at: (i32, i32),
    /// Around the ink, not around the line.
    pub ink: Rect,
    /// Pixels of ink that are on no canvas. A frame in tiles draws a text again
    /// for each tile.
    pub lost: usize,
    /// Where those pixels are, so that a second drawing on one canvas does not hide them.
    off: Vec<(i32, i32)>,
    /// WCAG contrast with the ground, at the worst pixel of the ink, times 100.
    pub contrast: u32,
}
std::thread_local! {
    static DRAWN: RefCell<Option<Vec<Drawn>>> = const { RefCell::new(None) };
}
/// The texts that `frame` draws.
pub fn record(frame: impl FnOnce()) -> Vec<Drawn> {
    DRAWN.with(|d| *d.borrow_mut() = Some(Vec::new()));
    frame();
    DRAWN.with(|d| d.borrow_mut().take()).unwrap_or_default()
}
/// The texts of `frame` that a person cannot read in full, each with the reason.
pub fn unreadable(frame: impl FnOnce()) -> Vec<String> {
    faults(&record(frame))
}
/// Those of a frame that `record` has drawn already.
pub fn faults(drawn: &[Drawn]) -> Vec<String> {
    assert!(!drawn.is_empty(), "no text was drawn");
    let bad = drawn.iter().filter(|t| t.lost > 0 || t.contrast < 450);
    bad.map(|t| std::format!("{:?} lost {} contrast {}", t.text, t.lost, t.contrast))
        .collect()
}
/// Pairs of texts with their ink over each other.
pub fn overlaps(drawn: &[Drawn]) -> Vec<String> {
    let mut bad = Vec::new();
    for (i, a) in drawn.iter().enumerate() {
        for b in &drawn[i + 1..] {
            if a.ink.intersects(b.ink) {
                bad.push(std::format!("{:?} over {:?}", b.text, a.text));
            }
        }
    }
    bad
}
/// `draw` in every language, those of the language file included. The language holds for
/// the whole program, so a test file that calls this has no other test.
pub fn in_every_language(mut draw: impl FnMut(&'static str)) {
    let out = std::env::temp_dir().join(std::format!("probe-{}.bnlr", std::process::id()));
    let tool = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/language_resource.py"
    );
    let packed = std::process::Command::new("python3")
        .args(["-B", tool])
        .arg(&out)
        .status();
    assert!(packed.unwrap().success());
    let file = std::fs::read(&out).unwrap();
    std::fs::remove_file(&out).unwrap();
    labels::open_languages(file.leak()).unwrap();
    assert_eq!(labels::languages().count(), 24);
    for tag in labels::languages() {
        labels::set_language(Some(tag));
        assert_eq!(labels::UI.language_tag, tag);
        draw(tag);
    }
}
fn luminance(color: u32) -> f64 {
    let part = |shift: u32| {
        let c = f64::from(color >> shift & 255) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
}
pub fn contrast(a: u32, b: u32) -> u32 {
    let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
    (a.max(b) / a.min(b) * 100.0) as u32
}
pub(crate) fn text(canvas: &Canvas<'_>, x: i32, y: i32, value: &str, font: Font, color: u32) {
    // The mask below draws text too.
    let Some(mut drawn) = DRAWN.with(|d| d.borrow_mut().take()) else {
        return;
    };
    // A frame in tiles draws each text once per tile: most tiles hold none of its ink.
    let same = |d: &Drawn| d.at == (x, y) && d.font == font && d.text == value;
    let known = drawn.iter().position(same);
    if known.is_some_and(|i| !canvas.rect.intersects(drawn[i].ink)) {
        DRAWN.with(|d| *d.borrow_mut() = Some(drawn));
        return;
    }
    let edge = font.height();
    let area = Rect::new(
        x - edge as i32,
        y - edge as i32,
        font.measure(value) + 2 * edge,
        3 * edge,
    );
    let mut mask = vec![0; (area.width * area.height) as usize];
    if let Ok(mut c) = Canvas::new(area, &mut mask) {
        // Only the lowest byte is read.
        c.text(x, y, value, font, 255);
    }
    let (mut left, mut top, mut right, mut bottom) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    let (mut off, mut worst) = (Vec::new(), u32::MAX);
    for (i, _) in mask.iter().enumerate().filter(|(_, m)| **m & 255 > 127) {
        let px = area.x + (i as u32 % area.width) as i32;
        let py = area.y + (i as u32 / area.width) as i32;
        (left, top) = (left.min(px), top.min(py));
        (right, bottom) = (right.max(px + 1), bottom.max(py + 1));
        match canvas.at(px, py) {
            Some(ground) => worst = worst.min(contrast(color, ground)),
            None => off.push((px, py)),
        }
    }
    if left < right {
        let ink = Rect::new(left, top, (right - left) as u32, (bottom - top) as u32);
        if let Some(d) = known.map(|i| &mut drawn[i]) {
            d.off.retain(|&(px, py)| canvas.at(px, py).is_none());
            d.lost = d.off.len();
            d.contrast = d.contrast.min(worst);
        } else {
            drawn.push(Drawn {
                text: value.into(),
                at: (x, y),
                font,
                ink,
                lost: off.len(),
                off,
                contrast: worst,
            });
        }
    }
    DRAWN.with(|d| *d.borrow_mut() = Some(drawn));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Size, Weight};

    #[test]
    fn a_cut_text_stays_cut_when_it_is_drawn_again_and_whole_in_tiles() {
        let font = Font::new(Size::Body, Weight::Regular, false);
        let mut pixels = vec![0; 64 * 32];
        let mut draw = |tiles: &[i32]| {
            let drawn = record(|| {
                for &x in tiles {
                    let area = Rect::new(x, 0, 32, 32);
                    let mut canvas = Canvas::new(area, &mut pixels[..32 * 32]).unwrap();
                    canvas.text(20, 4, "MMM", font, 255);
                }
            });
            assert_eq!(drawn.len(), 1);
            drawn[0].lost
        };
        let cut = draw(&[0]);
        assert!(cut > 0);
        assert_eq!(draw(&[0, 0, 0]), cut);
        assert_eq!(draw(&[0, 32]), 0);
    }
}
