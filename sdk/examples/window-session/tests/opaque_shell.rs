//! Exact host raster/damage contracts. No VM, display or latency acceptance.
use nieuw_os_graphics::Rect;
use nieuw_os_window_session::{
    clipboard::Broker,
    input::Queue,
    scene::{Damage, Scene, MAX_PIXELS},
    settings::Theme,
    shell::Page,
};

const PAGES: [Page; 9] = [
    Page::Lock,
    Page::Users,
    Page::Auth,
    Page::Unlocking,
    Page::Desktop,
    Page::Search,
    Page::Settings,
    Page::Session,
    Page::Capability,
];

fn backing() -> Vec<u32> {
    (0..MAX_PIXELS)
        .map(|i| (i as u32).wrapping_mul(0x045d_9f3b) & 0x00ff_ffff)
        .collect()
}
fn full(scene: &Scene) -> Rect {
    Rect::new(0, 0, scene.width, scene.height)
}
fn reference(scene: &Scene, backing: &[u32]) -> Vec<u32> {
    let mut pixels = vec![0x1234_5678; (scene.width * scene.height) as usize];
    scene
        .render_reference(full(scene), &mut pixels, backing)
        .unwrap();
    pixels
}
fn assert_screen(actual: &[u32], expected: &[u32], context: &str) {
    assert_eq!(actual.len(), expected.len());
    let mismatch = actual.iter().zip(expected).position(|(a, b)| a != b);
    assert!(
        mismatch.is_none(),
        "{context}: first differing pixel {mismatch:?}"
    );
}
fn repaint(scene: &Scene, backing: &[u32], damage: &mut Damage, screen: &mut [u32]) -> usize {
    let mut count = 0;
    while let Some(r) = damage.next_tile() {
        let mut pixels = [0x98ab_cdef; 260];
        scene.render(r, &mut pixels, backing).unwrap();
        let length = (r.width * r.height) as usize;
        assert_eq!(&pixels[length..], &[0x98ab_cdef; 260][length..]);
        for row in 0..r.height as usize {
            let start = (r.y as usize + row) * scene.width as usize + r.x as usize;
            screen[start..start + r.width as usize]
                .copy_from_slice(&pixels[row * r.width as usize..(row + 1) * r.width as usize]);
        }
        count += 1;
    }
    count
}
fn compare_tile(scene: &Scene, r: Rect, backing: &[u32]) {
    let count = (r.width * r.height) as usize;
    let mut fast = vec![0x9876_5432; count + 4];
    let mut slow = fast.clone();
    let actual = scene.render(r, &mut fast, backing);
    let expected = scene.render_reference(r, &mut slow, backing);
    assert_eq!(actual, expected, "error differs at {r:?}");
    if actual.is_ok() {
        assert_eq!(fast, slow, "raster differs at {r:?}");
    }
    assert_eq!(&fast[count..], &[0x9876_5432; 4]);
    assert_eq!(&slow[count..], &[0x9876_5432; 4]);
}

#[test]
fn opaque_shortcut_preserves_every_page_scale_focus_pointer_and_hidden_backing() {
    let pixels = backing();
    for (w, h, scale) in [
        (1280, 720, 1),
        (1440, 900, 1),
        (1024, 768, 1),
        (1920, 1080, 1),
        (1920, 1080, 2),
    ] {
        let mut scene = Scene::new(w, h, scale, [1, 2]).unwrap();
        scene.shell.set_clock(Some(1_793_649_600));
        for page in PAGES {
            scene.shell.open(page);
            let panel = scene.shell.panel(w, h, scale);
            for focus in 0..2 {
                scene.select(focus).unwrap();
                scene.shell.hidden[..2].copy_from_slice(&[focus == 1, focus == 0]);
                for pointer in [(0, 0), (w - 1, h - 1), (w / 2, h / 2)] {
                    scene.pointer = pointer;
                    for r in [
                        Rect::new(0, 0, 32, 8),
                        Rect::new(20, (44 * scale - 4) as i32, 32, 8),
                        Rect::new(panel.x, panel.y, 32, 8),
                        Rect::new(panel.x + 28, panel.y + 24, 32, 8),
                        Rect::new(panel.x + panel.width as i32 - 16, panel.y + 12, 32, 8),
                        Rect::new(w as i32 / 2, h as i32 - 64, 32, 8),
                        Rect::new(pointer.0 as i32 - 4, pointer.1 as i32 - 4, 32, 8),
                    ] {
                        compare_tile(&scene, r, &pixels);
                    }
                }
            }
        }
    }
}

