//! Exact raster contracts for the native compositor's opaque-body shortcut.
//! The reference is the full composite path, which skips only what a window hides; the last
//! test compares that with a picture in one piece. This is not a timing benchmark.
use nieuw_os_graphics::{text::labels::UI, Rect};
use nieuw_os_window_session::{
    scene::{Damage, Scene, MAX_PIXELS},
    settings::{self, Theme},
    shell::Page,
};

fn backing() -> Vec<u32> {
    (0..MAX_PIXELS)
        .map(|i| (i as u32).wrapping_mul(0x045d_9f3b) ^ ((i as u32) >> 8) | 0xab00_0000)
        .collect()
}

fn compare(scene: &Scene, rectangle: Rect, backing: &[u32]) {
    let count = (rectangle.width * rectangle.height) as usize;
    let mut fast = vec![0x8765_4321; count + 4];
    let mut reference = fast.clone();
    let actual = scene.render(rectangle, &mut fast, backing);
    let expected = scene.render_reference(rectangle, &mut reference, backing);
    assert_eq!(actual, expected, "error differs for {rectangle:?}");
    if actual.is_ok() {
        assert_eq!(fast, reference, "pixels differ for {rectangle:?}");
    }
    assert_eq!(&fast[count..], &[0x8765_4321; 4]);
    assert_eq!(&reference[count..], &[0x8765_4321; 4]);
}

#[test]
fn horizon_titles_draw_plain_app_symbols_at_both_scales() {
    use nieuw_os_graphics::{icon::orbital::Symbol, theme::rgb, tokens::dark, Canvas};
    let backing = backing();
    for (w, h, s) in [(1280, 720, 1), (1920, 1080, 2)] {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        for (index, symbol) in [Symbol::Files, Symbol::Calculator].into_iter().enumerate() {
            scene.select(1 - index).unwrap();
            let frame = scene.frame(index);
            let area = Rect::new(
                frame.x + 17 * s as i32,
                frame.y + 10 * s as i32,
                18 * s,
                18 * s,
            );
            let mut pixels = vec![0; (area.width * area.height) as usize];
            scene.render(area, &mut pixels, &backing).unwrap();
            let mut expected = vec![rgb(dark::HORIZON_BG); pixels.len()];
            Canvas::new(area, &mut expected).unwrap().symbol(
                area,
                symbol,
                rgb(dark::HORIZON_MUTED),
            );
            assert!(pixels == expected, "window {index} at scale {s}");
        }
    }
}

#[test]
fn title_control_feedback() {
    let backing = backing();
    for (width, height, scale) in [(1280, 720, 1), (1920, 1080, 2)] {
        let mut scene = Scene::new(width, height, scale, [1, 2]).unwrap();
        scene.select(0).unwrap();
        let button = scene.close_button(0);
        let x = button.x as u32 + button.width / 2;
        let y = button.y as u32 + button.height / 2;
        // Sample an interior pixel away from the glyph and cursor.
        let sample = Rect::new(
            button.x + 7 * scale as i32,
            button.y + 12 * scale as i32,
            1,
            1,
        );
        let pixel = |scene: &Scene| {
            let mut pixels = [0];
            scene.render(sample, &mut pixels, &backing).unwrap();
            pixels[0]
        };
        scene.mouse(0, 0, false, false).unwrap();
        let normal = pixel(&scene);
        scene.mouse(x, y, false, false).unwrap();
        let hover = pixel(&scene);
        scene.mouse(x, y, true, true).unwrap();
        let pressed = pixel(&scene);
        // Leave while held, then release outside: the press is cancelled.
        scene.mouse(0, 0, false, true).unwrap();
        scene.mouse(0, 0, false, false).unwrap();
        let cancelled = pixel(&scene);
        assert_eq!(scene.take_close_request(), None);
        assert_ne!(
            pressed, hover,
            "press did not change hover at scale {scale}"
        );
        assert_ne!(hover, normal, "hover tint missing at scale {scale}");
        assert_ne!(pressed, normal, "pressed tint missing at scale {scale}");
        assert_eq!(
            cancelled, normal,
            "pixel not restored after cancelled press at scale {scale}"
        );
    }
}

