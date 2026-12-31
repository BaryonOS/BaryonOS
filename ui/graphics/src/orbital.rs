//! Orbital v2 symbols. The source IDs in comments belong to the design system.
//! Regenerate with `python3 -B ui/graphics/scripts/generate_orbital.py`.
use crate::{Canvas, Rect};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
#[rustfmt::skip]
pub enum Symbol {
    Search, // zoeken
    Files, // bestanden
    Notes, // notities
    Settings, // instellingen
    Haven, // haven
    Device, // device
    Nas, // nas
    Versions, // versies
    Access, // toegang
    Internet, // internet
    Power, // power
    Lock, // lock
    Assistant, // assistent
    Minimize, // min
    Maximize, // max
    Close, // close
    Back, // back
    Forward, // fwd
    Add, // plus
    Check, // check
    Recent, // recent
    Desktop, // desk desktop
    Document, // doc note documents
    Image, // image fotos
    Download, // download downloads
    Trash, // trash
    Warning, // warn
    Drawing, // draw drawing
    List, // list
    Pdf, // pdf
    Location, // loc
    NoFiles, // nofiles
    Window, // window
    Chevron, // chev
    Projects, // coll
    Home, // huis
    Archive, // archief
    Browser, // web browser
    Clock, // klok
    Apps, // apps
    User, // user
    Accessibility, // a11y
    Calculator, // rekenmachine
    Music, // muziek
    Sheet, // sheet
    Dot, // dot
    Always, // altijd
    Camera, // camera
    Microphone, // microfoon
    Password, // password
    Visible, // visible
    Hidden, // hidden
    Keyboard, // keyboard
    EmptyFiles,
}

impl super::Icon {
    /// Resolve existing action identifiers without changing their wire values.
    pub fn symbol(self) -> Symbol {
        match self {
            Self::Folder => Symbol::Files,
            Self::Material => Symbol::Document,
            Self::Apps => Symbol::Apps,
            Self::Search => Symbol::Search,
            Self::Close => Symbol::Close,
            Self::Minimize => Symbol::Minimize,
            Self::Maximize => Symbol::Maximize,
            Self::Lock | Self::Shield => Symbol::Lock,
            Self::User | Self::Fingerprint => Symbol::User,
            Self::Key => Symbol::Access,
            Self::ChevronLeft => Symbol::Back,
            Self::ChevronRight => Symbol::Forward,
            Self::Check => Symbol::Check,
            Self::Settings => Symbol::Settings,
            Self::Power => Symbol::Power,
            Self::Add => Symbol::Add,
            Self::Refresh => Symbol::Versions,
            Self::Network => Symbol::Internet,
        }
    }
}

const N: usize = Symbol::EmptyFiles as usize + 1;
// Keep the full A8 export as the sole source. Omit transparent margins
// at compile time to fit the compositor's 512 KiB read-only segment.
const SOURCE: &[u8; N * 48 * 48] = include_bytes!("../assets/orbital-icons.a8");
#[derive(Clone, Copy)]
struct Row {
    start: u16,
    left: u8,
    len: u8,
}
const PACKED: ([Row; N * 48], usize) = {
    let mut rows = [Row {
        start: 0,
        left: 0,
        len: 0,
    }; N * 48];
    // Compile-time hint only. Share a span only after comparing every sample.
    let mut recent = [0usize; 8192];
    let mut pos = 0;
    let mut n = 0;
    while n < rows.len() {
        let mut left = 0;
        let mut right = 48;
        while left < right && SOURCE[n * 48 + left] == 0 {
            left += 1;
        }
        while left < right && SOURCE[n * 48 + right - 1] == 0 {
            right -= 1;
        }
        let len = right - left;
        let source = n * 48 + left;
        let mut key = 0;
        let mut x = 0;
        while x < len {
            key = (key * 31 + SOURCE[source + x] as usize) % recent.len();
            x += 1;
        }
        let previous = recent[key];
        let candidate = rows[previous];
        let mut start = pos;
        if len != 0 && candidate.len as usize == len {
            let other = previous * 48 + candidate.left as usize;
            let mut same = 0;
            while same < len && SOURCE[other + same] == SOURCE[source + same] {
                same += 1;
            }
            if same == len {
                start = candidate.start as usize;
            }
        }
        if start == pos {
            pos += len;
            assert!(pos <= u16::MAX as usize);
            recent[key] = n;
        }
        rows[n] = Row {
            start: start as u16,
            left: left as u8,
            len: len as u8,
        };
        n += 1;
    }
    (rows, pos)
};
const ROWS: [Row; N * 48] = PACKED.0;
const SIZE: usize = PACKED.1;
static COVERAGE: [u8; SIZE] = {
    let mut data = [0; SIZE];
    let mut n = 0;
    while n < ROWS.len() {
        let row = ROWS[n];
        let mut x = 0;
        while x < row.len as usize {
            data[row.start as usize + x] = SOURCE[n * 48 + row.left as usize + x];
            x += 1;
        }
        n += 1;
    }
    data
};

