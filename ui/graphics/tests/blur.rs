use nieuw_os_graphics::blur::{
    blur_damage, frost_scratch_len, frost_scratch_len_downsampled, MAX_BLUR_RADIUS,
};
use nieuw_os_graphics::{Canvas, Error, Rect};

fn pattern(width: u32, height: u32, seed: u32) -> Vec<u32> {
    let mut state = seed;
    (0..width * height)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            state >> 8
        })
        .collect()
}

fn channel_sums(pixels: &[u32]) -> [u64; 3] {
    let mut sums = [0u64; 3];
    for p in pixels {
        for (i, shift) in [0, 8, 16].into_iter().enumerate() {
            sums[i] += u64::from((p >> shift) & 255);
        }
    }
    sums
}

fn blurred(width: u32, height: u32, pixels: &[u32], r: Rect, radius: u32) -> Vec<u32> {
    let mut out = pixels.to_vec();
    let mut scratch = vec![0; 8192];
    Canvas::new(Rect::new(0, 0, width, height), &mut out)
        .unwrap()
        .backdrop_blur(r, radius, &mut scratch)
        .unwrap();
    out
}

fn frosted(width: u32, height: u32, pixels: &[u32], r: Rect, corner: u32, blur: u32) -> Vec<u32> {
    let mut out = pixels.to_vec();
    let mut scratch = vec![0; frost_scratch_len(r.width, r.height, corner)];
    Canvas::new(Rect::new(0, 0, width, height), &mut out)
        .unwrap()
        .frosted_rounded_rect(r, corner, blur, 0x10_2030, 150, &mut scratch)
        .unwrap();
    out
}

/// Pixels with any `rounded_rect` coverage sample inside the shape.
fn shape_mask(width: u32, height: u32, r: Rect, corner: u32) -> Vec<bool> {
    let mut mask = vec![0; (width * height) as usize];
    Canvas::new(Rect::new(0, 0, width, height), &mut mask)
        .unwrap()
        .rounded_rect(r, corner, 0xff_ffff);
    mask.into_iter().map(|p| p != 0).collect()
}

fn mirror_x(width: u32, pixels: &[u32]) -> Vec<u32> {
    pixels
        .chunks(width as usize)
        .flat_map(|row| row.iter().rev().copied())
        .collect()
}

fn mirror_y(width: u32, pixels: &[u32]) -> Vec<u32> {
    pixels
        .chunks(width as usize)
        .rev()
        .flatten()
        .copied()
        .collect()
}

#[test]
fn radius_zero_is_identity_and_frost_without_blur_is_translucent() {
    let source = pattern(32, 24, 1);
    let r = Rect::new(3, 2, 25, 19);
    assert_eq!(blurred(32, 24, &source, r, 0), source);
    let mut translucent = source.clone();
    Canvas::new(Rect::new(0, 0, 32, 24), &mut translucent)
        .unwrap()
        .translucent_rounded_rect(r, 6, 0x10_2030, 150);
    assert_eq!(frosted(32, 24, &source, r, 6, 0), translucent);
}

#[test]
fn uniform_colour_is_bit_exact_for_every_radius() {
    let source = vec![0x3c_a5_f1; 40 * 30];
    let mut scratch = vec![0; frost_scratch_len(40, 30, 9)];
    for radius in 1..=MAX_BLUR_RADIUS {
        assert_eq!(
            blurred(40, 30, &source, Rect::new(0, 0, 40, 30), radius),
            source,
            "{radius}"
        );
        let mut out = source.clone();
        Canvas::new(Rect::new(0, 0, 40, 30), &mut out)
            .unwrap()
            .frosted_rounded_rect(Rect::new(2, 1, 36, 27), 9, radius, 0, 0, &mut scratch)
            .unwrap();
        assert_eq!(out, source, "frosted {radius}");
    }
}

