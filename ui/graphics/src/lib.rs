//! Bounded scalar rendering into caller-owned pixels. No device, IPC, allocator,
//! floating point, runtime font parser or document/storage dependency.
#![no_std]
#![forbid(unsafe_code)]
pub mod blur;
pub mod damage;

#[cfg(not(feature = "inter-atlas"))]
mod atlas;
// Generated compact tables; the generator, not rustfmt, owns their layout.
#[cfg(all(feature = "inter-atlas", any(test, not(feature = "compact-atlas"))))]
#[rustfmt::skip]
#[path = "atlas_inter.rs"]
mod atlas;
pub mod cursor;
mod cursor_geometry;
pub mod icon;
pub mod language;
pub mod letters;
pub mod mark;
mod mark_geometry;
#[cfg(any(test, feature = "text-probe"))]
pub mod probe;
#[cfg(any(test, feature = "text-scale"))]
pub mod scale;
pub mod text;
pub mod theme;
pub mod tokens;

pub use icon::Icon;
#[cfg(any(test, feature = "text-scale"))]
pub use scale::Scale;
pub use text::{Font, Size, Weight};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}
impl Rect {
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
    pub fn contains(self, x: i32, y: i32) -> bool {
        i64::from(x) >= i64::from(self.x)
            && i64::from(y) >= i64::from(self.y)
            && i64::from(x) < i64::from(self.x) + i64::from(self.width)
            && i64::from(y) < i64::from(self.y) + i64::from(self.height)
    }
    pub fn intersects(self, other: Self) -> bool {
        self.width != 0
            && self.height != 0
            && other.width != 0
            && other.height != 0
            && i64::from(self.x) < i64::from(other.x) + i64::from(other.width)
            && i64::from(other.x) < i64::from(self.x) + i64::from(self.width)
            && i64::from(self.y) < i64::from(other.y) + i64::from(other.height)
            && i64::from(other.y) < i64::from(self.y) + i64::from(self.height)
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Geometry,
    Buffer,
}

pub struct Canvas<'a> {
    rect: Rect,
    pixels: &'a mut [u32],
}
impl<'a> Canvas<'a> {
    const RGB_MASK: u32 = 0x00ff_ffff;

