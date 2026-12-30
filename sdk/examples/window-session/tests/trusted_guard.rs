//! Veld overlays and shortcuts stay below main's trusted shell. Host model of
//! the compositor routing order, including switcher, palette and shell.
use nieuw_os_input_client::clipboard::{Header, Operation};
use nieuw_os_input_core::{wire, CancelReason, Event};
use nieuw_os_window_session::scene::{
    trusted_shell_key, AckDecision, Damage, Scene, WorkspaceMode,
};
use nieuw_os_window_session::shell::Page;
use nieuw_os_window_session::{
    clipboard::{Broker, Notice},
    input::Queue,
};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

const DISPLAYS: [(u32, u32, u32); 2] = [(1280, 720, 1), (1920, 1080, 2)];

fn chord(key: PhysicalKey, modifiers: KeyboardModifiers) -> KeyboardEvent {
    KeyboardEvent {
        key,
        action: KeyAction::Press,
        modifiers,
    }
}
fn plain(key: PhysicalKey) -> KeyboardEvent {
    chord(key, KeyboardModifiers::default())
}
fn alt(key: PhysicalKey) -> KeyboardEvent {
    chord(
        key,
        KeyboardModifiers {
            left_alt: true,
            ..Default::default()
        },
    )
}
fn shift(key: PhysicalKey) -> KeyboardEvent {
    chord(
        key,
        KeyboardModifiers {
            left_shift: true,
            ..Default::default()
        },
    )
}
fn ctrl(key: PhysicalKey) -> KeyboardEvent {
    chord(
        key,
        KeyboardModifiers {
            left_control: true,
            ..Default::default()
        },
    )
}
fn with_super(key: PhysicalKey) -> KeyboardEvent {
    chord(
        key,
        KeyboardModifiers {
            left_super: true,
            ..Default::default()
        },
    )
}
fn tap(scene: &mut Scene, damage: &mut Damage, key: KeyboardEvent) -> bool {
    let consumed = scene.palette_key(key, damage).unwrap();
    let mut release = key;
    release.action = KeyAction::Release;
    scene.palette_key(release, damage).unwrap();
    consumed
}
fn center(r: nieuw_os_graphics::Rect) -> (u32, u32) {
    (
        (r.x + r.width as i32 / 2) as u32,
        (r.y + r.height as i32 / 2) as u32,
    )
}
const FIVE_MINUTES: u64 = 300 * nieuw_os_sdk_runtime::clock::MONOTONIC_HZ;

fn ack(scene: &mut Scene, now: u64, event: Event) -> Option<Event> {
    let prepared = scene.prepare_input(event);
    match scene
        .accept_acknowledged_input(
            now,
            prepared,
            &mut Damage::new(1280, 720).unwrap(),
            [&mut None, &mut None],
            &mut [],
            &mut Broker::new(),
        )
        .unwrap()
    {
        AckDecision::Forward(event) => Some(event),
        AckDecision::Ignored => None,
        AckDecision::Locked => panic!("unexpected timeout"),
    }
}

#[test]
fn idle_lock_revokes_cover_input_once_and_drains_old_activations_before_return() {
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    let mut damage = Damage::new(1280, 720).unwrap();
    let mut queues = [
        Queue::new(42, 1, 17).unwrap(),
        Queue::new(43, 2, 17).unwrap(),
    ];
    let mut clipboard = Broker::new();
    let (mut capture, mut hover) = (Some(1), Some(0));
    let before = queues.each_ref().map(Queue::generation);
    let start = 10 * FIVE_MINUTES;
    let enter = Event::Key(plain(PhysicalKey::Enter));
    macro_rules! due {
        ($now:expr) => {
            scene
                .lock_if_idle(
                    $now,
                    &mut damage,
                    [&mut capture, &mut hover],
                    &mut queues,
                    &mut clipboard,
                )
                .unwrap()
        };
    }
    assert!(!due!(start));
    scene.select(1).unwrap();
    let layout = scene.windows.map(|w| w.body);
    open_overlay(&mut scene, &mut damage, 3);
    assert!(tap(&mut scene, &mut damage, plain(PhysicalKey::Left)));
    assert!(ack(
        &mut scene,
        start + 100,
        Event::Key(plain(PhysicalKey::Left))
    )
    .is_some());
    let deadline = start + 100 + FIVE_MINUTES;
    assert!(!due!(deadline - 1));
    let q = &mut queues[1];
    q.push(Event::Key(ctrl(PhysicalKey::C))).unwrap();
    let peek = wire::Request {
        operation: wire::Operation::Peek,
        id: 1,
        epoch: 17,
        arg0: 0,
        arg1: 0,
    }
    .encode();
    let offer = q.handle(43, &peek).unwrap();
    let copy = Header {
        operation: Operation::Copy,
        request: 2,
        epoch: 17,
        sequence: u64::from_le_bytes(offer[48..56].try_into().unwrap()),
        generation: u64::from_le_bytes(offer[56..64].try_into().unwrap()),
    };
    assert!(q.authorizes_clipboard(43, copy));
    // The input service completed this ACK after the turn crossed the deadline.
    let offered = scene.prepare_input(enter);
    assert_eq!(offered, Some(enter));
    let decision = scene
        .accept_acknowledged_input(
            deadline,
            offered,
            &mut damage,
            [&mut capture, &mut hover],
            &mut queues,
            &mut clipboard,
        )
        .unwrap();
    assert!(!queues[1].authorizes_clipboard(43, copy));
    assert_ne!(
        queues[1]
            .refresh_for_window(&offer, scene.keyboard_focus_visible(1))
            .unwrap(),
        offer
    );
    assert_eq!(decision, AckDecision::Locked);
    assert_eq!(scene.shell.page(), Page::Lock);
    assert_eq!(scene.windows.map(|w| w.body), layout);
    assert_eq!(scene.focused, 1);
    assert_eq!((capture, hover), (None, None));
    assert!(!scene.overlay_is_open());
    assert_eq!(clipboard.notice(), Notice::Cleared);
    assert_eq!(
        queues.each_ref().map(Queue::generation),
        before.map(|n| n + 1)
    );
    assert!(ack(&mut scene, deadline + 1, enter).is_none());
    assert!(!due!(deadline + FIVE_MINUTES));
    assert_eq!(
        queues.each_ref().map(Queue::generation),
        before.map(|n| n + 1)
    );
    let mut area = 0;
    while let Some(tile) = damage.next_tile() {
        area += tile.width * tile.height;
    }
    assert_eq!(area, 1280 * 720);
    scene.input_drained(0);
    assert!(!scene.finish_unlock(false, [Some(1), Some(1)]));
    let wake = deadline + FIVE_MINUTES + 10;
    for (i, page) in [Page::Users, Page::Auth, Page::Unlocking]
        .into_iter()
        .enumerate()
    {
        for action in [KeyAction::Press, KeyAction::Release] {
            let key = KeyboardEvent {
                action,
                ..plain(PhysicalKey::Enter)
            };
            assert_eq!(
                ack(&mut scene, wake + i as u64, Event::Key(key)),
                Some(Event::Key(key))
            );
            scene.shell.key(key, 1280, 720, 1);
        }
        assert_eq!(scene.shell.page(), page);
    }
    assert!(!scene.finish_unlock(true, [Some(1), Some(1)]));
    assert!(scene.finish_unlock(false, [Some(1), Some(1)]));
    assert_eq!(scene.focused, 1);
    // A held key or mouse chord from the old session may outlive guest re-entry.
    for action in [KeyAction::Repeat, KeyAction::Release] {
        let held = KeyboardEvent {
            action,
            ..plain(PhysicalKey::B)
        };
        assert_eq!(idle_key(&mut scene, &mut damage, wake + 2, held), None);
    }
    assert_eq!(
        idle_key(&mut scene, &mut damage, wake + 2, plain(PhysicalKey::B)),
        Some(plain(PhysicalKey::B))
    );
    assert!(due!(wake + 2 + FIVE_MINUTES));
}

