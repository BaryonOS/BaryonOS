//! Frost: a bounded backdrop blur for translucent shell surfaces.
//!
//! Three box passes per axis approximate a Gaussian. Every pass is an integer
//! sliding-window sum, so its cost per pixel does not depend on the radius.
//! Reads stay inside the clipped surface rectangle: its edges are replicated,
//! so no colour from outside the surface leaks into the blur.
//!
//! Radii are in physical pixels; callers multiply logical radii by the
//! output scale.
//!
//! The accessibility mode without blur (reduced transparency or motion
//! budget) is the existing [`Canvas::translucent_rounded_rect`]; it yields the
//! same pixels as [`Canvas::frosted_rounded_rect`] with `blur == 0`.
use super::{blend, rounded_sample, Canvas, Error, Rect};

pub const MAX_BLUR_RADIUS: u32 = 64;
const PASSES: usize = 3;
const RING: usize = 2 * MAX_BLUR_RADIUS as usize + 1;

/// Damage of a blur over `area`: `area` itself. The blur replicates the edges
/// of `area` and never reads or writes outside it, so callers must not grow
/// the damage rectangle by the radius.
pub fn blur_damage(area: Rect, _radius: u32) -> Rect {
    area
}

impl Canvas<'_> {
    /// Blurs the pixels inside the clipped `r` in place.
    ///
    /// `scratch` is the column buffer and must hold `max(w, h)` of the clipped
    /// rectangle. Radius 0 or an empty clip is a no-op.
    pub fn backdrop_blur(
        &mut self,
        r: Rect,
        radius: u32,
        scratch: &mut [u32],
    ) -> Result<(), Error> {
        if radius > MAX_BLUR_RADIUS {
            return Err(Error::Geometry);
        }
        let Some(region) = self.region(r) else {
            return Ok(());
        };
        if radius == 0 {
            return Ok(());
        }
        let line = scratch
            .get_mut(..region.w.max(region.h))
            .ok_or(Error::Buffer)?;
        blur_region(
            self.pixels,
            self.rect.width as usize,
            region,
            radius as usize,
            line,
        );
        Ok(())
    }

    /// Frosted surface: the backdrop inside the rounded shape is blurred by
    /// `blur`, then `tint` is laid over it at `alpha`/255.
    ///
    /// The blur runs in place on the row and column spans of the shape (pixels
    /// with any of the four `rounded_rect` coverage samples inside), with the
    /// span ends replicated. Pixels outside the shape are never written. Arc
    /// pixels with partial coverage keep `blend(blurred, original, coverage)`.
    /// `scratch` must hold `frost_scratch_len(r.width, r.height, corner)`.
    ///
    /// An ARGB material token splits into the tint and its alpha:
    ///
    /// ```ignore
    /// canvas.frosted_rounded_rect(
    ///     r,
    ///     corner,
    ///     blur,
    ///     MATERIAL_GLASS & 0x00ff_ffff,
    ///     (MATERIAL_GLASS >> 24) as u8,
    ///     &mut scratch,
    /// )?;
    /// ```
    pub fn frosted_rounded_rect(
        &mut self,
        r: Rect,
        corner: u32,
        blur: u32,
        tint: u32,
        alpha: u8,
        scratch: &mut [u32],
    ) -> Result<(), Error> {
        // Same size limit as `rounded`, which draws the tint.
        if blur > MAX_BLUR_RADIUS || r.width > 1_048_576 || r.height > 1_048_576 {
            return Err(Error::Geometry);
        }
        let Some(region) = self.region(r) else {
            return Ok(());
        };
        let c = clamp_corner(r.width, r.height, corner);
        let line_len = region.w.max(region.h);
        // At most 2c - 1 arc pixels per corner square: see `frost_scratch_len`.
        let needed = line_len + 8 * c as usize + 8;
        if scratch.len() < needed {
            return Err(Error::Buffer);
        }
        if blur > 0 {
            let (line, saved) = scratch[..needed].split_at_mut(line_len);
            let stride = self.rect.width as usize;
            let mut count = 0;
            // Fails before any write if the bound were ever exceeded.
            arc_pixels(r, c, region, |x, y, _| {
                let slot = saved.get_mut(count).ok_or(Error::Buffer)?;
                *slot = self.pixels[region.index(x, y, stride)];
                count += 1;
                Ok(())
            })?;
            self.blur_shape(r, c, region, blur as usize, line);
            let mut next = 0;
            arc_pixels(r, c, region, |x, y, coverage| {
                let index = region.index(x, y, stride);
                let alpha = (coverage * 255 / 4) as u8;
                self.pixels[index] = blend(self.pixels[index], saved[next], alpha);
                next += 1;
                Ok(())
            })?;
        }
        self.rounded(r, corner, 0, tint, alpha);
        Ok(())
    }

    fn blur_shape(&mut self, r: Rect, c: u32, region: Region, radius: usize, line: &mut [u32]) {
        let stride = self.rect.width as usize;
        let mut ring = [0u32; RING];
        let recip = reciprocal(2 * radius + 1);
        let (left, right) = (region.left, region.left + region.w as i32);
        let (top, bottom) = (region.top, region.top + region.h as i32);
        for y in top..bottom {
            let Some((a, b)) = span(left, right, |x| coverage(r, c, x, y) > 0) else {
                continue;
            };
            let start = region.index(a, y, stride);
            let row = &mut self.pixels[start..start + (b - a) as usize];
            for _ in 0..PASSES {
                box_line(row, radius, recip, &mut ring);
            }
        }
        for x in left..right {
            let Some((a, b)) = span(top, bottom, |y| coverage(r, c, x, y) > 0) else {
                continue;
            };
            let column = &mut line[..(b - a) as usize];
            let start = region.index(x, a, stride);
            for (i, value) in column.iter_mut().enumerate() {
                *value = self.pixels[start + i * stride];
            }
            for _ in 0..PASSES {
                box_line(column, radius, recip, &mut ring);
            }
            for (i, value) in column.iter().enumerate() {
                self.pixels[start + i * stride] = *value;
            }
        }
    }

    fn region(&self, r: Rect) -> Option<Region> {
        let (left, top, right, bottom) = self.clipped(r)?;
        // `clipped` keeps the bounds inside the canvas, so all values are
        // non-negative and below 8192.
        let column = (i64::from(left) - i64::from(self.rect.x)) as usize;
        let row = (i64::from(top) - i64::from(self.rect.y)) as usize;
        Some(Region {
            left,
            top,
            w: (i64::from(right) - i64::from(left)) as usize,
            h: (i64::from(bottom) - i64::from(top)) as usize,
            offset: row * self.rect.width as usize + column,
        })
    }
}