    pub fn new(rect: Rect, pixels: &'a mut [u32]) -> Result<Self, Error> {
        if rect.width == 0
            || rect.height == 0
            || rect.width > 8192
            || rect.height > 8192
            || i64::from(rect.x) + i64::from(rect.width) > i64::from(i32::MAX)
            || i64::from(rect.y) + i64::from(rect.height) > i64::from(i32::MAX)
        {
            return Err(Error::Geometry);
        }
        let count = usize::try_from(u64::from(rect.width) * u64::from(rect.height))
            .map_err(|_| Error::Geometry)?;
        if pixels.len() < count {
            return Err(Error::Buffer);
        }
        Ok(Self {
            rect,
            pixels: &mut pixels[..count],
        })
    }
    pub const fn bounds(&self) -> Rect {
        self.rect
    }
    pub fn clear(&mut self, color: u32) {
        self.pixels.fill(color & Self::RGB_MASK);
    }
    pub fn pixel(&mut self, x: i32, y: i32, color: u32) {
        self.blend_pixel(x, y, color, 255);
    }
    pub fn blend_pixel(&mut self, x: i32, y: i32, color: u32, coverage: u8) {
        if coverage == 0 || !self.rect.contains(x, y) {
            return;
        }
        let index = ((i64::from(y) - i64::from(self.rect.y)) * i64::from(self.rect.width)
            + i64::from(x)
            - i64::from(self.rect.x)) as usize;
        self.pixels[index] = blend(color, self.pixels[index], coverage);
    }
    #[cfg(any(test, feature = "text-probe"))]
    fn at(&self, x: i32, y: i32) -> Option<u32> {
        let row = (i64::from(y) - i64::from(self.rect.y)) * i64::from(self.rect.width);
        let index = row + i64::from(x) - i64::from(self.rect.x);
        self.rect
            .contains(x, y)
            .then(|| self.pixels[index as usize])
    }
    fn clipped(&self, r: Rect) -> Option<(i32, i32, i32, i32)> {
        if !self.rect.intersects(r) {
            return None;
        }
        let left = i64::from(r.x).max(i64::from(self.rect.x));
        let top = i64::from(r.y).max(i64::from(self.rect.y));
        let right = (i64::from(r.x) + i64::from(r.width))
            .min(i64::from(self.rect.x) + i64::from(self.rect.width));
        let bottom = (i64::from(r.y) + i64::from(r.height))
            .min(i64::from(self.rect.y) + i64::from(self.rect.height));
        Some((
            i32::try_from(left).ok()?,
            i32::try_from(top).ok()?,
            i32::try_from(right).ok()?,
            i32::try_from(bottom).ok()?,
        ))
    }
    // The clipped coordinates lie within this canvas, including on partial tiles.
    // Keep the row loop out of the rounded shape loop on size-optimised targets.
    #[inline(never)]
    fn fill_row(&mut self, left: i32, right: i32, y: i32, color: u32) {
        let row = (y - self.rect.y) as usize * self.rect.width as usize;
        let start = row + (left - self.rect.x) as usize;
        let end = row + (right - self.rect.x) as usize;
        self.pixels[start..end].fill(color & Self::RGB_MASK);
    }
    pub fn fill_rect(&mut self, r: Rect, color: u32) {
        if let Some((l, t, right, bottom)) = self.clipped(r) {
            for y in t..bottom {
                self.fill_row(l, right, y, color);
            }
        }
    }
    /// Bounded distance falloff around a surface; no backdrop read or blur. It
    /// continues for `spread` under the edge: a surface with round corners, or one
    /// above the middle of its shadow, does not cover all of `r`.
    pub fn soft_shadow(
        &mut self,
        r: Rect,
        spread: u32,
        color: u32,
        opacity: u8,
    ) -> Result<(), Error> {
        if spread == 0 || spread > 64 || r.width == 0 || r.height == 0 {
            return Err(Error::Geometry);
        }
        let left = i64::from(r.x) - i64::from(spread);
        let top = i64::from(r.y) - i64::from(spread);
        let right = i64::from(r.x) + i64::from(r.width);
        let bottom = i64::from(r.y) + i64::from(r.height);
        let x0 = left.max(i64::from(self.rect.x));
        let y0 = top.max(i64::from(self.rect.y));
        let x1 =
            (right + i64::from(spread)).min(i64::from(self.rect.x) + i64::from(self.rect.width));
        let y1 =
            (bottom + i64::from(spread)).min(i64::from(self.rect.y) + i64::from(self.rect.height));
        let extent = i64::from(spread).pow(2);
        let inset = i64::from(spread);
        for y in y0..y1 {
            for x in x0..x1 {
                if (i64::from(r.x) + inset..right - inset).contains(&x)
                    && (i64::from(r.y) + inset..bottom - inset).contains(&y)
                {
                    continue;
                }
                let dx = (i64::from(r.x) - x).max(x - right + 1).max(0);
                let dy = (i64::from(r.y) - y).max(y - bottom + 1).max(0);
                if dx >= i64::from(spread) || dy >= i64::from(spread) {
                    continue;
                }
                let distance = dx * dx + dy * dy;
                if distance < extent {
                    let alpha = (i64::from(opacity) * (extent - distance) / extent) as u8;
                    self.blend_pixel(x as i32, y as i32, color, alpha);
                }
            }
        }
        Ok(())
    }
    pub fn rounded_rect(&mut self, r: Rect, radius: u32, color: u32) {
        self.rounded(r, radius, 0, color, 255);
    }
    /// Frosted surface: `color` over what is already drawn, at `alpha`/255.
    pub fn translucent_rounded_rect(&mut self, r: Rect, radius: u32, color: u32, alpha: u8) {
        self.rounded(r, radius, 0, color, alpha);
    }
    pub fn stroke_rounded_rect(&mut self, r: Rect, radius: u32, stroke: u32, color: u32) {
        if stroke == 0 {
            return;
        }
        self.rounded(r, radius, stroke, color, 255);
    }
    fn rounded(&mut self, r: Rect, radius: u32, stroke: u32, color: u32, alpha: u8) {
        if r.width > 1_048_576 || r.height > 1_048_576 {
            return;
        }
        let Some((l, t, right, bottom)) = self.clipped(r) else {
            return;
        };
        let radius = radius.min(r.width / 2).min(r.height / 2);
        let inner = (stroke > 0
            && r.width > stroke.saturating_mul(2)
            && r.height > stroke.saturating_mul(2))
        .then(|| {
            let inset = stroke.min(i32::MAX as u32) as i32;
            Rect::new(
                r.x.saturating_add(inset),
                r.y.saturating_add(inset),
                r.width - 2 * stroke,
                r.height - 2 * stroke,
            )
        });
        for y in t..bottom {
            // Between the corner arcs every sample of a solid fill is covered.
            if stroke == 0
                && alpha == 255
                && (radius..r.height - radius).contains(&((y - r.y) as u32))
            {
                self.fill_row(l, right, y, color);
                continue;
            }
            for x in l..right {
                let hidden = inner.map_or(0, |inner| {
                    rounded_samples(inner, radius.saturating_sub(stroke), x, y)
                });
                let coverage = (rounded_samples(r, radius, x, y) & !hidden).count_ones();
                self.blend_pixel(x, y, color, (coverage * u32::from(alpha) / 4) as u8);
            }
        }
    }
    /// Integer antialiased segment. Geometry is clipped before pixel access.
    pub fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, thickness: u32, color: u32) {
        if thickness == 0
            || thickness > 128
            || (i64::from(x1) - i64::from(x0)).abs() > 65536
            || (i64::from(y1) - i64::from(y0)).abs() > 65536
        {
            return;
        }
        let pad = (thickness / 2 + 2) as i32;
        let left = x0.min(x1).saturating_sub(pad);
        let top = y0.min(y1).saturating_sub(pad);
        let right = x0.max(x1).saturating_add(pad);
        let bottom = y0.max(y1).saturating_add(pad);
        let width = (i64::from(right) - i64::from(left)).clamp(0, i64::from(u32::MAX)) as u32;
        let height = (i64::from(bottom) - i64::from(top)).clamp(0, i64::from(u32::MAX)) as u32;
        let Some((l, t, r, b)) = self.clipped(Rect::new(left, top, width, height)) else {
            return;
        };
        let ax = i128::from(x0) * 4 + 2;
        let ay = i128::from(y0) * 4 + 2;
        let dx = (i128::from(x1) - i128::from(x0)) * 4;
        let dy = (i128::from(y1) - i128::from(y0)) * 4;
        let length = dx * dx + dy * dy;
        let radius = i128::from(thickness) * 2;
        for y in t..b {
            for x in l..r {
                let mut coverage = 0;
                for sy in [1, 3] {
                    for sx in [1, 3] {
                        let px = i128::from(x) * 4 + sx - ax;
                        let py = i128::from(y) * 4 + sy - ay;
                        let dot = px * dx + py * dy;
                        let inside = if length == 0 || dot <= 0 {
                            px * px + py * py <= radius * radius
                        } else if dot >= length {
                            let bx = px - dx;
                            let by = py - dy;
                            bx * bx + by * by <= radius * radius
                        } else {
                            let cross = px * dy - py * dx;
                            cross * cross <= radius * radius * length
                        };
                        if inside {
                            coverage += 1;
                        }
                    }
                }
                self.blend_pixel(x, y, color, (coverage * 255 / 4) as u8);
            }
        }
    }
    pub fn ellipse(&mut self, r: Rect, color: u32) {
        if r.width > 1_048_576 || r.height > 1_048_576 {
            return;
        }
        let Some((l, t, right, bottom)) = self.clipped(r) else {
            return;
        };
        let rx = i128::from(r.width) * 2;
        let ry = i128::from(r.height) * 2;
        let cx = i128::from(r.x) * 4 + rx;
        let cy = i128::from(r.y) * 4 + ry;
        for y in t..bottom {
            for x in l..right {
                let mut coverage = 0;
                for sy in [1, 3] {
                    for sx in [1, 3] {
                        let dx = i128::from(x) * 4 + sx - cx;
                        let dy = i128::from(y) * 4 + sy - cy;
                        if dx * dx * ry * ry + dy * dy * rx * rx <= rx * rx * ry * ry {
                            coverage += 1;
                        }
                    }
                }
                self.blend_pixel(x, y, color, (coverage * 255 / 4) as u8);
            }
        }
    }
    pub fn text(&mut self, x: i32, y: i32, value: &str, font: Font, color: u32) -> u32 {
        #[cfg(any(test, feature = "text-probe"))]
        probe::text(self, x, y, value, font, color);
        text::draw(self, x, y, value, font, color)
    }
    pub fn icon(&mut self, r: Rect, icon: Icon, color: u32, stroke: u32) {
        icon::draw(self, r, icon, color, stroke);
    }
}
/// Pixel coverage of an opaque rounded fill, for clipped surfaces and hits.
/// Match the canvas's four quarter-pixel samples and geometry limits exactly.
pub fn rounded_coverage(rect: Rect, radius: u32, x: i32, y: i32) -> u8 {
    if rect.width > 1_048_576 || rect.height > 1_048_576 || !rect.contains(x, y) {
        return 0;
    }
    let radius = radius.min(rect.width / 2).min(rect.height / 2);
    let mut count = 0u16;
    for sy in [1, 3] {
        for sx in [1, 3] {
            count += u16::from(rounded_sample(
                rect,
                radius,
                i64::from(x) * 4 + sx,
                i64::from(y) * 4 + sy,
            ));
        }
    }
    (count * 255 / 4) as u8
}