fn mask(index: usize) -> impl Fn(usize, usize) -> u8 {
    // Index the static table by reference, never copy it onto the guest stack.
    static INDEX: [Row; N * 48] = ROWS;
    let rows = &INDEX.as_chunks::<48>().0[index];
    move |x, y| {
        let row = rows[y];
        let dx = x.wrapping_sub(row.left as usize);
        if dx < row.len as usize {
            COVERAGE[row.start as usize + dx]
        } else {
            0
        }
    }
}

static PARTICLES: &[u8; N * 146] = include_bytes!("../assets/orbital-particles.a8");

impl Canvas<'_> {
    /// Orbital MF9. Keep the same light source on title, search and Orbit tiles.
    /// Limit elevation to the owning control, including on partial repaint.
    pub fn app_tile(&mut self, r: Rect, scale: u32, symbol: Symbol, shadow_clip: Rect) {
        use crate::{blend, rounded_coverage, tokens::dark};

        if !matches!(scale, 1 | 2) || r.width != r.height || !r.width.is_multiple_of(scale) {
            return;
        }
        let (radius, glyph, offset) = match r.width / scale {
            28 => (8, 18, 0),
            32 => (9, 20, 58 * 58),
            40 => (12, 24, 58 * 58 + 62 * 62),
            _ => return,
        };
        self.tile_shadow(r, scale, shadow_clip, offset);
        let Some((left, top, right, bottom)) = self.clipped(r) else {
            return;
        };
        let radius = radius * scale;
        let width = r.width;
        let inset = |d: u32| {
            Rect::new(
                r.x.saturating_add_unsigned(d),
                r.y.saturating_add_unsigned(d),
                width - 2 * d,
                width - 2 * d,
            )
        };
        let inner = inset(scale);
        let shifted = Rect { y: inner.y, ..r };
        // Pixel centres in hundredths of a pixel. The radial stop at 55%
        // of a 120% radius is 66% of the tile width (at most 80 pixels).
        let stop = 66 * width;
        let end = 120 * width;
        for y in top..bottom {
            let dy = (y - r.y) * 100 + 50;
            for x in left..right {
                let coverage = rounded_coverage(r, radius, x, y);
                if coverage == 0 {
                    continue;
                }
                let dx = (x - r.x) * 100 + 50 - 28 * width as i32;
                let distance = ((dx * dx + dy * dy) as u32).isqrt().min(end);
                let mut color = if distance <= stop {
                    blend(0x131b2f, 0x2d3858, (255 * distance / stop) as u8)
                } else {
                    blend(
                        0x080a12,
                        0x131b2f,
                        (255 * (distance - stop) / (end - stop)) as u8,
                    )
                };
                // Combine the two inset layers before applying the outer coverage once.
                let rim = coverage.saturating_sub(rounded_coverage(inner, radius - scale, x, y));
                if rim != 0 {
                    let light = coverage.saturating_sub(rounded_coverage(shifted, radius, x, y));
                    let alpha =
                        |v: u8, opacity: u16| (u16::from(v) * opacity / u16::from(coverage)) as u8;
                    color = blend(0xaabcff, color, alpha(rim, 36));
                    color = blend(0xffffff, color, alpha(light, 51));
                }
                self.blend_pixel(x, y, color, coverage);
            }
        }
        let i = symbol as usize;
        paint(
            self,
            inset((width - glyph * scale) / 2),
            dark::MATERIAL_TILE_FG & 0x00ff_ffff,
            mask(symbol as usize),
            Some(&PARTICLES.as_chunks::<146>().0[i]),
        );
    }

    fn tile_shadow(&mut self, r: Rect, scale: u32, clip: Rect, offset: usize) {
        static MASKS: &[u8; 58 * 58 + 62 * 62 + 70 * 70] =
            include_bytes!("../assets/orbital-shadow.a8");
        let Some((l, t, right, bottom)) = self.clipped(clip) else {
            return;
        };
        let stride = (r.width / scale + 30) as usize;
        let mask = &MASKS[offset..];
        let half = i64::from(r.width / 2);
        // Mirror the quadrant about the centre between pixels. Work in i64
        // until clipped so extreme off-screen origins never wrap on entry.
        let range = |center: i64, start: i32, end: i32| {
            let span = stride as i64 * i64::from(scale) / 2;
            let step = (2 / scale) as usize;
            (i64::from(start).max(center - span)..i64::from(end).min(center + span)).map(move |v| {
                (
                    v as i32,
                    step * (if v < center {
                        center - 1 - v
                    } else {
                        v - center
                    }) as usize,
                )
            })
        };
        let xs = range(i64::from(r.x) + half, l, right);
        let ys = range(i64::from(r.y) + half + i64::from(4 * scale), t, bottom);
        for (y, j) in ys {
            for (x, i) in xs.clone() {
                let k = j * stride + i;
                let alpha = if scale == 2 {
                    mask[k]
                } else {
                    ((u16::from(mask[k])
                        + u16::from(mask[k + 1])
                        + u16::from(mask[k + stride])
                        + u16::from(mask[k + stride + 1])
                        + 2)
                        / 4) as u8
                };
                self.blend_pixel(x, y, 0, alpha);
            }
        }
    }

    /// Render a tinted design symbol in absolute coordinates, including its particle.
    pub fn symbol(&mut self, r: Rect, symbol: Symbol, color: u32) {
        paint(self, r, color, mask(symbol as usize), None);
    }
}