#[test]
fn idle_lock_tracks_real_motion_and_button_changes_but_ignores_repeats_and_resync() {
    use ui_core::{MouseButtons, MouseEvent};
    let event = |dx, bits| Event::Mouse {
        input: MouseEvent {
            dx,
            dy: 0,
            buttons: MouseButtons::checked(bits).unwrap(),
            changed: MouseButtons::checked(bits).unwrap(),
            x_overflow: false,
            y_overflow: false,
        },
        x: 10,
        y: 10,
    };
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    let mut damage = Damage::new(1280, 720).unwrap();
    let mut check = |scene: &mut Scene, now| {
        scene
            .lock_if_idle(
                now,
                &mut damage,
                [&mut None, &mut None],
                &mut [],
                &mut Broker::new(),
            )
            .unwrap()
    };
    assert!(!check(&mut scene, 0));
    assert!(ack(&mut scene, 10, event(3, 0)).is_some());
    assert!(!check(&mut scene, FIVE_MINUTES));
    assert!(ack(&mut scene, FIVE_MINUTES, event(0, 1)).is_some());
    assert!(!check(&mut scene, FIVE_MINUTES + 10));
    for ev in [
        event(0, 0),
        Event::Cancel(CancelReason::Resync),
        Event::PointerLeave,
        Event::Appearance {
            high_contrast: true,
        },
        Event::Key(KeyboardEvent {
            action: KeyAction::Repeat,
            ..plain(PhysicalKey::Enter)
        }),
    ] {
        assert_eq!(ack(&mut scene, 2 * FIVE_MINUTES - 1, ev), Some(ev));
    }
    assert!(check(&mut scene, 2 * FIVE_MINUTES));
    assert_eq!(scene.shell.page(), Page::Lock);
    scene.input_drained(0);
    let mut held = event(2, 1);
    if let Event::Mouse { input, .. } = &mut held {
        input.changed = MouseButtons::default();
    }
    assert!(ack(&mut scene, 2 * FIVE_MINUTES + 1, held).is_none());
    let mut release = event(0, 0);
    if let Event::Mouse { input, .. } = &mut release {
        input.changed = MouseButtons::checked(1).unwrap();
    }
    assert!(ack(&mut scene, 2 * FIVE_MINUTES + 2, release).is_none());
    assert!(ack(&mut scene, 2 * FIVE_MINUTES + 3, event(0, 1)).is_some());
}

#[test]
fn ctrl_alt_delete_locks_from_every_page_before_an_app_or_overlay_sees_it() {
    use PhysicalKey::{Delete, KeypadDecimal, LeftAlt, LeftControl, RightAlt};
    let both = KeyboardModifiers {
        left_control: true,
        right_alt: true,
        ..Default::default()
    };
    let one = |control| KeyboardModifiers {
        left_control: control,
        left_alt: !control,
        ..Default::default()
    };
    let send = |scene: &mut Scene, queues: &mut [Queue], broker: &mut Broker, key| {
        let event = scene.prepare_input(Event::Key(key));
        let mut damage = Damage::new(1280, 720).unwrap();
        let mut owners = [Some(0), Some(0)];
        let [capture, hover] = &mut owners;
        let owned = [capture, hover];
        let decision = scene
            .accept_acknowledged_input(1, event, &mut damage, owned, queues, broker)
            .unwrap();
        if decision == AckDecision::Locked {
            assert_eq!(owners, [None, None]);
        }
        decision
    };
    for page in [
        Page::Desktop,
        Page::Search,
        Page::Settings,
        Page::Session,
        Page::Launcher,
        Page::Users,
        Page::Auth,
        Page::Unlocking,
        Page::Capability,
        Page::Welcome,
        Page::Language,
        Page::ProfileName,
        Page::Password,
        Page::Storage,
        Page::Summary,
    ] {
        for key in [Delete, KeypadDecimal] {
            let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
            let mut queues = [Queue::new(42, 1, 17).unwrap()];
            let mut broker = Broker::new();
            // The pages of first use open only in this preview.
            scene.shell = nieuw_os_window_session::shell::Shell::new(true);
            scene.shell.open(page);
            assert_eq!(scene.shell.page(), page);
            if page == Page::Password {
                scene.shell.key(plain(PhysicalKey::A), 1280, 720, 1);
                assert_eq!(scene.shell.held_secret_bytes(), 1);
            }
            for modifiers in [Default::default(), one(true), one(false)] {
                let event = chord(key, modifiers);
                let forwarded = AckDecision::Forward(Event::Key(event));
                assert_eq!(send(&mut scene, &mut queues, &mut broker, event), forwarded);
                assert_eq!(scene.shell.page(), page);
            }
            if page == Page::Desktop {
                // The switcher would otherwise own the keyboard.
                let tab = alt(PhysicalKey::Tab);
                let mut damage = Damage::new(1280, 720).unwrap();
                assert!(scene.switcher_key(tab, &mut damage).unwrap());
            }
            let before = queues[0].generation();
            let event = chord(key, both);
            assert_eq!(
                send(&mut scene, &mut queues, &mut broker, event),
                AckDecision::Locked
            );
            assert_eq!(scene.shell.page(), Page::Lock, "{page:?}");
            assert_eq!(scene.shell.held_secret_bytes(), 0);
            assert_eq!(queues[0].generation(), before + 1);
            assert_eq!(broker.notice(), Notice::Cleared);
            // The rest of the chord acts on nothing, and a second one stays here.
            scene.input_drained(0);
            for held in [key, LeftControl, LeftAlt] {
                let release = KeyboardEvent {
                    action: KeyAction::Release,
                    ..plain(held)
                };
                assert_eq!(scene.prepare_input(Event::Key(release)), None);
            }
            for pressed in [LeftControl, RightAlt] {
                send(&mut scene, &mut queues, &mut broker, plain(pressed));
            }
            assert_eq!(
                send(&mut scene, &mut queues, &mut broker, event),
                AckDecision::Ignored
            );
            assert_eq!(scene.shell.page(), Page::Lock);
        }
    }
}