#[test]
fn cover_shortcut_keeps_short_buffers_and_backing_geometry_errors() {
    let pixels = backing();
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    scene.shell.lock();
    let body = scene.windows[0];
    let r = Rect::new(body.body.x + 8, body.body.y + 8, 32, 8);
    let end = body.offset + (body.body.width * body.body.height) as usize;
    compare_tile(&scene, r, &pixels[..end - 1]);
    let mut short = [0x1234_5678; 255];
    let before = short;
    assert!(scene.render(r, &mut short, &pixels).is_err());
    assert_eq!(short, before);
    for r in [Rect::new(0, 0, 0, 8), Rect::new(i32::MAX, 0, 32, 8)] {
        compare_tile(&scene, r, &pixels);
    }
    // A moved window shadow can extend past the viewport; retain the original
    // composite behavior instead of incorrectly treating those pixels as cover.
    scene.windows[0].body.x = (scene.width - scene.windows[0].body.width) as i32;
    compare_tile(&scene, Rect::new(1276, body.body.y, 8, 8), &pixels);
}

#[test]
fn panel_damage_matches_complete_frame_for_every_transition_with_clock_and_pointer() {
    let pixels = backing();
    for (w, h, scale) in [(1280, 720, 1), (1024, 768, 1), (1920, 1080, 2)] {
        let mut scene = Scene::new(w, h, scale, [1, 2]).unwrap();
        scene.shell.set_clock(Some(1_793_649_600));
        scene.shell.open(Page::Lock);
        let mut screen = reference(&scene, &pixels);
        for page in PAGES
            .into_iter()
            .chain([Page::Users, Page::Lock, Page::Desktop])
            .chain([
                Page::Session,
                Page::Capability,
                Page::Session,
                Page::Launcher,
            ])
        {
            let was_blocked = scene.shell.blocks_apps();
            let was_hidden = scene.shell.hidden;
            let was_panel = scene.shell.panel(w, h, scale);
            scene.shell.open(page);
            let mut damage = Damage::new(w, h).unwrap();
            scene.mark_shell_damage((was_blocked, was_hidden, was_panel), &mut damage);
            // The native loop does this in every turn.
            scene
                .revoke_new_cover(
                    &mut damage,
                    [&mut None, &mut None],
                    &mut [1, 2].map(|id| Queue::new(id, id, 1).unwrap()),
                    &mut Broker::new(),
                )
                .unwrap();
            damage.mark(scene.pointer_bounds());
            scene.pointer = if scene.pointer.0 == 1 {
                (w - 5, h - 5)
            } else {
                (1, 1)
            };
            damage.mark(scene.pointer_bounds());
            // The native loop independently marks the status bar on RTC change.
            scene.shell.set_clock(Some(1_793_649_660));
            scene.mark_clock_damage(&mut damage);
            repaint(&scene, &pixels, &mut damage, &mut screen);
            let expected = reference(&scene, &pixels);
            assert_screen(
                &screen,
                &expected,
                &format!("transition to {page:?} at {w}x{h}@{scale}"),
            );
            // A minute later only the clocks change, also the one in the dimmed Orbit.
            scene.shell.set_clock(Some(1_793_649_600));
            scene.mark_clock_damage(&mut damage);
            repaint(&scene, &pixels, &mut damage, &mut screen);
            assert_screen(
                &screen,
                &reference(&scene, &pixels),
                &format!("clock on {page:?} at {w}x{h}@{scale}"),
            );
        }
    }
}

#[test]
fn repeated_top_damage_cannot_starve_the_rest_of_a_lock_cover() {
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    let mut damage = Damage::new(scene.width, scene.height).unwrap();
    scene.shell.lock();
    damage.mark(full(&scene));

    // The compositor presents at most 32 tiles per turn. Re-dirty the top
    // strip before every turn, even while the first cover is still pending.
    let mut covered = [false; 40 * 90];
    for i in 0..covered.len() {
        if i % 32 == 0 {
            damage.mark(Rect::new(0, 0, 1024, 8));
        }
        let r = damage.next_tile().unwrap();
        covered[(r.y / 8 * 40 + r.x / 32) as usize] = true;
    }
    assert!(covered.iter().all(|&painted| painted));
    // The newer marks behind the cursor must survive until the next pass.
    assert_eq!(core::iter::from_fn(|| damage.next_tile()).count(), 32);
    assert!(!damage.has_pending());
}