#[derive(Clone, Copy)]
struct Region {
    left: i32,
    top: i32,
    w: usize,
    h: usize,
    offset: usize,
}
impl Region {
    /// Pixel index of the absolute point `(x, y)`, which lies in the region.
    fn index(self, x: i32, y: i32, stride: usize) -> usize {
        self.offset + (y - self.top) as usize * stride + (x - self.left) as usize
    }
}

/// Scratch length that [`Canvas::frosted_rounded_rect`] always accepts for a
/// `width` x `height` surface: a column line plus the saved arc pixels.
///
/// Partial-coverage pixels lie only in the four `corner` x `corner` squares.
/// The arc is monotone within a square, so it crosses at most `2 * corner - 1`
/// pixel interiors there; `8 * corner + 8` bounds all four. The clipped
/// rectangle is never larger, so pass the unclipped surface size.
pub const fn frost_scratch_len(width: u32, height: u32, corner: u32) -> usize {
    let line = if width > height { width } else { height };
    (line as u64 + 8 * clamp_corner(width, height, corner) as u64 + 8) as usize
}

/// The corner radius `rounded` draws: at most half of either side.
const fn clamp_corner(width: u32, height: u32, corner: u32) -> u32 {
    let half = if width < height {
        width / 2
    } else {
        height / 2
    };
    if corner < half {
        corner
    } else {
        half
    }
}

/// The number of `rounded` coverage samples (0..=4) inside the shape.
fn coverage(r: Rect, corner: u32, x: i32, y: i32) -> u32 {
    let mut count = 0;
    for sy in [1, 3] {
        for sx in [1, 3] {
            if rounded_sample(r, corner, i64::from(x) * 4 + sx, i64::from(y) * 4 + sy) {
                count += 1;
            }
        }
    }
    count
}

/// The contiguous run `[a, b)` in `[lo, hi)` where `inside` holds. The shape is
/// convex, so each row and column meets it in one run.
fn span(lo: i32, hi: i32, inside: impl Fn(i32) -> bool) -> Option<(i32, i32)> {
    let a = (lo..hi).find(|&v| inside(v))?;
    let b = (a..hi).rev().find(|&v| inside(v))? + 1;
    Some((a, b))
}