#[test]
fn mean_per_channel_is_preserved() {
    let source = pattern(96, 96, 7);
    let out = blurred(96, 96, &source, Rect::new(0, 0, 96, 96), 3);
    let (before, after) = (channel_sums(&source), channel_sums(&out));
    for i in 0..3 {
        let count = 96 * 96;
        assert!(
            before[i].abs_diff(after[i]) <= count,
            "{before:?} {after:?}"
        );
    }
    assert_ne!(out, source);
}

#[test]
fn a_sharp_edge_becomes_a_monotone_ramp() {
    let source: Vec<u32> = (0..64 * 8)
        .map(|i| if i % 64 < 32 { 0 } else { 0xff_ffff })
        .collect();
    let radius = 8;
    let out = blurred(64, 8, &source, Rect::new(0, 0, 64, 8), radius);
    let window = 2 * radius + 1;
    for row in out.chunks(64) {
        assert_eq!(row[0], 0);
        assert_eq!(row[63], 0xff_ffff);
        let blue: Vec<u32> = row.iter().map(|p| p & 255).collect();
        for pair in blue.windows(2) {
            assert!(pair[0] <= pair[1], "{blue:?}");
            assert!(pair[1] - pair[0] <= 255 / window + 2, "{blue:?}");
        }
        assert!(blue[28] > 0 && blue[35] < 255, "{blue:?}");
        // Every channel follows the same ramp.
        assert!(row
            .iter()
            .all(|p| p >> 16 == p & 255 && (p >> 8) & 255 == p & 255));
    }
}

#[test]
fn a_single_bright_pixel_spreads_symmetrically() {
    let mut source = vec![0x08_0808; 41 * 41];
    source[20 * 41 + 20] = 0xff_ffff;
    let out = blurred(41, 41, &source, Rect::new(0, 0, 41, 41), 4);
    assert_eq!(mirror_x(41, &out), out);
    assert_eq!(mirror_y(41, &out), out);
    assert!(out[20 * 41 + 20] < 0xff_ffff && out[20 * 41 + 24] > 0x08_0808);
}

#[test]
fn blur_of_a_mirrored_image_is_the_mirrored_blur() {
    let source = pattern(37, 23, 3);
    let r = Rect::new(0, 0, 37, 23);
    let out = blurred(37, 23, &source, r, 5);
    assert_eq!(
        blurred(37, 23, &mirror_x(37, &source), r, 5),
        mirror_x(37, &out)
    );
    assert_eq!(
        blurred(37, 23, &mirror_y(37, &source), r, 5),
        mirror_y(37, &out)
    );
    let shape = Rect::new(2, 3, 33, 17);
    let out = frosted(37, 23, &source, shape, 7, 5);
    assert_eq!(
        frosted(37, 23, &mirror_x(37, &source), shape, 7, 5),
        mirror_x(37, &out)
    );
    assert_eq!(
        frosted(37, 23, &mirror_y(37, &source), shape, 7, 5),
        mirror_y(37, &out)
    );
}

#[test]
fn pixels_outside_r_are_untouched_and_never_read() {
    let mut source = pattern(30, 20, 5);
    let r = Rect::new(6, 4, 15, 9);
    for (i, p) in source.iter_mut().enumerate() {
        if !r.contains(i as i32 % 30, i as i32 / 30) {
            *p = 0x00_ff00 + i as u32 % 7;
        }
    }
    let out = blurred(30, 20, &source, r, 6);
    for (i, (a, b)) in source.iter().zip(&out).enumerate() {
        if !r.contains(i as i32 % 30, i as i32 / 30) {
            assert_eq!(a, b, "{i}");
        }
    }
    let mut lit = source.clone();
    for (x, y) in [(5, 8), (21, 8), (10, 3), (10, 13)] {
        lit[y * 30 + x] = 0xff_ffff;
    }
    let lit_out = blurred(30, 20, &lit, r, 6);
    for (i, (a, b)) in out.iter().zip(&lit_out).enumerate() {
        if r.contains(i as i32 % 30, i as i32 / 30) {
            assert_eq!(a, b, "{i}");
        }
    }
}

