//! Orbital v2 Binding and Dageraad, in the 1440 × 900 coordinate system of the design board.
//! Only the caller's clipped pixels are visited, including for the Frost strip.
use crate::{blend, tokens::component::dawn, Canvas, Rect};

// Charge positions relative to (926,435), with the corresponding light and core.
const CHARGES: [(i64, i64, u32, u32); 3] = [
    (-48, -237, 0xff7a6c, 0xffe9e5),
    (370, 42, 0x6fb0ff, 0xeaf3ff),
    (-321, 195, 0x5be095, 0xe8fff1),
];

// Semi-axes and centres of the bright dashes before the -7 degree rotation.
const RINGS: [(i64, i64, i64, i64); 3] = [
    (600, 205, -260, -185),
    (410, 136, 252, 107),
    (232, 76, -171, 52),
];

fn light(back: u32, color: u32, power: i64, distance2: i64, radius: i64) -> u32 {
    let r2 = radius * radius;
    if distance2 >= r2 {
        return back;
    }
    let falloff = (r2 - distance2) * 256 / r2;
    blend(color, back, ((power * falloff * falloff) >> 16) as u8)
}

fn pixel(px: i64, py: i64) -> u32 {
    let (x, y) = (px - 926, py - 435);
    let mut c = blend(0x03040a, 0x080a18, (py * 255 / 900) as u8);
    c = light(
        c,
        0x161c42,
        138,
        (px - 115).pow(2) + (py - 54).pow(2) * 2,
        532,
    );
    let centre = x * x + y * y;
    c = light(c, 0x283074, 132, centre + y * y, 714);
    c = light(c, 0xdee6ff, 28, centre, 200);
    let seed = (px as u32).wrapping_mul(2654435761) ^ (py as u32).wrapping_mul(2246822519);
    if seed % 8191 == 1 {
        c = blend(0xcfdcff, c, 60);
    }

    // Inverse rotation. Distance from the implicit ellipse divided by its
    // local gradient gives a narrow antialiased edge without per-pixel roots.
    let u = (x * 1016 - y * 125) >> 10;
    let v = (x * 125 + y * 1016) >> 10;
    for (rx, ry, bx, by) in RINGS {
        if u.abs() > rx + 2 || v.abs() > ry + 2 {
            continue;
        }
        let error = (u * u * ry * ry + v * v * rx * rx - rx * rx * ry * ry).abs();
        let slope = 2 * (u.abs() * ry * ry + v.abs() * rx * rx);
        if error >= 2 * slope {
            continue;
        }
        let along = (u - bx).abs() + (v - by).abs();
        let shine = if rx == 232 {
            (36 - along).max(0) * 2
        } else {
            (220 - along).max(0) / 3 + (120 - 3 * along).max(0)
        };
        let coverage = (256 + shine - error * 256 / slope).clamp(0, 256);
        c = blend(0xdce5ff, c, ((28 + shine) * coverage / 256) as u8);
    }
    for (i, (cx, cy, col, core)) in CHARGES.into_iter().enumerate() {
        let d = (x - cx).pow(2) + (y - cy).pow(2);
        // Quadratic tethers from each charge to the common centre.
        let (axis, extent, across, bend, radius, opacity) = match i {
            0 => (-y, -cy, x, 146, 338, 42),
            1 => (x, cx, y, 208, 388, 54),
            _ => (-x, -cx, y, -125, 360, 32),
        };
        c = light(c, col, opacity, d, radius);
        if (0..=extent).contains(&axis) {
            let t = axis * 1024 / extent;
            let end = if i == 0 { cx } else { cy };
            let delta = (across * 1024 - end * t - bend * t * (1024 - t) / 1024).abs();
            if delta < 3072 {
                let alpha = ((3072 - delta) * t / 24576).min(160);
                c = blend(col, c, alpha as u8);
            }
        }
        c = light(c, col, 145, d, if i == 1 { 38 } else { 34 });
        if d <= 9 {
            c = blend(core, c, if d <= 5 { 255 } else { 152 });
        }
    }
    light(c, 0xffffff, 56, centre, 46)
}

// Dageraad is anchored to the board, not the current damage tile. Use
// sixteenths of a board pixel to keep the fine strokes on a cropped display.
const Q: i64 = 16;

fn radial(back: u32, color: u32, dx: i64, dy: i64, rx: i64, ry: i64) -> u32 {
    if dx.abs() >= rx * Q || dy.abs() >= ry * Q {
        return back;
    }
    let distance = ((dx * Q / rx).pow(2) + (dy * Q / ry).pow(2)) as u32;
    let opacity = (color >> 24) * 256u32.saturating_sub(distance.isqrt()) / 256;
    blend(color, back, opacity as u8)
}

