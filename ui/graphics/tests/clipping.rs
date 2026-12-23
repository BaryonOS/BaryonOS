use nieuw_os_graphics::{Canvas, Font, Icon, Rect, Size, Weight};
#[test]
fn buffer_and_geometry_fail_before_writing() {
    let mut pixels = [0xdead_beef; 255];
    assert!(Canvas::new(Rect::new(0, 0, 32, 8), &mut pixels).is_err());
    assert_eq!(pixels, [0xdead_beef; 255]);
    assert!(Canvas::new(Rect::new(i32::MAX, 0, 1, 1), &mut pixels).is_err());
}
fn scene(c: &mut Canvas<'_>) {
    nieuw_os_graphics::theme::wallpaper(
        c,
        Rect::new(0, 0, 64, 64),
        nieuw_os_graphics::theme::ORBITAAL_LIGHT,
    );
    c.soft_shadow(Rect::new(3, 3, 50, 34), 12, 0x202229, 40)
        .unwrap();
    c.rounded_rect(Rect::new(3, 3, 50, 34), 9, 0x16394c);
    c.stroke_rounded_rect(Rect::new(2, 2, 52, 36), 10, 2, 0x91d4c2);
    c.ellipse(Rect::new(-5, 15, 24, 30), 0xe9b889);
    c.line(-15, 40, 61, 4, 2, 0x4b85bc);
    c.translucent_rounded_rect(Rect::new(10, 20, 40, 30), 8, 0x0b1a24, 180);
    c.icon(Rect::new(32, 12, 24, 24), Icon::Material, 0xffffff, 1);
    c.text(
        2,
        40,
        "Materiaal Café",
        Font::new(Size::Body, Weight::Regular, false),
        0x102030,
    );
}
#[test]
fn tile_rendering_matches_one_scene_without_changing_guard() {
    let mut full = [0; 64 * 64];
    scene(&mut Canvas::new(Rect::new(0, 0, 64, 64), &mut full).unwrap());
    let mut tiles = [0; 64 * 64];
    for y in (0..64).step_by(8) {
        for x in (0..64).step_by(32) {
            let mut tile = [0xabad1dea; 258];
            scene(&mut Canvas::new(Rect::new(x, y, 32, 8), &mut tile[..256]).unwrap());
            assert_eq!(&tile[256..], &[0xabad1dea; 2]);
            for row in 0..8 {
                tiles[((y + row) * 64 + x) as usize..((y + row) * 64 + x + 32) as usize]
                    .copy_from_slice(&tile[row as usize * 32..row as usize * 32 + 32]);
            }
        }
    }
    assert_eq!(full, tiles);
    assert!(full.iter().all(|p| p >> 24 == 0));
}
#[test]
fn extreme_coordinates_and_empty_shapes_are_safe() {
    let mut pixels = [0x123456; 256];
    let mut c = Canvas::new(Rect::new(0, 0, 32, 8), &mut pixels).unwrap();
    c.rounded_rect(
        Rect::new(i32::MIN, i32::MIN, u32::MAX, u32::MAX),
        u32::MAX,
        1,
    );
    c.stroke_rounded_rect(
        Rect::new(i32::MIN, i32::MIN, u32::MAX, u32::MAX),
        u32::MAX,
        u32::MAX,
        1,
    );
    c.ellipse(Rect::new(i32::MIN, i32::MIN, u32::MAX, u32::MAX), 1);
    c.line(i32::MIN, i32::MIN, i32::MAX, i32::MAX, 128, 1);
    c.soft_shadow(Rect::new(i32::MIN, i32::MIN, 1, 1), 64, 1, 255)
        .unwrap();
    c.soft_shadow(
        Rect::new(i32::MAX, i32::MAX, u32::MAX, u32::MAX),
        64,
        1,
        255,
    )
    .unwrap();
    assert!(pixels.iter().all(|p| *p == 0x123456));
}
#[test]
fn invalid_shadow_is_atomic_and_coverage_fades_from_under_the_surface() {
    let mut pixels = [0xffffff; 64 * 64];
    let mut c = Canvas::new(Rect::new(0, 0, 64, 64), &mut pixels).unwrap();
    for (r, spread) in [
        (Rect::new(10, 10, 32, 32), 0),
        (Rect::new(10, 10, 32, 32), 65),
        (Rect::new(10, 10, 0, 32), 12),
    ] {
        assert!(c.soft_shadow(r, spread, 0, 255).is_err());
    }
    assert!(pixels.iter().all(|p| *p == 0xffffff));
    let mut c = Canvas::new(Rect::new(0, 0, 64, 64), &mut pixels).unwrap();
    c.soft_shadow(Rect::new(16, 16, 32, 32), 12, 0, 64).unwrap();
    for y in 0..64 {
        for x in 0..64 {
            let p = pixels[y * 64 + x];
            if (28..36).contains(&x) && (28..36).contains(&y)
                || !(4..60).contains(&x)
                || !(4..60).contains(&y)
            {
                assert_eq!(p, 0xffffff);
            }
        }
    }
    assert!(pixels[20 * 64 + 15] < pixels[20 * 64 + 7]);
    assert!(pixels[20 * 64 + 7] < 0xffffff);
    // A surface drawn 4 px higher leaves no bright strip and no bright corner.
    let mut c = Canvas::new(Rect::new(0, 0, 64, 64), &mut pixels).unwrap();
    c.rounded_rect(Rect::new(16, 12, 32, 32), 10, 0xffffff);
    for (x, y) in [(32, 44), (32, 47), (16, 43), (47, 43)] {
        assert!(pixels[y * 64 + x] <= pixels[48 * 64 + 32], "{x},{y}");
    }
}
#[test]
fn glyphs_and_vectors_have_real_intermediate_coverage() {
    let mut pixels = [0; 64 * 64];
    let mut c = Canvas::new(Rect::new(0, 0, 64, 64), &mut pixels).unwrap();
    c.text(
        0,
        0,
        "Ag",
        Font::new(Size::Title, Weight::Semibold, false),
        0xffffff,
    );
    c.icon(Rect::new(30, 28, 28, 28), Icon::Search, 0xffffff, 2);
    assert!(pixels.iter().any(|p| *p > 0 && *p < 0xffffff));
    assert!(pixels.iter().filter(|p| **p != 0).count() > 100);
}