#[test]
fn ctrl_alt_delete_locks_from_a_black_screen_with_the_modifiers_already_held() {
    const MINUTE: u64 = FIVE_MINUTES / 5;
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    scene.shell.open(Page::Settings);
    use nieuw_os_graphics::text::labels::UI;
    for label in [UI.display(), UI.blank_never()] {
        let control = scene
            .shell
            .controls(1280, 720, 1)
            .into_iter()
            .flatten()
            .find(|c| c.label.split(" · ").next() == label.split(" · ").next())
            .unwrap();
        let at = center(control.bounds);
        for down in [true, false] {
            scene.shell.mouse(at, down, down, 1280, 720, 1);
        }
    }
    let mut send = |now, event| {
        let mut damage = Damage::new(1280, 720).unwrap();
        let owners = [&mut None, &mut None];
        scene
            .accept_acknowledged_input(now, event, &mut damage, owners, &mut [], &mut Broker::new())
            .unwrap()
    };
    send(0, None);
    send(MINUTE, None);
    let both = KeyboardModifiers {
        left_control: true,
        left_alt: true,
        ..Default::default()
    };
    let key = Event::Key(chord(PhysicalKey::Delete, both));
    assert_eq!(send(MINUTE + 1, Some(key)), AckDecision::Locked);
    assert_eq!(scene.shell.page(), Page::Lock);
}

#[test]
fn idle_lock_checks_the_deadline_even_without_a_dispatchable_offer() {
    // Both refused and superseded ACKs commit no event.
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    let mut damage = Damage::new(1280, 720).unwrap();
    let mut queues = [Queue::new(42, 1, 17).unwrap()];
    let mut broker = Broker::new();
    let before = queues[0].generation();
    let mut reject = |now| {
        scene
            .accept_acknowledged_input(
                now,
                None,
                &mut damage,
                [&mut None, &mut None],
                &mut queues,
                &mut broker,
            )
            .unwrap()
    };
    assert_eq!(reject(0), AckDecision::Ignored);
    assert_eq!(reject(FIVE_MINUTES - 1), AckDecision::Ignored);
    assert_eq!(reject(FIVE_MINUTES), AckDecision::Locked);
    assert_eq!(scene.shell.page(), Page::Lock);
    assert_eq!(queues[0].generation(), before + 1);
    assert_eq!(broker.notice(), Notice::Cleared);
}

#[test]
fn idle_lock_survives_time_jumps_and_rejects_stale_clicks_under_a_cover() {
    for (start, now) in [(0, u64::MAX), (u64::MAX - 10, 1)] {
        let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
        let mut damage = Damage::new(1280, 720).unwrap();
        let mut check = |scene: &mut Scene, now| {
            scene
                .lock_if_idle(
                    now,
                    &mut damage,
                    [&mut None, &mut None],
                    &mut [],
                    &mut Broker::new(),
                )
                .unwrap()
        };
        scene.shell.open(Page::Session);
        assert!(!check(&mut scene, start));
        let p = center(scene.shell.controls(1280, 720, 1)[0].unwrap().bounds);
        scene.shell.mouse(p, true, true, 1280, 720, 1);
        assert!(check(&mut scene, now));
        let lock = center(scene.shell.controls(1280, 720, 1)[0].unwrap().bounds);
        scene.shell.mouse(lock, false, false, 1280, 720, 1);
        assert_eq!(scene.shell.page(), Page::Lock);
    }
}
/// Every Veld overlay, opened through its real shortcut or pointer route.
fn idle_key(
    scene: &mut Scene,
    damage: &mut Damage,
    now: u64,
    key: KeyboardEvent,
) -> Option<KeyboardEvent> {
    let event = Event::Key(key);
    if !scene.shell.blocks_apps() {
        assert!(!scene
            .prepare_input(event)
            .is_some_and(|e| scene.session_action(e)));
    }
    let Event::Key(key) = ack(scene, now, event)? else {
        unreachable!()
    };
    if dispatch_key(scene, damage, key) {
        return None;
    }
    (!scene.shell.key(key, 1280, 720, 1).consumed).then_some(key)
}

fn mouse_return(held: KeyboardEvent) -> (Scene, Damage) {
    use ui_core::{MouseButtons, MouseEvent};
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    let mut damage = Damage::new(1280, 720).unwrap();
    idle_key(&mut scene, &mut damage, 0, held);
    assert!(scene
        .lock_if_idle(
            FIVE_MINUTES,
            &mut damage,
            [&mut None, &mut None],
            &mut [],
            &mut Broker::new()
        )
        .unwrap());
    scene.input_drained(0);
    for next in [Page::Users, Page::Auth, Page::Unlocking] {
        let p = center(scene.shell.controls(1280, 720, 1)[0].unwrap().bounds);
        for down in [true, false] {
            let event = Event::Mouse {
                x: p.0,
                y: p.1,
                input: MouseEvent {
                    dx: 0,
                    dy: 0,
                    buttons: MouseButtons::checked(u8::from(down)).unwrap(),
                    changed: MouseButtons::checked(1).unwrap(),
                    x_overflow: false,
                    y_overflow: false,
                },
            };
            assert_eq!(ack(&mut scene, FIVE_MINUTES + 1, event), Some(event));
            dispatch_mouse(&mut scene, &mut damage, p, down, down);
        }
        assert_eq!(scene.shell.page(), next);
    }
    assert!(scene.finish_unlock(false, [Some(1), Some(1)]));
    (scene, damage)
}

#[test]
fn idle_lock_drops_old_trusted_repeats_before_shell_dispatch() {
    let key = plain(PhysicalKey::F3);
    let (mut scene, mut damage) = mouse_return(key);
    for action in [KeyAction::Repeat, KeyAction::Release] {
        assert_eq!(
            idle_key(
                &mut scene,
                &mut damage,
                FIVE_MINUTES + 2,
                KeyboardEvent { action, ..key }
            ),
            None
        );
        assert_eq!(scene.shell.page(), Page::Desktop);
    }
    idle_key(&mut scene, &mut damage, FIVE_MINUTES + 3, key);
    assert_eq!(scene.shell.page(), Page::Search);
}

#[test]
fn idle_lock_does_not_close_a_window_with_old_alt_and_fresh_f4() {
    let alt_key = alt(PhysicalKey::LeftAlt);
    let (mut scene, mut damage) = mouse_return(alt_key);
    let now = FIVE_MINUTES + 2;
    let old = idle_key(&mut scene, &mut damage, now, alt(PhysicalKey::F4));
    assert_eq!(scene.take_close_request(), None);
    assert_eq!(old, Some(plain(PhysicalKey::F4)));
    for key in [PhysicalKey::F4, PhysicalKey::LeftAlt] {
        idle_key(
            &mut scene,
            &mut damage,
            now,
            KeyboardEvent {
                action: KeyAction::Release,
                ..plain(key)
            },
        );
    }
    idle_key(&mut scene, &mut damage, now, alt_key);
    idle_key(&mut scene, &mut damage, now, alt(PhysicalKey::F4));
    assert_eq!(scene.take_close_request(), Some(scene.focused));
}