#[test]
fn a_partly_visible_surface_blurs_only_its_clipped_part() {
    let source = pattern(20, 20, 9);
    let mut out = source.clone();
    let mut scratch = vec![0; 14];
    Canvas::new(Rect::new(0, 0, 20, 20), &mut out)
        .unwrap()
        .backdrop_blur(Rect::new(-10, 6, 24, 30), 3, &mut scratch)
        .unwrap();
    assert_eq!(out, blurred(20, 20, &source, Rect::new(0, 6, 14, 14), 3));
    assert_eq!(out[..20 * 6], source[..20 * 6]);
    // Fully outside: nothing to do, any scratch.
    Canvas::new(Rect::new(0, 0, 20, 20), &mut out)
        .unwrap()
        .backdrop_blur(Rect::new(40, 40, 5, 5), 3, &mut [])
        .unwrap();
    let r = Rect::new(-6, -4, 18, 16);
    let clipped = frosted(20, 20, &source, r, 5, 4);
    let mask = shape_mask(20, 20, r, 5);
    for (i, inside) in mask.iter().enumerate() {
        if !inside {
            assert_eq!(clipped[i], source[i], "{i}");
        }
    }
}

#[test]
fn pixels_outside_the_rounded_shape_are_never_written() {
    let (w, h) = (48, 40);
    let source = pattern(w, h, 11);
    for corner in [0, 1, 2, 5, 12, 17, 40] {
        let r = Rect::new(4, 3, 34, 30);
        let mask = shape_mask(w, h, r, corner);
        let out = frosted(w, h, &source, r, corner, 9);
        for (i, inside) in mask.iter().enumerate() {
            if !inside {
                assert_eq!(out[i], source[i], "corner {corner} pixel {i}");
            }
        }
        assert!(!mask[(3 * w + 4) as usize] || corner < 3);
        assert_ne!(out, source);
    }
}

#[test]
fn the_documented_scratch_length_is_always_enough() {
    for (w, h) in [(1, 1), (2, 9), (7, 7), (16, 5), (31, 44), (64, 64)] {
        for corner in [0, 1, 2, 3, 7, 15, 31, 100] {
            let source = pattern(70, 70, w * h + corner);
            let mut out = source.clone();
            let mut scratch = vec![0; frost_scratch_len(w, h, corner)];
            Canvas::new(Rect::new(0, 0, 70, 70), &mut out)
                .unwrap()
                .frosted_rounded_rect(Rect::new(3, 2, w, h), corner, 4, 0, 0, &mut scratch)
                .unwrap();
        }
    }
}

#[test]
fn every_error_leaves_the_canvas_bit_identical() {
    let source = pattern(24, 24, 13);
    let r = Rect::new(2, 2, 20, 16);
    let mut out = source.clone();
    let mut canvas = Canvas::new(Rect::new(0, 0, 24, 24), &mut out).unwrap();
    let mut short = vec![0; 19];
    assert_eq!(canvas.backdrop_blur(r, 3, &mut short), Err(Error::Buffer));
    let mut line = vec![0; 20];
    assert_eq!(
        canvas.backdrop_blur(r, MAX_BLUR_RADIUS + 1, &mut line),
        Err(Error::Geometry)
    );
    let mut frost = vec![0; frost_scratch_len(20, 16, 4)];
    assert_eq!(
        canvas.frosted_rounded_rect(r, 4, MAX_BLUR_RADIUS + 1, 0, 255, &mut frost),
        Err(Error::Geometry)
    );
    assert_eq!(
        canvas.frosted_rounded_rect(r, 4, 3, 0, 255, &mut frost[1..]),
        Err(Error::Buffer)
    );
    assert_eq!(
        canvas.frosted_rounded_rect(Rect::new(0, 0, 2_000_000, 8), 4, 3, 0, 255, &mut frost),
        Err(Error::Geometry)
    );
    assert_eq!(out, source);
    // The exact minimum lengths are accepted.
    let mut canvas = Canvas::new(Rect::new(0, 0, 24, 24), &mut out).unwrap();
    assert_eq!(canvas.backdrop_blur(r, 3, &mut line), Ok(()));
    assert_eq!(
        canvas.frosted_rounded_rect(r, 4, 3, 0, 255, &mut frost),
        Ok(())
    );
    assert_ne!(out, source);
}