/// Which of the four samples of a pixel are inside, one bit for each.
fn rounded_samples(r: Rect, radius: u32, x: i32, y: i32) -> u32 {
    let (dx, dy) = (i64::from(x) - i64::from(r.x), i64::from(y) - i64::from(r.y));
    let (width, height, edge) = (i64::from(r.width), i64::from(r.height), i64::from(radius));
    if dx < 0 || dy < 0 || dx >= width || dy >= height {
        return 0;
    }
    // Only the four corners need a closer look.
    if (edge..width - edge).contains(&dx) || (edge..height - edge).contains(&dy) {
        return 0b1111;
    }
    let mut inside = 0;
    for (bit, (sx, sy)) in [(1, 1), (3, 1), (1, 3), (3, 3)].into_iter().enumerate() {
        let (px, py) = (i64::from(x) * 4 + sx, i64::from(y) * 4 + sy);
        inside |= u32::from(rounded_sample(r, radius, px, py)) << bit;
    }
    inside
}
fn rounded_sample(r: Rect, radius: u32, x: i64, y: i64) -> bool {
    let left = i64::from(r.x) * 4;
    let top = i64::from(r.y) * 4;
    let right = left + i64::from(r.width) * 4;
    let bottom = top + i64::from(r.height) * 4;
    if x < left || y < top || x >= right || y >= bottom {
        return false;
    }
    let radius = i64::from(radius) * 4;
    if radius == 0 {
        return true;
    }
    let cx = x.clamp(left + radius, right - radius);
    let cy = y.clamp(top + radius, bottom - radius);
    let dx = x - cx;
    let dy = y - cy;
    dx * dx + dy * dy <= radius * radius
}
pub fn blend(front: u32, back: u32, alpha: u8) -> u32 {
    if alpha == 255 {
        return front & !(0xff << 24);
    }
    // Two channels at a time, sixteen bits each: a sum is at most 255 * 255. Adding 128 and
    // the high byte divides by 255 and rounds to the nearest, without a division.
    const ONE: u32 = 0xff;
    const BOTH: u32 = ONE << 16 | ONE;
    const HALF: u32 = 128 << 16 | 128;
    let a = u32::from(alpha);
    let mix = |channels: u32, shift: u32| {
        let (f, b) = ((front >> shift) & channels, (back >> shift) & channels);
        let sum = f * a + b * (255 - a) + (HALF & channels);
        (((sum + ((sum >> 8) & channels)) >> 8) & channels) << shift
    };
    mix(BOTH, 0) | mix(ONE, 8)
}
#[cfg(any(test, not(feature = "compact-atlas")))]
#[derive(Clone, Copy)]
struct FontRecord {
    first: u16,
    size: u8,
    height: u8,
}
#[derive(Clone, Copy)]
struct Glyph {
    offset: u32,
    left: i16,
    top: i16,
    width: u8,
    height: u8,
    advance: u16,
}