#[test]
fn idle_lock_strips_held_modifiers_before_session_gate_and_app_forwarding() {
    use PhysicalKey::*;
    for (held, chord) in [
        (with_super(LeftSuper), with_super(I)),
        (ctrl(LeftControl), ctrl(V)),
        (shift(LeftShift), shift(B)),
    ] {
        let (mut scene, mut damage) = mouse_return(held);
        let now = FIVE_MINUTES + 2;
        let app = idle_key(&mut scene, &mut damage, now, chord);
        assert_eq!(app, Some(plain(chord.key)));
        assert_eq!(scene.shell.page(), Page::Desktop);
        if held.key == LeftShift {
            assert!(scene.prepare_input(Event::Key(shift(F10))).is_none());
        }
        idle_key(
            &mut scene,
            &mut damage,
            now,
            KeyboardEvent {
                action: KeyAction::Release,
                ..chord
            },
        );
        assert_eq!(
            idle_key(
                &mut scene,
                &mut damage,
                now,
                KeyboardEvent {
                    action: KeyAction::Release,
                    ..plain(held.key)
                }
            ),
            None
        );
        // A superseded modifier preview cannot give ownership to the next key.
        assert_eq!(
            scene.prepare_input(Event::Key(held)),
            Some(Event::Key(held))
        );
        assert_eq!(
            scene.prepare_input(Event::Key(chord)),
            Some(Event::Key(plain(chord.key)))
        );
        idle_key(&mut scene, &mut damage, now, held);
        if held.key == LeftSuper {
            let event = scene.prepare_input(Event::Key(chord)).unwrap();
            assert!(scene.session_action(event));
            assert_eq!(ack(&mut scene, now, event), Some(event));
            assert!(!dispatch_key(&mut scene, &mut damage, chord));
            scene.shell.key(chord, 1280, 720, 1);
            assert_eq!(scene.shell.page(), Page::Settings);
        } else {
            assert_eq!(idle_key(&mut scene, &mut damage, now, chord), Some(chord));
        }
    }
}

#[test]
fn idle_lock_preserves_device_locks_and_each_fresh_right_modifier() {
    use PhysicalKey::*;
    for (key, modifiers) in [
        (
            RightControl,
            KeyboardModifiers {
                right_control: true,
                ..Default::default()
            },
        ),
        (
            RightShift,
            KeyboardModifiers {
                right_shift: true,
                ..Default::default()
            },
        ),
        (
            RightSuper,
            KeyboardModifiers {
                right_super: true,
                ..Default::default()
            },
        ),
        (
            RightAlt,
            KeyboardModifiers {
                right_alt: true,
                ..Default::default()
            },
        ),
    ] {
        let held = chord(key, modifiers);
        let (mut scene, mut damage) = mouse_return(held);
        let locks = KeyboardModifiers {
            caps_lock: true,
            num_lock: true,
            scroll_lock: true,
            ..Default::default()
        };
        let probe = chord(
            B,
            KeyboardModifiers {
                caps_lock: true,
                num_lock: true,
                scroll_lock: true,
                ..modifiers
            },
        );
        assert_eq!(
            scene.prepare_input(Event::Key(probe)),
            Some(Event::Key(chord(B, locks)))
        );
        idle_key(
            &mut scene,
            &mut damage,
            FIVE_MINUTES + 2,
            KeyboardEvent {
                action: KeyAction::Release,
                ..plain(key)
            },
        );
        idle_key(&mut scene, &mut damage, FIVE_MINUTES + 2, held);
        assert_eq!(
            scene.prepare_input(Event::Key(probe)),
            Some(Event::Key(probe))
        );
    }
}

#[test]
fn idle_lock_allows_a_fresh_title_drag_after_mouse_sign_in() {
    use ui_core::{MouseButtons, MouseEvent};
    let (mut scene, mut damage) = mouse_return(alt(PhysicalKey::LeftAlt));
    for (x, held, changed) in [
        (100, true, true),
        (116, true, false),
        (116, false, true),
        (132, false, false),
    ] {
        let event = Event::Mouse {
            x,
            y: 90,
            input: MouseEvent {
                dx: if changed { 0 } else { 16 },
                dy: 0,
                buttons: MouseButtons::checked(u8::from(held)).unwrap(),
                changed: MouseButtons::checked(u8::from(changed)).unwrap(),
                x_overflow: false,
                y_overflow: false,
            },
        };
        assert_eq!(ack(&mut scene, FIVE_MINUTES + 2, event), Some(event));
        dispatch_mouse(&mut scene, &mut damage, (x, 90), held && changed, held);
    }
    assert_eq!(scene.moves, 1);
}

fn open_overlay(scene: &mut Scene, damage: &mut Damage, overlay: usize) {
    match overlay {
        0 => assert!(tap(scene, damage, ctrl(PhysicalKey::K))),
        1 => assert!(tap(scene, damage, alt(PhysicalKey::Space))),
        2 => assert!(tap(scene, damage, alt(PhysicalKey::N))),
        3 => assert!(tap(scene, damage, alt(PhysicalKey::F7))),
        _ => {
            let (x, y) = center(scene.clipboard_notice_bounds());
            scene.mouse_with_damage(x, y, true, true, damage).unwrap();
        }
    }
    assert!(scene.overlay_is_open(), "overlay {overlay}");
}

#[test]
fn closing_settings_keeps_held_keys_out_of_the_resumed_app() {
    for (w, h, s) in DISPLAYS {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        let shell = &mut scene.shell;
        shell.key(with_super(PhysicalKey::I), w, h, s);
        let mut letter = plain(PhysicalKey::B);
        shell.key(letter, w, h, s);
        letter.action = KeyAction::Repeat;
        shell.key(letter, w, h, s);
        assert_eq!(shell.query(), "bb");
        assert!(shell.key(plain(PhysicalKey::Escape), w, h, s).consumed);
        assert_eq!(shell.page(), Page::Desktop);
        for key in [PhysicalKey::Escape, PhysicalKey::B] {
            let mut event = plain(key);
            for action in [KeyAction::Repeat, KeyAction::Release] {
                event.action = action;
                let effect = shell.key(event, w, h, s);
                assert!(effect.consumed, "{key:?} {action:?}");
                assert!(!effect.changed, "a stale key must not interrupt a new drag");
            }
            assert!(!shell.key(plain(key), w, h, s).consumed);
        }
    }
}

