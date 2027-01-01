//! Host tests only: what a frame draws as text, and whether it can be read.
//! The feature `text-probe` is a development dependency; no image enables it.
extern crate std;
use crate::{text::labels, Canvas, Font, Rect};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    string::String,
    sync::{
        atomic::{AtomicU32, Ordering::Relaxed},
        Arc, Mutex, PoisonError,
    },
    vec,
    vec::Vec,
};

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
    /// Ink coordinates and whether a tile in this frame has covered each pixel.
    pixels: Vec<(i32, i32, bool)>,
    /// WCAG contrast with the ground, at the worst pixel of the ink, times 100.
    pub contrast: u32,
}
/// A decorated background, drawn once per process. It depends on the size and the theme only, and
/// drawing it again for every language took two thirds of the longest screen tests.
pub(crate) struct Backdrop(Arc<[AtomicU32]>);
type Backdrops = BTreeMap<(u32, u32, bool), Arc<[AtomicU32]>>;
static BACKDROPS: Mutex<Backdrops> = Mutex::new(BTreeMap::new());
/// No colour: the drawing functions leave the top byte zero.
const NOT_DRAWN: u32 = u32::MAX;
impl Backdrop {
    /// A size above 4K is not kept, so a test with an extreme size takes no memory.
    pub(crate) fn of(width: u32, height: u32, light: bool) -> Self {
        let pixels = u64::from(width) * u64::from(height);
        if pixels > 3840 * 2160 {
            return Self(Arc::new([]));
        }
        let mut all = BACKDROPS.lock().unwrap_or_else(PoisonError::into_inner);
        let kept = all
            .entry((width, height, light))
            .or_insert_with(|| (0..pixels).map(|_| AtomicU32::new(NOT_DRAWN)).collect());
        Self(kept.clone())
    }
    pub(crate) fn pixel(&self, at: usize, draw: impl FnOnce() -> u32) -> u32 {
        let Some(kept) = self.0.get(at) else {
            return draw();
        };
        match kept.load(Relaxed) {
            NOT_DRAWN => {
                let color = draw();
                kept.store(color, Relaxed);
                color
            }
            color => color,
        }
    }

    /// A miss leaves a prefix painted. The caller repaints the whole opaque frame.
    pub(crate) fn copy_full(&self, pixels: &mut [u32]) -> bool {
        if self.0.len() != pixels.len() {
            return false;
        }
        for (dst, src) in pixels.iter_mut().zip(self.0.iter()) {
            let color = src.load(Relaxed);
            if color == NOT_DRAWN {
                return false;
            }
            *dst = crate::blend(color, *dst, 255);
        }
        true
    }
}
std::thread_local! {
    static DRAWN: RefCell<Option<Vec<Drawn>>> = const { RefCell::new(None) };
}
std::thread_local! {
    static READS: RefCell<Option<Vec<usize>>> = const { RefCell::new(None) };
}
pub(crate) fn letter_read(what: usize) {
    READS.with(|reads| {
        if let Some(reads) = &mut *reads.borrow_mut() {
            reads.push(what);
        }
    });
}
/// Every look in a letter set, which other processes can see, while `run` runs in this thread.
pub fn letter_reads(run: impl FnOnce()) -> Vec<usize> {
    READS.with(|reads| *reads.borrow_mut() = Some(Vec::new()));
    run();
    READS
        .with(|reads| reads.borrow_mut().take())
        .unwrap_or_default()
}
/// Tests of a program with the emergency set draw from `latin`, as the program does with a
/// language file. This takes that away for the whole process, as without the file.
#[cfg(feature = "compact-atlas")]
pub fn without_letters() {
    WITHOUT.store(true, Relaxed);
}
#[cfg(feature = "compact-atlas")]
static WITHOUT: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
#[cfg(feature = "compact-atlas")]
pub(crate) fn latin() -> Option<&'static crate::letters::LetterSet<'static>> {
    static LATIN: std::sync::OnceLock<crate::letters::LetterSet<'static>> =
        std::sync::OnceLock::new();
    (!WITHOUT.load(Relaxed)).then(|| {
        LATIN.get_or_init(|| {
            let file = include_bytes!("../assets/letters-latin.bnls");
            crate::letters::LetterSet::parse(file).unwrap()
        })
    })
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
        assert_eq!(labels::UI.language_tag(), tag);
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
    if let Some(d) = drawn.iter_mut().find(|d| same(d)) {
        d.observe(canvas, color);
    } else if let Some(mut d) = rasterize(x, y, value, font) {
        d.observe(canvas, color);
        drawn.push(d);
    }
    DRAWN.with(|d| *d.borrow_mut() = Some(drawn));
}

impl Drawn {
    fn observe(&mut self, canvas: &Canvas<'_>, color: u32) {
        // The foreground is fixed for this draw. Repeated backgrounds give the same contrast.
        let mut previous = None;
        // Rasterization stores ink in row order. Only rows in this tile can gain coverage.
        let Some((_, top, _, bottom)) = canvas.clipped(self.ink) else {
            return;
        };
        let first = self.pixels.partition_point(|&(_, y, _)| y < top);
        let end = self.pixels.partition_point(|&(_, y, _)| y < bottom);
        for (px, py, covered) in &mut self.pixels[first..end] {
            if let Some(ground) = canvas.at(*px, *py) {
                if !*covered {
                    *covered = true;
                    self.lost -= 1;
                }
                if previous != Some(ground) {
                    self.contrast = self.contrast.min(contrast(color, ground));
                    previous = Some(ground);
                }
            }
        }
    }
}

