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

    /// Cheaper [`Canvas::frosted_rounded_rect`] that blurs a copy downsampled by
    /// `factor` (2 or 4).
    ///
    /// 1. `factor` x `factor` blocks of the clipped rectangle are box-averaged
    ///    into `scratch`; edge blocks average only the pixels that exist.
    /// 2. The small copy is blurred by the same box passes at radius
    ///    `round(blur / factor)`, at least 1.
    /// 3. It is upsampled bilinearly (8-bit fixed point) and written only to
    ///    pixels inside the rounded shape; arc pixels with partial coverage keep
    ///    `blend(blurred, original, coverage)` as in the full-resolution method.
    /// 4. `tint` is laid over at `alpha`/255 with the coverage of
    ///    [`Canvas::translucent_rounded_rect`] and the same `blend`. For fully
    ///    covered pixels the tint is applied to the small copy before the
    ///    upsample, so they may differ by 1 per channel from tinting after it;
    ///    arc pixels are tinted after the arc blend, exactly as `rounded` does.
    ///
    /// `blur == 0` yields exactly [`Canvas::translucent_rounded_rect`]. Reads and
    /// writes stay inside the clipped `r`, so [`blur_damage`] holds unchanged.
    /// Every input is checked before any pixel is written: `factor` other than
    /// 2 or 4, a side above 4096 or `blur` above [`MAX_BLUR_RADIUS`] is
    /// [`Error::Geometry`]; `scratch` shorter than
    /// [`frost_scratch_len_downsampled`] of the unclipped size is
    /// [`Error::Buffer`].
    #[allow(clippy::too_many_arguments)]
    pub fn frosted_rounded_rect_downsampled(
        &mut self,
        r: Rect,
        corner: u32,
        blur: u32,
        tint: u32,
        alpha: u8,
        factor: u32,
        scratch: &mut [u32],
    ) -> Result<(), Error> {
        if !(factor == 2 || factor == 4)
            || blur > MAX_BLUR_RADIUS
            || r.width > MAX_DOWNSAMPLED_SIDE
            || r.height > MAX_DOWNSAMPLED_SIDE
        {
            return Err(Error::Geometry);
        }
        if scratch.len() < frost_scratch_len_downsampled(r.width, r.height, corner, factor) {
            return Err(Error::Buffer);
        }
        let Some(region) = self.region(r) else {
            return Ok(());
        };
        if blur == 0 {
            self.rounded(r, corner, 0, tint, alpha);
            return Ok(());
        }
        let f = factor as usize;
        let (sw, sh) = (region.w.div_ceil(f), region.h.div_ceil(f));
        let (small, rest) = scratch.split_at_mut(sw * sh);
        let (line, saved) = rest.split_at_mut(sw.max(sh));
        let small = Small {
            pixels: small,
            w: sw,
            h: sh,
        };
        // round(blur / factor), at least 1.
        let radius = ((blur + factor / 2) / factor).max(1) as usize;
        let frost = Frost {
            r,
            c: clamp_corner(r.width, r.height, corner),
            region,
            tint,
            alpha,
        };
        if f == 2 {
            self.frost_small::<2>(frost, small, radius, line, saved)
        } else {
            self.frost_small::<4>(frost, small, radius, line, saved)
        }
    }

    fn frost_small<const F: usize>(
        &mut self,
        frost: Frost,
        small: Small,
        radius: usize,
        line: &mut [u32],
        saved: &mut [u32],
    ) -> Result<(), Error> {
        let Frost {
            r,
            c,
            region,
            tint,
            alpha,
        } = frost;
        let stride = self.rect.width as usize;
        self.downsample::<F>(region, &mut *small.pixels, small.w, line);
        let whole = Region {
            left: 0,
            top: 0,
            w: small.w,
            h: small.h,
            offset: 0,
        };
        blur_region(&mut *small.pixels, small.w, whole, radius, line);
        // Arc pixels: untinted sample, arc blend and tint as `rounded`, kept
        // aside before the fill overwrites the originals. Fails before any
        // write if the bound were ever exceeded.
        let mut count = 0;
        arc_pixels(r, c, region, |x, y, coverage| {
            let pixel = self.pixels[region.index(x, y, stride)];
            let dx = (x - region.left) as usize;
            let dy = (y - region.top) as usize;
            let value = blend(small.sample::<F>(dx, dy), pixel, (coverage * 255 / 4) as u8);
            let shade = (coverage * u32::from(alpha) / 4) as u8;
            let slot = saved.get_mut(count).ok_or(Error::Buffer)?;
            *slot = if shade > 0 {
                blend(tint, value, shade)
            } else {
                value
            };
            count += 1;
            Ok(())
        })?;
        if alpha > 0 {
            let paint = Paint::new(tint, alpha);
            for value in small.pixels.iter_mut() {
                *value = paint.over(*value);
            }
        }
        self.fill::<F>(r, c, region, &small, &mut line[..small.w]);
        let mut next = 0;
        arc_pixels(r, c, region, |x, y, _| {
            self.pixels[region.index(x, y, stride)] = saved[next];
            next += 1;
            Ok(())
        })
    }

    /// Box average of `F` x `F` blocks of `region` into `small` (`sw` wide),
    /// streaming each source row once. `small` collects red and blue, `green`
    /// (at least `sw` long) the green sums; per field at most `16 * 255`, so
    /// the packed red and blue sums never carry.
    fn downsample<const F: usize>(
        &self,
        region: Region,
        small: &mut [u32],
        sw: usize,
        green: &mut [u32],
    ) {
        let stride = self.rect.width as usize;
        let green = &mut green[..sw];
        let last_cols = (region.w - (sw - 1) * F) as u32;
        for (by, out) in small.chunks_exact_mut(sw).enumerate() {
            out.fill(0);
            green.fill(0);
            let y0 = by * F;
            let rows = F.min(region.h - y0);
            for y in y0..y0 + rows {
                let start = region.offset + y * stride;
                let (blocks, rest) = self.pixels[start..start + region.w].as_chunks::<F>();
                for ((block, rb), g) in blocks.iter().zip(out.iter_mut()).zip(green.iter_mut()) {
                    for p in block {
                        *rb += p & 0x00ff_00ff;
                        *g += p & 0x0000_ff00;
                    }
                }
                for p in rest {
                    out[sw - 1] += p & 0x00ff_00ff;
                    green[sw - 1] += p & 0x0000_ff00;
                }
            }
            for (bx, (rb, g)) in out.iter_mut().zip(green.iter()).enumerate() {
                let cols = if bx + 1 == sw { last_cols } else { F as u32 };
                let count = rows as u32 * cols;
                // Full blocks divide by the constant F * F (a shift); only edge
                // blocks pay for a runtime division.
                let mean = |sum: u32| {
                    if count == (F * F) as u32 {
                        (sum + (F * F / 2) as u32) / (F * F) as u32
                    } else {
                        (sum + count / 2) / count
                    }
                };
                *rb = mean(*rb >> 16) << 16 | mean(g >> 8) << 8 | mean(*rb & 0xffff);
            }
        }
    }

    /// Writes the bilinear upsample of `small` to every pixel of the shape's
    /// row spans (arc pixels included; the caller restores those).
    fn fill<const F: usize>(
        &mut self,
        r: Rect,
        c: u32,
        region: Region,
        small: &Small,
        row: &mut [u32],
    ) {
        let stride = self.rect.width as usize;
        let (left, right) = (region.left, region.left + region.w as i32);
        let half = F / 2;
        for y in region.top..region.top + region.h as i32 {
            let Some((a, b)) = span(left, right, |x| coverage(r, c, x, y) > 0) else {
                continue;
            };
            let (j0, j1, fy) = sample::<F>((y - region.top) as usize, small.h);
            let (top, bottom) = (&small.pixels[j0 * small.w..], &small.pixels[j1 * small.w..]);
            for ((value, p), q) in row.iter_mut().zip(top).zip(bottom) {
                *value = lerp(*p, *q, fy);
            }
            let start = region.index(a, y, stride);
            let out = &mut self.pixels[start..start + (b - a) as usize];
            let (da, db) = ((a - left) as usize, (b - left) as usize);
            // Pixel `F / 2 + F * k + m` lies between `row[k]` and `row[k + 1]`
            // at weight `(2m + 1) * 128 / F`, as `sample::<F>` gives. Whole
            // groups run the lerp incrementally: per field
            // `p * 256 + 128 + (q - p) * t` stays in 0..65_536, so the packed
            // wrapping sums are exact and equal `lerp`.
            let at = |d: usize| {
                let (i0, i1, fx) = sample::<F>(d, small.w);
                lerp(row[i0], row[i1], fx)
            };
            let first = if da <= half {
                0
            } else {
                (da - half).div_ceil(F)
            };
            let last = if db < half {
                0
            } else {
                ((db - half) / F).min(small.w - 1)
            };
            let (mid_start, mid_end) = if first < last {
                (half + F * first, half + F * last)
            } else {
                (db, db)
            };
            for d in da..mid_start {
                out[d - da] = at(d);
            }
            let (groups, _) = out[mid_start - da..mid_end - da].as_chunks_mut::<F>();
            for (group, pair) in groups.iter_mut().zip(row[first..=last].windows(2)) {
                let (p_rb, p_g) = (pair[0] & 0x00ff_00ff, (pair[0] >> 8) & 255);
                let d_rb = (pair[1] & 0x00ff_00ff).wrapping_sub(p_rb);
                let d_g = ((pair[1] >> 8) & 255).wrapping_sub(p_g);
                let t = 128 / F as u32;
                let mut rb = (p_rb << 8) + 0x0080_0080;
                let mut g = (p_g << 8) + 128;
                rb = rb.wrapping_add(d_rb.wrapping_mul(t));
                g = g.wrapping_add(d_g.wrapping_mul(t));
                for pixel in group {
                    *pixel = ((rb >> 8) & 0x00ff_00ff) | (g & 0xff00);
                    rb = rb.wrapping_add(d_rb.wrapping_mul(2 * t));
                    g = g.wrapping_add(d_g.wrapping_mul(2 * t));
                }
            }
            for d in mid_end.max(da)..db {
                out[d - da] = at(d);
            }
        }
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

/// Largest side [`Canvas::frosted_rounded_rect_downsampled`] accepts.
pub const MAX_DOWNSAMPLED_SIDE: u32 = 4096;

/// Scratch length that [`Canvas::frosted_rounded_rect_downsampled`] always
/// accepts for an unclipped `width` x `height` surface (an upper bound: the
/// clipped rectangle is never larger):
///
/// ```text
/// sw = ceil(width / factor), sh = ceil(height / factor)
/// len = sw * sh + max(sw, sh) + 8 * clamped_corner + 8
/// ```
///
/// The small copy, one line (the downsample's green sums, the blur columns and
/// the upsampled row) and the saved arc pixels, bounded as in
/// [`frost_scratch_len`]. Example: 2560 x 1600, corner 32, factor 4 gives
/// 640 * 400 + 640 + 264 = 256_904 `u32` (1_027_616 bytes). A `factor` of 0 is
/// treated as 1; the method itself rejects every factor except 2 and 4.
pub const fn frost_scratch_len_downsampled(
    width: u32,
    height: u32,
    corner: u32,
    factor: u32,
) -> usize {
    let f = if factor == 0 { 1 } else { factor as u64 };
    let sw = (width as u64).div_ceil(f);
    let sh = (height as u64).div_ceil(f);
    let line = if sw > sh { sw } else { sh };
    (sw * sh + line + 8 * clamp_corner(width, height, corner) as u64 + 8) as usize
}

/// The two source indices (clamped to `0..n`) and the 8-bit weight of the
/// second for output pixel `d` when upsampling by `F` (2 or 4): its centre
/// `(d + 0.5) / F - 0.5` in 1/256 units is `(2d + 1 - F) * 128 / F`.
fn sample<const F: usize>(d: usize, n: usize) -> (usize, usize, u32) {
    let u = (2 * d as i32 + 1 - F as i32) * (128 / F as i32);
    let i = u >> 8; // Floor, also for the negative first half block.
    let clamp = |v: i32| v.clamp(0, n as i32 - 1) as usize;
    (clamp(i), clamp(i + 1), (u & 255) as u32)
}

/// `a + (b - a) * t / 256` per channel, rounded, with red and blue packed in
/// one multiply. Each field stays below 2^16, so no carry crosses fields.
fn lerp(a: u32, b: u32, t: u32) -> u32 {
    let s = 256 - t;
    let rb = ((a & 0x00ff_00ff) * s + (b & 0x00ff_00ff) * t + 0x0080_0080) >> 8;
    let g = ((a & 0x0000_ff00) * s + (b & 0x0000_ff00) * t + 0x0000_8000) >> 8;
    (rb & 0x00ff_00ff) | (g & 0x0000_ff00)
}

/// The shape and tint of one downsampled frost.
#[derive(Clone, Copy)]
struct Frost {
    r: Rect,
    c: u32,
    region: Region,
    tint: u32,
    alpha: u8,
}

/// The downsampled copy: `w` x `h` pixels, row-major.
struct Small<'a> {
    pixels: &'a mut [u32],
    w: usize,
    h: usize,
}
impl Small<'_> {
    /// Bilinear value at output pixel `(dx, dy)`: vertical, then horizontal,
    /// in the order `fill` uses.
    fn sample<const F: usize>(&self, dx: usize, dy: usize) -> u32 {
        let (j0, j1, fy) = sample::<F>(dy, self.h);
        let (i0, i1, fx) = sample::<F>(dx, self.w);
        let at = |j: usize, i: usize| self.pixels[j * self.w + i];
        lerp(
            lerp(at(j0, i0), at(j1, i0), fy),
            lerp(at(j0, i1), at(j1, i1), fy),
            fx,
        )
    }
}