#[test]
fn settings_shortcut_belongs_to_the_desktop_and_does_not_type_into_search() {
    let (w, h, s) = DISPLAYS[0];
    let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
    let shell = &mut scene.shell;
    let mut key = with_super(PhysicalKey::I);
    assert!(!trusted_shell_key(plain(PhysicalKey::I)));
    key.modifiers.left_control = true;
    assert!(!trusted_shell_key(key));
    assert!(!shell.key(key, w, h, s).consumed);
    key.modifiers.left_control = false;
    assert!(shell.key(key, w, h, s).consumed);
    assert_eq!(shell.page(), Page::Settings);
    let mut release = plain(PhysicalKey::LeftSuper);
    release.action = KeyAction::Release;
    shell.key(release, w, h, s);
    let mut repeat = plain(PhysicalKey::I);
    repeat.action = KeyAction::Repeat;
    assert!(shell.key(repeat, w, h, s).consumed);
    assert_eq!(shell.query(), "");
    shell.key(shift(PhysicalKey::LeftShift), w, h, s);
    repeat.modifiers.left_shift = true;
    assert!(shell.key(repeat, w, h, s).consumed);
    assert_eq!(shell.query(), "");
    release.key = PhysicalKey::LeftShift;
    shell.key(release, w, h, s);
    release.key = PhysicalKey::I;
    shell.key(release, w, h, s);
    shell.key(plain(PhysicalKey::I), w, h, s);
    assert_eq!(shell.query(), "i");
    shell.key(plain(PhysicalKey::Escape), w, h, s);
    assert_eq!(shell.page(), Page::Desktop);
    // Dismiss before I comes up. Only this release still belongs to Settings.
    shell.key(key, w, h, s);
    shell.key(plain(PhysicalKey::Escape), w, h, s);
    assert!(shell.key(release, w, h, s).consumed);
    assert!(!shell.key(release, w, h, s).consumed);
    shell.lock();
    assert!(shell.key(key, w, h, s).consumed);
    assert_eq!(shell.page(), Page::Lock);
}

#[test]
fn files_shortcut_restores_the_existing_window_and_owns_the_key_until_release() {
    use nieuw_os_window_session::shell::Command;
    let (w, h, s) = DISPLAYS[0];
    let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
    let mut damage = Damage::new(w, h).unwrap();
    scene.minimize(0, &mut damage).unwrap();
    assert_eq!(scene.focused, 1);
    let key = with_super(PhysicalKey::E);
    let mut modified = key;
    modified.modifiers.left_shift = true;
    assert!(!trusted_shell_key(modified));
    assert!(!scene.shell.key(modified, w, h, s).consumed);
    assert!(scene.shell.hidden[0]);
    assert!(trusted_shell_key(key));
    let effect = scene.shell.key(key, w, h, s);
    assert!(effect.consumed && effect.changed);
    assert_eq!(effect.command, Command::Activate(0));
    scene.select(0).unwrap();
    assert!(scene.focused_visible());
    let mut up = plain(PhysicalKey::LeftSuper);
    up.action = KeyAction::Release;
    scene.shell.key(up, w, h, s);
    assert_eq!(scene.shell.page(), Page::Desktop);
    let mut held = plain(PhysicalKey::E);
    held.action = KeyAction::Repeat;
    assert!(scene.shell.key(held, w, h, s).consumed);
    up.key = PhysicalKey::E;
    assert!(scene.shell.key(up, w, h, s).consumed);
    assert!(!scene.shell.key(plain(PhysicalKey::E), w, h, s).consumed);

    scene.shell.closed[0] = true;
    assert_eq!(scene.shell.key(key, w, h, s).command, Command::None);
    assert!(scene.shell.closed[0]);
    scene.shell.key(up, w, h, s);
    scene.shell.lock();
    assert_eq!(scene.shell.key(key, w, h, s).command, Command::None);
    assert_eq!(scene.shell.page(), Page::Lock);
}

#[test]
fn files_shortcut_leaves_the_next_bare_super_available_after_an_overlay() {
    let (w, h, s) = DISPLAYS[0];
    for overlay in [0, 2] {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        let mut damage = Damage::new(w, h).unwrap();
        open_overlay(&mut scene, &mut damage, overlay);
        let down = with_super(PhysicalKey::LeftSuper);
        let mut up = plain(PhysicalKey::LeftSuper);
        up.action = KeyAction::Release;
        let mut e_up = with_super(PhysicalKey::E);
        e_up.action = KeyAction::Release;
        for key in [down, with_super(PhysicalKey::E), e_up, up, down, up] {
            if !scene.switcher_key(key, &mut damage).unwrap()
                && !scene.palette_key(key, &mut damage).unwrap()
            {
                scene.shell.key(key, w, h, s);
            }
        }
        assert!(!scene.overlay_is_open());
        assert_eq!(scene.shell.page(), Page::Search);
    }
}

#[test]
fn trusted_shell_keys_close_every_veld_overlay_and_reach_the_shell() {
    let trusted = [
        (with_super(PhysicalKey::L), Some(Page::Lock)),
        (with_super(PhysicalKey::I), Some(Page::Settings)),
        (plain(PhysicalKey::F3), Some(Page::Search)),
        (plain(PhysicalKey::Menu), Some(Page::Session)),
        (plain(PhysicalKey::F10), None),
        (plain(PhysicalKey::F12), None),
    ];
    for (w, h, s) in DISPLAYS {
        for overlay in 0..5 {
            for (key, page) in trusted {
                assert!(trusted_shell_key(key));
                let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
                let mut damage = Damage::new(w, h).unwrap();
                let origin = scene.windows.map(|window| window.body);
                open_overlay(&mut scene, &mut damage, overlay);
                if overlay == 3 {
                    assert!(tap(&mut scene, &mut damage, plain(PhysicalKey::Right)));
                    assert_ne!(scene.windows.map(|window| window.body), origin);
                }
                // An overlay may never answer Ok(true) for a trusted key, and
                // its repeat is not owned either.
                assert!(!scene.palette_key(key, &mut damage).unwrap());
                let mut repeat = key;
                repeat.action = KeyAction::Repeat;
                assert!(!scene.palette_key(repeat, &mut damage).unwrap());
                assert!(!scene.overlay_is_open());
                assert_eq!(scene.windows.map(|window| window.body), origin);
                let effect = scene.shell.key(key, w, h, s);
                match page {
                    Some(page) => {
                        assert!(effect.consumed);
                        assert_eq!(scene.shell.page(), page);
                        assert!(scene.shell.blocks_apps());
                    }
                    // F10/F12 stay unconsumed for main.rs' native routes.
                    None => assert!(!effect.consumed),
                }
            }
        }
    }
}