#[test]
fn title_control_damage_follows_ownership_even_without_motion() {
    use nieuw_os_window_session::scene::Damage;

    fn covers(damage: &mut Damage, button: Rect) {
        let mut area = 0;
        while let Some(tile) = damage.next_tile() {
            let w = (tile.x + tile.width as i32).min(button.x + button.width as i32)
                - tile.x.max(button.x);
            let h = (tile.y + tile.height as i32).min(button.y + button.height as i32)
                - tile.y.max(button.y);
            area += w.max(0) * h.max(0);
        }
        assert_eq!(area as u32, button.width * button.height);
    }

    for (width, height, scale) in [(1280, 720, 1), (1920, 1080, 2)] {
        let mut scene = Scene::new(width, height, scale, [1, 2]).unwrap();
        let mut damage = Damage::new(width, height).unwrap();
        scene.select(0).unwrap();
        let button = scene.close_button(0);
        let x = button.x as u32 + 20 * scale;
        let y = button.y as u32 + 16 * scale;
        scene.update_pointer(x, y, &mut damage);
        covers(&mut damage, button);
        damage.track_title_controls(&scene);
        assert!(!damage.has_pending());
        assert!(scene.palette_open());
        damage.track_title_controls(&scene);
        covers(&mut damage, button);
        assert!(scene.palette_close());
        damage.track_title_controls(&scene);
        covers(&mut damage, button);
        scene
            .mouse_with_damage(x, y, true, true, &mut damage)
            .unwrap();
        covers(&mut damage, button);
        scene
            .mouse_with_damage(0, 0, false, true, &mut damage)
            .unwrap();
        covers(&mut damage, button);
        scene
            .mouse_with_damage(0, 0, false, false, &mut damage)
            .unwrap();
        while damage.next_tile().is_some() {}

        // Cover the target with another window's body. A stationary pointer
        // must never light up the control underneath.
        scene.windows[1].body.x = x as i32 - 40;
        scene.windows[1].body.y = y as i32 - 10;
        scene.select(1).unwrap();
        scene.pointer = (x, y);
        damage.track_title_controls(&scene);
        assert!(!damage.has_pending());
        scene.select(0).unwrap();
        damage.track_title_controls(&scene);
        covers(&mut damage, button);
    }
}

#[test]
fn rounded_frame_preserves_the_full_app_surface_and_owns_its_margins() {
    const APP: u32 = 0x00ff_00ff;
    let backing = vec![APP; MAX_PIXELS];
    for (width, height, scale) in [(1280, 720, 1), (1920, 1080, 2)] {
        let mut scene = Scene::new(width, height, scale, [1, 2]).unwrap();
        scene.select(0).unwrap();
        scene.pointer = (0, 0);
        let body = scene.windows[0].body;
        let frame = scene.frame(0);
        let mut pixels = vec![0; (body.width * body.height) as usize];
        scene.render_reference(body, &mut pixels, &backing).unwrap();
        assert!(pixels.iter().all(|&pixel| pixel == APP));
        let bottom = body.y + body.height as i32 - 1;
        let right = body.x + body.width as i32 - 1;
        for x in [body.x, (body.x + right) / 2, right] {
            for y in [body.y, bottom] {
                scene.pointer = (0, 0);
                compare(&scene, Rect::new(x, y, 1, 1), &backing);
                assert_eq!(
                    scene.mouse(x as u32, y as u32, true, true).unwrap(),
                    Some(0)
                );
                scene.mouse(x as u32, y as u32, false, false).unwrap();
            }
        }
        // A transparent corner or a painted margin must never send an
        // out-of-bounds press, even with a second window underneath.
        let edge = frame.y + frame.height as i32 - 1;
        let original = scene.windows[1].body;
        for (x, y) in [
            (frame.x, edge),
            (frame.x + frame.width as i32 - 1, edge),
            (frame.x, bottom - 40),
            ((body.x + right) / 2, edge),
        ] {
            scene.pointer = (0, 0);
            let rect = Rect::new(x, y, 1, 1);
            compare(&scene, rect, &backing);
            let mut tile = [0];
            scene.render(rect, &mut tile, &backing).unwrap();
            assert_ne!(tile[0], APP, "app pixel at frame edge {rect:?}");
            let peer = &mut scene.windows[1].body;
            peer.x = (x - peer.width as i32 / 2).max(8);
            peer.y = edge + 2 - peer.height as i32;
            assert!(peer.contains(x, y));
            for (down, held) in [(true, true), (false, true), (false, false)] {
                assert_eq!(scene.mouse(x as u32, y as u32, down, held).unwrap(), None);
                assert_eq!(scene.focused, 0);
            }
            scene.windows[1].body = original;
        }
    }
}

