//! Combinations pressed one key at a time, as the desktop sees them.
use nieuw_os_graphics::{text::labels::UI, Rect};
use nieuw_os_input_core::{CancelReason, Event};
use nieuw_os_settings_core::Timers;
use nieuw_os_settings_volume_example::{encode, proto};
use nieuw_os_window_session::{
    clipboard::Broker,
    scene::{sem1, AckDecision, Damage, Scene},
    shell::Page,
    sticky::{Stay, StickyKeys},
};
use ui_core::{
    semantics::{Live, Node},
    KeyAction, KeyboardEvent, KeyboardModifiers, MouseButtons, MouseEvent, PhysicalKey,
};
use KeyAction::{Press, Release};
use PhysicalKey::{LeftAlt, LeftControl, LeftShift, LeftSuper, Tab, C as KeyC};

fn follow(fingers: &mut KeyboardModifiers, key: PhysicalKey, action: KeyAction) {
    let down = action != Release;
    match key {
        LeftShift => fingers.left_shift = down,
        LeftControl => fingers.left_control = down,
        LeftAlt => fingers.left_alt = down,
        LeftSuper => fingers.left_super = down,
        _ => {}
    }
}

/// Feed physical keys and collect what the desktop gets.
struct Desk {
    sticky: StickyKeys,
    on: bool,
    fingers: KeyboardModifiers,
}