#[test]
fn veld_shortcuts_and_pointer_do_nothing_under_lock_or_any_cover() {
    let shortcuts = [
        alt(PhysicalKey::N),
        alt(PhysicalKey::F7),
        alt(PhysicalKey::F9),
        alt(PhysicalKey::Space),
        plain(PhysicalKey::F7),
        plain(PhysicalKey::F8),
        ctrl(PhysicalKey::K),
        shift(PhysicalKey::F10),
    ];
    for (w, h, s) in DISPLAYS {
        for page in [
            Page::Lock,
            Page::Users,
            Page::Auth,
            Page::Unlocking,
            Page::Search,
            Page::Settings,
            Page::Session,
            Page::Capability,
        ] {
            let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
            let mut damage = Damage::new(w, h).unwrap();
            scene.shell.open(page);
            let bodies = scene.windows.map(|window| window.body);
            for key in shortcuts {
                assert!(
                    !scene.palette_key(key, &mut damage).unwrap(),
                    "{page:?} {key:?}"
                );
                let effect = scene.shell.key(key, w, h, s);
                assert!(effect.consumed, "the cover owns {key:?}");
                scene.shell.open(page);
            }
            assert!(!scene.overlay_is_open());
            assert_eq!(scene.workspace_mode(), WorkspaceMode::Work);
            assert_eq!(scene.shell.hidden[..scene.active_count()], [false; 2]);
            assert_eq!(scene.windows.map(|window| window.body), bodies);
            assert_eq!(scene.focused, 0);
            // Pointer: no Veld control, title button or app body reacts, and
            // the compositor never routes a covered pointer to the scene.
            for target in [
                scene.clipboard_notice_bounds(),
                scene.window_menu_button(0),
                scene.minimize_button(1),
                scene.windows[1].body,
            ] {
                let (x, y) = center(target);
                assert!(!scene.desktop_control_at(x, y));
                assert_eq!(
                    scene.mouse_with_damage(x, y, true, true, &mut damage),
                    Ok(None)
                );
                assert_eq!(
                    scene.mouse_with_damage(x, y, false, false, &mut damage),
                    Ok(None)
                );
            }
            assert!(!scene.overlay_is_open());
            assert_eq!(scene.shell.hidden[..scene.active_count()], [false; 2]);
            assert_eq!(scene.focused, 0);
            assert_eq!(scene.hovered_task(), None);
        }
    }
}

#[test]
fn shift_f10_stays_with_an_open_overlay_while_plain_f10_reaches_the_shutdown_route() {
    for (w, h, s) in DISPLAYS {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        let mut damage = Damage::new(w, h).unwrap();
        open_overlay(&mut scene, &mut damage, 3);
        assert!(tap(&mut scene, &mut damage, plain(PhysicalKey::Right)));
        let moved = scene.windows[0].body;
        assert!(!trusted_shell_key(shift(PhysicalKey::F10)));
        assert!(scene
            .palette_key(shift(PhysicalKey::F10), &mut damage)
            .unwrap());
        assert!(scene.keyboard_move_is_active());
        assert_eq!(scene.windows[0].body, moved);
        assert!(!scene
            .palette_key(plain(PhysicalKey::F10), &mut damage)
            .unwrap());
        assert!(!scene.keyboard_move_is_active());
        assert_ne!(scene.windows[0].body, moved, "cancel restores the origin");
        // Under the lock screen Shift+F10 is the cover's key, not the app's.
        scene.shell.lock();
        assert!(!scene
            .palette_key(shift(PhysicalKey::F10), &mut damage)
            .unwrap());
        assert!(scene.shell.key(shift(PhysicalKey::F10), w, h, s).consumed);
    }
}

#[test]
fn overlay_pointer_is_released_at_lock_and_cover() {
    for (w, h, s) in DISPLAYS {
        for (target, guard) in [
            (0, true),
            (1, true),
            (2, true),
            (0, false),
            (1, false),
            (2, false),
        ] {
            let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
            let mut damage = Damage::new(w, h).unwrap();
            // A press swallowed by a Veld control is still held...
            let (x, y) = center(match target {
                0 => scene.minimize_button(0),
                1 => scene.window_menu_button(0),
                _ => scene.clipboard_notice_bounds(),
            });
            assert_eq!(
                scene.mouse_with_damage(x, y, true, true, &mut damage),
                Ok(None)
            );
            // ...when Super+L locks. The compositor closes every overlay as
            // the cover starts; the release then goes to the shell.
            // Without the key guard (any other cover start), the compositor's
            // cover transition alone must release the swallowed press.
            if guard {
                assert!(!scene
                    .palette_key(with_super(PhysicalKey::L), &mut damage)
                    .unwrap());
                assert!(
                    scene
                        .shell
                        .key(with_super(PhysicalKey::L), w, h, s)
                        .consumed
                );
            } else {
                scene.shell.lock();
            }
            assert!(scene.shell.blocks_apps());
            scene.cancel_palette_input(&mut damage);
            scene.cancel_pointer();
            assert!(!scene.overlay_is_open());
            scene.shell.mouse((x, y), false, false, w, h, s);
            scene.shell.open(Page::Desktop);
            // The first click after unlock reaches its app instead of being
            // swallowed by a stale overlay press.
            scene.shell.hidden[..2].fill(false);
            let (bx, by) = center(scene.windows[1].body);
            assert_eq!(
                scene.mouse_with_damage(bx, by, true, true, &mut damage),
                Ok(Some(1)),
                "target {target} guard {guard}"
            );
        }
    }
}

#[test]
fn trusted_guard_keys_are_exactly_the_shell_and_native_routes() {
    for key in [
        with_super(PhysicalKey::L),
        plain(PhysicalKey::F3),
        plain(PhysicalKey::Menu),
        plain(PhysicalKey::F10),
        plain(PhysicalKey::F12),
    ] {
        assert!(trusted_shell_key(key));
    }
    for key in [
        plain(PhysicalKey::L),
        shift(PhysicalKey::F10),
        alt(PhysicalKey::N),
        plain(PhysicalKey::F7),
        ctrl(PhysicalKey::K),
    ] {
        assert!(!trusted_shell_key(key));
    }
}

/// Compositor order for a key: Alt+Tab switcher, then the palette route.
fn dispatch_key(scene: &mut Scene, damage: &mut Damage, key: KeyboardEvent) -> bool {
    scene.switcher_key(key, damage).unwrap() || scene.palette_key(key, damage).unwrap()
}

#[test]
fn alt_tab_during_keyboard_move_rolls_back_and_never_reaches_a_failure_path() {
    for (w, h, s) in DISPLAYS {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        let mut damage = Damage::new(w, h).unwrap();
        let origin = scene.windows.map(|window| window.body);
        assert!(dispatch_key(&mut scene, &mut damage, alt(PhysicalKey::F7)));
        assert!(dispatch_key(
            &mut scene,
            &mut damage,
            plain(PhysicalKey::Right)
        ));
        assert_ne!(scene.windows[0].body, origin[0]);
        let mut tab = alt(PhysicalKey::Tab);
        assert!(scene.switcher_key(tab, &mut damage).unwrap());
        assert!(scene.switcher_is_open());
        assert!(!scene.keyboard_move_is_active());
        assert_eq!(scene.windows.map(|window| window.body), origin);
        // Releasing Alt commits the selection; `select` must not be rejected
        // (the compositor treats Err as a fatal failure).
        tab.key = PhysicalKey::LeftAlt;
        tab.action = KeyAction::Release;
        tab.modifiers = KeyboardModifiers::default();
        assert!(scene.switcher_key(tab, &mut damage).is_ok());
        assert!(!scene.switcher_is_open());
        assert!(!scene.overlay_is_open());
    }
}

