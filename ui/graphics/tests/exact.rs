//! The quick forms of blending and rounding give exactly what the plain formulas give.
use nieuw_os_graphics::{blend, Canvas, Rect};

fn plain_blend(front: u32, back: u32, alpha: u8) -> u32 {
    let a = u32::from(alpha);
    [0, 8, 16].into_iter().fold(0, |result, shift| {
        let (f, b) = ((front >> shift) & 255, (back >> shift) & 255);
        result | ((f * a + b * (255 - a) + 127) / 255) << shift
    })
}

fn plain_sample(r: Rect, radius: i64, x: i64, y: i64) -> bool {
    let (left, top) = (i64::from(r.x) * 4, i64::from(r.y) * 4);
    let (right, bottom) = (left + i64::from(r.width) * 4, top + i64::from(r.height) * 4);
    if x < left || y < top || x >= right || y >= bottom {
        return false;
    }
    let radius = radius * 4;
    let dx = x - x.clamp(left + radius, right - radius);
    let dy = y - y.clamp(top + radius, bottom - radius);
    dx * dx + dy * dy <= radius * radius
}

fn plain_coverage(r: Rect, radius: u32, stroke: u32, x: i64, y: i64) -> u32 {
    let radius = i64::from(radius.min(r.width / 2).min(r.height / 2));
    let hollow = stroke > 0 && r.width > 2 * stroke && r.height > 2 * stroke;
    let mut coverage = 0;
    for (sx, sy) in [(1, 1), (3, 1), (1, 3), (3, 3)] {
        let (px, py) = (x * 4 + sx, y * 4 + sy);
        let inside = hollow && {
            let s = stroke as i32;
            let inner = Rect::new(
                r.x + s,
                r.y + s,
                r.width - 2 * stroke,
                r.height - 2 * stroke,
            );
            plain_sample(inner, (radius - i64::from(stroke)).max(0), px, py)
        };
        coverage += u32::from(plain_sample(r, radius, px, py) && !inside);
    }
    coverage
}

#[test]
fn blending_is_exact_for_every_value() {
    for alpha in 0..=255u8 {
        for front in 0..=255u32 {
            for back in 0..=255u32 {
                // Different values beside each other show a carry between the channels.
                let (f, b) = (
                    (front * 0x01_01_01) ^ 0xff_00_00,
                    (back * 0x01_01_01) ^ 0x00_00_ff,
                );
                let (f, b) = (f | 0xab00_0000, b | 0xcd00_0000);
                assert_eq!(
                    blend(f, b, alpha),
                    plain_blend(f, b, alpha),
                    "{f:x} {b:x} {alpha}"
                );
            }
        }
    }
}

#[test]
fn rounded_shapes_are_exact() {
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut next = |limit: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state % limit
    };
    const VIEW: Rect = Rect::new(-3, 5, 48, 40);
    for _ in 0..3000 {
        let r = Rect::new(
            next(60) as i32 - 20,
            next(60) as i32 - 10,
            next(50) as u32,
            next(50) as u32,
        );
        let (radius, stroke, alpha) = (next(30) as u32, next(6) as u32, next(256) as u8);
        let mut drawn = vec![0x0012_3456; (VIEW.width * VIEW.height) as usize];
        let mut canvas = Canvas::new(VIEW, &mut drawn).unwrap();
        let alpha = if stroke == 0 {
            canvas.translucent_rounded_rect(r, radius, 0x00fe_dcba, alpha);
            alpha
        } else {
            canvas.stroke_rounded_rect(r, radius, stroke, 0x00fe_dcba);
            255
        };
        for (at, pixel) in drawn.iter().enumerate() {
            let x = i64::from(VIEW.x) + at as i64 % i64::from(VIEW.width);
            let y = i64::from(VIEW.y) + at as i64 / i64::from(VIEW.width);
            let coverage = plain_coverage(r, radius, stroke, x, y) * u32::from(alpha) / 4;
            let want = plain_blend(0x00fe_dcba, 0x0012_3456, coverage as u8);
            assert_eq!(
                *pixel, want,
                "{r:?} radius {radius} stroke {stroke} at {x},{y}"
            );
        }
    }
}

#[test]
fn opaque_rows_match_the_samples_inside_each_tile() {
    const BG: u32 = 0xfe12_3456;
    const FG: u32 = 0xabfe_dcba;
    for (x, y) in [(-9, -4), (i32::MIN, i32::MAX - 8)] {
        let view = Rect::new(x, y, 13, 8);
        for r in [
            Rect::new(x + 2, y + 1, 9, 6),
            Rect::new(x + 5, y, 13, 12),
            Rect::new(x, y, 0, 7),
            Rect::new(x, y + 4, 17, 1),
        ] {
            for radius in [None, Some(0), Some(2), Some(u32::MAX)] {
                let mut pixels = [BG; 13 * 8 + 1];
                let mut canvas = Canvas::new(view, &mut pixels).unwrap();
                match radius {
                    Some(n) => canvas.rounded_rect(r, n, FG),
                    None => canvas.fill_rect(r, FG),
                }
                for (i, &got) in pixels[..13 * 8].iter().enumerate() {
                    let px = i64::from(x) + (i % 13) as i64;
                    let py = i64::from(y) + (i / 13) as i64;
                    let samples = plain_coverage(r, radius.unwrap_or(0), 0, px, py);
                    let want = if samples == 0 {
                        BG
                    } else {
                        plain_blend(FG, BG, (samples * 255 / 4) as u8)
                    };
                    assert_eq!(got, want, "{r:?} {radius:?} at {px},{py}");
                }
                assert_eq!(pixels[13 * 8], BG);
            }
        }
    }
}