#[test]
fn blur_damage_is_the_area_itself() {
    let area = Rect::new(-3, 7, 120, 44);
    for radius in [0, 1, 32, MAX_BLUR_RADIUS] {
        assert_eq!(blur_damage(area, radius), area);
    }
}

#[test]
fn pixel_oracle() {
    let source = pattern(16, 12, 42);
    let checksum = |pixels: &[u32]| {
        pixels.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, p| {
            (hash ^ u64::from(*p)).wrapping_mul(0x0000_0100_0000_01b3)
        })
    };
    let out = blurred(16, 12, &source, Rect::new(1, 1, 14, 10), 2);
    let frost = frosted(16, 12, &source, Rect::new(1, 1, 14, 10), 4, 2);
    assert_eq!(out[5 * 16 + 7], ORACLE_PIXEL);
    assert_eq!(checksum(&out), ORACLE_BLUR);
    assert_eq!(checksum(&frost), ORACLE_FROST);
}
const ORACLE_PIXEL: u32 = 0x81_7783;
const ORACLE_BLUR: u64 = 13_544_559_776_638_262_223;
const ORACLE_FROST: u64 = 11_232_223_957_486_484_560;

/// Direct clamped box sums, three horizontal then three vertical passes.
fn reference(width: usize, height: usize, pixels: &[u32], radius: usize) -> Vec<u32> {
    let mut out = pixels.to_vec();
    let pass = |line: &[u32]| -> Vec<u32> {
        let n = line.len() as isize;
        let len = (2 * radius + 1) as u32;
        (0..n)
            .map(|i| {
                let mut value = 0;
                for shift in [0, 8, 16] {
                    let sum: u32 = (i - radius as isize..=i + radius as isize)
                        .map(|j| (line[j.clamp(0, n - 1) as usize] >> shift) & 255)
                        .sum();
                    value |= ((sum + len / 2) / len) << shift;
                }
                value
            })
            .collect()
    };
    for row in out.chunks_mut(width) {
        for _ in 0..3 {
            let next = pass(row);
            row.copy_from_slice(&next);
        }
    }
    for x in 0..width {
        let mut column: Vec<u32> = (0..height).map(|y| out[y * width + x]).collect();
        for _ in 0..3 {
            column = pass(&column);
        }
        for (y, value) in column.into_iter().enumerate() {
            out[y * width + x] = value;
        }
    }
    out
}

#[test]
fn sliding_sums_match_direct_sums() {
    for (w, h, radius) in [(23, 17, 1), (23, 17, 5), (9, 40, 12), (5, 3, 64), (1, 1, 7)] {
        let source = pattern(w, h, w + radius);
        assert_eq!(
            blurred(w, h, &source, Rect::new(0, 0, w, h), radius),
            reference(w as usize, h as usize, &source, radius as usize),
            "{w}x{h} r{radius}"
        );
    }
}