/// Combined routing as in the compositor: Veld owns the packet or the shell.
fn dispatch_mouse(
    scene: &mut Scene,
    damage: &mut Damage,
    p: (u32, u32),
    down: bool,
    held: bool,
) -> Option<usize> {
    let (w, h, s) = (scene.width, scene.height, scene.scale);
    if scene.veld_owns_pointer(p.0, p.1) {
        return scene
            .mouse_with_damage(p.0, p.1, down, held, damage)
            .unwrap();
    }
    let effect = scene.shell.mouse(p, down, held, w, h, s);
    if effect.consumed {
        scene.update_pointer(p.0, p.1, damage);
        return None;
    }
    scene
        .mouse_with_damage(p.0, p.1, down, held, damage)
        .unwrap()
}

#[test]
fn title_drag_crosses_orbit_until_release_but_never_takes_a_trusted_cover() {
    for (w, h, s) in DISPLAYS {
        for (motion, locked) in [(false, false), (true, false), (true, true)] {
            let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
            let mut damage = Damage::new(w, h).unwrap();
            let title = (100 * s, 90 * s);
            let rail = (100 * s, h - 20 * s);
            assert!(scene.dock().contains(rail.0 as i32, rail.1 as i32));
            assert_eq!(
                dispatch_mouse(&mut scene, &mut damage, title, true, true),
                None
            );
            if locked {
                scene.shell.lock();
                assert!(!scene.veld_owns_pointer(rail.0, rail.1));
                scene.cancel_pointer();
            }
            if motion {
                assert_eq!(
                    dispatch_mouse(&mut scene, &mut damage, rail, false, true),
                    None
                );
            }
            assert_eq!(scene.moves, u64::from(motion && !locked));
            let stopped = scene.windows[0].body;
            assert_eq!(
                dispatch_mouse(&mut scene, &mut damage, rail, false, false),
                None
            );
            if locked {
                assert!(scene.shell.blocks_apps());
                scene.shell.open(Page::Desktop);
            }
            let body = center(scene.windows[1].body);
            assert_eq!(
                dispatch_mouse(&mut scene, &mut damage, body, true, true),
                Some(1)
            );
            assert_eq!(scene.windows[0].body, stopped);
        }
    }
}

#[test]
fn dismissed_overlay_over_the_dock_owns_its_button_up_and_not_the_next_press() {
    for (w, h, s) in DISPLAYS {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        let mut damage = Damage::new(w, h).unwrap();
        assert!(tap(&mut scene, &mut damage, ctrl(PhysicalKey::K)));
        // Dismiss the palette with a click on the dock, outside the overlay.
        let dock = center(scene.dock());
        assert_eq!(
            dispatch_mouse(&mut scene, &mut damage, dock, true, true),
            None
        );
        assert!(!scene.overlay_is_open());
        assert_eq!(
            dispatch_mouse(&mut scene, &mut damage, dock, false, false),
            None
        );
        // The next packet combines movement with a new press and reaches the app.
        let body = center(scene.windows[1].body);
        assert_eq!(
            dispatch_mouse(&mut scene, &mut damage, body, true, true),
            Some(1)
        );
        // A trusted cover keeps priority over a pending Veld pointer.
        assert!(tap(&mut scene, &mut damage, ctrl(PhysicalKey::K)));
        dispatch_mouse(&mut scene, &mut damage, dock, true, true);
        scene.shell.lock();
        scene.cancel_palette_input(&mut damage);
        assert!(!scene.veld_owns_pointer(dock.0, dock.1));
    }
}

#[test]
fn show_desktop_round_trip_preserves_focus_minimization_and_key_ownership() {
    for (w, h, s) in DISPLAYS {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        let mut damage = Damage::new(w, h).unwrap();
        scene.minimize(0, &mut damage).unwrap();
        scene.toggle_focus(&mut damage);
        let before = scene.shell.hidden;
        let key = with_super(PhysicalKey::D);
        let mut modified = key;
        modified.modifiers.left_shift = true;
        assert!(!trusted_shell_key(modified));
        assert!(!scene.shell.key(modified, w, h, s).consumed);
        open_overlay(&mut scene, &mut damage, 0);
        assert!(!scene.palette_key(key, &mut damage).unwrap());
        assert!(!scene.overlay_is_open());
        let effect = scene.shell.key(key, w, h, s);
        assert!(effect.changed && effect.consumed);
        assert!(!scene.focused_visible());
        assert!(scene.shell.hidden.iter().all(|hidden| *hidden));
        let mut up = plain(PhysicalKey::LeftSuper);
        up.action = KeyAction::Release;
        scene.shell.key(up, w, h, s);
        assert_eq!(scene.shell.page(), Page::Desktop);
        let mut tail = plain(PhysicalKey::D);
        for action in [KeyAction::Repeat, KeyAction::Release] {
            tail.action = action;
            assert!(scene.shell.key(tail, w, h, s).consumed);
            assert!(!scene.focused_visible());
        }
        assert!(scene.shell.key(key, w, h, s).changed);
        assert_eq!(scene.shell.hidden, before);
        assert_eq!(scene.workspace_mode(), WorkspaceMode::Focus);
        assert_eq!(scene.focused, 1);
        assert!(scene.focused_visible());
        scene.shell.lock();
        scene.shell.key(key, w, h, s);
        assert_eq!(scene.shell.page(), Page::Lock);
        assert_eq!(scene.shell.hidden, before);
    }
}

#[test]
fn show_desktop_does_not_revive_closed_windows_or_override_a_new_selection() {
    let (w, h, s) = DISPLAYS[0];
    let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
    let mut damage = Damage::new(w, h).unwrap();
    let key = with_super(PhysicalKey::D);
    scene.shell.key(key, w, h, s);
    scene.select(0).unwrap();
    scene.shell.key(key, w, h, s);
    assert!(!scene.visible(0) && !scene.visible(1));
    scene.shell.key(key, w, h, s);
    assert!(scene.visible(0) && !scene.visible(1));
    scene.select(1).unwrap();
    scene.shell.key(key, w, h, s);
    scene.close_leaf(0, &mut damage).unwrap();
    scene.shell.key(key, w, h, s);
    assert!(!scene.visible(0) && scene.visible(1));
}

#[test]
fn show_desktop_reserves_live_focus_if_the_active_leaf_exits_while_hidden() {
    let (w, h, s) = DISPLAYS[0];
    for closed in [false, true] {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        let mut damage = Damage::new(w, h).unwrap();
        scene.toggle_focus(&mut damage);
        let gone = scene.focused;
        let key = with_super(PhysicalKey::D);
        scene.shell.key(key, w, h, s);
        if closed {
            scene.close_leaf(gone, &mut damage).unwrap();
        } else {
            scene.retire_leaf(gone, &mut damage).unwrap();
        }
        assert_eq!(scene.shell.page(), Page::Desktop);
        assert!(!scene.focused_visible());
        scene.shell.key(key, w, h, s);
        assert_eq!(scene.focused, 1 - gone);
        assert!(scene.focused_visible());
        assert!(!scene.visible(gone));
    }
}