#[test]
fn pending_first_cover_and_hidden_inactive_window_cannot_leave_old_pixels() {
    let pixels = backing();
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    let mut screen = reference(&scene, &pixels);
    let mut damage = Damage::new(scene.width, scene.height).unwrap();
    scene.shell.lock();
    damage.mark(full(&scene));
    // An input arrives while the first opaque cover is still being presented.
    let first = damage.next_tile().unwrap();
    let mut tile = [0; 256];
    scene.render(first, &mut tile, &pixels).unwrap();
    for row in 0..8 {
        screen[row * scene.width as usize..row * scene.width as usize + 32]
            .copy_from_slice(&tile[row * 32..row * 32 + 32]);
    }
    scene.shell.open(Page::Users);
    damage.mark(scene.shell_damage(
        true,
        [false; 2],
        scene.shell.panel(scene.width, scene.height, scene.scale),
    ));
    repaint(&scene, &pixels, &mut damage, &mut screen);
    assert_screen(&screen, &reference(&scene, &pixels), "pending first cover");

    scene.shell.open(Page::Desktop);
    screen = reference(&scene, &pixels);
    let old_focus = scene.focused;
    let old_hidden = scene.shell.hidden;
    let inactive = scene.minimize_button(1);
    scene
        .mouse(
            inactive.x as u32 + inactive.width / 2,
            inactive.y as u32 + inactive.height / 2,
            true,
            true,
        )
        .unwrap();
    assert_eq!(scene.focused, old_focus);
    assert!(scene.shell.hidden[1]);
    damage.mark(scene.shell_damage(
        false,
        old_hidden,
        scene.shell.panel(scene.width, scene.height, scene.scale),
    ));
    repaint(&scene, &pixels, &mut damage, &mut screen);
    assert_screen(&screen, &reference(&scene, &pixels), "inactive window hide");
}

#[test]
fn blocked_page_changes_reduce_tiles_but_desktop_and_visibility_changes_are_full() {
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    scene.shell.open(Page::Users);
    let mut damage = Damage::new(scene.width, scene.height).unwrap();
    damage.mark(scene.shell_damage(
        true,
        [false; 2],
        scene.shell.panel(scene.width, scene.height, scene.scale),
    ));
    let mut tiles = 0;
    while damage.next_tile().is_some() {
        tiles += 1;
    }
    // The user panel, with its "Nieuw profiel" row, spans 18 columns and 46 tile rows.
    assert_eq!(tiles, 828);
    assert_eq!(
        scene.shell_damage(
            false,
            [false; 2],
            scene.shell.panel(scene.width, scene.height, scene.scale)
        ),
        full(&scene)
    );
    assert_eq!(
        scene.shell_damage(
            true,
            [true, false],
            scene.shell.panel(scene.width, scene.height, scene.scale)
        ),
        full(&scene)
    );
    scene.shell.open(Page::Desktop);
    assert_eq!(
        scene.shell_damage(
            true,
            [false; 2],
            scene.shell.panel(scene.width, scene.height, scene.scale)
        ),
        full(&scene)
    );
}

#[test]
fn lock_action_tracks_the_clock_column_and_cannot_reveal_app_pixels() {
    let a = backing();
    let b = vec![0; MAX_PIXELS];
    for (w, h, scale, left) in [(800, 500, 1, 54), (1440, 900, 1, 156), (1920, 1080, 2, 208)] {
        let mut scene = Scene::new(w, h, scale, [1, 2]).unwrap();
        scene.shell.lock();
        scene.shell.set_clock(Some(951_825_600));
        let button = scene.shell.controls(w, h, scale)[0].unwrap().bounds;
        assert_eq!(button.x, left);
        assert!(button.width >= 110 * scale && button.width < 200 * scale);
        assert_eq!(button.height, 44 * scale);
        let frame = reference(&scene, &a);
        assert_screen(&frame, &reference(&scene, &b), "locked backing");
        assert!(scene.shell.set_clock(None));
        let mut damage = Damage::new(w, h).unwrap();
        scene.mark_clock_damage(&mut damage);
        let mut updated = frame.clone();
        repaint(&scene, &a, &mut damage, &mut updated);
        assert_screen(&updated, &reference(&scene, &a), "lost RTC");
        let changed_rows = frame
            .chunks_exact(w as usize)
            .zip(updated.chunks_exact(w as usize))
            .skip((44 * scale) as usize)
            .filter(|(a, b)| a != b)
            .count();
        assert!(changed_rows > (56 * scale) as usize);
        assert_eq!(scene.shell.controls(w, h, scale)[0].unwrap().bounds, button);
    }
}