/// `blend(tint, back, alpha)` with the constant front term precomputed and red
/// and blue packed: per field `tint * alpha + 127 + back * (255 - alpha)` is
/// at most 65_152, where `(x + 1 + (x >> 8)) >> 8 == x / 255` holds exactly.
#[derive(Clone, Copy)]
struct Paint {
    rb: u32,
    g: u32,
    inverse: u32,
}
impl Paint {
    fn new(tint: u32, alpha: u8) -> Self {
        let a = u32::from(alpha);
        Self {
            rb: (tint & 0x00ff_00ff) * a + 0x007f_007f,
            g: ((tint >> 8) & 255) * a + 127,
            inverse: 255 - a,
        }
    }
    fn over(self, back: u32) -> u32 {
        let rb = self.rb + (back & 0x00ff_00ff) * self.inverse;
        let rb = (rb + 0x0001_0001 + ((rb >> 8) & 0x00ff_00ff)) >> 8;
        let g = self.g + ((back >> 8) & 255) * self.inverse;
        let g = (g + 1 + (g >> 8)) >> 8;
        (rb & 0x00ff_00ff) | g << 8
    }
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

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{blend, coverage, lerp, Canvas, Paint, Rect, Small};
    use std::{vec, vec::Vec};

    /// `fill` writes exactly the per-pixel bilinear sample to every span pixel
    /// and nothing else, for spans that start and end mid-group.
    #[test]
    fn fill_matches_the_per_pixel_sample() {
        fn check<const F: usize>(r: Rect, corner: u32) {
            let (cw, ch) = (61u32, 47u32);
            let mut pixels = vec![0x0123_4567; (cw * ch) as usize];
            let mut canvas = Canvas::new(Rect::new(0, 0, cw, ch), &mut pixels).unwrap();
            let region = canvas.region(r).unwrap();
            let (sw, sh) = (region.w.div_ceil(F), region.h.div_ceil(F));
            let mut state = 7u32;
            let mut data: Vec<u32> = (0..sw * sh)
                .map(|_| {
                    state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    state >> 8
                })
                .collect();
            let small = Small {
                pixels: &mut data,
                w: sw,
                h: sh,
            };
            let mut row = vec![0; sw];
            let c = corner.min(r.width / 2).min(r.height / 2);
            canvas.fill::<F>(r, c, region, &small, &mut row);
            for y in 0..ch as i32 {
                for x in 0..cw as i32 {
                    let got = pixels[(y as u32 * cw + x as u32) as usize];
                    let inside = (region.left..region.left + region.w as i32).contains(&x)
                        && (region.top..region.top + region.h as i32).contains(&y)
                        && coverage(r, c, x, y) > 0;
                    let want = if inside {
                        let dx = (x - region.left) as usize;
                        small.sample::<F>(dx, (y - region.top) as usize)
                    } else {
                        0x0123_4567
                    };
                    assert_eq!(got, want, "F {F} {r:?} corner {corner} ({x}, {y})");
                }
            }
        }
        for (r, corner) in [
            (Rect::new(3, 2, 50, 40), 9),
            (Rect::new(-5, -3, 37, 29), 11),
            (Rect::new(20, 10, 60, 50), 13),
            (Rect::new(1, 1, 7, 5), 2),
            (Rect::new(4, 4, 2, 2), 1),
        ] {
            check::<2>(r, corner);
            check::<4>(r, corner);
        }
    }

    #[test]
    fn paint_is_exactly_blend() {
        for alpha in 0..=255u8 {
            for back in 0..=255u32 {
                for tint in [0, 1, 127, 128, 254, 255] {
                    let (tint, back) = (
                        (tint * 0x01_0101) ^ 0x00_ff00,
                        (back * 0x01_0101) ^ 0x00_00ff,
                    );
                    assert_eq!(
                        Paint::new(tint, alpha).over(back),
                        blend(tint, back, alpha),
                        "{tint:x} {back:x} {alpha}"
                    );
                }
            }
        }
    }

    #[test]
    fn lerp_ends_and_middle() {
        assert_eq!(lerp(0x12_3456, 0xff_ffff, 0), 0x12_3456);
        assert_eq!(lerp(0xff_00ff, 0x00_ff00, 128), 0x80_8080);
        assert_eq!(lerp(0xff_ffff, 0xff_ffff, 255), 0xff_ffff);
    }
}
