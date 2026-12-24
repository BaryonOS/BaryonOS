//! Combinations pressed one key at a time, as the desktop sees them.
use nieuw_os_input_core::{CancelReason, Event};
use nieuw_os_graphics::Rect;
use nieuw_os_window_session::{
    scene::{Damage, Scene},
    sticky::{Stay, StickyKeys},
};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};
use KeyAction::{Press, Release};
use PhysicalKey::{C as KeyC, LeftAlt, LeftControl, LeftShift, LeftSuper, Tab};

/// Feed physical keys and collect what the desktop gets.
struct Desk {
    sticky: StickyKeys,
    on: bool,
}

impl Desk {
    fn new() -> Self {
        Self {
            sticky: StickyKeys::default(),
            on: true,
        }
    }
    fn send(&mut self, key: PhysicalKey, action: KeyAction) -> Vec<KeyboardEvent> {
        let mut seen = Vec::new();
        let event = Event::Key(KeyboardEvent {
            key,
            action,
            modifiers: KeyboardModifiers::default(),
        });
        seen.extend(self.sticky.map(event, self.on));
        while let Some(event) = self.sticky.release(self.on) {
            seen.push(event);
        }
        seen.into_iter()
            .map(|event| match event {
                Event::Key(key) => key,
                other => panic!("{other:?}"),
            })
            .collect()
    }
    fn tap(&mut self, key: PhysicalKey) -> Vec<(PhysicalKey, KeyAction)> {
        let mut seen = self.send(key, Press);
        seen.extend(self.send(key, Release));
        seen.iter().map(|key| (key.key, key.action)).collect()
    }
}

#[test]
fn a_tapped_modifier_stays_down_for_one_key() {
    let mut desk = Desk::new();
    assert_eq!(desk.tap(LeftControl), [(LeftControl, Press)]);
    assert_eq!(desk.sticky.shown()[1], Stay::Once);
    let press = desk.send(KeyC, Press);
    assert_eq!(press.len(), 1);
    assert!(press[0].modifiers.left_control);
    let end = desk.send(KeyC, Release);
    assert_eq!(
        end.iter().map(|k| (k.key, k.action)).collect::<Vec<_>>(),
        [(KeyC, Release), (LeftControl, Release)]
    );
    assert!(!end[1].modifiers.left_control);
    assert_eq!(desk.sticky, StickyKeys::default());
    assert!(!desk.send(KeyC, Press)[0].modifiers.left_control);
}

#[test]
fn several_modifiers_add_up() {
    let mut desk = Desk::new();
    desk.tap(LeftControl);
    desk.tap(LeftShift);
    let press = desk.send(KeyC, Press);
    assert!(press[0].modifiers.left_control && press[0].modifiers.left_shift);
    assert_eq!(desk.send(KeyC, Release).len(), 3);
    assert_eq!(desk.sticky, StickyKeys::default());
}

#[test]
fn twice_locks_until_the_third_time() {
    let mut desk = Desk::new();
    desk.tap(LeftAlt);
    assert_eq!(desk.tap(LeftAlt), []);
    assert_eq!(desk.sticky.shown()[2], Stay::Locked);
    for _ in 0..3 {
        assert!(desk.send(Tab, Press)[0].modifiers.left_alt);
        assert_eq!(desk.send(Tab, Release).len(), 1);
    }
    assert_eq!(desk.tap(LeftAlt), [(LeftAlt, Release)]);
    assert_eq!(desk.sticky, StickyKeys::default());
}

#[test]
fn super_twice_is_the_ordinary_tap() {
    let mut desk = Desk::new();
    assert_eq!(desk.tap(LeftSuper), [(LeftSuper, Press)]);
    assert_eq!(desk.tap(LeftSuper), [(LeftSuper, Release)]);
    assert_eq!(desk.sticky, StickyKeys::default());
}

#[test]
fn an_ordinary_combination_still_works() {
    let mut desk = Desk::new();
    desk.send(LeftControl, Press);
    assert!(desk.send(KeyC, Press)[0].modifiers.left_control);
    // The finger is still on Control, so nothing is let go here.
    assert_eq!(desk.send(KeyC, Release).len(), 1);
    assert!(desk.send(KeyC, Press)[0].modifiers.left_control);
    desk.send(KeyC, Release);
    let end = desk.send(LeftControl, Release);
    assert_eq!((end[0].key, end[0].action), (LeftControl, Release));
    assert_eq!(desk.sticky, StickyKeys::default());
}