/// `cargo test --release --test blur -- --ignored --nocapture`
#[test]
#[ignore]
fn bench() {
    use std::time::Instant;
    for (w, h, radius) in [
        (1280, 800, 16),
        (1280, 800, 32),
        (640, 480, 16),
        (1000, 1000, 16),
        (1720, 1216, 32),
        (1720, 1216, 64),
        (2560, 1600, 32),
    ] {
        let source = pattern(w, h, 1);
        let r = Rect::new(0, 0, w, h);
        let frost_r = Rect::new(0, 0, w, h);
        let mut out = source.clone();
        let mut scratch = vec![0; frost_scratch_len(w, h, 24)];
        let rounds = 5;
        let mut canvas = Canvas::new(r, &mut out).unwrap();
        let start = Instant::now();
        for _ in 0..rounds {
            canvas.backdrop_blur(r, radius, &mut scratch).unwrap();
        }
        let blur = start.elapsed() / rounds;
        let start = Instant::now();
        for _ in 0..rounds {
            canvas
                .frosted_rounded_rect(frost_r, 24, radius, 0x10_2030, 150, &mut scratch)
                .unwrap();
        }
        let frost = start.elapsed() / rounds;
        let pixels = u128::from(w * h);
        println!(
            "{w}x{h} r{radius}: backdrop_blur {:.2} ms ({} ns/px), frosted_rounded_rect {:.2} ms ({} ns/px)",
            blur.as_secs_f64() * 1e3,
            blur.as_nanos() / pixels,
            frost.as_secs_f64() * 1e3,
            frost.as_nanos() / pixels,
        );
    }
    for (w, h) in [(1280, 800), (1720, 1216), (2560, 1600)] {
        for factor in [2, 4] {
            let r = Rect::new(0, 0, w, h);
            let mut out = pattern(w, h, 1);
            let mut scratch = vec![0; frost_scratch_len_downsampled(w, h, 24, factor)];
            let rounds = 5;
            let mut canvas = Canvas::new(r, &mut out).unwrap();
            let start = Instant::now();
            for _ in 0..rounds {
                canvas
                    .frosted_rounded_rect_downsampled(
                        r,
                        24,
                        32,
                        0x10_2030,
                        150,
                        factor,
                        &mut scratch,
                    )
                    .unwrap();
            }
            let frost = start.elapsed() / rounds;
            println!(
                "{w}x{h} r32 factor {factor}: frosted_rounded_rect_downsampled {:.2} ms ({} ns/px)",
                frost.as_secs_f64() * 1e3,
                frost.as_nanos() / u128::from(w * h),
            );
        }
    }
}

fn downsampled(
    width: u32,
    height: u32,
    pixels: &[u32],
    r: Rect,
    corner: u32,
    blur: u32,
    factor: u32,
) -> Vec<u32> {
    let mut out = pixels.to_vec();
    let mut scratch = vec![0; frost_scratch_len_downsampled(r.width, r.height, corner, factor)];
    Canvas::new(Rect::new(0, 0, width, height), &mut out)
        .unwrap()
        .frosted_rounded_rect_downsampled(r, corner, blur, 0x10_2030, 150, factor, &mut scratch)
        .unwrap();
    out
}

#[test]
fn downsampled_errors_leave_the_canvas_bit_identical() {
    let source = pattern(24, 24, 17);
    let r = Rect::new(2, 2, 20, 16);
    let mut out = source.clone();
    let mut canvas = Canvas::new(Rect::new(0, 0, 24, 24), &mut out).unwrap();
    let mut big = vec![0; frost_scratch_len_downsampled(4097, 4097, 4, 2)];
    for factor in [0, 1, 3, 8] {
        assert_eq!(
            canvas.frosted_rounded_rect_downsampled(r, 4, 3, 0, 255, factor, &mut big),
            Err(Error::Geometry),
            "factor {factor}"
        );
    }
    for wide in [Rect::new(0, 0, 4097, 8), Rect::new(0, 0, 8, 4097)] {
        assert_eq!(
            canvas.frosted_rounded_rect_downsampled(wide, 4, 3, 0, 255, 2, &mut big),
            Err(Error::Geometry)
        );
    }
    assert_eq!(
        canvas.frosted_rounded_rect_downsampled(r, 4, MAX_BLUR_RADIUS + 1, 0, 255, 2, &mut big),
        Err(Error::Geometry)
    );
    for factor in [2, 4] {
        let len = frost_scratch_len_downsampled(20, 16, 4, factor);
        assert_eq!(
            canvas.frosted_rounded_rect_downsampled(r, 4, 3, 0, 255, factor, &mut big[..len - 1]),
            Err(Error::Buffer)
        );
        // blur 0 checks the scratch too.
        assert_eq!(
            canvas.frosted_rounded_rect_downsampled(r, 4, 0, 0, 255, factor, &mut big[..len - 1]),
            Err(Error::Buffer)
        );
    }
    assert_eq!(out, source);
}