#[test]
fn opaque_tiles_match_composite_at_both_scales_focuses_and_overlaps() {
    let pixels = backing();
    for (width, height, scale) in [(1280, 720, 1), (1920, 1080, 2)] {
        for focus in 0..2 {
            for moved in [false, true] {
                let mut scene = Scene::new(width, height, scale, [1, 2]).unwrap();
                if moved {
                    // Overlap the bodies and put their lower rows near the
                    // dock, within the same bounds used by title dragging.
                    scene.windows[1].body.x = scene.windows[0].body.x + 40 * scale as i32;
                    for window in &mut scene.windows {
                        window.body.y = (height - window.body.height - 72 * scale) as i32;
                    }
                }
                scene.select(focus).unwrap();
                let body = scene.windows[focus].body;
                for pointer_on_body in [false, true] {
                    scene.pointer = if pointer_on_body {
                        (body.x as u32 + 20 * scale, body.y as u32 + 20 * scale)
                    } else {
                        (0, 0)
                    };
                    // Interior fast tiles, partial tiles, and each body edge.
                    let rectangles = [
                        Rect::new(body.x + 8, body.y + 8, 32, 8),
                        Rect::new(body.x + 32, body.y + 24, 17, 5),
                        Rect::new(
                            body.x + body.width as i32 - 13,
                            body.y + body.height as i32 - 5,
                            13,
                            5,
                        ),
                        Rect::new(body.x - 1, body.y + 8, 32, 8),
                        Rect::new(body.x + body.width as i32 - 16, body.y + 8, 32, 8),
                        Rect::new(body.x + 32, body.y - 4, 32, 8),
                        Rect::new(body.x + 32, body.y + body.height as i32 - 4, 32, 8),
                        Rect::new(
                            scene.pointer.0 as i32 - 4,
                            scene.pointer.1 as i32 - 4,
                            32,
                            8,
                        ),
                        Rect::new(scene.dock().x, scene.dock().y, 32, 8),
                    ];
                    for rectangle in rectangles {
                        compare(&scene, rectangle, &pixels);
                    }
                    // Exercise every sub-tile position over a patch including
                    // the cursor and, when moved, another window underneath.
                    for y in (0..40).step_by(7) {
                        for x in (0..80).step_by(13) {
                            compare(&scene, Rect::new(body.x + x, body.y + y, 32, 8), &pixels);
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn optimized_path_preserves_short_backing_buffer_and_geometry_errors() {
    let pixels = backing();
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    scene.pointer = (0, 0);
    for focus in 0..2 {
        scene.select(focus).unwrap();
        let window = scene.windows[focus];
        let rectangle = Rect::new(window.body.x + 32, window.body.y + 32, 32, 8);
        let end = window.offset + (window.body.width * window.body.height) as usize;
        compare(&scene, rectangle, &pixels[..end - 1]);
        let mut short = [0; 255];
        let mut reference = short;
        assert!(scene.render(rectangle, &mut short, &pixels).is_err());
        assert_eq!(
            scene.render(rectangle, &mut short, &pixels),
            scene.render_reference(rectangle, &mut reference, &pixels)
        );
        for invalid in [
            Rect::new(0, 0, 0, 8),
            Rect::new(0, 0, 32, 0),
            Rect::new(i32::MAX, 0, 32, 8),
        ] {
            compare(&scene, invalid, &pixels);
        }
    }
}

/// Presses the first of `labels` that is on the page.
fn click(scene: &mut Scene, labels: &[&str]) {
    let (w, h, s) = (scene.width, scene.height, scene.scale);
    let controls = scene.shell.controls(w, h, s);
    let found = |label| controls.iter().flatten().find(|c| c.label == label);
    let b = labels
        .iter()
        .find_map(|l| found(*l))
        .expect(labels[0])
        .bounds;
    let p = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
    scene.shell.mouse(p, true, true, w, h, s);
    scene.shell.mouse(p, false, false, w, h, s);
}

/// A tile that one window hides is drawn without what is below it. No window hides the whole
/// screen, so a picture made in one piece draws everything.
fn compare_tiles(scene: &Scene, backing: &[u32], what: &str) {
    let (width, height) = (scene.width, scene.height);
    let mut whole = vec![0; (width * height) as usize];
    scene
        .render_reference(Rect::new(0, 0, width, height), &mut whole, backing)
        .unwrap();
    for y in (0..height).step_by(8) {
        for x in (0..width).step_by(32) {
            let tile = Rect::new(x as i32, y as i32, 32.min(width - x), 8.min(height - y));
            // A colour that no theme uses shows a pixel that nothing painted.
            let mut pixels = vec![0x00ff_00ff; (tile.width * tile.height) as usize];
            scene.render(tile, &mut pixels, backing).unwrap();
            for (row, line) in pixels.chunks(tile.width as usize).enumerate() {
                let at = ((y + row as u32) * width + x) as usize;
                assert!(
                    line == &whole[at..at + line.len()],
                    "{what}: tile {x},{y} row {row}"
                );
            }
        }
    }
}
#[test]
fn what_a_window_hides_changes_no_pixel() {
    let backing = backing();
    let same = |scene: &Scene, what: &str| compare_tiles(scene, &backing, what);
    for (width, height, scale) in [(1280, 720, 1), (1920, 1080, 2)] {
        let mut scene = Scene::new(width, height, scale, [1, 2]).unwrap();
        let mut damage = Damage::new(width, height).unwrap();
        for theme in [Theme::Dark, Theme::Light, Theme::Contrast] {
            if scene.shell.settings().theme() != theme {
                scene.shell.open(Page::Settings);
                let accessibility = settings::categories(&UI)[8].0;
                click(&mut scene, &[accessibility]);
                // A small page has one button that goes to the next theme.
                let next = if theme == Theme::Light {
                    UI.light()
                } else {
                    UI.contrast()
                };
                click(&mut scene, &[next, UI.dark(), UI.light()]);
                scene.shell.open(Page::Desktop);
            }
            assert_eq!(scene.shell.settings().theme(), theme);
            for front in [0, 1] {
                scene.select(front).unwrap();
                same(&scene, &format!("{theme:?}, window {front} in front"));
            }
        }
        // The front window over the other one, with its corners inside it.
        let (frame, other) = (scene.frame(1), scene.frame(0));
        let (x, y) = ((frame.x + 90) as u32, (frame.y + 15) as u32);
        scene.mouse(x, y, true, true).unwrap();
        let to = (other.x + 200, other.y + 90);
        scene.mouse(to.0 as u32, to.1 as u32, false, true).unwrap();
        scene.mouse(to.0 as u32, to.1 as u32, false, false).unwrap();
        assert!(scene.frame(1).x < frame.x, "the window did not move");
        same(&scene, "one window over the other");
        scene.retire_leaf(1, &mut damage).unwrap();
        same(&scene, "a stopped app over the other");
        scene.minimize(1, &mut damage).unwrap();
        same(&scene, "one window hidden");
    }
}

#[test]
fn overview_tiles_match_the_whole_desktop_including_card_edges() {
    let backing = backing();
    for (width, height, scale, count) in [(800, 500, 1, 5), (1920, 1080, 1, 5), (1920, 1080, 2, 2)]
    {
        let mut scene = Scene::with_apps(width, height, scale, &[1, 2, 3, 4, 5][..count]).unwrap();
        let mut damage = Damage::new(width, height).unwrap();
        scene.shell.open(Page::Desktop);
        scene.show_windows(&mut damage);
        assert!(scene.switcher_is_open());
        let bounds = scene.switcher_bounds();
        let inside = Rect::new(bounds.x + 1, bounds.y + 1, 32, 8);
        assert!(scene.render(inside, &mut [0; 256], &backing[..1]).is_err());
        compare_tiles(&scene, &backing, "open windows");
    }
}
