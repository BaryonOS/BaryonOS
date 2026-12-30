//! Language selection is process-wide. Keep this check in its own test binary.
use nieuw_os_graphics::{probe, Rect};
use nieuw_os_window_session::{
    no_input::{MISSING, NOTHING_CONNECTED},
    scene::{sem1, Damage, Scene},
};
use ui_core::semantics::{Node, Role};

const REASONS: std::ops::RangeInclusive<u8> = 0..=NOTHING_CONNECTED;

fn scene(w: u32, h: u32, scale: u32) -> (Scene, Damage) {
    let scene = Scene::with_apps(w, h, scale, &[1, 2]).unwrap();
    (scene, Damage::new(w, h).unwrap())
}

#[test]
fn every_reason_fits_in_every_language_at_every_size() {
    probe::in_every_language(|tag| {
        for (w, h, s) in [
            (800, 500, 1),
            (1280, 720, 1),
            (1920, 1080, 1),
            (1600, 1000, 2),
        ] {
            let (mut scene, mut damage) = scene(w, h, s);
            let screen = Rect::new(0, 0, w, h);
            let mut pixels = vec![0; (w * h) as usize];
            for reason in REASONS {
                scene.follow_input(MISSING | u64::from(reason), 0, &mut damage);
                scene.follow_input(MISSING | u64::from(reason), 300, &mut damage);
                assert_eq!(scene.no_input(), Some(reason));
                let drawn =
                    probe::record(|| scene.render(screen, &mut pixels, &backing()).unwrap());
                for d in &drawn {
                    let (x, y) = (d.ink.x + d.ink.width as i32, d.ink.y + d.ink.height as i32);
                    assert!(
                        d.lost == 0
                            && d.ink.x >= 0
                            && d.ink.y >= 0
                            && x <= w as i32
                            && y <= h as i32,
                        "{tag} {w}x{h} U{reason}: {}",
                        d.text
                    );
                }
                let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
                let count = scene.sem1_nodes(&mut nodes).unwrap();
                // A screen reader hears the same words, in the same order.
                let words = |text: &mut dyn Iterator<Item = &str>| {
                    text.flat_map(|t| t.split(' ').map(String::from).collect::<Vec<_>>())
                        .collect::<Vec<_>>()
                };
                assert_eq!(nodes[1].role, Role::Heading);
                assert_eq!(
                    words(&mut nodes[1..count].iter().map(|n| n.label)),
                    words(&mut drawn.iter().map(|d| &*d.text)),
                    "{tag}"
                );
            }
        }
    });
}

#[test]
fn the_screen_waits_for_usb_covers_a_dark_screen_and_closes_by_itself() {
    let (mut scene, mut damage) = scene(800, 500, 1);
    let mut pixels = vec![0; 800 * 500];
    let missing = MISSING | 9;
    assert_eq!(scene.follow_input(missing, 1000, &mut damage), None);
    // A keyboard that is found in time leaves no trace.
    assert_eq!(scene.follow_input(0, 1299, &mut damage), None);
    assert_eq!(scene.follow_input(missing, 1300, &mut damage), None);
    assert_eq!(scene.follow_input(missing, 1599, &mut damage), None);
    assert_eq!(
        scene.follow_input(missing, 1600, &mut damage),
        Some(missing)
    );
    assert_eq!(scene.follow_input(missing, 1601, &mut damage), None);
    assert!(scene.needs_full_cover());
    // Another reason does not start the wait again.
    let nothing = MISSING | u64::from(NOTHING_CONNECTED);
    assert_eq!(
        scene.follow_input(nothing, 1700, &mut damage),
        Some(nothing)
    );
    let screen = Rect::new(0, 0, 800, 500);
    let drawn = probe::record(|| scene.render(screen, &mut pixels, &backing()).unwrap());
    assert!(!drawn.is_empty());
    assert_eq!(scene.follow_input(0, 1800, &mut damage), Some(0));
    assert_eq!(scene.no_input(), None);
    // A word that the kernel never writes is no reason.
    for word in [1, 0x200, u64::MAX] {
        assert_eq!(scene.follow_input(word, 5000, &mut damage), None);
    }
}
#[test]
fn a_tile_is_drawn_like_the_whole_screen() {
    let (mut scene, mut damage) = scene(800, 500, 1);
    scene.follow_input(MISSING, 0, &mut damage);
    scene.follow_input(MISSING, 300, &mut damage);
    let mut whole = vec![0; 800 * 500];
    scene
        .render(Rect::new(0, 0, 800, 500), &mut whole, &backing())
        .unwrap();
    let tile = Rect::new(100, 150, 300, 100);
    let mut part = vec![0; 300 * 100];
    scene.render(tile, &mut part, &backing()).unwrap();
    for y in 0..100 {
        assert_eq!(
            part[y * 300..][..300],
            whole[(y + 150) * 800 + 100..][..300]
        );
    }
}
/// Room for every window; the page covers them all.
fn backing() -> Vec<u32> {
    vec![0; 8_000_000]
}