#[test]
fn blank_and_lock_timers_run_independently_and_waking_never_reaches_hidden_content() {
    use ui_core::{MouseButtons, MouseEvent};
    const MINUTE: u64 = FIVE_MINUTES / 5;
    let mouse = |dx, buttons, changed| Event::Mouse {
        input: MouseEvent {
            dx,
            dy: 0,
            buttons: MouseButtons::checked(buttons).unwrap(),
            changed: MouseButtons::checked(changed).unwrap(),
            x_overflow: false,
            y_overflow: false,
        },
        x: 10,
        y: 10,
    };
    let key = |key, action| {
        Event::Key(KeyboardEvent {
            action,
            ..plain(key)
        })
    };
    let pixels = |scene: &Scene| {
        let backing = vec![0x00ff_00ff; 1_750_000];
        let mut pixels = vec![1; 64 * 64];
        let area = nieuw_os_graphics::Rect::new(0, 0, 64, 64);
        scene.render(area, &mut pixels, &backing).unwrap();
        pixels
    };
    let black = |scene: &Scene| pixels(scene).iter().all(|&pixel| pixel == 0);
    let mut damage = Damage::new(1280, 720).unwrap();
    let mut idle = |scene: &mut Scene, now| {
        scene
            .lock_if_idle(
                now,
                &mut damage,
                [&mut None, &mut None],
                &mut [],
                &mut Broker::new(),
            )
            .unwrap()
    };
    let start = |blank, lock| {
        use nieuw_os_graphics::text::labels::UI;
        let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
        scene.shell.open(Page::Settings);
        let mut click = |label: &str| {
            let control = scene
                .shell
                .controls(1280, 720, 1)
                .into_iter()
                .flatten()
                .find(|c| c.label.split(" · ").next() == label.split(" · ").next())
                .unwrap()
                .bounds;
            for down in [true, false] {
                let at = center(control);
                scene.shell.mouse(at, down, down, 1280, 720, 1);
            }
        };
        click(UI.display());
        for _ in 0..blank {
            click(UI.blank_never());
        }
        for _ in 0..lock {
            click(UI.lock_5());
        }
        scene
    };

    // Default: never dim or blank, lock after five minutes.
    let mut scene = start(0, 0);
    let lit = pixels(&scene);
    assert!(!idle(&mut scene, 0));
    assert!(!idle(&mut scene, FIVE_MINUTES - 1));
    assert_eq!(pixels(&scene), lit);
    assert!(idle(&mut scene, FIVE_MINUTES));
    assert!(!idle(&mut scene, 100 * FIVE_MINUTES));
    assert!(!black(&scene));

    // Blank after one minute, lock after fifteen. Wake before the deadline.
    let mut scene = start(1, 1);
    assert!(!idle(&mut scene, 0));
    assert!(!idle(&mut scene, MINUTE - 1));
    assert!(!black(&scene));
    assert!(!idle(&mut scene, MINUTE));
    assert!(black(&scene));
    assert_ne!(scene.shell.page(), Page::Lock);
    // Input that is not activity leaves the screen black.
    let release = key(PhysicalKey::B, KeyAction::Release);
    assert_eq!(ack(&mut scene, MINUTE + 1, release), Some(release));
    assert!(black(&scene));
    // The waking key does nothing else until it is pressed again.
    for action in [KeyAction::Press, KeyAction::Repeat, KeyAction::Release] {
        let event = key(PhysicalKey::Enter, action);
        assert_eq!(ack(&mut scene, MINUTE + 2, event), None);
        assert!(!black(&scene));
    }
    let again = key(PhysicalKey::Enter, KeyAction::Press);
    assert_eq!(ack(&mut scene, MINUTE + 3, again), Some(again));
    // The waking click is dropped with its release; the next click counts.
    assert!(!idle(&mut scene, 2 * MINUTE + 3));
    assert!(black(&scene));
    assert_eq!(ack(&mut scene, 2 * MINUTE + 4, mouse(0, 1, 1)), None);
    assert!(!black(&scene));
    assert_eq!(ack(&mut scene, 2 * MINUTE + 5, mouse(0, 0, 1)), None);
    let click = mouse(0, 1, 1);
    assert_eq!(ack(&mut scene, 2 * MINUTE + 6, click), Some(click));
    // The app that already owns a held button still gets its release.
    assert!(!idle(&mut scene, 3 * MINUTE + 6));
    assert!(black(&scene));
    let release = mouse(0, 0, 1);
    assert_eq!(ack(&mut scene, 3 * MINUTE + 7, release), Some(release));
    assert!(!black(&scene));
    // Motion and a lone modifier wake without losing the chord.
    for event in [
        mouse(1, 0, 0),
        key(PhysicalKey::LeftSuper, KeyAction::Press),
    ] {
        let now = 20 * MINUTE;
        scene = start(1, 1);
        assert!(!idle(&mut scene, now));
        assert!(!idle(&mut scene, now + MINUTE));
        assert!(black(&scene));
        assert_eq!(ack(&mut scene, now + MINUTE, event), Some(event));
        assert!(!black(&scene));
    }

    // Blanking does not extend the lock deadline; waking later shows the lock.
    let mut scene = start(1, 1);
    assert!(!idle(&mut scene, 0));
    assert!(!idle(&mut scene, 15 * MINUTE - 1));
    assert!(black(&scene));
    assert!(idle(&mut scene, 15 * MINUTE));
    assert!(black(&scene));
    scene.input_drained(0);
    assert_eq!(ack(&mut scene, 16 * MINUTE, again), None);
    assert!(!black(&scene));
    assert_eq!(scene.shell.page(), Page::Lock);
    // The lock screen blanks as well.
    assert!(!idle(&mut scene, 17 * MINUTE));
    assert!(black(&scene));

    // Lock first, blank later.
    let mut scene = start(3, 0);
    assert!(!idle(&mut scene, 0));
    assert!(idle(&mut scene, FIVE_MINUTES));
    assert!(!black(&scene));
    assert!(!idle(&mut scene, 15 * MINUTE));
    assert!(black(&scene));

    // Dim every channel for the last fifteen seconds. Activity restores the
    // screen, and a click on the still readable content acts normally.
    let dim = MINUTE - MINUTE / 4;
    let mut scene = start(1, 1);
    let lit = pixels(&scene);
    let half = |scene: &Scene| {
        pixels(scene).iter().zip(&lit).all(|(d, l)| {
            let channels = d.to_le_bytes().into_iter().zip(l.to_le_bytes());
            channels.take(3).all(|(d, l)| d.abs_diff(l / 2) <= 1)
        })
    };
    assert!(!half(&scene));
    assert!(!idle(&mut scene, 0));
    assert!(!idle(&mut scene, dim - 1));
    assert_eq!(pixels(&scene), lit);
    assert!(!idle(&mut scene, dim));
    assert!(half(&scene));
    assert_eq!(ack(&mut scene, dim, click), Some(click));
    assert_eq!(pixels(&scene), lit);
    // Dimming moves neither deadline.
    assert!(!idle(&mut scene, 2 * dim));
    assert!(half(&scene));
    assert!(!idle(&mut scene, dim + MINUTE));
    assert!(black(&scene));
    assert!(!idle(&mut scene, dim + 15 * MINUTE - 1));
    assert!(idle(&mut scene, dim + 15 * MINUTE));
}