#[test]
fn translucent_surface_keeps_what_is_behind_it() {
    let mut pixels = [0; 16 * 16];
    let mut c = Canvas::new(Rect::new(0, 0, 16, 16), &mut pixels).unwrap();
    c.clear(0xffffff);
    c.translucent_rounded_rect(Rect::new(0, 0, 16, 16), 4, 0x000000, 128);
    // Centre is half covered, the rounded corner stays untouched.
    assert_eq!(pixels[8 * 16 + 8], 0x7f7f7f);
    assert_eq!(pixels[0], 0xffffff);
}

#[test]
fn wallpaper_handles_screen_heights_smaller_than_fade_divisors() {
    let mut pixels = [0_u32; 8 * 41];
    // Exercises the sky, atmospheric glow, and planet on undersized viewports.
    for &(width, height) in &[
        (1_u32, 1_u32),
        (1, 2),
        (1, 3),
        (1, 6),
        (1, 7),
        (1, 39),
        (8, 39),
        (1, 40),
        (1, 41),
    ] {
        let frame = Rect::new(0, 0, width, height);
        let len = (width * height) as usize;
        let mut canvas = Canvas::new(frame, &mut pixels[..len]).unwrap();
        nieuw_os_graphics::theme::wallpaper(
            &mut canvas,
            frame,
            nieuw_os_graphics::theme::ORBITAAL_LIGHT,
        );
    }
}