#[test]
fn account_pages_retain_the_trusted_backdrop_and_the_lock_column() {
    let a = backing();
    let b = vec![0; MAX_PIXELS];
    for (w, h, scale) in [(800, 500, 1), (1440, 900, 1), (1920, 1080, 2)] {
        let mut scene = Scene::new(w, h, scale, [1, 2]).unwrap();
        scene.shell.lock();
        let lock = reference(&scene, &a);
        let x = scene.shell.controls(w, h, scale)[0].unwrap().bounds.x;
        for page in [Page::Users, Page::Auth] {
            scene.shell.open(page);
            let panel = scene.shell.panel(w, h, scale);
            let screen = reference(&scene, &a);
            assert_screen(&screen, &reference(&scene, &b), "covered account");
            // Restart and Shut down stand in the corner.
            let controls = scene.shell.controls(w, h, scale);
            for control in (controls.iter().flatten()).filter(|c| {
                ![
                    nieuw_os_graphics::text::labels::UI.restart(),
                    nieuw_os_graphics::text::labels::UI.shutdown(),
                ]
                .contains(&c.label)
            }) {
                let r = control.bounds;
                assert_eq!(r.x, x);
                assert!(r.y + r.height as i32 <= panel.y + panel.height as i32 - 24 * scale as i32);
            }
            for row in (h / 4..h * 3 / 4).step_by(17) {
                let i = (row * w + w * 7 / 8) as usize;
                assert_eq!(screen[i], lock[i]);
            }
        }
    }
}

#[test]
fn long_profile_names_do_not_escape_the_row_or_survive_sign_in() {
    use nieuw_os_window_session::{
        session::{AccountId, UnavailableBroker},
        shell::{LocalProfile, Shell, UnavailableEnrolment},
    };
    const ACCOUNTS: [LocalProfile; 1] = [LocalProfile {
        id: AccountId::new(2).unwrap(),
        // 32 bytes, the most a name has.
        name: "WẀWWWWWWWWWWWWWWWWWWWWWWWWWWWW",
    }];
    const SHORT: [LocalProfile; 1] = [LocalProfile {
        id: AccountId::new(2).unwrap(),
        name: "W",
    }];
    let pixels = backing();
    for (w, h, s) in [(1280, 720, 1), (1920, 1080, 2)] {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        scene.shell = Shell::with_services(false, UnavailableBroker, UnavailableEnrolment, &SHORT);
        scene.shell.lock();
        scene.shell.open(Page::Users);
        let short = reference(&scene, &pixels);
        scene.shell =
            Shell::with_services(false, UnavailableBroker, UnavailableEnrolment, &ACCOUNTS);
        scene.shell.lock();
        scene.shell.open(Page::Users);
        let mut users = reference(&scene, &pixels);
        let row = scene.shell.controls(w, h, s)[1].unwrap();
        assert_eq!(row.label, ACCOUNTS[0].name);
        let b = row.bounds;
        for y in b.y as u32..b.y as u32 + b.height {
            let from = (y * w + b.x as u32 + b.width + 6 * s) as usize;
            let to = ((y + 1) * w) as usize;
            assert!(
                users[from..to] == short[from..to],
                "label exceeded row at {y}"
            );
        }
        let panel = scene.shell.panel(w, h, s);
        let point = (b.x as u32 + s, b.y as u32 + s);
        scene.shell.mouse(point, true, true, w, h, s);
        scene.shell.mouse(point, false, false, w, h, s);
        assert_eq!(scene.shell.page(), Page::Auth);
        let mut damage = Damage::new(w, h).unwrap();
        scene.mark_shell_damage((true, scene.shell.hidden, panel), &mut damage);
        repaint(&scene, &pixels, &mut damage, &mut users);
        assert_screen(&users, &reference(&scene, &pixels), "profile to sign-in");
    }
}

#[test]
fn lock_clock_updates_both_status_and_large_clock_without_a_page_change() {
    let pixels = backing();
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    scene.shell.lock();
    scene.shell.set_clock(Some(1_793_649_600));
    let mut screen = reference(&scene, &pixels);
    assert!(scene.shell.set_clock(Some(1_793_736_060)));
    let mut damage = Damage::new(scene.width, scene.height).unwrap();
    scene.mark_clock_damage(&mut damage);
    repaint(&scene, &pixels, &mut damage, &mut screen);
    assert_screen(&screen, &reference(&scene, &pixels), "clock update");
}

#[test]
fn shrinking_panel_union_erases_old_panel_and_focus_outside_new_bounds() {
    let pixels = backing();
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    scene.shell.open(Page::Capability);
    let panel = scene.shell.panel(scene.width, scene.height, scene.scale);
    // Model a previously taller/wider page, including its border and focus.
    let previous = Rect::new(
        panel.x - 16,
        panel.y - 16,
        panel.width + 32,
        panel.height + 32,
    );
    let mut screen = reference(&scene, &pixels);
    nieuw_os_graphics::Canvas::new(full(&scene), &mut screen)
        .unwrap()
        .fill_rect(previous, 0xff00ff);
    scene.shell.open(Page::Users);
    let mut damage = Damage::new(scene.width, scene.height).unwrap();
    let region = scene.shell_damage(true, [false; 2], previous);
    assert!(region.x <= previous.x && region.y <= previous.y);
    assert!(region.width >= previous.width && region.height >= previous.height);
    damage.mark(region);
    repaint(&scene, &pixels, &mut damage, &mut screen);
    assert_screen(
        &screen,
        &reference(&scene, &pixels),
        "shrinking panel union",
    );
}