impl Desk {
    fn new() -> Self {
        Self {
            sticky: StickyKeys::default(),
            on: true,
            fingers: KeyboardModifiers::default(),
        }
    }
    fn send(&mut self, key: PhysicalKey, action: KeyAction) -> Vec<KeyboardEvent> {
        follow(&mut self.fingers, key, action);
        // The state after the event, as the input service gives it.
        let event = Event::Key(KeyboardEvent {
            key,
            action,
            modifiers: self.fingers,
        });
        let mut seen = Vec::new();
        while let Some(event) = self.sticky.release(Some(&event), self.on) {
            seen.push(event);
        }
        seen.extend(self.sticky.map(event, self.on));
        while let Some(event) = self.sticky.release(None, self.on) {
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
fn pause_has_no_release_and_completes_a_combination() {
    let mut desk = Desk::new();
    desk.tap(LeftControl);
    let pause = desk.send(PhysicalKey::Pause, KeyAction::Pulse);
    assert!(pause[0].modifiers.left_control);
    assert_eq!((pause[1].key, pause[1].action), (LeftControl, Release));
    assert_eq!(desk.sticky, StickyKeys::default());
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
    let release = desk.sticky.release(None, false).expect("Alt is let go");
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
    assert_eq!(desk.sticky.release(None, true), None);
}

/// The input service can say that a key is down that this filter never saw.
#[test]
fn switched_off_every_event_passes_unchanged() {
    let mut sticky = StickyKeys::default();
    let shift = KeyboardModifiers {
        left_shift: true,
        right_alt: true,
        caps_lock: true,
        ..KeyboardModifiers::default()
    };
    for key in [PhysicalKey::F10, KeyC, LeftShift, PhysicalKey::RightAlt] {
        for action in [Press, KeyAction::Repeat, KeyAction::Pulse, Release] {
            let event = Event::Key(KeyboardEvent {
                key,
                action,
                modifiers: shift,
            });
            assert_eq!(sticky.release(Some(&event), false), None);
            assert_eq!(sticky.map(event, false), Some(event));
            let cancel = Event::Cancel(CancelReason::QueueFull);
            assert_eq!(sticky.map(cancel, false), Some(cancel));
        }
    }
}

#[test]
fn a_locked_key_still_joins_a_held_combination() {
    let mut desk = Desk::new();
    desk.tap(LeftControl);
    desk.tap(LeftControl);
    assert_eq!(desk.send(LeftControl, Press), []);
    assert_eq!(desk.send(LeftAlt, Press).len(), 1);
    let delete = desk.send(PhysicalKey::Delete, Press)[0];
    assert!(delete.modifiers.left_control && delete.modifiers.left_alt);
    desk.send(PhysicalKey::Delete, Release);
    desk.send(LeftAlt, Release);
    let end = desk.send(LeftControl, Release);
    assert_eq!((end[0].key, end[0].action), (LeftControl, Release));
    assert_eq!(desk.sticky.shown(), [Stay::No; 4]);
}

#[test]
fn the_next_key_of_a_fast_typist_is_not_part_of_the_combination() {
    let mut desk = Desk::new();
    desk.tap(LeftControl);
    assert!(desk.send(KeyC, Press)[0].modifiers.left_control);
    let next = desk.send(Tab, Press);
    assert_eq!(
        next.iter().map(|k| (k.key, k.action)).collect::<Vec<_>>(),
        [(LeftControl, Release), (Tab, Press)]
    );
    assert!(!next[1].modifiers.left_control);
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

const SECOND: u64 = nieuw_os_sdk_runtime::clock::MONOTONIC_HZ;

/// The desktop with the setting on, and the steps of its main loop for one event.
struct Machine {
    scene: Scene,
    damage: Damage,
    clipboard: Broker,
    fingers: KeyboardModifiers,
    now: u64,
    seen: Vec<(PhysicalKey, KeyAction)>,
    locked: bool,
}

impl Machine {
    fn new() -> Self {
        let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
        scene.shell.connect_settings(77, 9, 300, 0);
        let mut frame = scene.shell.take_settings_request().unwrap();
        let op = u16::from_le_bytes([frame[6], frame[7]]) | proto::REPLY;
        let on = proto::defaults()
            .with_sticky_keys(true)
            .with_timers(Timers::default().next_blank());
        frame[6..8].copy_from_slice(&op.to_le_bytes());
        frame[24..32].copy_from_slice(&proto::COMMITTED.to_le_bytes());
        frame[32..40].copy_from_slice(&encode(on).to_le_bytes());
        assert!(scene.shell.settings_reply(77, 0, proto::TAG, &frame));
        assert!(scene.shell.settings().input.sticky_keys);
        let mut machine = Self {
            scene,
            damage: Damage::new(1280, 720).unwrap(),
            clipboard: Broker::new(),
            fingers: KeyboardModifiers::default(),
            now: SECOND,
            seen: Vec::new(),
            locked: false,
        };
        machine.open(Page::Desktop);
        machine
    }
    fn cover(&mut self) {
        self.scene
            .revoke_new_cover(
                &mut self.damage,
                [&mut None, &mut None],
                &mut [],
                &mut self.clipboard,
            )
            .unwrap();
    }
    /// Go to a page as the main loop does when its cover of the apps changes.
    fn open(&mut self, page: Page) {
        self.scene.shell.open(page);
        self.scene
            .revoke_cover_input(
                &mut self.damage,
                [&mut None, &mut None],
                &mut [],
                &mut self.clipboard,
            )
            .unwrap();
    }
    fn offer(&mut self, offered: Option<Event>) {
        loop {
            self.cover();
            let keys = self.scene.preview_keys(offered);
            let event = keys.event.and_then(|event| self.scene.prepare_input(event));
            self.scene.set_sticky(keys.sticky, &mut self.damage);
            let decision = self
                .scene
                .accept_acknowledged_input(
                    self.now,
                    event,
                    &mut self.damage,
                    [&mut None, &mut None],
                    &mut [],
                    &mut self.clipboard,
                )
                .unwrap();
            self.locked = decision == AckDecision::Locked;
            if let AckDecision::Forward(Event::Key(key)) = decision {
                self.seen.push((key.key, key.action));
                self.scene.shell.key(key, 1280, 720, 1);
            }
            if !keys.owed && (offered.is_some() || event.is_none()) {
                break;
            }
        }
    }
    fn key(&mut self, key: PhysicalKey, action: KeyAction) {
        follow(&mut self.fingers, key, action);
        self.offer(Some(Event::Key(KeyboardEvent {
            key,
            action,
            modifiers: self.fingers,
        })));
        if !self.locked {
            self.offer(None);
        }
    }
    fn tap(&mut self, key: PhysicalKey) {
        self.key(key, Press);
        self.key(key, Release);
    }
    fn click(&mut self) {
        for down in [1, 0] {
            self.offer(Some(Event::Mouse {
                x: 640,
                y: 360,
                input: MouseEvent {
                    buttons: MouseButtons::checked(down).unwrap(),
                    changed: MouseButtons::checked(1).unwrap(),
                    dx: 0,
                    dy: 0,
                    x_overflow: false,
                    y_overflow: false,
                },
            }));
        }
        self.offer(None);
    }
    fn stays(&self) -> [Stay; 4] {
        self.scene.sticky().shown()
    }
}
const NONE: [Stay; 4] = [Stay::No; 4];

#[test]
fn ctrl_alt_delete_locks_one_key_at_a_time_and_held() {
    let mut desk = Machine::new();
    desk.tap(LeftControl);
    desk.tap(LeftAlt);
    desk.key(PhysicalKey::Delete, Press);
    assert!(desk.locked);
    assert_eq!((desk.scene.shell.page(), desk.stays()), (Page::Lock, NONE));
    desk.key(PhysicalKey::Delete, Release);
    // Still emptying the queue of before the lock: this tap is dropped and starts nothing.
    desk.tap(LeftControl);
    assert_eq!(desk.stays(), NONE);
    desk.scene.input_drained(0);
    desk.tap(LeftControl);
    assert_eq!(desk.stays()[1], Stay::Once);
    desk.open(Page::Desktop);
    assert_eq!(desk.stays(), NONE);
    for key in [LeftControl, LeftAlt, PhysicalKey::Delete] {
        assert!(!desk.locked);
        desk.key(key, Press);
    }
    assert!(desk.locked, "the ordinary combination");
}

#[test]
fn a_locked_key_does_not_go_along_to_another_page() {
    let mut desk = Machine::new();
    for (from, to) in [
        (Page::Auth, Page::Desktop),
        (Page::Desktop, Page::Capability),
        (Page::Desktop, Page::Lock),
    ] {
        desk.open(from);
        desk.tap(LeftShift);
        desk.tap(LeftShift);
        assert_eq!(desk.stays()[0], Stay::Locked);
        desk.open(to);
        assert_eq!(desk.stays(), NONE);
        desk.offer(None);
        // Its next tap is a first tap again.
        desk.tap(LeftShift);
        assert_eq!(desk.stays()[0], Stay::Once);
    }
}

#[test]
fn a_locked_key_does_not_go_from_the_lock_to_the_password() {
    let mut desk = Machine::new();
    for (from, to) in [
        (Page::Lock, Page::Users),
        (Page::Users, Page::Auth),
        (Page::Search, Page::Settings),
    ] {
        // These pages cover the apps in the same way, so the main loop does not revoke.
        desk.scene.shell.open(from);
        desk.offer(None);
        desk.tap(LeftShift);
        desk.tap(LeftShift);
        assert_eq!(desk.stays()[0], Stay::Locked, "{from:?}");
        desk.scene.shell.open(to);
        desk.offer(None);
        assert_eq!(desk.stays(), NONE, "{to:?}");
        assert_eq!(desk.seen.last(), Some(&(LeftShift, Release)));
    }
}

#[test]
fn a_click_completes_a_combination() {
    let mut desk = Machine::new();
    desk.tap(LeftControl);
    desk.click();
    assert_eq!(desk.stays(), NONE);
    assert_eq!(
        desk.seen,
        [(LeftControl, Press), (LeftControl, Release)],
        "and lets go of the key"
    );
    // Held during a click it was not a tap, so it stays down no longer than the finger.
    desk.key(LeftControl, Press);
    desk.click();
    desk.key(LeftControl, Release);
    assert_eq!(desk.stays(), NONE);
}

#[test]
fn a_dimmed_screen_lets_go_and_super_opens_nothing_by_itself() {
    let mut desk = Machine::new();
    let blank = u64::from(desk.scene.shell.settings().timers.blank_minutes()) * 60 * SECOND;
    desk.tap(LeftSuper);
    assert_eq!(desk.stays()[3], Stay::Once);
    for at in [blank - 10 * SECOND, blank + 2 * SECOND] {
        desk.now = SECOND + at;
        desk.offer(None);
        assert_eq!(desk.stays(), NONE);
        assert_eq!(desk.scene.shell.page(), Page::Desktop);
    }
    // The tap that wakes a black screen starts no combination either.
    desk.tap(LeftControl);
    assert_eq!(desk.stays(), NONE);
    desk.tap(LeftSuper);
    desk.tap(LeftSuper);
    assert_eq!(desk.scene.shell.page(), Page::Search);
}

#[test]
fn a_screen_reader_can_tell_which_keys_stay_down() {
    let mut desk = Machine::new();
    desk.tap(LeftControl);
    desk.tap(LeftAlt);
    desk.tap(LeftAlt);
    let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
    let count = desk.scene.sem1_nodes(&mut nodes).unwrap();
    let told: Vec<_> = nodes[..count]
        .iter()
        .filter(|node| (sem1::STICKY..sem1::STICKY + 4).contains(&node.id))
        .map(|node| (node.label, node.description, node.live))
        .collect();
    assert_eq!(
        told,
        [
            ("Ctrl", Some(UI.sticky_once()), Live::Polite),
            ("Alt", Some(UI.sticky_locked()), Live::Polite)
        ]
    );
}

/// A finger that never left Shift still protects F10 after a lock, and a key
/// that stayed down does not reach the page that asks for a password.
#[test]
fn a_lock_lets_go_and_keeps_what_the_fingers_do() {
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    let mut damage = Damage::new(1280, 720).unwrap();
    let mut desk = Desk::new();
    desk.tap(LeftControl);
    desk.send(LeftShift, Press);
    scene.set_sticky(desk.sticky, &mut damage);
    let mut clipboard = Broker::new();
    for locks in [false, true] {
        if locks {
            scene.shell.lock();
        }
        scene
            .revoke_new_cover(&mut damage, [&mut None, &mut None], &mut [], &mut clipboard)
            .unwrap();
        assert_eq!(scene.sticky().shown() == [Stay::No; 4], locks);
    }
    desk.sticky = scene.sticky();
    let f10 = desk.send(PhysicalKey::F10, Press);
    let f10 = f10.last().unwrap();
    assert!(f10.modifiers.left_shift && !f10.modifiers.left_control);
}