// Letter sets change only between frames. The ink for the same text, font and
// origin is fixed within record(), even when the tiles and colours differ.
fn rasterize(x: i32, y: i32, value: &str, font: Font) -> Option<Drawn> {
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
    let mut pixels = Vec::new();
    for (i, _) in mask.iter().enumerate().filter(|(_, m)| **m & 255 > 127) {
        let px = area.x + (i as u32 % area.width) as i32;
        let py = area.y + (i as u32 / area.width) as i32;
        (left, top) = (left.min(px), top.min(py));
        (right, bottom) = (right.max(px + 1), bottom.max(py + 1));
        pixels.push((px, py, false));
    }
    (left < right).then(|| Drawn {
        text: value.into(),
        at: (x, y),
        font,
        ink: Rect::new(left, top, (right - left) as u32, (bottom - top) as u32),
        lost: pixels.len(),
        pixels,
        contrast: u32::MAX,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Size, Weight};

    #[test]
    fn a_kept_background_pixel_is_drawn_once_for_its_size_and_theme() {
        let dark = || Backdrop::of(3, 2, false);
        assert_eq!(dark().pixel(5, || 0), 0);
        assert_eq!(dark().pixel(5, || unreachable!()), 0);
        assert_eq!(dark().pixel(4, || 7), 7);
        assert_eq!(Backdrop::of(3, 2, true).pixel(5, || 8), 8);
        assert_eq!(Backdrop::of(2, 3, false).pixel(5, || 9), 9);
        // Outside the screen, or above the largest kept size: always drawn.
        assert_eq!(dark().pixel(6, || 1), 1);
        assert_eq!(dark().pixel(6, || 2), 2);
        let large = || Backdrop::of(u32::MAX, u32::MAX, false);
        assert_eq!(large().pixel(0, || 1), 1);
        assert_eq!(large().pixel(0, || 2), 2);
    }

    #[test]
    fn a_partial_backdrop_cannot_supply_a_full_frame() {
        use crate::theme::ORBITAAL_DARK;
        let expected = [ORBITAAL_DARK.background, ORBITAAL_DARK.text];
        let kept = Backdrop(Arc::new([
            AtomicU32::new(expected[0]),
            AtomicU32::new(NOT_DRAWN),
        ]));
        let mut pixels = [u32::MAX; 2];
        assert!(!kept.copy_full(&mut pixels));
        kept.pixel(1, || expected[1]);
        assert!(!kept.copy_full(&mut pixels[..1]));
        assert!(kept.copy_full(&mut pixels));
        assert_eq!(pixels, expected);
    }

    #[cfg(feature = "text-probe")]
    #[test]
    fn warm_full_wallpapers_match_clipped_rows_at_a_shifted_origin() {
        use crate::theme::{wallpaper, ORBITAAL_DARK, ORBITAAL_LIGHT};
        let screen = Rect::new(-7, 9, 43, 29);
        for palette in [ORBITAAL_DARK, ORBITAAL_LIGHT] {
            let mut rows = [0; 43 * 29];
            for (y, row) in rows.chunks_mut(43).enumerate() {
                let area = Rect::new(screen.x, screen.y + y as i32, 43, 1);
                wallpaper(&mut Canvas::new(area, row).unwrap(), screen, palette);
            }
            let mut full = [u32::MAX; 43 * 29];
            wallpaper(
                &mut Canvas::new(screen, &mut full).unwrap(),
                screen,
                palette,
            );
            assert_eq!(full, rows);
        }
    }

    #[test]
    fn reversed_single_row_tiles_cover_every_ink_pixel_once() {
        let font = Font::new(Size::Body, Weight::Regular, false);
        let mut word = rasterize(-7, -9, "MMM", font).unwrap();
        let ink = word.ink;
        let palette = crate::theme::OrbitalTheme::Contrast.palette();
        let mut pixels = vec![palette.background; ink.width as usize];
        for y in (ink.y..ink.y + ink.height as i32).rev() {
            let row = Rect::new(ink.x, y, ink.width, 1);
            let tile = Canvas::new(row, &mut pixels).unwrap();
            word.observe(&tile, palette.text);
            word.observe(&tile, palette.text);
            assert!(word.pixels.iter().all(|&(_, py, seen)| seen == (py >= y)));
        }
        assert_eq!(word.lost, 0);
    }

    #[test]
    fn one_low_contrast_pixel_inside_an_otherwise_clear_word_counts() {
        let font = Font::new(Size::Body, Weight::Regular, false);
        let palette = crate::theme::OrbitalTheme::Contrast.palette();
        let mut word = rasterize(4, 4, "MMM", font).unwrap();
        let (x, y, _) = word.pixels[word.pixels.len() / 2];
        let mut pixels = vec![palette.background; 64 * 32];
        pixels[(y * 64 + x) as usize] = palette.text;
        let canvas = Canvas::new(Rect::new(0, 0, 64, 32), &mut pixels).unwrap();
        word.observe(&canvas, palette.text);
        assert_eq!(word.lost, 0);
        assert_eq!(word.contrast, 100);
    }

    #[test]
    fn a_redraw_checks_the_new_colours_without_counting_ink_twice() {
        let font = Font::new(Size::Body, Weight::Regular, false);
        let palette = crate::theme::OrbitalTheme::Contrast.palette();
        for ground in [palette.text, palette.background] {
            let drawn = record(|| {
                let mut pixels = vec![palette.background; 64 * 32];
                let mut canvas = Canvas::new(Rect::new(0, 0, 64, 32), &mut pixels).unwrap();
                canvas.text(4, 4, "MMM", font, palette.text);
                canvas.clear(ground);
                canvas.text(4, 4, "MMM", font, ground);
            });
            assert_eq!(drawn.len(), 1);
            assert_eq!(drawn[0].lost, 0);
            assert_eq!(drawn[0].contrast, 100);
            assert_eq!(faults(&drawn).len(), 1);
        }
    }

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