#[test]
fn unlock_keeps_the_cover_until_both_app_frames_and_cover_are_complete() {
    use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    scene.shell.lock();
    for _ in 0..3 {
        scene.shell.key(
            KeyboardEvent {
                key: PhysicalKey::Enter,
                action: KeyAction::Press,
                modifiers: KeyboardModifiers::default(),
            },
            scene.width,
            scene.height,
            scene.scale,
        );
    }
    assert_eq!(scene.shell.page(), Page::Unlocking);
    for (damage, frames) in [
        (true, [Some(1), Some(1)]),
        (false, [None, Some(1)]),
        (false, [Some(1), None]),
        (false, [Some(0), Some(1)]),
    ] {
        assert!(!scene.finish_unlock(damage, frames));
        assert_eq!(scene.shell.page(), Page::Unlocking);
        let b = scene.windows[0].body;
        assert_eq!(
            scene
                .mouse(b.x as u32 + 8, b.y as u32 + 8, true, true)
                .unwrap(),
            None
        );
    }
    assert!(scene.finish_unlock(false, [Some(1), Some(1)]));
    assert_eq!(scene.shell.page(), Page::Desktop);
    assert!(!scene.finish_unlock(false, [Some(1), Some(1)]));
}

#[test]
fn clipboard_status_is_visible_only_in_its_trusted_desktop_region() {
    use nieuw_os_window_session::clipboard::Notice;
    let pixels = backing();
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    let none = reference(&scene, &pixels);
    scene.set_clipboard_notice(Notice::Copied);
    let copied = reference(&scene, &pixels);
    let region = scene.clipboard_notice_bounds();
    let mut changed = 0;
    for (i, (a, b)) in none.iter().zip(&copied).enumerate() {
        if a != b {
            changed += 1;
            assert!(region.contains(
                (i % scene.width as usize) as i32,
                (i / scene.width as usize) as i32
            ));
        }
    }
    assert!(changed > 0);
    scene.shell.lock();
    let covered = reference(&scene, &pixels);
    scene.set_clipboard_notice(Notice::Empty);
    assert_screen(
        &covered,
        &reference(&scene, &pixels),
        "clipboard text under cover",
    );
}

fn click_setting(scene: &mut Scene, label: &str) {
    let (w, h, s) = (scene.width, scene.height, scene.scale);
    let b = scene
        .shell
        .controls(w, h, s)
        .into_iter()
        .flatten()
        .find(|c| c.label == label)
        .unwrap()
        .bounds;
    let p = (
        (b.x + b.width as i32 / 2) as u32,
        (b.y + b.height as i32 / 2) as u32,
    );
    scene.shell.mouse(p, true, true, w, h, s);
    scene.shell.mouse(p, false, false, w, h, s);
}