/// Calls `f(x, y, coverage)` for every partially covered pixel of the clipped
/// region, in a fixed order. Such pixels exist only in the corner squares.
fn arc_pixels(
    r: Rect,
    c: u32,
    region: Region,
    mut f: impl FnMut(i32, i32, u32) -> Result<(), Error>,
) -> Result<(), Error> {
    if c == 0 {
        return Ok(());
    }
    let (left, top) = (i64::from(region.left), i64::from(region.top));
    let (right, bottom) = (left + region.w as i64, top + region.h as i64);
    let near_x = i64::from(r.x);
    let near_y = i64::from(r.y);
    let far_x = near_x + i64::from(r.width) - i64::from(c);
    let far_y = near_y + i64::from(r.height) - i64::from(c);
    for (x0, y0) in [
        (near_x, near_y),
        (far_x, near_y),
        (near_x, far_y),
        (far_x, far_y),
    ] {
        // Clamped to the region, so the coordinates fit in i32.
        for y in y0.max(top)..(y0 + i64::from(c)).min(bottom) {
            for x in x0.max(left)..(x0 + i64::from(c)).min(right) {
                let value = coverage(r, c, x as i32, y as i32);
                if value > 0 && value < 4 {
                    f(x as i32, y as i32, value)?;
                }
            }
        }
    }
    Ok(())
}

/// All horizontal passes per row, then all vertical passes per column. Box
/// filters on separate axes commute, so this equals alternating H and V passes
/// up to per-pass rounding, while touching each strided column only once.
fn blur_region(pixels: &mut [u32], stride: usize, region: Region, radius: usize, line: &mut [u32]) {
    let mut ring = [0u32; RING];
    let recip = reciprocal(2 * radius + 1);
    for y in 0..region.h {
        let start = region.offset + y * stride;
        let row = &mut pixels[start..start + region.w];
        for _ in 0..PASSES {
            box_line(row, radius, recip, &mut ring);
        }
    }
    let column = &mut line[..region.h];
    for x in 0..region.w {
        for (y, value) in column.iter_mut().enumerate() {
            *value = pixels[region.offset + y * stride + x];
        }
        for _ in 0..PASSES {
            box_line(column, radius, recip, &mut ring);
        }
        for (y, value) in column.iter().enumerate() {
            pixels[region.offset + y * stride + x] = *value;
        }
    }
}

/// `ceil(2^32 / len)`. For every window sum `s` below 2^16 (see `box_line`),
/// `(s * reciprocal) >> 32 == s / len` exactly: the multiplier's error is below
/// `len`, so the product error `s * error / 2^32` stays below `1 / len`.
fn reciprocal(len: usize) -> u64 {
    (1u64 << 32).div_ceil(len as u64)
}

/// One clamped box pass of width `2 * radius + 1`, in place. `ring` keeps the
/// original values of the last `2 * radius + 1` positions.
///
/// Per channel a window sum is at most `255 * 129 = 32_895`, plus the rounding
/// term `64`: well below 2^16, so `u32` sums cannot overflow.
fn box_line(p: &mut [u32], radius: usize, recip: u64, ring: &mut [u32; RING]) {
    let n = p.len();
    let len = 2 * radius + 1;
    let half = (len / 2) as u32;
    let (first, last) = (p[0], p[n - 1]);
    let mut sum = [0u32; 3];
    add(&mut sum, first, radius as u32 + 1);
    let inside = radius.min(n - 1);
    for &value in &p[1..=inside] {
        add(&mut sum, value, 1);
    }
    add(&mut sum, last, (radius - inside) as u32);
    let mut write = 0; // Ring slot of position i.
    let mut leaving = radius + 1; // Ring slot of position i - radius.
    for i in 0..n {
        ring[write] = p[i];
        p[i] = channel(sum[0], half, recip)
            | channel(sum[1], half, recip) << 8
            | channel(sum[2], half, recip) << 16;
        let out = if i >= radius { ring[leaving] } else { first };
        let incoming = if i + radius + 1 < n {
            p[i + radius + 1]
        } else {
            last
        };
        add(&mut sum, incoming, 1);
        for (shift, lane) in [0, 8, 16].into_iter().zip(sum.iter_mut()) {
            *lane -= (out >> shift) & 255;
        }
        write = if write + 1 == len { 0 } else { write + 1 };
        leaving = if leaving + 1 == len { 0 } else { leaving + 1 };
    }
}

fn add(sum: &mut [u32; 3], value: u32, times: u32) {
    for (shift, lane) in [0, 8, 16].into_iter().zip(sum.iter_mut()) {
        *lane += ((value >> shift) & 255) * times;
    }
}

fn channel(sum: u32, half: u32, recip: u64) -> u32 {
    ((u64::from(sum + half) * recip) >> 32) as u32
}