#[test]
fn binding_is_clipped_and_independent_of_tile_origin_and_scale() {
    use nieuw_os_graphics::theme::{wallpaper, ORBITAAL_DARK};
    for scale in [1, 2] {
        let screen = Rect::new(-16, 11, 1440 * scale, 900 * scale);
        for (x, y, core) in [
            (878, 198, 0xffe9e5),
            (1296, 477, 0xeaf3ff),
            (605, 630, 0xe8fff1),
        ] {
            let tile = Rect::new(
                screen.x + x * scale as i32 - 16,
                screen.y + y * scale as i32 - 4,
                32,
                8,
            );
            let mut pixels = [0; 256];
            wallpaper(
                &mut Canvas::new(tile, &mut pixels).unwrap(),
                screen,
                ORBITAAL_DARK,
            );
            assert_eq!(pixels[4 * 32 + 16], core);
            for (i, p) in pixels.iter().enumerate() {
                let one = Rect::new(tile.x + i as i32 % 32, tile.y + i as i32 / 32, 1, 1);
                let mut sample = [0];
                wallpaper(
                    &mut Canvas::new(one, &mut sample).unwrap(),
                    screen,
                    ORBITAAL_DARK,
                );
                assert_eq!(*p, sample[0]);
            }
        }
    }
    let mut pixels = [0xdead_beef; 4];
    let mut c = Canvas::new(Rect::new(-1, -1, 2, 2), &mut pixels).unwrap();
    wallpaper(&mut c, Rect::new(0, 0, 1, 1), ORBITAAL_DARK);
    assert_eq!(&pixels[..3], &[0xdead_beef; 3]);
    assert_ne!(pixels[3], 0xdead_beef);
}

#[test]
fn application_tile_preserves_svg_particles_and_clips_only_elevation() {
    use nieuw_os_graphics::icon::orbital::Symbol;
    for scale in [1, 2] {
        let side = 80 * scale;
        let size = (side * side) as usize;
        let full = Rect::new(0, 0, side, side);
        let tile = Rect::new(
            (20 * scale) as i32,
            (20 * scale) as i32,
            40 * scale,
            40 * scale,
        );
        let clip = Rect::new((4 * scale) as i32, 0, 72 * scale, 70 * scale);
        // The 24px glyph starts at (28,28). Sample the Files divider and SVG particles.
        for (symbol, x, y, ink) in [
            (Symbol::Files, 12, 11, 0xdce3f0),
            (Symbol::Notes, 14, 15, 0xe6ebf5),
            (Symbol::Calculator, 14, 16, 0xe6ebf5),
            (Symbol::Settings, 15, 12, 0xe6ebf5),
        ] {
            let mut px = vec![0xffffff; size];
            Canvas::new(full, &mut px)
                .unwrap()
                .app_tile(tile, scale, symbol, clip);
            let at = |x: u32, y: u32| px[((y * side + x) * scale) as usize];
            assert_eq!(at(28 + x, 28 + y), ink);
            assert!(px.contains(&0xdce3f0));
            assert!(at(40, 61) < at(40, 68) && at(40, 68) < at(40, 18));
            assert_eq!(at(40, 70), 0xffffff);
            let strip = Rect::new(0, (60 * scale) as i32, side, 12 * scale);
            let mut row = vec![0xffffff; (strip.width * strip.height) as usize];
            Canvas::new(strip, &mut row)
                .unwrap()
                .app_tile(tile, scale, symbol, clip);
            let start = (strip.y as u32 * side) as usize;
            assert_eq!(&row[..], &px[start..start + row.len()]);
        }
        let mut px = vec![0; size];
        Canvas::new(full, &mut px)
            .unwrap()
            .app_tile(tile, scale, Symbol::Image, clip);
        assert!(px.contains(&0xdce3f0) && !px.contains(&0xe6ebf5));
    }
}