#[test]
fn light_shell_repaints_the_surround_and_keeps_app_pixels_at_both_scales() {
    use nieuw_os_graphics::{text::labels::UI, theme::rgb, tokens::light};
    use nieuw_os_window_session::settings::categories;
    for (w, h, s) in [(1280, 720, 1), (1920, 1080, 2)] {
        let mut pixels = backing();
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        // Keep the pointer clear of the header fill sampled at (0, 0).
        scene.pointer = (w / 2, h / 2);
        assert_eq!(scene.refresh_frost(&mut pixels), Ok(true));
        scene.shell.open(Page::Settings);
        click_setting(&mut scene, categories(&UI)[8].0);
        let mut damage = Damage::new(w, h).unwrap();
        let delivered = scene.theme_change(None, &mut damage);
        let mut screen = reference(&scene, &pixels);
        while damage.next_tile().is_some() {}
        let panel = scene.shell.panel(w, h, s);
        click_setting(&mut scene, UI.dark());
        scene.mark_shell_damage((true, scene.shell.hidden, panel), &mut damage);
        assert_eq!(
            scene.theme_change(delivered, &mut damage),
            Some((Theme::Light, UI.language_tag()))
        );
        repaint(&scene, &pixels, &mut damage, &mut screen);
        assert_screen(&screen, &reference(&scene, &pixels), "light surround");
        assert_eq!(screen[0], rgb(light::COLOR_SURFACE_PANEL));
        assert!(scene.frost_backdrop(&pixels).is_none());
        assert_eq!(scene.refresh_frost(&mut pixels), Ok(false));
        scene.shell.open(Page::Desktop);
        scene.mark_shell_damage((true, scene.shell.hidden, panel), &mut damage);
        repaint(&scene, &pixels, &mut damage, &mut screen);
        assert_screen(&screen, &reference(&scene, &pixels), "light desktop");
        let at = |screen: &[u32], x: i32, y: i32| screen[(y * w as i32 + x) as usize];
        let dock = scene.dock();
        assert_eq!(at(&screen, 4, dock.y + 4), rgb(light::HORIZON_PANEL));
        // Visible between the trusted top bar and the first window at both scales.
        let sky = at(&screen, 4, 48 * s as i32);
        assert!(
            sky >> 16 > 128 && (sky & 255) > 200,
            "Light must not retain dark Binding"
        );
        for i in [1, 0] {
            let body = scene.windows[i].body;
            assert_eq!(at(&screen, body.x, body.y), pixels[scene.windows[i].offset]);
            let button = scene.task_button(i);
            let x = button.x as u32 + button.width / 2;
            let y = button.y as u32 + button.height / 2;
            for down in [true, false] {
                scene
                    .mouse_with_damage(x, y, down, down, &mut damage)
                    .unwrap();
            }
            assert_eq!(scene.focused, i);
            repaint(&scene, &pixels, &mut damage, &mut screen);
            assert_screen(&screen, &reference(&scene, &pixels), "light focus");
            assert_eq!(at(&screen, x as i32, dock.y), rgb(light::HORIZON_ACCENT));
            let frame = scene.frame(i);
            assert_eq!(
                at(
                    &screen,
                    frame.x + frame.width as i32 * 3 / 4,
                    frame.y + 35 * s as i32
                ),
                rgb(light::HORIZON_BG)
            );
            let title_has = |index, color| {
                let f = scene.frame(index);
                (f.y..scene.windows[index].body.y).any(|row| {
                    let start = (row * w as i32 + f.x) as usize;
                    screen[start..start + f.width as usize].contains(&rgb(color))
                })
            };
            assert!(title_has(i, light::HORIZON_INK));
            assert!(title_has(1 - i, light::HORIZON_MUTED));
            let control = scene.close_button(i);
            let cx = control.x as u32 + control.width / 2;
            let cy = control.y as u32 + control.height / 2;
            for (press, fill) in [(false, light::HORIZON_LIT), (true, light::HORIZON_KEY_BASE)] {
                scene
                    .mouse_with_damage(cx, cy, press, press, &mut damage)
                    .unwrap();
                repaint(&scene, &pixels, &mut damage, &mut screen);
                assert_eq!(
                    at(&screen, control.x + 7 * s as i32, control.y + 12 * s as i32),
                    rgb(fill)
                );
            }
            scene
                .mouse_with_damage(0, 0, false, true, &mut damage)
                .unwrap();
            scene
                .mouse_with_damage(0, 0, false, false, &mut damage)
                .unwrap();
            assert_eq!(scene.take_close_request(), None);
            repaint(&scene, &pixels, &mut damage, &mut screen);
            assert_screen(
                &screen,
                &reference(&scene, &pixels),
                "cancelled light press",
            );
        }
        scene.shell.lock();
        assert!(scene.shell.blocks_apps());
        let locked = reference(&scene, &pixels);
        pixels.fill(0);
        assert_screen(
            &locked,
            &reference(&scene, &pixels),
            "light lock hides apps",
        );
    }
}

#[test]
fn a_local_contrast_change_in_settings_repaints_the_surround() {
    use nieuw_os_graphics::text::labels::UI;
    use nieuw_os_window_session::settings::categories;
    let pixels = backing();
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    let (w, h, s) = (scene.width, scene.height, scene.scale);
    let mut damage = Damage::new(w, h).unwrap();
    // Without a settings service the shown default is confirmed: a fresh
    // compositor delivers it, false included, and then only a change.
    let delivered = scene.theme_change(None, &mut damage);
    assert_eq!(delivered, Some((Theme::Dark, UI.language_tag())));
    assert_eq!(scene.theme_change(delivered, &mut damage), None);
    scene.shell.open(Page::Settings);
    click_setting(&mut scene, categories(&UI)[8].0);
    let mut screen = reference(&scene, &pixels);
    let mut damage = Damage::new(w, h).unwrap();
    // Dark -> Light -> Contrast, each with the damage the native loop marks.
    for label in [UI.dark(), UI.light()] {
        let (was_blocked, was_hidden) = (scene.shell.blocks_apps(), scene.shell.hidden);
        let was_panel = scene.shell.panel(w, h, s);
        click_setting(&mut scene, label);
        scene.mark_shell_damage((was_blocked, was_hidden, was_panel), &mut damage);
    }
    assert!(scene.shell.high_contrast());
    assert_eq!(
        scene.theme_change(delivered, &mut damage),
        Some((Theme::Contrast, UI.language_tag()))
    );
    repaint(&scene, &pixels, &mut damage, &mut screen);
    assert_screen(
        &screen,
        &reference(&scene, &pixels),
        "local contrast change",
    );

    // Horizon 1.3 entryContrast has its own signal, distinct from desktop focus.
    scene.shell.lock();
    let lock = reference(&scene, &pixels);
    let button = scene.shell.controls(w, h, s)[0].unwrap().bounds;
    let sample = ((button.y as u32 + 22) * w + button.x as u32 + 8) as usize;
    assert_eq!(lock[sample], 0xffe097);
    assert_eq!(lock[(h / 2 * w + w * 3 / 4) as usize], 0);
}