#[test]
fn downsampled_without_blur_is_translucent() {
    let source = pattern(32, 24, 19);
    let r = Rect::new(3, 2, 25, 19);
    let mut translucent = source.clone();
    Canvas::new(Rect::new(0, 0, 32, 24), &mut translucent)
        .unwrap()
        .translucent_rounded_rect(r, 6, 0x10_2030, 150);
    for factor in [2, 4] {
        assert_eq!(downsampled(32, 24, &source, r, 6, 0, factor), translucent);
    }
}

/// Full-coverage pixels are tinted on the small copy before the upsample, so
/// they may differ by 1 per channel from a separate tint pass; arc pixels and
/// everything outside the shape match exactly.
#[test]
fn downsampled_tint_is_within_one_of_a_separate_translucent_pass() {
    let (w, h) = (40, 30);
    let source = pattern(w, h, 23);
    let r = Rect::new(-3, 2, 37, 25);
    for factor in [2, 4] {
        let mut two_pass = source.clone();
        let mut scratch = vec![0; frost_scratch_len_downsampled(r.width, r.height, 7, factor)];
        let mut canvas = Canvas::new(Rect::new(0, 0, w, h), &mut two_pass).unwrap();
        canvas
            .frosted_rounded_rect_downsampled(r, 7, 6, 0, 0, factor, &mut scratch)
            .unwrap();
        canvas.translucent_rounded_rect(r, 7, 0x10_2030, 150);
        let fused = downsampled(w, h, &source, r, 7, 6, factor);
        let mut full = vec![0; (w * h) as usize];
        Canvas::new(Rect::new(0, 0, w, h), &mut full)
            .unwrap()
            .rounded_rect(r, 7, 0xff_ffff);
        for (i, (a, b)) in fused.iter().zip(&two_pass).enumerate() {
            if full[i] == 0xff_ffff {
                for shift in [0, 8, 16] {
                    let (a, b) = ((a >> shift) & 255, (b >> shift) & 255);
                    assert!(a.abs_diff(b) <= 1, "factor {factor} pixel {i}");
                }
            } else {
                assert_eq!(a, b, "factor {factor} arc or outside pixel {i}");
            }
        }
    }
}

#[test]
fn downsampled_uniform_colour_stays_uniform() {
    let source = vec![0x3c_a5_f1; 40 * 30];
    let r = Rect::new(2, 1, 35, 27);
    for factor in [2, 4] {
        let mut scratch = vec![0; frost_scratch_len_downsampled(35, 27, 9, factor)];
        for blur in 1..=MAX_BLUR_RADIUS {
            let mut out = source.clone();
            Canvas::new(Rect::new(0, 0, 40, 30), &mut out)
                .unwrap()
                .frosted_rounded_rect_downsampled(r, 9, blur, 0, 0, factor, &mut scratch)
                .unwrap();
            for (a, b) in out.iter().zip(&source) {
                for shift in [0, 8, 16] {
                    let (a, b) = ((a >> shift) & 255, (b >> shift) & 255);
                    assert!(a.abs_diff(b) <= 1, "factor {factor} blur {blur}");
                }
            }
        }
    }
}

#[test]
fn downsampled_never_writes_outside_the_rounded_shape() {
    let (w, h) = (48, 40);
    let source = pattern(w, h, 29);
    let r = Rect::new(4, 3, 34, 30);
    for factor in [2, 4] {
        for corner in [0, 1, 2, 5, 12, 17, 40] {
            let mask = shape_mask(w, h, r, corner);
            let out = downsampled(w, h, &source, r, corner, 9, factor);
            for (i, inside) in mask.iter().enumerate() {
                if !inside {
                    assert_eq!(
                        out[i], source[i],
                        "factor {factor} corner {corner} pixel {i}"
                    );
                }
            }
            assert_ne!(out, source);
        }
        // Partly visible: the clipped part only.
        let r = Rect::new(-6, -4, 18, 16);
        let mask = shape_mask(20, 20, r, 5);
        let small = pattern(20, 20, 31);
        let out = downsampled(20, 20, &small, r, 5, 4, factor);
        for (i, inside) in mask.iter().enumerate() {
            if !inside {
                assert_eq!(out[i], small[i], "clipped {i}");
            }
        }
    }
}

