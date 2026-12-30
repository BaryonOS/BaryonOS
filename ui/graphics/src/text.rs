//! Fixed UI atlas. Glyph fallback never changes stored document bytes.
//! Built in: Open Sans 1.10, or with feature `inter-atlas` Inter 4.001 at the type-1.0
//! role sizes (13r 15r 15sb 22sb 48r, and 26r 30r 30sb 44sb at 200 %).
//! `draw_letters` replaces it by a letter set, which holds the same Inter records.
use crate::{
    atlas,
    language::Resource,
    letters::{Fault, LetterSet},
    Canvas, Rect,
};
use core::sync::atomic::{AtomicU8, Ordering};
use fill_once::FillOnce;

#[path = "labels.rs"]
pub mod labels;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Size {
    Small,
    Body,
    Title,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Weight {
    Regular,
    Semibold,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Font {
    size: Size,
    weight: Weight,
    double: bool,
    magnify: bool,
    scaled_em: u16,
    // The Inter display record (48r) has no Size/Weight/double combination.
    display: bool,
    // Zero retains the original clock metrics.
    #[cfg(any(test, feature = "text-scale"))]
    line_height: u16,
}
impl Font {
    pub const fn new(size: Size, weight: Weight, double: bool) -> Self {
        Self {
            size,
            weight,
            double,
            magnify: false,
            scaled_em: 0,
            #[cfg(any(test, feature = "text-scale"))]
            line_height: 0,
            display: false,
        }
    }
    /// The same font at a text size of 100 to 200 percent. 200 percent has letters of its
    /// own at display scale 1; the steps between are drawn from the next larger letters.
    #[cfg(any(test, feature = "text-scale"))]
    pub fn percent(self, percent: u16) -> Self {
        let percent = u32::from(percent.clamp(100, 200));
        if percent == 100 || self.scaled_em != 0 || self.display {
            return self;
        }
        if percent == 200 && !self.double {
            return Self {
                double: true,
                ..self
            };
        }
        // Resolve the intended metrics once, before choosing a larger source atlas.
        let face = Face::of(self);
        Self {
            double: true,
            // Only regular roles may use the large regular display record.
            // Keep the body semibold record for its corrected word spacing.
            display: self.double
                && matches!(
                    (self.size, self.weight),
                    (Size::Small, _) | (Size::Body, Weight::Regular)
                ),
            scaled_em: ((u32::from(face.em) * percent + 50) / 100) as u16,
            line_height: (u32::from(face.height) * percent).div_ceil(100) as u16,
            ..self
        }
    }
    /// Fixed display face for clocks: the 64-pixel Open Sans record (48 px
    /// Inter regular with `inter-atlas`) at 100%, bounded 2x coverage expansion
    /// at 200%. No runtime font parser or asset. This is not an optically
    /// rerasterized font or general text shaping.
    pub const fn display(double: bool) -> Self {
        Self {
            size: Size::Title,
            weight: Weight::Semibold,
            double: true,
            magnify: double,
            scaled_em: 0,
            #[cfg(any(test, feature = "text-scale"))]
            line_height: 0,
            display: true,
        }
    }
    /// Physical em for the lock clock. Use the linked display face, including
    /// its existing tabular digits, with 1.06 line height and -0.028em tracking.
    /// Compact displays use 64px at 1x. The full size at 2x is 384px.
    pub fn clock(pixels: u32) -> Self {
        Self {
            scaled_em: pixels.clamp(64, 384) as u16,
            ..Self::display(false)
        }
    }
    /// The display face for the name of a person, in physical pixels.
    pub fn name(pixels: u32) -> Self {
        Self {
            scaled_em: pixels.clamp(28, 96) as u16,
            ..Self::display(false)
        }
    }
    const fn factor(self) -> u32 {
        if self.magnify {
            2
        } else {
            1
        }
    }
    #[cfg(not(feature = "inter-atlas"))]
    fn built_in(self) -> usize {
        match (self.size, self.weight, self.double) {
            (Size::Small, _, false) => 0,
            (Size::Small, _, true) => 2,
            (Size::Body, Weight::Regular, false) => 1,
            (Size::Body, Weight::Regular, true) => 3,
            (Size::Body, Weight::Semibold, false) => 4,
            (Size::Body, Weight::Semibold, true) => 5,
            // Titles have one deliberate semibold design weight at both scales.
            (Size::Title, _, false) => 5,
            (Size::Title, _, true) => 6,
        }
    }
    #[cfg(feature = "inter-atlas")]
    fn built_in(self) -> usize {
        self.inter()
    }
    /// Inter records: 13r 15r 15sb 22sb 48r 26r 30r 30sb 44sb.
    fn inter(self) -> usize {
        if self.display {
            return 4;
        }
        match (self.size, self.weight, self.double) {
            (Size::Small, _, false) => 0,
            (Size::Small, _, true) => 5,
            (Size::Body, Weight::Regular, false) => 1,
            (Size::Body, Weight::Regular, true) => 6,
            (Size::Body, Weight::Semibold, false) => 2,
            (Size::Body, Weight::Semibold, true) => 7,
            // Titles keep one semibold design weight at both scales.
            (Size::Title, _, false) => 3,
            (Size::Title, _, true) => 8,
        }
    }
    fn scaled_line(self) -> Option<u32> {
        #[cfg(any(test, feature = "text-scale"))]
        if self.line_height != 0 {
            return Some(self.line_height.into());
        }
        None
    }
    pub fn height(self) -> u32 {
        if let Some(height) = self.scaled_line() {
            return height;
        }
        if self.scaled_em != 0 {
            return (u32::from(self.scaled_em) * 106 + 50) / 100;
        }
        u32::from(Face::of(self).height) * self.factor()
    }
    pub fn em(self) -> u32 {
        if self.scaled_em != 0 {
            return self.scaled_em.into();
        }
        u32::from(Face::of(self).em) * self.factor()
    }
    fn glyph_advance(self, face: &Face, glyph: crate::Glyph) -> u32 {
        let advance = u32::from(glyph.advance);
        let em = u32::from(self.scaled_em);
        if em == 0 {
            return advance * self.factor();
        }
        let base = u32::from(face.em);
        let tracking = if self.scaled_line().is_some() {
            0
        } else {
            (em * 64 * 28 + 500) / 1000
        };
        ((advance * em + base / 2) / base).saturating_sub(tracking)
    }
    /// Whether this character draws from the active set without the replacement glyph.
    pub fn supports(self, character: char) -> bool {
        character != '\u{fffd}'
            && match Face::of(self).set {
                Some(set) => set.has(character),
                None => index(character) != atlas::GLYPH_COUNT - 1,
            }
    }
    /// Exact 26.6-pixel advance used by `Canvas::text`, including fallback.
    /// Consumers must accumulate before rounding; summing rounded character
    /// widths would make selection and caret drift from rendered text.
    pub fn advance_64(self, character: char) -> u32 {
        let face = Face::of(self);
        self.glyph_advance(&face, face.glyph(character))
    }
    /// Immutable glyph advance in 26.6 fixed-point pixels. Summing these and
    /// flooring a prefix matches the exact placement used by the atlas drawer.
    pub fn advance(self, character: char) -> u32 {
        self.advance_64(character)
    }
    pub fn measure(self, value: &str) -> u32 {
        let face = Face::of(self);
        let advance = value.chars().fold(0u64, |n, ch| {
            n.saturating_add(u64::from(self.glyph_advance(&face, face.glyph(ch))))
        });
        u32::try_from(advance.div_ceil(64)).unwrap_or(u32::MAX)
    }
}
fn index(ch: char) -> usize {
    // Both built-in atlases start with the printable ASCII range in order.
    if (' '..='~').contains(&ch) {
        return ch as usize - ' ' as usize;
    }
    atlas::CHARS
        .binary_search(&(ch as u32))
        .unwrap_or(atlas::GLYPH_COUNT - 1)
}
/// The letter sets that have been used, and which one draws now: 0 is the built-in atlas.
static SETS: [FillOnce<LetterSet<'static>>; 4] = [const { FillOnce::new() }; 4];
static ACTIVE: AtomicU8 = AtomicU8::new(0);

/// Draw text from the letter set `name` from now on. The set is checked at its first use;
/// on a fault the letters in use stay. A later resource with a set of the same name does not
/// replace it.
///
/// Call this from one thread and between two frames: a set has its own text sizes and widths,
/// so everything must be laid out and drawn again.
pub fn draw_letters(resource: &Resource<'static>, name: &str) -> Result<(), Fault> {
    let used = |place: &FillOnce<LetterSet>| place.get().is_some_and(|set| set.name() == name);
    let at = match SETS.iter().position(used) {
        Some(at) => at,
        None => {
            let set = resource.letters(name)?;
            // There are fewer sets than places, so a full table means a wrong file.
            SETS.iter()
                .position(|place| place.set(set))
                .ok_or(Fault::Missing)?
        }
    };
    ACTIVE.store(at as u8 + 1, Ordering::Release);
    Ok(())
}
/// Draw text from the built-in atlas again.
pub fn draw_built_in() {
    ACTIVE.store(0, Ordering::Release);
}

// Each built-in glyph starts with one bit per row. A set bit reuses the
// preceding encoded row within the same glyph. External letter sets stay raw.
#[cfg(feature = "compact-atlas")]
const ROW_BYTES: usize = 197_929;
#[cfg(feature = "compact-atlas")]
static PACKED: ([u8; ROW_BYTES], [u32; atlas::GLYPHS.len()]) = {
    let mut bytes = [0; ROW_BYTES];
    let mut offsets = [0; atlas::GLYPHS.len()];
    let mut out = 0;
    let mut i = 0;
    while i < offsets.len() {
        let g = atlas::GLYPHS[i];
        let mask = out;
        offsets[i] = mask as u32;
        out += (g.height as usize).div_ceil(8);
        let mut start = g.offset as usize;
        let mut previous = start;
        let mut y = 0;
        while y < g.height as usize {
            let mut end = start;
            let mut width = 0;
            let mut same = y != 0;
            while width < g.width {
                let run = atlas::DATA[end];
                width += (run >> 4) + 1;
                same = same && run == atlas::DATA[previous + (end - start)];
                end += 1;
            }
            assert!(width == g.width);
            if same && end - start == start - previous {
                bytes[mask + y / 8] |= 1 << (y % 8);
            } else {
                let mut j = start;
                while j < end {
                    bytes[out] = atlas::DATA[j];
                    j += 1;
                    out += 1;
                }
            }
            previous = start;
            start = end;
            y += 1;
        }
        i += 1;
    }
    assert!(out == bytes.len());
    (bytes, offsets)
};

// Only the built-in Inter metrics have these bounds. Keep external records full-width.
#[cfg(feature = "compact-atlas")]
fn built_in_glyph(index: usize) -> crate::Glyph {
    // Store the four-byte span and three remaining metric bytes without padding.
    #[derive(Clone, Copy)]
    #[repr(C, packed)]
    struct Metric {
        span: u32,
        top: i8,
        advance: u16,
    }
    static METRICS: [Metric; atlas::GLYPHS.len()] = {
        let mut table = [Metric {
            span: 0,
            top: 0,
            advance: 0,
        }; atlas::GLYPHS.len()];
        let mut i = 0;
        while i < table.len() {
            let g = atlas::GLYPHS[i];
            assert!(g.offset < 1 << 18 && g.width < 64 && g.height < 64);
            assert!(g.left >= -3 && g.left <= 0 && g.top == g.top as i8 as i16);
            table[i] = Metric {
                span: PACKED.1[i]
                    | ((g.width as u32) << 18)
                    | ((g.height as u32) << 24)
                    | ((-g.left as u32) << 30),
                top: g.top as i8,
                advance: g.advance,
            };
            i += 1;
        }
        table
    };
    let Metric { span, top, advance } = METRICS[index];
    crate::Glyph {
        offset: span & 0x3_ffff,
        left: -((span >> 30) as i16),
        top: top.into(),
        width: ((span >> 18) & 63) as u8,
        height: ((span >> 24) & 63) as u8,
        advance,
    }
}

/// One record of the letters in use.
struct Face {
    set: Option<&'static LetterSet<'static>>,
    record: usize,
    em: u16,
    height: u16,
}
impl Face {
    fn of(font: Font) -> Self {
        let active = usize::from(ACTIVE.load(Ordering::Acquire));
        let set = active.checked_sub(1).and_then(|at| SETS.get(at)?.get());
        let (record, em, height) = match set {
            Some(set) => {
                let (em, height) = set.size(font.inter());
                (font.inter(), em, height)
            }
            None => {
                let face = atlas::FONTS[font.built_in()];
                (face.first.into(), face.size.into(), face.height.into())
            }
        };
        Self {
            set,
            record,
            em,
            height,
        }
    }
    fn glyph(&self, character: char) -> crate::Glyph {
        match self.set {
            Some(set) => set.draws(self.record, character),
            #[cfg(feature = "compact-atlas")]
            None => built_in_glyph(self.record + index(character)),
            #[cfg(not(feature = "compact-atlas"))]
            None => atlas::GLYPHS[self.record + index(character)],
        }
    }
    fn encoded(&self, glyph: crate::Glyph) -> Rows {
        let start = glyph.offset as usize;
        #[cfg(feature = "compact-atlas")]
        if self.set.is_none() {
            static DATA: [u8; ROW_BYTES] = PACKED.0;
            let (mask, rest) = DATA[start..].split_at(usize::from(glyph.height).div_ceil(8));
            let mut bits = [0; 8];
            bits[..mask.len()].copy_from_slice(mask);
            return Rows {
                repeats: u64::from_le_bytes(bits),
                ..Rows::raw(rest)
            };
        }
        #[cfg(feature = "compact-atlas")]
        let data = self.set.map_or(&[][..], LetterSet::rows);
        #[cfg(not(feature = "compact-atlas"))]
        let data = self.set.map_or(atlas::DATA, LetterSet::rows);
        Rows::raw(data.get(start..).unwrap_or(&[]))
    }
}

#[derive(Clone, Copy)]
struct Rows {
    rest: &'static [u8],
    #[cfg(feature = "compact-atlas")]
    repeats: u64,
    #[cfg(feature = "compact-atlas")]
    previous: &'static [u8],
}

impl Rows {
    fn raw(rest: &'static [u8]) -> Self {
        Self {
            rest,
            #[cfg(feature = "compact-atlas")]
            previous: &[],
            #[cfg(feature = "compact-atlas")]
            repeats: 0,
        }
    }

    fn next(&mut self, width: u8) -> &'static [u8] {
        #[cfg(feature = "compact-atlas")]
        {
            if self.repeats & 1 == 0 {
                self.previous = next_row(&mut self.rest, width);
            }
            self.repeats >>= 1;
            self.previous
        }
        #[cfg(not(feature = "compact-atlas"))]
        next_row(&mut self.rest, width)
    }
}
/// Splits the next row off the data of a glyph. A row ends where its runs fill
/// the glyph width, so the atlas stores no row offsets.
fn next_row(rest: &mut &'static [u8], width: u8) -> &'static [u8] {
    let (mut column, mut runs) = (0, 0);
    while column < usize::from(width) {
        let Some(run) = rest.get(runs) else { break };
        column += usize::from(run >> 4) + 1;
        runs += 1;
    }
    let (row, tail) = rest.split_at_checked(runs).unwrap_or((&[], &[]));
    *rest = tail;
    row
}

// Two adjacent rows, each padded by one transparent sample at both edges.
// The atlas bounds test below checks the 96-pixel maximum for both faces.
type ClockRow = [u8; 98];
fn clock_row(mut rest: Rows, glyph: crate::Glyph, row: usize, out: &mut ClockRow) {
    out.fill(0);
    let width = usize::from(glyph.width);
    // Smooth quantized source edges before enlarging their coverage. The
    // separable [1,2,1] filter sums at most 16 * 15, fitting in one byte.
    for r in 0..usize::from(glyph.height).min(row + 1) {
        let encoded = rest.next(glyph.width);
        let weight = match row - r {
            0 | 2 => 1,
            1 => 2,
            _ => continue,
        };
        let mut at = 1;
        for &byte in encoded {
            let end = at + usize::from(byte >> 4) + 1;
            if end > width + 1 {
                break;
            }
            if byte & 15 != 0 {
                for sample in &mut out[at..end] {
                    *sample += (byte & 15) * weight;
                }
            }
            at = end;
        }
    }
    let mut previous = 0;
    for x in 0..=width + 1 {
        let center = out[x];
        let sum = previous + 2 * center + out.get(x + 1).copied().unwrap_or(0);
        out[x] = ((u16::from(sum) * 17 + 8) / 16) as u8;
        previous = center;
    }
}

fn scaled_glyph(
    canvas: &mut Canvas<'_>,
    x: i64,
    y: i32,
    face: &Face,
    glyph: crate::Glyph,
    font: Font,
    color: u32,
) {
    if glyph.width == 0 || glyph.height == 0 || glyph.width > 96 {
        return;
    }
    let base = i64::from(face.em);
    let em = i64::from(font.scaled_em);
    // Distribute tracking across both side bearings so the final digit
    // does not lose its antialiased edge at the measured right boundary.
    let gx = x + (i64::from(glyph.left) * em + base / 2).div_euclid(base)
        - if font.scaled_line().is_some() {
            0
        } else {
            (14 * em + 500) / 1000
        };
    let gy = i64::from(y)
        + ((2 * i64::from(glyph.top) - i64::from(face.height)) * em
            + i64::from(font.height()) * base
            + base)
            .div_euclid(2 * base);
    // Clip the footprint, including half a source pixel of filter support,
    // before decoding any rows. Absolute origins stay wide until clipped.
    let clip = canvas.bounds();
    let span = |origin: i64, count: u8, low: i32, len: u32| {
        let start = origin - (em + base) / (2 * base);
        let end = origin + ((2 * i64::from(count) + 1) * em + base - 1) / (2 * base);
        (
            start.max(i64::from(low)),
            end.min(i64::from(low) + i64::from(len)),
        )
    };
    let (left, right) = span(gx, glyph.width, clip.x, clip.width);
    // At 1x the fallback face has less than one pixel of side bearing.
    // Keep its filter fringe inside the clock cell, including on partial tiles.
    let (left, right) = if font.scaled_line().is_some() {
        // Text may extend beyond its advance on either side of the pen.
        (left, right)
    } else {
        let end = x + i64::from(font.glyph_advance(face, glyph).div_ceil(64));
        (left.max(x), right.min(end))
    };
    let (top, bottom) = span(gy, glyph.height, clip.y, clip.height);
    if left >= right || top >= bottom {
        return;
    }

    let encoded = face.encoded(glyph);
    // Pixel centres in 16.16 source coordinates. An enlarged face advances
    // by at most one source row, so the two row buffers are reused in turn; a
    // reduced one can skip a row and then decodes both.
    let step = (base << 16) / em;
    // At a straight edge the filter halves the slope. Restore most of it
    // while leaving a narrow blend on curved and diagonal strokes.
    let gain = (em * 384 / base).max(256) as i32;
    let sample = |d: i64| ((d * step + step / 2 + 32768).max(0)) as usize;
    let first = sample(left - gx);
    let mut rows = [[0; 98]; 2];
    let mut previous = None;
    for py in top..bottom {
        let fy = sample(py - gy);
        let sy = fy >> 16;
        if previous != Some(sy) {
            if previous.is_none_or(|row| row + 1 != sy) {
                clock_row(encoded, glyph, sy, &mut rows[sy & 1]);
            }
            clock_row(encoded, glyph, sy + 1, &mut rows[(sy + 1) & 1]);
            previous = Some(sy);
        }
        let (a, b) = (&rows[sy & 1], &rows[(sy + 1) & 1]);
        let dy = ((fy >> 8) & 255) as i32;
        let offset =
            ((py - i64::from(clip.y)) * i64::from(clip.width) + left - i64::from(clip.x)) as usize;
        let mut fx = first;
        for pixel in &mut canvas.pixels[offset..offset + (right - left) as usize] {
            let sx = (fx >> 16).min(96);
            let dx = ((fx >> 8) & 255) as i32;
            fx += step as usize;
            let (tl, tr, bl, br) = (a[sx], a[sx + 1], b[sx], b[sx + 1]);
            if tl | tr | bl | br == 0 {
                continue;
            }
            if tl & tr & bl & br == 255 {
                *pixel = crate::theme::rgb(color);
                continue;
            }
            // Bilinear edge coverage, steepened by the scale to keep the
            // antialias transition near a destination pixel at high zoom.
            let lerp = |v: u8, w: u8| i32::from(v) * (256 - dx) + i32::from(w) * dx;
            let alpha = (lerp(tl, tr) * (256 - dy) + lerp(bl, br) * dy) >> 8;
            let coverage = (((alpha - 255 * 128) * gain) >> 16) + 128;
            if coverage >= 255 {
                *pixel = crate::theme::rgb(color);
            } else if coverage > 0 {
                *pixel = crate::blend(color, *pixel, coverage as u8);
            }
        }
    }
}

pub(crate) fn draw(
    canvas: &mut Canvas<'_>,
    x: i32,
    y: i32,
    value: &str,
    font: Font,
    color: u32,
) -> u32 {
    let face = Face::of(font);
    let factor = font.factor();
    let scaled = font.scaled_em != 0;
    let mut advance = 0u64;
    for ch in value.chars() {
        let glyph = face.glyph(ch);
        if scaled {
            scaled_glyph(
                canvas,
                i64::from(x) + (advance / 64) as i64,
                y,
                &face,
                glyph,
                font,
                color,
            );
            advance = advance.saturating_add(u64::from(font.glyph_advance(&face, glyph)));
            continue;
        }
        let gx = i64::from(x)
            + i64::try_from(advance.saturating_mul(u64::from(factor)) / 64).unwrap_or(i64::MAX / 2)
            + i64::from(glyph.left) * i64::from(factor);
        let gy = i64::from(y) + i64::from(glyph.top) * i64::from(factor);
        if let (Ok(gx), Ok(gy)) = (i32::try_from(gx), i32::try_from(gy)) {
            let r = Rect::new(
                gx,
                gy,
                u32::from(glyph.width) * factor,
                u32::from(glyph.height) * factor,
            );
            if r.intersects(canvas.bounds()) {
                let mut rest = face.encoded(glyph);
                for row in 0..i32::from(glyph.height) {
                    let encoded = rest.next(glyph.width);
                    let py = gy.saturating_add(row * factor as i32);
                    if i64::from(py) + i64::from(factor) <= i64::from(canvas.bounds().y)
                        || i64::from(py)
                            >= i64::from(canvas.bounds().y) + i64::from(canvas.bounds().height)
                    {
                        continue;
                    }
                    let mut column = 0usize;
                    for byte in encoded {
                        let count = usize::from(byte >> 4) + 1;
                        let coverage = (byte & 15) * 17;
                        if column + count > usize::from(glyph.width) {
                            break;
                        }
                        if coverage != 0 {
                            for dx in 0..count {
                                for sy in 0..factor {
                                    for sx in 0..factor {
                                        canvas.blend_pixel(
                                            gx.saturating_add(
                                                ((column + dx) as u32 * factor + sx) as i32,
                                            ),
                                            py.saturating_add(sy as i32),
                                            color,
                                            coverage,
                                        );
                                    }
                                }
                            }
                        }
                        column += count;
                    }
                }
            }
        }
        advance = advance.saturating_add(u64::from(glyph.advance));
    }
    u32::try_from(advance.saturating_mul(u64::from(factor)).div_ceil(64)).unwrap_or(u32::MAX)
}
#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    #[cfg(feature = "compact-atlas")]
    #[test]
    fn every_inter_metric_matches_the_generated_atlas() {
        let fields = |g: crate::Glyph| (g.offset, g.left, g.top, g.width, g.height, g.advance);
        let face = Face {
            set: None,
            record: 0,
            em: 0,
            height: 0,
        };
        let mut decoded = 0;
        let mut packed = 0;
        for (i, glyph) in atlas::GLYPHS.iter().enumerate() {
            let mut actual = built_in_glyph(i);
            assert_eq!(actual.offset as usize, packed);
            let mut rows = face.encoded(actual);
            actual.offset = decoded as u32;
            assert_eq!(fields(actual), fields(*glyph), "glyph {i}");
            let mut original = &atlas::DATA[decoded..];
            for y in 0..glyph.height {
                let row = rows.next(actual.width);
                assert_eq!(
                    row,
                    next_row(&mut original, glyph.width),
                    "glyph {i} row {y}"
                );
                decoded += row.len();
            }
            packed = PACKED.0.len() - rows.rest.len();
        }
        assert_eq!(decoded, atlas::DATA.len());
        assert_eq!(packed, PACKED.0.len());
        assert!(packed < decoded);
    }

    #[test]
    fn built_in_indices_match_the_atlas_and_fallback() {
        for (i, &code) in atlas::CHARS.iter().enumerate() {
            assert_eq!(index(char::from_u32(code).unwrap()), i);
        }
        for ch in ['\0', '\x1f', '\x7f', '🪐'] {
            assert_eq!(index(ch), index('\u{fffd}'));
        }
    }

    #[test]
    fn clock_metrics_follow_the_physical_em_and_horizon_tracking() {
        assert_eq!(Font::clock(0), Font::clock(64));
        assert_eq!(Font::clock(u32::MAX), Font::clock(384));
        for (em, height) in [(64, 68), (72, 76), (144, 153), (191, 202), (384, 407)] {
            let f = Font::clock(em);
            assert_eq!((f.em(), f.height()), (em, height));
            let face = Font::display(false);
            let text = "09:41";
            let units = text.chars().map(|ch| face.advance_64(ch)).sum::<u32>();
            let expected = (units * em / face.em() - 5 * em * 64 * 28 / 1000).div_ceil(64);
            assert!(f.measure(text).abs_diff(expected) <= 1);
            assert_eq!(f.measure(""), 0);
            assert_eq!(f.advance_64('8'), f.advance('8'));
            assert_eq!(f.measure("漢"), f.measure("\u{fffd}"));
        }
    }

    #[test]
    fn clock_filters_edges_and_matches_every_clipped_tile() {
        const BG: u32 = crate::theme::ORBITAAL_DARK.background;
        const FG: u32 = crate::theme::ORBITAAL_DARK.text;
        for (em, text) in [
            (64, "09:41"),
            (72, "15:27"),
            (145, "08:43"),
            (384, "09:56"),
            (384, "漢"),
        ] {
            let f = Font::clock(em);
            let (w, h) = (f.measure(text), f.height());
            let mut full = std::vec![BG; (w*h) as usize];
            let mut c = Canvas::new(Rect::new(0, 0, w, h), &mut full).unwrap();
            assert_eq!(c.text(0, 0, text, f, FG), w);
            assert!(full.contains(&FG));
            assert!(full.iter().any(|&p| p != BG && p != FG));
            if text.is_ascii() {
                let ink = full
                    .chunks_exact(w as usize)
                    .filter(|row| row.iter().any(|&p| p != BG))
                    .count() as u32;
                assert!((em * 68 / 100..=em * 79 / 100).contains(&ink), "{em} {ink}");
            }
            for y in (0..h).step_by(31) {
                for x in (0..w).step_by(37) {
                    let (tw, th) = (37.min(w - x), 31.min(h - y));
                    let mut tile = [BG; 37 * 31 + 2];
                    let end = (tw * th) as usize + 1;
                    let mut c = Canvas::new(
                        Rect::new(x as i32 - 17, y as i32 - 23, tw, th),
                        &mut tile[1..end],
                    )
                    .unwrap();
                    assert_eq!(c.text(-17, -23, text, f, FG), w);
                    for row in 0..th {
                        let at = ((y + row) * w + x) as usize;
                        let t = (1 + row * tw) as usize;
                        assert_eq!(&tile[t..t + tw as usize], &full[at..at + tw as usize]);
                    }
                    assert_eq!((tile[0], tile[end]), (BG, BG));
                }
            }
        }
    }

    #[test]
    fn clock_rounds_smoothly_and_clips_extreme_origins() {
        let f = Font::clock(384);
        let mut pixels = std::vec![0; (f.measure("8")*f.height()) as usize];
        let mut c = Canvas::new(Rect::new(0, 0, f.measure("8"), f.height()), &mut pixels).unwrap();
        let white = crate::theme::rgb(crate::tokens::contrast::HORIZON_INK);
        c.text(0, 0, "8", f, white);
        // The source only has 16 coverage values. Enlarged blocks would
        // have no intermediate coverage along the curved outlines.
        assert!(pixels.iter().any(|p| (p & 255) % 17 != 0));
        let mut tile = [0u32; 256];
        let mut c = Canvas::new(Rect::new(0, 0, 16, 16), &mut tile).unwrap();
        for n in [i32::MIN, i32::MAX] {
            assert_eq!(c.text(n, n, "09:41", f, white), f.measure("09:41"));
        }
        assert_eq!(tile, [0; 256]);
    }
    #[test]
    fn a_name_smaller_than_its_face_has_no_gaps_in_its_letters() {
        const BG: u32 = crate::theme::ORBITAAL_DARK.background;
        const FG: u32 = crate::theme::ORBITAAL_DARK.text;
        for em in 28..=96 {
            let font = Font::name(em);
            let (w, h) = (font.measure("o"), font.height());
            let mut pixels = std::vec![BG; (w * h) as usize];
            let mut canvas = Canvas::new(Rect::new(0, 0, w, h), &mut pixels).unwrap();
            canvas.text(0, 0, "o", font, FG);
            // The middle of an "o" crosses its top and its bottom, nothing else.
            let ink = |y: u32| pixels[(y * w + w / 2) as usize] & 255 > 128;
            let strokes = (1..h).filter(|&y| ink(y) && !ink(y - 1)).count();
            assert_eq!(strokes, 2, "{em} px");
            assert!(pixels.iter().filter(|&&p| p != BG).count() < (w * h / 2) as usize);
        }
    }

    #[test]
    fn clock_digit_ink_fits_its_measured_box() {
        let ink = crate::theme::rgb(crate::tokens::contrast::HORIZON_INK);
        for em in [64, 72, 144, 192, 384] {
            let f = Font::clock(em);
            for digit in ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"] {
                let (w, h) = (f.measure(digit), f.height());
                let mut pixels = std::vec![0; ((w+2)*(h+2)) as usize];
                let mut c = Canvas::new(Rect::new(-1, -1, w + 2, h + 2), &mut pixels).unwrap();
                c.text(0, 0, digit, f, ink);
                for (i, row) in pixels.chunks_exact((w + 2) as usize).enumerate() {
                    if i == 0 || i == h as usize + 1 {
                        assert!(row.iter().all(|&p| p == 0));
                    }
                    assert_eq!((row[0], row[w as usize + 1]), (0, 0), "{digit} at {em}");
                }
            }
        }
    }
    /// The pixels of a glyph, decoded here without the row reader.
    fn coverage(glyph: crate::Glyph) -> std::vec::Vec<u8> {
        let size = usize::from(glyph.width) * usize::from(glyph.height);
        atlas::DATA[glyph.offset as usize..]
            .iter()
            .flat_map(|&run| std::iter::repeat_n(run & 15, usize::from(run >> 4) + 1))
            .take(size)
            .collect()
    }
    #[test]
    fn every_glyph_row_is_drawn_in_its_place() {
        const FG: u32 = crate::theme::ORBITAAL_DARK.text;
        for font in [
            Font::new(Size::Body, Weight::Regular, false),
            Font::display(true),
        ] {
            let factor = font.factor();
            for ch in "Ag:.".chars() {
                let glyph =
                    atlas::GLYPHS[usize::from(atlas::FONTS[font.built_in()].first) + index(ch)];
                let expected = coverage(glyph);
                let (w, h) = (240, 240);
                let mut pixels = std::vec![0; (w * h) as usize];
                let mut c = Canvas::new(Rect::new(0, 0, w, h), &mut pixels).unwrap();
                c.text(20, 20, ch.encode_utf8(&mut [0; 4]), font, FG);
                let left = (20 + i32::from(glyph.left) * factor as i32) as u32;
                let top = (20 + i32::from(glyph.top) * factor as i32) as u32;
                for (at, &pixel) in pixels.iter().enumerate() {
                    let (x, y) = (at as u32 % w, at as u32 / w);
                    let (gx, gy) = (x.wrapping_sub(left) / factor, y.wrapping_sub(top) / factor);
                    let inside = x >= left
                        && gx < glyph.width.into()
                        && y >= top
                        && gy < glyph.height.into();
                    let level = if inside {
                        expected[(gy * u32::from(glyph.width) + gx) as usize]
                    } else {
                        0
                    };
                    assert_eq!(pixel == 0, level == 0, "{ch} at {x},{y}");
                }
            }
        }
    }
    #[test]
    fn a_clock_row_weighs_three_glyph_rows() {
        let glyph =
            atlas::GLYPHS[usize::from(atlas::FONTS[Font::clock(64).built_in()].first) + index('4')];
        let (width, expected) = (usize::from(glyph.width), coverage(glyph));
        let at = |row: isize, column: isize| {
            let inside = (0..isize::from(glyph.height)).contains(&row)
                && (0..width as isize).contains(&column);
            if inside {
                u32::from(expected[row as usize * width + column as usize])
            } else {
                0
            }
        };
        let mut out = [0; 98];
        for row in 0..usize::from(glyph.height) + 2 {
            clock_row(
                Rows::raw(&atlas::DATA[glyph.offset as usize..]),
                glyph,
                row,
                &mut out,
            );
            for (column, &value) in out.iter().enumerate().take(width + 2) {
                // Source row and column 0 are the transparent sample in front of the glyph.
                let (r, c) = (row as isize - 1, column as isize - 1);
                let line = |r| at(r, c - 1) + 2 * at(r, c) + at(r, c + 1);
                let sum = line(r - 1) + 2 * line(r) + line(r + 1);
                assert_eq!(
                    u32::from(value),
                    (sum * 17 + 8) / 16,
                    "row {row}, column {column}"
                );
            }
        }
    }
    #[test]
    fn all_static_rows_are_canonical_and_bounded() {
        assert_eq!(atlas::GLYPHS.len(), atlas::FONTS.len() * atlas::GLYPH_COUNT);
        let mut end = 0;
        for glyph in &atlas::GLYPHS {
            assert!(glyph.width <= 96 && glyph.height <= 96);
            assert_eq!(
                glyph.offset as usize, end,
                "glyphs follow each other without gaps"
            );
            let mut rest = &atlas::DATA[glyph.offset as usize..];
            for _ in 0..glyph.height {
                let row = next_row(&mut rest, glyph.width);
                let width: usize = row.iter().map(|b| usize::from(b >> 4) + 1).sum();
                assert_eq!(width, usize::from(glyph.width));
                end += row.len();
            }
        }
        assert_eq!(end, atlas::DATA.len());
    }
    #[cfg(not(feature = "inter-atlas"))]
    #[test]
    fn proportional_metrics_and_real_double_rasters() {
        let a = Font::new(Size::Body, Weight::Regular, false);
        let b = Font::new(Size::Body, Weight::Regular, true);
        assert!(a.measure("WWW") > a.measure("iii") * 2);
        assert!(b.measure("Materiaal") > a.measure("Materiaal"));
        assert_eq!(b.em(), 32);
        assert_eq!(a.measure(""), 0);
    }
    #[test]
    fn missing_characters_use_visible_fixed_replacement() {
        let f = Font::new(Size::Body, Weight::Regular, false);
        assert!(f.supports('é'));
        assert!(!f.supports('漢'));
        assert!(!f.supports('\u{fffd}'));
        assert_eq!(f.measure("漢"), f.measure("\u{fffd}"));
    }
    #[cfg(not(feature = "inter-atlas"))]
    #[test]
    fn display_scale_doubles_metrics_without_changing_regular_faces() {
        let a = Font::display(false);
        let b = Font::display(true);
        let title = Font::new(Size::Title, Weight::Semibold, true);
        assert_eq!(a.built_in(), title.built_in());
        assert_eq!(b.em(), 2 * a.em());
        assert_eq!(b.height(), 2 * a.height());
        assert!(b.measure("14:32").abs_diff(2 * a.measure("14:32")) <= 1);
        for glyph in &atlas::GLYPHS {
            assert!(u32::from(glyph.width) * b.factor() <= 192);
            assert!(u32::from(glyph.height) * b.factor() <= 192);
        }
        assert_eq!(Font::new(Size::Body, Weight::Regular, false).em(), 16);
        assert_eq!(Font::new(Size::Body, Weight::Regular, true).em(), 32);
    }
    #[test]
    fn display_text_clips_at_every_tile_edge_and_preserves_guards() {
        let mut full = [0u32; 192 * 192];
        let font = Font::display(true);
        let mut c = Canvas::new(Rect::new(0, 0, 192, 192), &mut full).unwrap();
        c.text(-13, -17, "8", font, 0xffffff);
        assert!(full.iter().any(|p| *p != 0));
        for (x, y) in [(0, 0), (8, 8), (24, 32), (64, 96), (128, 128)] {
            let mut tile = [0x125589; 258];
            let mut c = Canvas::new(Rect::new(x, y, 16, 16), &mut tile[1..257]).unwrap();
            c.clear(0);
            c.text(-13, -17, "8", font, 0xffffff);
            for row in 0..16usize {
                assert_eq!(
                    &tile[1 + row * 16..1 + (row + 1) * 16],
                    &full[(y as usize + row) * 192 + x as usize
                        ..(y as usize + row) * 192 + x as usize + 16]
                );
            }
            assert_eq!(tile[0], 0x125589);
            assert_eq!(tile[257], 0x125589);
        }
    }
    #[cfg(feature = "inter-atlas")]
    mod inter {
        use super::*;
        const SIZES: [u8; 9] = [13, 15, 15, 22, 48, 26, 30, 30, 44];
        const LINES: [u8; 9] = [18, 22, 22, 28, 56, 36, 44, 44, 56];
        fn glyph(record: usize, ch: char) -> crate::Glyph {
            atlas::GLYPHS[usize::from(atlas::FONTS[record].first) + index(ch)]
        }
        #[test]
        fn chars_sorted_with_replacement_last() {
            assert_eq!(atlas::GLYPH_COUNT, 204);
            assert!(atlas::CHARS.windows(2).all(|w| w[0] < w[1]));
            assert_eq!(atlas::CHARS[atlas::GLYPH_COUNT - 1], 0xfffd);
            for ch in "–—‘’“”•…€›↑↓ÿ ~".chars() {
                assert!(atlas::CHARS.binary_search(&(ch as u32)).is_ok(), "{ch}");
            }
        }
        #[test]
        fn records_follow_type_roles() {
            assert_eq!(atlas::FONTS.map(|r| r.size), SIZES);
            assert_eq!(atlas::FONTS.map(|r| r.height), LINES);
            for (i, r) in atlas::FONTS.iter().enumerate() {
                assert_eq!(usize::from(r.first), i * atlas::GLYPH_COUNT);
            }
            let ems = [Size::Small, Size::Body, Size::Title]
                .map(|s| [false, true].map(|d| Font::new(s, Weight::Regular, d).em()));
            assert_eq!(ems, [[13, 26], [15, 30], [22, 44]]);
            for d in [false, true] {
                let (r, sb) = (Weight::Regular, Weight::Semibold);
                assert_eq!(
                    Font::new(Size::Title, r, d).inter(),
                    Font::new(Size::Title, sb, d).inter()
                );
                assert!(
                    Font::new(Size::Body, sb, d).measure("Bestanden")
                        > Font::new(Size::Body, r, d).measure("Bestanden")
                );
            }
            let (a, b) = (Font::display(false), Font::display(true));
            assert_eq!((a.inter(), b.inter()), (4, 4));
            assert_eq!((a.em(), b.em()), (48, 96));
            assert_eq!((a.height(), b.height()), (56, 112));
            assert!(b.measure("09:41").abs_diff(2 * a.measure("09:41")) <= 1);
            assert_eq!(Font::new(Size::Body, Weight::Semibold, true).height(), 44);
        }
        #[test]
        fn digits_are_tabular_in_every_record() {
            for record in 0..atlas::FONTS.len() {
                let zero = glyph(record, '0').advance;
                assert!(('1'..='9').all(|d| glyph(record, d).advance == zero));
            }
        }
        #[test]
        fn semibold_body_space_is_widened_by_two_pixels_per_scale() {
            for record in 0..atlas::FONTS.len() {
                let extra = match record {
                    2 => 2 * 64,
                    7 => 4 * 64,
                    _ => 0,
                };
                assert_eq!(
                    glyph(record, ' ').advance,
                    atlas::UNWIDENED_SPACE_64[record] + extra
                );
            }
            let f = Font::new(Size::Body, Weight::Semibold, false);
            assert_eq!(
                f.advance(' '),
                u32::from(atlas::UNWIDENED_SPACE_64[2]) + 128
            );
        }
        #[test]
        fn unknown_characters_fall_back_to_the_visible_last_slot() {
            for record in 0..atlas::FONTS.len() {
                let fallback = glyph(record, '\u{fffd}');
                assert!(fallback.width > 0 && fallback.height > 0);
                assert_eq!(glyph(record, '漢').offset, fallback.offset);
                assert_eq!(glyph(record, '\u{10ffff}').offset, fallback.offset);
            }
            let f = Font::new(Size::Small, Weight::Regular, true);
            assert_eq!(f.measure("漢"), f.measure("\u{fffd}"));
        }
    }
}