#[test]
fn cancelled_search_close_clears_the_pressed_frame_and_refuses_a_late_release() {
    use nieuw_os_window_session::orbit::Orbit;
    let (w, h, s) = (1280, 720, 1);
    let pixels = backing();
    for tray in [false, true] {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        scene.shell.open(Page::Desktop);
        let orbit = Orbit::new(w, h, s);
        let button = if tray { orbit.keyboard } else { orbit.search };
        let at = (
            button.x as u32 + button.width / 2,
            button.y as u32 + button.height / 2,
        );
        scene.shell.mouse(at, true, true, w, h, s);
        scene.shell.mouse(at, false, false, w, h, s);
        let p = scene.shell.panel(w, h, s);
        let close = (p.x as u32 + 426, p.y as u32 + if tray { 30 } else { 54 });
        let before = reference(&scene, &pixels);
        scene.shell.mouse(close, true, true, w, h, s);
        let mut screen = reference(&scene, &pixels);
        assert!(screen != before);
        let mut damage = Damage::new(w, h).unwrap();
        scene.cancel_shell_pointer(&mut damage);
        repaint(&scene, &pixels, &mut damage, &mut screen);
        assert_screen(&screen, &before, "cancel Search close");
        scene.shell.mouse(close, false, false, w, h, s);
        assert_eq!(scene.shell.page(), Page::Search);
        assert_eq!(scene.shell.keyboard(w, h, s).is_some(), tray);

        // Physical input takes over before a pending release can close Search.
        use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};
        let previous = scene.shell_bounds();
        scene.shell.mouse(close, true, true, w, h, s);
        let mut screen = reference(&scene, &pixels);
        let effect = scene.shell.key(
            KeyboardEvent {
                key: PhysicalKey::C,
                action: KeyAction::Press,
                modifiers: KeyboardModifiers::default(),
            },
            w,
            h,
            s,
        );
        assert!(effect.changed);
        assert_eq!(scene.shell.pressed_key_bounds(w, h, s), None);
        scene.mark_shell_damage((true, scene.shell.hidden, previous), &mut damage);
        repaint(&scene, &pixels, &mut damage, &mut screen);
        assert_screen(&screen, &reference(&scene, &pixels), "type while closing");
        scene.shell.mouse(close, false, false, w, h, s);
        assert_eq!(scene.shell.page(), Page::Search);
        assert_eq!(scene.shell.query(), "c");
    }
}

#[test]
fn keyboard_press_cancel_edit_and_hide_repaint_the_complete_frame() {
    use nieuw_os_window_session::{
        keyboard::{Key, Keyboard, Layout},
        orbit::Orbit,
    };
    let pixels = backing();
    for (w, h, s) in [(800, 500, 1), (1280, 720, 1), (1920, 1080, 2)] {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        scene.shell.open(Page::Desktop);
        let point = |r: Rect| (r.x as u32 + r.width / 2, r.y as u32 + r.height / 2);
        let open = point(Orbit::new(w, h, s).keyboard);
        scene.shell.mouse(open, true, true, w, h, s);
        scene.shell.mouse(open, false, false, w, h, s);
        let board = Keyboard::new(w, h, s, Layout::Abc, false);
        let key = |target| board.keys().find(|(k, _)| *k == target).unwrap().1;
        let mut screen = reference(&scene, &pixels);
        let mut damage = Damage::new(w, h).unwrap();
        let a = key(Key::Text('a'));
        for &target in &[a, a, key(Key::Hide)] {
            let at = point(target);
            assert!(scene.shell.mouse(at, true, true, w, h, s).changed);
            assert_eq!(scene.shell.pressed_key_bounds(w, h, s), Some(target));
            damage.mark(target);
            repaint(&scene, &pixels, &mut damage, &mut screen);
            assert_screen(&screen, &reference(&scene, &pixels), "key press");
            if target == a && scene.shell.query().is_empty() {
                scene.cancel_shell_pointer(&mut damage);
                repaint(&scene, &pixels, &mut damage, &mut screen);
                assert_screen(&screen, &reference(&scene, &pixels), "lost pointer");
                scene.shell.mouse(at, true, true, w, h, s);
            }
            let before = scene.shell_bounds();
            assert!(scene.shell.mouse(at, false, false, w, h, s).changed);
            scene.mark_shell_damage((true, scene.shell.hidden, before), &mut damage);
            repaint(&scene, &pixels, &mut damage, &mut screen);
            assert_screen(&screen, &reference(&scene, &pixels), "release or hide");
        }
        assert_eq!(scene.shell.query(), "aa");
        assert!(scene.shell.keyboard(w, h, s).is_none());
    }
}

