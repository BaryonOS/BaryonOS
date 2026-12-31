//! After a change of theme a window shows no pixel of its app in the old colours.
use nieuw_os_graphics::{theme, Rect};
use nieuw_os_input_core::wire::{self, Operation, Request};
use nieuw_os_surface_protocol::Rectangle;
use nieuw_os_window_session::input::{Queue, Shown};
use nieuw_os_window_session::scene::{Damage, Scene, MAX_PIXELS};
use nieuw_os_window_session::settings::Theme;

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

#[test]
fn parts_without_an_end_do_not_keep_a_window_blank() {
    // The app starts again and again, before or after it took the look.
    for taken in [false, true] {
        let (mut scene, backing, mut damage) = start();
        let index = scene.focused;
        scene.restyle(index, 10, &mut damage);
        for now in 11..1010 {
            if taken && now == 20 {
                scene.take_look(index, 4, now);
            }
            assert!(scene.restyle_tile(index, now));
            scene.follow_restyle(index, None, now, &mut damage);
            assert!(scene.is_restyling(index), "{now}");
        }
        scene.follow_restyle(index, None, 1010, &mut damage);
        assert_eq!(middle(&scene, &backing), OLD);
    }
}

#[test]
fn a_new_size_starts_the_frames_again() {
    for taken in [false, true] {
        let (mut scene, _, mut damage) = start();
        let index = scene.focused;
        scene.restyle(index, 10, &mut damage);
        if taken {
            scene.take_look(index, 5, 11);
        }
        scene.restart_frames(index);
        // The app keeps its number for the same picture in the new size.
        scene.follow_restyle(index, Some(5), 12, &mut damage);
        assert_eq!(scene.is_restyling(index), !taken);
    }
}

fn request(operation: Operation, id: u64, arg0: u64) -> [u8; wire::SIZE] {
    Request {
        operation,
        id,
        epoch: 7,
        arg0,
        arg1: 0,
    }
    .encode()
}

#[test]
fn windows_wait_from_the_message_of_the_theme_until_the_app_ends_it() {
    let (mut scene, backing, mut damage) = start();
    let index = scene.focused;
    let mut queues = [1, 2].map(|id| Queue::new(40 + id, id, 7).unwrap());
    let dark = Shown::new(Theme::Dark, 100, false);
    let light = Shown::new(Theme::Light, 100, false);
    // The first look and one with the same theme hide nothing.
    for (shown, before) in [
        (dark, None),
        (Shown::new(Theme::Dark, 150, false), Some(dark)),
    ] {
        scene
            .push_look(&mut queues, shown, before, 10, &mut damage)
            .unwrap();
        assert!(!scene.is_restyling(0) && !scene.is_restyling(1));
    }
    scene
        .push_look(&mut queues, light, Some(dark), 11, &mut damage)
        .unwrap();
    assert!(scene.is_restyling(0) && scene.is_restyling(1));
    let pid = 41 + index as u64;
    let queue = &mut queues[index];
    let frame = |scene: &mut Scene, whole, now, damage: &mut Damage| {
        scene.follow_restyle(index, Some(whole), now, damage);
        scene.is_restyling(index)
    };
    // The app reads its messages. It has the look only when it has ended all of them.
    let mut id = 0;
    while queue.look_waits() {
        assert!(frame(&mut scene, 5 + id, 12, &mut damage));
        let peek = request(Operation::PeekLook, id + 1, 0);
        let offer = scene
            .answer_input(index, queue, (pid, &peek), 4, 12)
            .unwrap();
        let sequence = u64::from_le_bytes(offer[48..56].try_into().unwrap());
        let ack = request(Operation::Ack, id + 2, sequence);
        scene
            .answer_input(index, queue, (pid, &ack), 9, 12)
            .unwrap();
        id += 2;
    }
    assert!(id > 0);
    assert!(frame(&mut scene, 9, 13, &mut damage), "the old picture");
    assert!(!frame(&mut scene, 10, 14, &mut damage));
    assert_eq!(middle(&scene, &backing), OLD);
    // The other app did nothing, and its window still waits.
    assert!(scene.is_restyling(1 - index));
}

#[test]
fn a_window_beside_the_settings_panel_is_drawn_again_in_the_new_colours() {
    use nieuw_os_window_session::shell::Page;
    let (mut scene, _, mut damage) = start();
    let index = scene.focused;
    scene.shell.open(Page::Settings);
    assert!(scene.shell.shows_desktop());
    scene.restyle(index, 10, &mut damage);
    scene.take_look(index, 5, 11);
    while damage.next_tile().is_some() {}
    scene.follow_restyle(index, Some(6), 12, &mut damage);
    assert!(!scene.is_restyling(index));
    assert!(damage.has_pending());
}