#[test]
fn downsampled_reads_and_writes_only_inside_r() {
    let mut source = pattern(30, 20, 37);
    let r = Rect::new(6, 4, 15, 9);
    let outside = |i: usize| !r.contains(i as i32 % 30, i as i32 / 30);
    for (i, p) in source.iter_mut().enumerate() {
        if outside(i) {
            *p = 0x00_ff00 + i as u32 % 7;
        }
    }
    let mut lit = source.clone();
    for (x, y) in [(5, 8), (21, 8), (10, 3), (10, 13), (5, 3), (21, 13)] {
        lit[y * 30 + x] = 0xff_ffff;
    }
    for factor in [2, 4] {
        let out = downsampled(30, 20, &source, r, 3, 6, factor);
        let lit_out = downsampled(30, 20, &lit, r, 3, 6, factor);
        for i in 0..out.len() {
            if outside(i) {
                assert_eq!(out[i], source[i], "write {i}");
                assert_eq!(lit_out[i], lit[i], "write lit {i}");
            } else {
                assert_eq!(out[i], lit_out[i], "read {i}");
            }
        }
    }
}

#[test]
fn the_downsampled_scratch_length_is_exact_and_always_enough() {
    assert_eq!(frost_scratch_len_downsampled(2560, 1600, 32, 4), 256_904);
    assert_eq!(
        frost_scratch_len_downsampled(4096, 4096, 0, 0),
        4096 * 4096 + 4096 + 8
    );
    for (w, h) in [(1, 1), (2, 9), (7, 7), (16, 5), (31, 44), (64, 64), (65, 3)] {
        for corner in [0, 1, 2, 3, 7, 15, 31, 100] {
            for factor in [2, 4] {
                let source = pattern(70, 70, w * h + corner);
                let mut out = source.clone();
                let len = frost_scratch_len_downsampled(w, h, corner, factor);
                let (sw, sh) = (w.div_ceil(factor) as usize, h.div_ceil(factor) as usize);
                assert!(len >= sw * sh + sw.max(sh), "{w}x{h}");
                let mut scratch = vec![0; len];
                let mut canvas = Canvas::new(Rect::new(0, 0, 70, 70), &mut out).unwrap();
                let r = Rect::new(3, 2, w, h);
                assert_eq!(
                    canvas.frosted_rounded_rect_downsampled(
                        r,
                        corner,
                        4,
                        0,
                        0,
                        factor,
                        &mut scratch[..len - 1]
                    ),
                    Err(Error::Buffer)
                );
                canvas
                    .frosted_rounded_rect_downsampled(r, corner, 4, 0, 0, factor, &mut scratch)
                    .unwrap();
            }
        }
    }
}

/// A smooth gradient stays within `GRADIENT_TOLERANCE` per channel of the
/// full-resolution blur.
#[test]
fn downsampled_gradient_is_close_to_full_resolution() {
    let (w, h) = (128u32, 96u32);
    let source: Vec<u32> = (0..w * h)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            (x * 255 / (w - 1)) << 16 | (y * 255 / (h - 1)) << 8 | ((x + y) * 255 / (w + h - 2))
        })
        .collect();
    let r = Rect::new(5, 4, 118, 88);
    for factor in [2, 4] {
        for blur in [8, 16, 32] {
            let full = frosted(w, h, &source, r, 12, blur);
            let fast = downsampled(w, h, &source, r, 12, blur, factor);
            let worst = full
                .iter()
                .zip(&fast)
                .flat_map(|(a, b)| [0, 8, 16].map(|s| ((a >> s) & 255).abs_diff((b >> s) & 255)))
                .max()
                .unwrap();
            println!("factor {factor} blur {blur}: max channel difference {worst}");
            assert!(
                worst <= GRADIENT_TOLERANCE,
                "factor {factor} blur {blur}: {worst}"
            );
        }
    }
}
const GRADIENT_TOLERANCE: u32 = 6;