#[test]
fn only_four_pages_show_the_desktop_and_never_through_their_panel() {
    use nieuw_os_graphics::text::labels::UI;
    use nieuw_os_window_session::settings::categories;
    let (a, b) = (vec![0xff00ff; MAX_PIXELS], vec![0x00ff00; MAX_PIXELS]);
    for (w, h, scale) in [(1280, 720, 1), (1920, 1080, 2)] {
        for contrast in [false, true] {
            let mut scene = Scene::new(w, h, scale, [1, 2]).unwrap();
            if contrast {
                scene.shell.open(Page::Settings);
                for label in [categories(&UI)[8].0, UI.dark(), UI.light()] {
                    click_setting(&mut scene, label);
                }
                assert_eq!(scene.shell.settings().theme(), Theme::Contrast);
            }
            for page in PAGES.into_iter().chain([Page::Launcher]) {
                scene.shell.open(page);
                if page == Page::Desktop {
                    continue;
                }
                // Settings fills a small screen completely.
                let panel = scene.shell.panel(w, h, scale);
                let shows = !contrast
                    && panel.width < w
                    && matches!(
                        page,
                        Page::Launcher | Page::Search | Page::Settings | Page::Session
                    );
                let (x, y) = (reference(&scene, &a), reference(&scene, &b));
                let mut beside = false;
                for (i, (x, y)) in x.iter().zip(&y).enumerate() {
                    if x != y {
                        let at = ((i as u32 % w) as i32, (i as u32 / w) as i32);
                        let inner = Rect::new(
                            panel.x + (26 * scale) as i32,
                            panel.y,
                            panel.width - 52 * scale,
                            panel.height,
                        );
                        assert!(!inner.contains(at.0, at.1), "{page:?} {at:?}");
                        assert!(*x != 0xff00ff && *y != 0x00ff00, "{page:?} is not dimmed");
                        beside = true;
                    }
                }
                assert_eq!(
                    beside, shows,
                    "{page:?} {w}x{h}@{scale} contrast {contrast}"
                );
                if !shows && panel.width < w {
                    // Orbit marks which windows are open: that stays hidden as well.
                    let hidden = scene.shell.hidden;
                    scene.shell.hidden[0] = !hidden[0];
                    // Search may list the windows inside its own panel.
                    let leak =
                        reference(&scene, &a)
                            .iter()
                            .zip(&x)
                            .enumerate()
                            .any(|(i, (now, then))| {
                                let at = ((i as u32 % w) as i32, (i as u32 / w) as i32);
                                now != then && !panel.contains(at.0, at.1)
                            });
                    assert!(!leak, "{page:?} shows Orbit");
                    scene.shell.hidden = hidden;
                }
            }
        }
    }
}

#[test]
fn a_click_beside_the_panel_leads_back_to_the_desktop() {
    for page in [Page::Launcher, Page::Search, Page::Settings, Page::Session] {
        let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
        scene.shell.open(page);
        let panel = scene.shell.panel(1280, 720, 1);
        let beside = (panel.x as u32 - 8, 360);
        let inside = (panel.x as u32 + 8, panel.y as u32 + panel.height - 8);
        let mut mouse = |at, down, held| {
            scene.shell.mouse(at, down, held, 1280, 720, 1);
            scene.shell.page()
        };
        // A press that began or ended in the panel does not close it.
        mouse(inside, true, true);
        assert_eq!(mouse(beside, false, false), page);
        mouse(beside, true, true);
        assert_eq!(mouse(inside, false, false), page);
        assert_eq!(mouse(beside, true, true), page);
        assert_eq!(mouse(beside, false, false), Page::Desktop, "{page:?}");
    }
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    scene.shell.lock();
    for held in [true, false] {
        scene.shell.mouse((4, 360), held, held, 1280, 720, 1);
    }
    assert_eq!(scene.shell.page(), Page::Lock);
}