fn dawn_pixel(px: i64, py: i64) -> u32 {
    use dawn::*;
    // The four vertical stops and the five .wall-lt layers, back to front.
    // Radii include the outer transparent stop (72% or 80% where applicable).
    let (a, b, top, bottom) = if py < 252 * Q {
        (SKY_TOP, SKY_HIGH, 0, 252)
    } else if py < 540 * Q {
        (SKY_HIGH, SKY_LOW, 252, 540)
    } else {
        (SKY_LOW, SKY_BOTTOM, 540, i64::from(HEIGHT))
    };
    let mut c = blend(b, a, ((py - top * Q) * 255 / ((bottom - top) * Q)) as u8);
    let (x, y) = (px - 926 * Q, py - 435 * Q);
    c = radial(c, AIR, px - 720 * Q, py + 72 * Q, 960, 416);
    c = radial(c, GREEN, px - 605 * Q, py - 648 * Q, 389, 302);
    c = radial(c, BLUE, px - 1296 * Q, py - 477 * Q, 418, 317);
    c = radial(c, WARM, px - 878 * Q, py - 180 * Q, 374, 245);
    c = radial(c, HAZE, x, y, 320, 240);

    let u = (x * 1016 - y * 125) >> 10;
    let v = (x * 125 + y * 1016) >> 10;
    for (rx, ry, _, _) in RINGS {
        if u.abs() > (rx + 2) * Q || v.abs() > (ry + 2) * Q {
            continue;
        }
        let error = (u * u * ry * ry + v * v * rx * rx - (Q * rx * ry).pow(2)).abs();
        let du = u.abs() * ry * ry;
        let dv = v.abs() * rx * rx;
        if error >= 4 * Q * (du + dv) {
            continue;
        }
        let d = error / (2 * (du * du + dv * dv).isqrt());
        // End points of the SVG pathLength=1000 dashes in the unrotated
        // ellipse frame. Each occupied arc is monotone in u.
        let (half, alpha) = match rx {
            600 => (10, 179),
            410 => (9, 153),
            _ => (8, 140),
        };
        let stroke = |base, ink, half: i64, alpha: i64| {
            let coverage = (half + Q / 2 - d).clamp(0, Q);
            blend(ink, base, (coverage * alpha / Q) as u8)
        };
        c = stroke(c, WHITE, half, alpha);
        if rx == 600 && v < 0 && (-537 * Q..35 * Q).contains(&u) {
            let bright = (-312 * Q..-206 * Q).contains(&u);
            c = stroke(c, WHITE, if bright { 27 } else { 16 }, 255);
        } else if rx == 410 && v > 0 && (98 * Q..390 * Q).contains(&u) {
            c = stroke(c, BLUE_BOND, 11, 89);
            if (225 * Q..278 * Q).contains(&u) {
                c = stroke(c, WHITE, 24, 255);
            }
        }
    }

    for (i, (cx, cy, _, _)) in CHARGES.into_iter().enumerate() {
        let (dx, dy) = (x - cx * Q, y - cy * Q);
        // Invert the monotone coordinate of each board quadratic. The other
        // coordinate is evaluated at that same t (0..1024).
        let (along, across, b, a, control, end, bond, glow, r) = match i {
            0 => (dy, dx, 204, 33, 97i64, 48i64, RED_BOND, RED_GLOW, 40),
            1 => (-dx, dy, 372, -2, 83, -42, BLUE_BOND, BLUE_GLOW, 42),
            _ => (dx, dy, 190, 131, -160, -195, GREEN_BOND, GREEN_GLOW, 40),
        };
        if (0..=(b + a) * Q).contains(&along)
            && across.abs() < (end.abs().max(control.abs()) + 3) * Q
        {
            let root = ((b * b * Q + 4 * a * along) * 256).isqrt();
            let t = along * 8192 / (b * 64 + root);
            let line = (2 * control * (1024 - t) + end * t) * t * Q / (1024 * 1024);
            let d = (across - line).abs();
            if d < 36 {
                let slope = (control * (1024 - t) + (end - control) * t).abs() / (root / 4);
                let half = 14 + (7 * slope * slope / 1024).min(14);
                let coverage = (half + Q / 2 - d).clamp(0, Q);
                let gy = if i == 0 { -255 } else { cy };
                let fade = ((x * cx + y * gy) * 100 / ((cx * cx + gy * gy) * Q) - 15).clamp(0, 85);
                c = blend(
                    bond,
                    c,
                    ((bond >> 24) as i64 * fade * coverage / (85 * Q)) as u8,
                );
            }
        }
        c = radial(c, glow, dx, dy, r, r);
        if dx.abs() < 4 * Q && dy.abs() < 4 * Q {
            let d = (dx * dx + dy * dy).isqrt();
            c = blend(WHITE, c, ((62 - d) * 16).clamp(0, 255) as u8);
        }
    }
    c
}

pub(super) fn wallpaper(canvas: &mut Canvas<'_>, screen: Rect, light_theme: bool) {
    let (w, h) = (i64::from(screen.width), i64::from(screen.height));
    let (bw, bh) = (i64::from(dawn::WIDTH), i64::from(dawn::HEIGHT));
    let (source, display) = if w * bh >= h * bw { (bw, w) } else { (bh, h) };
    let cover = |at: i64, size: i64, extent: i64| {
        extent * Q / 2 + (2 * at + 1 - size) * source * Q / (2 * display)
    };
    #[cfg(feature = "text-probe")]
    let drawn = crate::probe::Backdrop::of(screen.width, screen.height, light_theme);
    let b = canvas.bounds();
    #[cfg(feature = "text-probe")]
    if b == screen && drawn.copy_full(canvas.pixels) {
        return;
    }
    for dy in 0..b.height {
        let y = b.y.saturating_add(dy as i32);
        for dx in 0..b.width {
            let x = b.x.saturating_add(dx as i32);
            if screen.contains(x, y) {
                // Containment guarantees nonzero extents and bounds every
                // subsequent product independently of screen origin and size.
                let dx = i64::from(x) - i64::from(screen.x);
                let dy = i64::from(y) - i64::from(screen.y);
                let color = || {
                    if light_theme {
                        dawn_pixel(cover(dx, w, bw), cover(dy, h, bh))
                    } else {
                        pixel(dx * bw / w, dy * bh / h)
                    }
                };
                #[cfg(feature = "text-probe")]
                let color = || drawn.pixel((dy * w + dx) as usize, color);
                let color = color();
                canvas.pixel(x, y, color);
            }
        }
    }
}