#[test]
fn application_tile_is_clip_invariant() {
    use nieuw_os_graphics::icon::orbital::Symbol;
    fn check_clip(logical: u32, symbol: Symbol) {
        for scale in [1, 2] {
            let width = logical * scale;
            let tile = Rect::new(-7, -1, width, width);
            let mut pixels = [0; 96 * 96];
            Canvas::new(Rect::new(-15, -9, 96, 96), &mut pixels)
                .unwrap()
                .app_tile(tile, scale, symbol, tile);
            let at = |x: u32, y: u32| pixels[((8 + y) * 96 + 8 + x) as usize];
            assert_eq!(at(0, 0), 0);
            assert_eq!(at(width - 1, width - 1), 0);
            let upper = at(width / 3, 3 * scale);
            let lower = at(2 * width / 3, width - 3 * scale);
            assert!(
                upper > lower && lower != 0,
                "gradient {logical} at {scale}x"
            );
            // The 18px and 20px strokes can be entirely antialiased. Compare
            // the complete left edge against the original single-ink SVG on
            // an identical tile. Dot occupies only the centre (x >= 6/24).
            let glyph = match logical {
                28 => 18,
                32 => 20,
                _ => 24,
            } * scale;
            let inset = ((width - glyph) / 2) as i32;
            let mut reference = vec![0; pixels.len()];
            let mut c = Canvas::new(Rect::new(-15, -9, 96, 96), &mut reference).unwrap();
            c.app_tile(tile, scale, Symbol::Dot, tile);
            let edge = |image: &[u32]| {
                let x = 8 + inset as usize;
                image
                    .as_chunks::<96>()
                    .0
                    .iter()
                    .flat_map(|row| row[x..x + (glyph / 4) as usize].iter().copied())
                    .collect::<Vec<_>>()
            };
            assert_ne!(edge(&pixels), edge(&reference));
            let fg = nieuw_os_graphics::tokens::dark::MATERIAL_TILE_FG & 0x00ff_ffff;
            Canvas::new(Rect::new(-15, -9, 96, 96), &mut reference)
                .unwrap()
                .symbol(
                    Rect::new(tile.x + inset, tile.y + inset, glyph, glyph),
                    symbol,
                    fg,
                );
            assert_eq!(edge(&pixels), edge(&reference));
            assert_eq!(pixels.contains(&0xe6ebf5), symbol == Symbol::Notes);
            if glyph >= 24 {
                assert!(pixels.contains(&fg));
            }
            // Recompose in strips whose boundaries cross the rim and the glyph.
            for y in (0..96).step_by(7) {
                for x in (0..96).step_by(17) {
                    let w = 17.min(96 - x);
                    let h = 7.min(96 - y);
                    let mut clipped = [0; 17 * 7 + 1];
                    clipped[w * h] = 0xabad1dea;
                    Canvas::new(
                        Rect::new(x as i32 - 15, y as i32 - 9, w as u32, h as u32),
                        &mut clipped,
                    )
                    .unwrap()
                    .app_tile(tile, scale, symbol, tile);
                    for row in 0..h {
                        let src = (y + row) * 96 + x;
                        assert_eq!(clipped[row * w..row * w + w], pixels[src..src + w]);
                    }
                    assert_eq!(clipped[w * h], 0xabad1dea);
                }
            }
        }
    }
    for logical in [28, 32, 40] {
        check_clip(logical, Symbol::Files);
        check_clip(logical, Symbol::Notes);
    }
    let mut guard = [0xabad1dea; 260];
    let mut c = Canvas::new(Rect::new(0, 0, 16, 16), &mut guard).unwrap();
    for (r, scale) in [
        (Rect::new(0, 0, 28, 28), 0),
        (Rect::new(0, 0, 84, 84), 3),
        (Rect::new(0, 0, 57, 57), 2),
        (Rect::new(0, 0, 28, 40), 1),
        (Rect::new(0, 0, u32::MAX, u32::MAX), 1),
        (Rect::new(i32::MAX, i32::MAX, 28, 28), 1),
        (Rect::new(i32::MIN, i32::MIN, 28, 28), 1),
    ] {
        c.app_tile(r, scale, Symbol::Files, c.bounds());
    }
    assert_eq!(guard, [0xabad1dea; 260]);
}

#[test]
fn coverage_matches_the_rounded_fill() {
    use nieuw_os_graphics::rounded_coverage;
    let tile = Rect::new(-8, -8, 48, 48);
    let frame = Rect::new(-6, -3, 37, 39);
    for radius in [0, 1, 15, u32::MAX] {
        let mut pixels = [0; 48 * 48];
        Canvas::new(tile, &mut pixels)
            .unwrap()
            .rounded_rect(frame, radius, 0xffffff);
        for (i, &color) in pixels.iter().enumerate() {
            let x = tile.x + (i % 48) as i32;
            let y = tile.y + (i / 48) as i32;
            let coverage = rounded_coverage(frame, radius, x, y);
            assert_eq!(color, u32::from(coverage) * 0x010101, "{x},{y} r={radius}");
        }
    }
    assert_eq!(
        rounded_coverage(Rect::new(0, 0, u32::MAX, u32::MAX), u32::MAX, 1, 1),
        0
    );
}
