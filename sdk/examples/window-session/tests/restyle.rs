//! After a change of theme a window shows no pixel of its app in the old colours.
use nieuw_os_graphics::{theme, Rect};
use nieuw_os_surface_protocol::Rectangle;
use nieuw_os_window_session::scene::{Damage, Scene, MAX_PIXELS};

const OLD: u32 = 0x00ff_ffff;
const NEW: u32 = 0x0012_3456;

/// The middle of the window in front, by both ways to draw it.
fn middle(scene: &Scene, backing: &[u32]) -> u32 {
    let body = scene.windows[scene.focused].body;
    let at = Rect::new(
        body.x + body.width as i32 / 2,
        body.y + body.height as i32 / 2,
        8,
        8,
    );
    let (mut fast, mut reference) = ([1; 64], [2; 64]);
    scene.render(at, &mut fast, backing).unwrap();
    scene.render_reference(at, &mut reference, backing).unwrap();
    assert_eq!(fast, reference);
    assert!(fast.iter().all(|pixel| *pixel == fast[0]));
    fast[0]
}

fn start() -> (Scene, Vec<u32>, Damage) {
    let scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    let damage = Damage::new(1280, 720).unwrap();
    (scene, vec![OLD; MAX_PIXELS], damage)
}

#[test]
fn a_window_waits_for_a_whole_frame_in_the_new_colours() {
    let (mut scene, mut backing, mut damage) = start();
    let index = scene.focused;
    assert_eq!(middle(&scene, &backing), OLD);
    scene.restyle(index, 10, &mut damage);
    assert!(damage.has_pending());
    let background = theme::ORBITAAL_DARK.background;
    assert_eq!(middle(&scene, &backing), background);
    // The app takes the look during frame 5, which it still finishes in the old colours.
    for (now, frame) in [
        (11, Some(4)),
        (12, None),
        (13, None),
        (14, Some(5)),
        (15, None),
    ] {
        if now == 13 {
            scene.take_look(index, 5, now);
        }
        scene.follow_restyle(index, frame, now, &mut damage);
        assert_eq!(middle(&scene, &backing), background, "{now}");
    }
    // Its tiles go to the store, out of sight.
    let body = scene.windows[index].body;
    for y in (0..body.height).step_by(8) {
        for x in (0..body.width).step_by(32) {
            let tile = Rectangle {
                x,
                y,
                width: 32.min(body.width - x) as u16,
                height: 8.min(body.height - y) as u16,
            };
            let pixels = NEW
                .to_le_bytes()
                .repeat(usize::from(tile.width) * usize::from(tile.height));
            scene.copy_tile(index, tile, &pixels, &mut backing).unwrap();
        }
    }
    assert_eq!(middle(&scene, &backing), background);
    while damage.next_tile().is_some() {}
    scene.follow_restyle(index, Some(6), 16, &mut damage);
    assert!(damage.has_pending());
    assert!(!scene.is_restyling(index));
    assert_eq!(middle(&scene, &backing), NEW);
}

#[test]
fn an_app_that_does_not_draw_shows_what_it_has() {
    // It never takes the look, takes it and has nothing to draw, or stops after one tile.
    for (taken, tile, end) in [
        (false, false, 510),
        (true, false, 120),
        (false, true, 600),
        (true, true, 600),
    ] {
        let (mut scene, backing, mut damage) = start();
        let index = scene.focused;
        scene.restyle(index, 10, &mut damage);
        if taken {
            scene.take_look(index, 4, 20);
        }
        if tile {
            assert!(scene.restyle_tile(index, 100));
        }
        scene.follow_restyle(index, Some(4), end - 1, &mut damage);
        assert!(scene.is_restyling(index));
        scene.follow_restyle(index, Some(4), end, &mut damage);
        assert!(!scene.restyle_tile(index, end));
        assert_eq!(middle(&scene, &backing), OLD);
    }
}

#[test]
fn an_ended_app_has_no_colours_to_wait_for() {
    let (mut scene, _, mut damage) = start();
    scene.restyle(1, 10, &mut damage);
    scene.retire_leaf(1, &mut damage).unwrap();
    scene.follow_restyle(1, None, 11, &mut damage);
    assert!(!scene.is_restyling(1));
    scene.restyle(1, 12, &mut damage);
    assert!(!scene.is_restyling(1));
    // No such window.
    scene.restyle(99, 12, &mut damage);
    scene.follow_restyle(99, None, 13, &mut damage);
}