// In a common integer grid a destination pixel spans 48 units, a source
// pixel spans size units. Every footprint has exactly 48 * 48 units of area.
fn spans(pixel: u32, size: u32) -> impl Iterator<Item = (usize, u32)> {
    let start = pixel * 48;
    let end = start + 48;
    (start / size..end.div_ceil(size)).map(move |i| {
        let overlap = end.min((i + 1) * size) - start.max(i * size);
        (i as usize, overlap)
    })
}

fn paint(
    c: &mut Canvas<'_>,
    r: Rect,
    color: u32,
    mask: impl Fn(usize, usize) -> u8,
    particle: Option<&[u8; 146]>,
) {
    if r.width == 0 || r.height == 0 || r.width > 256 || r.height > 256 || !r.intersects(c.bounds())
    {
        return;
    }

    let side = r.width.min(r.height);
    let ox = i64::from(r.x) + (i64::from(r.width) - i64::from(side)) / 2;
    let oy = i64::from(r.y) + (i64::from(r.height) - i64::from(side)) / 2;

    let b = c.bounds();
    let vx0 = ox.max(i64::from(b.x));
    let vy0 = oy.max(i64::from(b.y));
    let vx1 = (ox + i64::from(side)).min(i64::from(b.x) + i64::from(b.width));
    let vy1 = (oy + i64::from(side)).min(i64::from(b.y) + i64::from(b.height));

    for y in vy0..vy1 {
        for x in vx0..vx1 {
            let mut sum = 0;
            let mut dot = 0;
            for (sy, h) in spans((y - oy) as u32, side) {
                for (sx, w) in spans((x - ox) as u32, side) {
                    sum += u32::from(mask(sx, sy)) * w * h;
                    if let Some(pc) = particle {
                        let dx = sx.wrapping_sub(pc[0] as usize);
                        let dy = sy.wrapping_sub(pc[1] as usize);
                        if dx < 12 && dy < 12 {
                            dot += u32::from(pc[2 + dy * 12 + dx]) * w * h;
                        }
                    }
                }
            }
            // Preserve the combined alpha at joins and antialiased edges.
            let ink = if dot != 0 && sum != 0 {
                crate::blend(
                    crate::tokens::dark::MATERIAL_TILE_PC & 0x00ff_ffff,
                    color,
                    ((dot.min(sum) * 255 + sum / 2) / sum) as u8,
                )
            } else {
                color
            };
            c.blend_pixel(x as i32, y as i32, ink, ((sum + 1152) / 2304) as u8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_rows_preserve_every_exported_sample() {
        for (i, glyph) in SOURCE.as_chunks::<2304>().0.iter().enumerate() {
            let at = mask(i);
            for (p, &a) in glyph.iter().enumerate() {
                assert_eq!(at(p % 48, p / 48), a, "symbol {i}, pixel {p}");
            }
        }
        let bytes = SIZE + core::mem::size_of_val(&ROWS);
        assert!(bytes < SOURCE.len() / 2);
        // Keep the mask and its index within eleven compositor pages.
        assert!(bytes <= 11 * 4096, "{bytes} bytes");
    }

    #[test]
    fn files_has_a_folder_tab_divider_and_clear_pocket_at_both_scales() {
        use crate::tokens::dark::contrast_increased::COLOR_TEXT;

        assert_eq!(crate::Icon::Folder.symbol(), Symbol::Files);
        for side in [18, 36] {
            let mut pixels = [0; 36 * 36];
            let r = Rect::new(0, 0, side, side);
            Canvas::new(r, &mut pixels)
                .unwrap()
                .symbol(r, Symbol::Files, COLOR_TEXT);
            // On black, one white ink channel gives coverage on the 24-unit grid.
            let ink =
                |x: u32, y: u32| pixels[((y * side / 24) * side + x * side / 24) as usize] as u8;
            assert!(ink(6, 5) >= 191);
            assert_eq!(ink(16, 5), 0);
            for x in [5, 12, 19] {
                assert!(ink(x, 11) >= 191);
            }
            assert_eq!(ink(10, 14), 0);
            assert!(ink(22, 15) >= 191);
            assert!(ink(12, 20) >= 191);
        }
    }

    #[test]
    fn exact_area_and_centering_even_at_extreme_origins() {
        for side in 1..=256 {
            for x in 0..side {
                let mut total = 0;
                for (i, w) in spans(x, side) {
                    assert!(i < 48 && w > 0);
                    total += w;
                }
                assert_eq!(total, 48);
            }
        }
        let mut pixels = [0; 9];
        let r = Rect::new(i32::MAX - 3, i32::MIN, 3, 3);
        let mut c = Canvas::new(r, &mut pixels).unwrap();
        paint(
            &mut c,
            Rect::new(r.x, r.y, 3, 1),
            0xffffff,
            |_, _| 255,
            None,
        );
        paint(
            &mut c,
            Rect::new(r.x, r.y + 1, 257, 3),
            0xffffff,
            |_, _| 255,
            None,
        );
        assert_eq!(pixels, [0, 0xffffff, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn search_particle_and_antialiasing_survive_tiled_repaint() {
        for size in [16, 23, 24, 31, 48, 62] {
            let r = Rect::new(-8, -6, size, size);
            let mut full = [0; 62 * 62];
            Canvas::new(r, &mut full)
                .unwrap()
                .symbol(r, Symbol::Search, 0xffffff);
            let at = size * 19 / 24;
            assert!(full[(at * size + at) as usize] & 255 > 180);
            assert!(full.iter().any(|&v| v != 0 && v != 0xffffff));
            for x in [0, size / 2] {
                let width = if x == 0 { size / 2 } else { size - x };
                let tile = Rect::new(r.x + x as i32, r.y, width, size);
                let mut part = [0; 62 * 62];
                Canvas::new(tile, &mut part)
                    .unwrap()
                    .symbol(r, Symbol::Search, 0xffffff);
                for y in 0..size {
                    for dx in 0..width {
                        assert_eq!(
                            part[(y * width + dx) as usize],
                            full[(y * size + x + dx) as usize]
                        );
                    }
                }
            }
        }
    }
}