#[test]
fn switching_off_lets_go_and_then_changes_nothing() {
    let mut desk = Desk::new();
    desk.tap(LeftAlt);
    desk.tap(LeftAlt);
    desk.on = false;
    let release = desk.sticky.release(false).expect("Alt is let go");
    assert!(matches!(release, Event::Key(k) if (k.key, k.action) == (LeftAlt, Release)));
    assert_eq!(desk.sticky.shown(), [Stay::No; 4]);
    assert_eq!(desk.tap(LeftAlt), [(LeftAlt, Press), (LeftAlt, Release)]);
}

#[test]
fn an_interrupted_keyboard_forgets_everything() {
    let mut desk = Desk::new();
    desk.tap(LeftControl);
    let cancel = Event::Cancel(CancelReason::Resync);
    assert!(matches!(
        desk.sticky.map(cancel, true),
        Some(Event::Cancel(_))
    ));
    assert_eq!(desk.sticky, StickyKeys::default());
    assert_eq!(desk.sticky.release(true), None);
}

/// Whatever is pressed, the desktop sees every key go down and up in turn.
#[test]
fn the_desktop_never_sees_a_key_go_down_twice() {
    let keys = [LeftControl, LeftShift, LeftAlt, LeftSuper, KeyC, Tab];
    let mut desk = Desk::new();
    let (mut held, mut seen) = ([false; 6], [false; 6]);
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    for _ in 0..20_000 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        if seed.is_multiple_of(64) {
            desk.on = !desk.on;
        }
        let index = (seed >> 8) as usize % keys.len();
        held[index] = !held[index];
        for key in desk.send(keys[index], if held[index] { Press } else { Release }) {
            let at = keys.iter().position(|&k| k == key.key).unwrap();
            assert_eq!(seen[at], key.action == Release, "{key:?}");
            seen[at] = !seen[at];
            assert_eq!(key.modifiers.left_control, seen[0]);
            assert_eq!(key.modifiers.left_super, seen[3]);
        }
    }
}

/// What stays down is on the screen, over everything, until it is let go.
#[test]
fn the_screen_names_the_keys_that_stay_down() {
    for (width, height, scale) in [(1280, 720, 1), (1920, 1080, 2)] {
        let mut scene = Scene::new(width, height, scale, [1, 2]).unwrap();
        let backing = vec![0; (width * height * 8) as usize];
        let picture = |scene: &Scene, rect: Rect| {
            let mut fast = vec![0; (rect.width * rect.height) as usize];
            let mut full = fast.clone();
            scene.render(rect, &mut fast, &backing).unwrap();
            scene.render_reference(rect, &mut full, &backing).unwrap();
            assert_eq!(fast, full);
            fast
        };
        assert_eq!(scene.sticky_bounds(), Rect::new(0, 0, 0, 0));
        let mut desk = Desk::new();
        desk.tap(LeftControl);
        desk.tap(LeftAlt);
        let whole = Rect::new(0, 0, width, height);
        let mut damage = Damage::new(width, height).unwrap();
        let before = picture(&scene, whole);
        scene.set_sticky(desk.sticky, &mut damage);
        let bounds = scene.sticky_bounds();
        assert!(bounds.x > 0 && bounds.x as u32 + bounds.width < width);
        let tiles: Vec<Rect> = core::iter::from_fn(|| damage.next_tile()).collect();
        let once = picture(&scene, bounds);
        // A lock looks different, and nothing changes outside the names.
        desk.tap(LeftAlt);
        scene.set_sticky(desk.sticky, &mut damage);
        assert_eq!(scene.sticky_bounds(), bounds);
        assert_ne!(picture(&scene, bounds), once);
        let after = picture(&scene, whole);
        for (at, (old, new)) in before.iter().zip(&after).enumerate() {
            let (x, y) = ((at as u32 % width) as i32, (at as u32 / width) as i32);
            let drawn = bounds.contains(x, y) && tiles.iter().any(|tile| tile.contains(x, y));
            assert!(old == new || drawn, "{x},{y}");
        }
        scene.set_sticky(StickyKeys::default(), &mut damage);
        assert_eq!(picture(&scene, whole), before);
    }
}
