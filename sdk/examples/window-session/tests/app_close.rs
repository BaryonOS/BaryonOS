//! #1041: a clean app exit closes its window instead of showing a fallback.
use nieuw_os_graphics::text::labels::UI;
use nieuw_os_window_session::scene::{Damage, Scene, WindowState, MAX_PIXELS};
use nieuw_os_window_session::shell::{Command, Page, Shell};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

fn route(
    scene: &mut Scene,
    damage: &mut Damage,
    key: PhysicalKey,
    action: KeyAction,
    alt: bool,
) -> bool {
    let event = KeyboardEvent {
        key,
        action,
        modifiers: KeyboardModifiers {
            left_alt: alt,
            ..Default::default()
        },
    };
    scene.switcher_key(event, damage).unwrap() || scene.palette_key(event, damage).unwrap()
}

#[test]
fn close_shortcut_requests_once_without_hiding_and_owns_its_release() {
    for selected in 0..2 {
        let (mut scene, mut damage) = fresh();
        scene.select(selected).unwrap();
        assert!(route(
            &mut scene,
            &mut damage,
            PhysicalKey::F4,
            KeyAction::Press,
            true
        ));
        assert_eq!(scene.take_close_request(), Some(selected));
        assert!(scene.visible(selected));
        assert!(!scene.shell.closed[selected]);
        assert!(route(
            &mut scene,
            &mut damage,
            PhysicalKey::F4,
            KeyAction::Repeat,
            true
        ));
        assert_eq!(scene.take_close_request(), None);
        // Alt may already have been released; the F4 tail still belongs to the shell.
        assert!(route(
            &mut scene,
            &mut damage,
            PhysicalKey::F4,
            KeyAction::Release,
            false
        ));
        assert!(!route(
            &mut scene,
            &mut damage,
            PhysicalKey::F4,
            KeyAction::Press,
            false
        ));
        assert_eq!(scene.take_close_request(), None);
    }
}

#[test]
fn close_cannot_reach_an_app_behind_a_cover_or_dismissed_overlay() {
    for overlay in 0..4 {
        let (mut scene, mut damage) = fresh();
        match overlay {
            0 => scene.shell.open(Page::Lock),
            1 => {
                assert!(route(
                    &mut scene,
                    &mut damage,
                    PhysicalKey::Space,
                    KeyAction::Press,
                    true
                ));
            }
            2 => {
                assert!(route(
                    &mut scene,
                    &mut damage,
                    PhysicalKey::Tab,
                    KeyAction::Press,
                    true
                ));
            }
            _ => {
                assert!(route(
                    &mut scene,
                    &mut damage,
                    PhysicalKey::N,
                    KeyAction::Press,
                    true
                ));
            }
        }
        assert!(route(
            &mut scene,
            &mut damage,
            PhysicalKey::F4,
            KeyAction::Press,
            true
        ));
        assert_eq!(scene.take_close_request(), None);
        assert!(scene.visible(0));
        assert!(!scene.shell.closed[0]);
        if overlay == 0 {
            assert_eq!(scene.shell.page(), Page::Lock);
        } else {
            assert!(!scene.overlay_is_open() && !scene.switcher_is_open());
        }
        scene.cancel_palette_input(&mut damage);
        assert!(route(
            &mut scene,
            &mut damage,
            PhysicalKey::F4,
            KeyAction::Repeat,
            false
        ));
        assert!(route(
            &mut scene,
            &mut damage,
            PhysicalKey::F4,
            KeyAction::Release,
            false
        ));
        assert_eq!(scene.take_close_request(), None);
    }
}

#[test]
fn keyboard_and_pointer_close_menu_only_request_the_target_at_both_scales() {
    for scale in [1, 2] {
        for pointer in [false, true] {
            let mut scene = Scene::new(800 * scale, 500 * scale, scale, [1, 2]).unwrap();
            let mut damage = Damage::new(scene.width, scene.height).unwrap();
            scene.select(1).unwrap();
            assert!(route(
                &mut scene,
                &mut damage,
                PhysicalKey::Space,
                KeyAction::Press,
                true
            ));
            assert!(scene.window_menu_is_open());
            if pointer {
                let menu = scene.window_menu_bounds();
                assert_eq!(
                    scene
                        .mouse_with_damage(
                            (menu.x + (20 * scale) as i32) as u32,
                            (menu.y + (204 * scale) as i32) as u32,
                            true,
                            true,
                            &mut damage
                        )
                        .unwrap(),
                    None
                );
            } else {
                // Up wraps from the first row to the new final close action.
                assert!(route(
                    &mut scene,
                    &mut damage,
                    PhysicalKey::Up,
                    KeyAction::Press,
                    false
                ));
                assert!(route(
                    &mut scene,
                    &mut damage,
                    PhysicalKey::Enter,
                    KeyAction::Press,
                    false
                ));
            }
            assert!(!scene.window_menu_is_open());
            assert_eq!(scene.take_close_request(), Some(1));
            assert_eq!(scene.take_close_request(), None);
            assert!(scene.visible(0) && scene.visible(1));
            assert!(!scene.shell.closed[1]);
        }
    }
}

fn fresh() -> (Scene, Damage) {
    (
        Scene::new(1280, 720, 1, [1, 2]).unwrap(),
        Damage::new(1280, 720).unwrap(),
    )
}

#[test]
fn closing_focused_leaf_focuses_visible_peer_and_is_never_restored() {
    for gone in 0..2 {
        let (mut scene, mut damage) = fresh();
        scene.select(gone).unwrap();
        scene.close_leaf(gone, &mut damage).unwrap();
        scene.close_leaf(gone, &mut damage).unwrap();
        assert_eq!(scene.focused, 1 - gone);
        assert!(scene.focused_visible());
        assert!(!scene.visible(gone));
        assert_eq!(scene.window_state(gone), Some(WindowState::Minimized));
        // Neither explicit selection nor cycling brings it back.
        scene.select(gone).unwrap();
        scene.cycle().unwrap();
        assert_eq!(scene.focused, 1 - gone);
        assert!(!scene.visible(gone));
        assert_eq!(scene.shell.page(), Page::Desktop);
    }
}

#[test]
fn closing_the_last_window_hands_focus_to_start_but_never_past_the_lock() {
    for gone in 0..2 {
        let (mut scene, mut damage) = fresh();
        scene.minimize(1 - gone, &mut damage).unwrap();
        scene.select(gone).unwrap();
        scene.close_leaf(gone, &mut damage).unwrap();
        assert_eq!(scene.shell.page(), Page::Search);
        // A minimized peer is not restored behind the user's back.
        assert!(!scene.visible(1 - gone));

        let (mut scene, mut damage) = fresh();
        scene.select(gone).unwrap();
        scene.close_leaf(1 - gone, &mut damage).unwrap();
        scene.shell.open(Page::Lock);
        scene.close_leaf(gone, &mut damage).unwrap();
        assert_eq!(scene.shell.page(), Page::Lock);
    }
}

#[test]
fn close_replaces_an_earlier_retirement_fallback() {
    use nieuw_os_graphics::Rect;
    for gone in 0..2 {
        let (mut scene, mut damage) = fresh();
        scene.retire_leaf(gone, &mut damage).unwrap();
        scene.select(gone).unwrap();
        assert!(scene.visible(gone));
        scene.close_leaf(gone, &mut damage).unwrap();
        assert!(!scene.visible(gone));
        assert!(scene.is_retired(gone));
        let body = scene.windows[gone].body;
        let rect = Rect::new(body.x + 20, body.y + 20, 32, 8);
        let backing = vec![0x00fa_00fa; MAX_PIXELS];
        let (mut fast, mut reference) = (vec![0; 256], vec![0; 256]);
        scene.render(rect, &mut fast, &backing).unwrap();
        scene
            .render_reference(rect, &mut reference, &backing)
            .unwrap();
        assert_eq!(fast, reference);
    }
}

#[test]
fn closed_app_cannot_be_activated_from_the_dock_or_switcher() {
    use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};
    for gone in 0..2 {
        let (mut scene, mut damage) = fresh();
        scene.close_leaf(gone, &mut damage).unwrap();
        assert_eq!(scene.task_button(gone), nieuw_os_graphics::Rect::default());
        let remaining = scene.task_button(1 - gone);
        let point = (remaining.x as u32 + 1, remaining.y as u32 + 1);
        let effect = scene.shell.mouse(point, true, true, 1280, 720, 1);
        assert_eq!(effect.command, Command::Activate(1 - gone));
        let blank = scene.shell.mouse((640, 690), true, true, 1280, 720, 1);
        assert_eq!(blank.command, Command::None);
        assert!(scene.shell.hidden[gone]);
        let tab = KeyboardEvent {
            key: PhysicalKey::Tab,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers {
                left_alt: true,
                ..Default::default()
            },
        };
        assert_eq!(scene.switcher_key(tab, &mut damage), Ok(false));
        assert!(!scene.switcher_is_open());
    }
}

#[test]
fn after_a_refused_stop_under_lock_the_sign_in_shows_the_question() {
    // The refusal comes before or during the sign-in, or a new request follows it.
    // Files asks, or another app that says so.
    for (unlocking, again, asker) in [
        (false, false, None),
        (true, false, None),
        (false, true, None),
        (false, false, Some(1)),
        (true, false, Some(1)),
    ] {
        let (mut scene, mut damage) = fresh();
        scene.minimize(asker.map_or(0, |_| 1), &mut damage).unwrap();
        scene.select(asker.map_or(1, |_| 0)).unwrap();
        scene.shell.lock();
        let mut refuse = |scene: &mut Scene| {
            let mut clipboard = nieuw_os_window_session::clipboard::Broker::new();
            let owners = [&mut None, &mut None];
            let shown = scene
                .stop_refused(true, &mut damage, owners, &mut [], &mut clipboard)
                .unwrap();
            if let Some(asker) = asker {
                let owners = [&mut None, &mut None];
                scene
                    .show_app(asker, &mut damage, owners, &mut [], &mut clipboard)
                    .unwrap();
            }
            shown
        };
        if !unlocking {
            assert!(refuse(&mut scene));
        }
        if again {
            assert!(scene.prepare_session_stop(1).unwrap());
        }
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
        if unlocking {
            assert!(!refuse(&mut scene));
        }
        assert_eq!(scene.focused, asker.map_or(1, |_| 0));
        assert!(scene.finish_unlock(false, [Some(1); 2]));
        assert_eq!(scene.shell.page(), Page::Desktop);
        assert_eq!(scene.focused, usize::from(again || asker.is_some()));
        assert!(scene.focused_visible());
    }
}

#[test]
fn closing_the_only_visible_window_under_lock_defers_search_until_unlock() {
    for gone in 0..2 {
        let (mut scene, mut damage) = fresh();
        let hidden = 1 - gone;
        scene.select(gone).unwrap();
        scene.minimize(hidden, &mut damage).unwrap();
        scene.shell.lock();
        scene.close_leaf(gone, &mut damage).unwrap();
        let mut frames = [None; 2];
        frames[hidden] = Some(1);
        assert!(!scene.finish_unlock(false, frames));
        assert_eq!(scene.shell.page(), Page::Lock);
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
        assert!(!scene.finish_unlock(true, frames));
        assert!(!scene.finish_unlock(false, [None; 2]));
        assert_eq!(scene.shell.page(), Page::Unlocking);
        assert!(scene.finish_unlock(false, frames));
        assert_eq!(scene.shell.page(), Page::Search);
        assert!(scene.shell.closed[gone]);
        assert!(!scene.shell.closed[hidden]);
        assert_eq!(scene.window_state(hidden), Some(WindowState::Minimized));
        assert!(!scene.focused_visible());
    }
}

#[test]
fn session_stop_reaches_the_editor_without_lowering_a_trusted_cover() {
    for page in [Page::Desktop, Page::Settings, Page::Session] {
        let (mut scene, mut damage) = fresh();
        scene.minimize(0, &mut damage).unwrap();
        scene.select(1).unwrap();
        scene.shell.open(page);
        assert!(scene.prepare_session_stop(1).unwrap());
        assert_eq!(scene.shell.page(), Page::Desktop);
        assert_eq!(scene.focused, 0);
        assert!(scene.focused_visible());
    }
    // These pages can stop the computer themselves and stay where they are.
    for page in [Page::Lock, Page::Users, Page::Auth] {
        let (mut scene, _) = fresh();
        scene.select(1).unwrap();
        scene.shell.open(page);
        assert!(!scene.prepare_session_stop(0).unwrap());
        assert!(scene.prepare_session_stop(1).unwrap());
        assert_eq!(scene.shell.page(), page);
        assert_eq!(scene.focused, 1);
    }
    for page in [Page::Unlocking, Page::Password, Page::Capability] {
        let (mut scene, _) = fresh();
        scene.select(1).unwrap();
        // The password cover is reachable only with an enrolment adapter or preview.
        if page == Page::Password {
            scene.shell = Shell::new(true);
        }
        scene.shell.open(page);
        assert!(!scene.prepare_session_stop(1).unwrap());
        assert!(!scene.prepare_session_stop(0).unwrap());
        assert_eq!(scene.shell.page(), page);
        assert_eq!(scene.focused, 1);
    }
    let (mut scene, mut damage) = fresh();
    scene.close_leaf(0, &mut damage).unwrap();
    scene.shell.open(Page::Session);
    assert!(!scene.prepare_session_stop(0).unwrap());
    assert!(!scene.shell.notice().is_empty());
    assert!(scene.prepare_session_stop(1).unwrap());
    assert!(scene.shell.notice().is_empty());
    assert!(scene.shell.closed[0]);
    assert_eq!(scene.focused, 1);
}

#[test]
fn a_stop_timeout_keeps_both_windows_and_returns_to_session_controls() {
    use nieuw_os_window_session::{
        clipboard::{Broker, Notice},
        input::Queue,
    };
    let (mut scene, mut damage) = fresh();
    let mut queues = [
        Queue::new(42, 1, 17).unwrap(),
        Queue::new(43, 2, 17).unwrap(),
    ];
    let previous = queues.each_ref().map(Queue::generation);
    let mut clipboard = Broker::new();
    let (mut capture, mut hover) = (Some(1), Some(0));
    scene.select(1).unwrap();
    for page in [Page::Unlocking, Page::Password, Page::Capability] {
        // The password cover is reachable only with an enrolment adapter or preview.
        if page == Page::Password {
            scene.shell = Shell::new(true);
        }
        scene.shell.open(page);
        assert!(!scene
            .stop_refused(
                false,
                &mut damage,
                [&mut capture, &mut hover],
                &mut queues,
                &mut clipboard
            )
            .unwrap());
        assert_eq!(scene.shell.page(), page);
    }
    // These pages say it themselves and stay; no app loses or gets input.
    for page in [Page::Lock, Page::Users, Page::Auth] {
        for declined in [false, true] {
            scene.shell.open(page);
            assert!(scene
                .stop_refused(
                    declined,
                    &mut damage,
                    [&mut capture, &mut hover],
                    &mut queues,
                    &mut clipboard
                )
                .unwrap());
            assert_eq!(scene.shell.page(), page);
            assert_eq!(scene.shell.notice(), UI.app_stop_locked());
        }
    }
    assert_eq!((capture, hover, scene.focused), (Some(1), Some(0), 1));
    assert_eq!(queues.each_ref().map(Queue::generation), previous);
    scene.shell.open(Page::Desktop);
    // Here the question of the app is on the screen.
    assert!(!scene
        .stop_refused(
            true,
            &mut damage,
            [&mut capture, &mut hover],
            &mut queues,
            &mut clipboard
        )
        .unwrap());
    assert_eq!(scene.shell.page(), Page::Desktop);
    assert!(scene
        .stop_refused(
            false,
            &mut damage,
            [&mut capture, &mut hover],
            &mut queues,
            &mut clipboard
        )
        .unwrap());
    assert_eq!((capture, hover), (None, None));
    assert_ne!(clipboard.notice(), Notice::Cleared);
    assert!(queues
        .iter()
        .zip(previous)
        .all(|(q, old)| q.generation() > old));
    assert_eq!(scene.shell.page(), Page::Session);
    assert!(!scene.shell.notice().is_empty());
    assert_eq!(scene.focused, 1);
    assert!(!scene.shell.closed[0] && !scene.shell.closed[1]);
    assert!(scene.prepare_session_stop(1).unwrap());
    assert_eq!(scene.shell.page(), Page::Desktop);
    assert!(scene.shell.notice().is_empty());
}

#[test]
fn a_stop_waits_for_a_short_write_and_only_then_asks_the_user() {
    use nieuw_os_window_session::{app_exit::ANYWAY, clipboard::Broker, input::Queue};
    let mut damage = Damage::new(1280, 720).unwrap();
    let mut scene = Scene::with_apps(1280, 720, 1, &[1, 2]).unwrap();
    let mut queues = [1, 2].map(|i| Queue::new(i + 9, i, 1).unwrap());
    let mut capture = Some(1);
    let mut due = |scene: &mut Scene, storage, now| {
        let owners = [&mut capture, &mut None];
        scene.stop_due(
            storage,
            now,
            &mut damage,
            owners,
            &mut queues,
            &mut Broker::new(),
        )
    };
    assert_eq!(due(&mut scene, 1, 0), Ok(None)); // Nobody asked.
    scene.ask_stop(9, 100);
    assert_eq!(due(&mut scene, 0, 100), Ok(None));
    assert_eq!(scene.shell.page(), Page::Desktop);
    assert!(scene.shell.notice().is_empty());
    // Between two requests of one removal nothing runs for a moment.
    assert_eq!(due(&mut scene, 1, 101), Ok(None));
    assert_eq!(due(&mut scene, 0, 330), Ok(None));
    assert_eq!(due(&mut scene, 1, 349), Ok(None));
    // The write ended: the stop goes on by itself, once.
    assert_eq!(due(&mut scene, 1, 350), Ok(Some(9)));
    assert_eq!(due(&mut scene, 1, 351), Ok(None));

    // A write that does not end. A second request does not start the wait again, a text says
    // after five seconds that the computer waits, and after a minute it stays on.
    scene.ask_stop(9, 1_000);
    scene.ask_stop(10, 1_400);
    assert_eq!(due(&mut scene, 0, 1_499), Ok(None));
    assert_eq!(scene.shell.page(), Page::Desktop);
    assert_eq!(due(&mut scene, 0, 1_500), Ok(None));
    assert_eq!(scene.shell.page(), Page::Session);
    assert_eq!(scene.shell.notice(), UI.ins_stopping());
    assert_eq!(due(&mut scene, 0, 6_999), Ok(None));
    assert_eq!(scene.shell.notice(), UI.ins_stopping());
    assert_eq!(due(&mut scene, 0, 7_000), Ok(None));
    let busy = format!("{} {}", UI.storage_busy(), UI.storage_unconfirmed());
    assert_eq!(scene.shell.notice(), busy);
    assert_eq!(due(&mut scene, 1, 7_001), Ok(None)); // Told: asks again.

    // Who read that for a second and asks again goes on, whatever the disk does.
    scene.shell.set_time(7_010);
    scene.question_painted(7_010);
    scene.shell.set_time(7_109);
    assert!(!scene.prepare_session_stop(0).unwrap());
    // A press before the reading interval must not become confirmation while polling.
    scene.ask_stop(10, 7_109);
    scene.shell.set_time(7_110);
    assert_eq!(due(&mut scene, 0, 7_110), Ok(None));
    scene.shell.set_time(7_210);
    assert_eq!(due(&mut scene, 0, 7_210), Ok(None));
    scene.ask_stop(10, 7_210);
    assert_eq!(due(&mut scene, 0, 7_210), Ok(Some(10 | ANYWAY)));
    assert_eq!(scene.shell.page(), Page::Desktop);
    // While init waits, the page says so, and a question of Files comes in front of it.
    let told = |scene: &mut Scene, declined: Option<bool>| {
        let (mut damage, owners) = (Damage::new(1280, 720).unwrap(), [&mut None, &mut None]);
        let broker = &mut Broker::new();
        match declined {
            None => scene.stop_waits(&mut damage, owners, &mut [], broker),
            Some(d) => scene.stop_refused(d, &mut damage, owners, &mut [], broker),
        }
    };
    assert_eq!(told(&mut scene, None), Ok(true));
    assert_eq!(scene.shell.page(), Page::Session);
    assert_eq!(scene.shell.notice(), UI.ins_stopping());
    assert_eq!(told(&mut scene, Some(true)), Ok(true));
    assert_eq!(scene.shell.page(), Page::Desktop);
    // An app was late. A request from before that text is no answer to it.
    scene.ask_stop(9, 7_120);
    assert_eq!(told(&mut scene, Some(false)), Ok(true));
    let late = format!("{} {}", UI.app_stop_timeout(), UI.storage_unconfirmed());
    assert_eq!(scene.shell.notice(), late);
    scene.shell.set_time(7_120);
    scene.question_painted(7_120);
    scene.shell.set_time(7_300);
    assert_eq!(due(&mut scene, 1, 7_300), Ok(None));
    scene.ask_stop(9, 7_301);
    assert_eq!(due(&mut scene, 1, 7_301), Ok(Some(9 | ANYWAY)));
    // That choice was for one stop.
    scene.ask_stop(9, 7_400);
    assert_eq!(due(&mut scene, 1, 7_400), Ok(Some(9)));

    // A write that ends after five seconds: the stop goes on by itself, as at the first
    // request and as after an answer to Files.
    for op in [9, 10] {
        scene.shell.open(Page::Desktop);
        scene.ask_stop(op, 10_000);
        assert_eq!(due(&mut scene, 0, 10_000), Ok(None));
        assert_eq!(due(&mut scene, 0, 10_600), Ok(None));
        assert_eq!(due(&mut scene, 0, 12_000), Ok(None));
        assert_eq!(due(&mut scene, 1, 12_020), Ok(Some(op)));
        assert!(scene.shell.notice().is_empty());
    }
    // Closing the page with that text calls the stop off.
    scene.ask_stop(9, 20_000);
    assert_eq!(due(&mut scene, 0, 20_500), Ok(None));
    assert_eq!(scene.shell.page(), Page::Session);
    scene.shell.open(Page::Desktop);
    assert_eq!(due(&mut scene, 1, 20_600), Ok(None));
    assert_eq!(due(&mut scene, 1, 20_700), Ok(None));

    // A write that failed during the wait is said, not skipped.
    scene.ask_stop(10, 2_000);
    assert_eq!(due(&mut scene, 0, 2_000), Ok(None));
    assert_eq!(due(&mut scene, 2, 2_020), Ok(None));
    assert!(!scene.shell.notice().is_empty());
    // Without a write it goes on at once.
    scene.ask_stop(10, 2_021);
    assert_eq!(due(&mut scene, 1, 2_021), Ok(Some(10)));

    // Files comes to the front for its question: the other app hears that it left.
    scene.select(1).unwrap();
    scene.ask_stop(9, 3_000);
    assert_eq!(due(&mut scene, 0, 3_000), Ok(None));
    assert_eq!(scene.focused, 1);
    assert_eq!(due(&mut scene, 1, 3_100), Ok(Some(9)));
    assert_eq!(scene.focused, 0);

    // The user opened or closed a page meanwhile and goes on working.
    for (from, to) in [
        (Page::Desktop, Page::Search),
        (Page::Session, Page::Desktop),
    ] {
        scene.shell.open(from);
        scene.ask_stop(9, 4_000);
        assert_eq!(due(&mut scene, 0, 4_000), Ok(None));
        scene.shell.open(to);
        assert_eq!(due(&mut scene, 1, 4_010), Ok(None));
        scene.shell.open(from);
        assert_eq!(due(&mut scene, 1, 4_100), Ok(None));
    }
    assert_eq!(capture, None);
    assert_ne!(
        queues[1].generation(),
        Queue::new(11, 2, 1).unwrap().generation()
    );
}

#[test]
fn storage_refusal_keeps_the_session_and_does_not_switch_apps() {
    for page in [Page::Desktop, Page::Session, Page::Settings] {
        let (mut scene, mut damage) = fresh();
        scene.minimize(0, &mut damage).unwrap();
        scene.select(1).unwrap();
        scene.shell.open(page);
        for status in [0, 2, 0, u64::MAX] {
            assert!(!scene.prepare_session_stop(status).unwrap());
            assert_eq!(scene.shell.page(), Page::Session);
            assert!(!scene.shell.notice().is_empty());
            assert_eq!(scene.focused, 1);
            assert_eq!(scene.window_state(0), Some(WindowState::Minimized));
            assert!(!scene.shell.closed[0]);
        }
        assert!(scene.prepare_session_stop(1).unwrap());
        assert!(scene.shell.notice().is_empty());
        assert!(scene.focused_visible());
        assert_eq!(scene.focused, 0);
    }
}

/// A display that replaces another one does not know whether the session was locked.
#[test]
fn a_new_display_stays_locked_until_init_opens_the_session() {
    let covers = |page| {
        matches!(
            page,
            Page::Lock | Page::Users | Page::Auth | Page::Unlocking
        )
    };
    let (mut scene, _) = fresh();
    let shell = &mut scene.shell;
    shell.hold();
    for key in [
        PhysicalKey::Enter,
        PhysicalKey::Escape,
        PhysicalKey::Menu,
        PhysicalKey::Tab,
        PhysicalKey::Enter,
        PhysicalKey::F10,
    ] {
        let event = KeyboardEvent {
            key,
            action: KeyAction::Press,
            modifiers: Default::default(),
        };
        shell.key(event, 1280, 720, 1);
        assert!(!shell.finish_unlock());
        assert!(covers(shell.page()));
        assert!(shell.blocks_apps());
    }
    // A window, a question or a refused stop cannot open it either.
    for page in [Page::Desktop, Page::Settings, Page::Session] {
        shell.open(page);
        assert_eq!(shell.page(), Page::Lock);
    }
    // The person can sign in meanwhile. The desktop still waits for init.
    for page in [Page::Users, Page::Auth, Page::Unlocking] {
        shell.open(page);
        assert_eq!(shell.page(), page);
        assert!(!shell.finish_unlock());
    }
    assert!(shell.release());
    assert_eq!(shell.page(), Page::Desktop);
    // The user locks. A message that comes twice does not undo that.
    shell.lock();
    assert!(!shell.release());
    assert_eq!(shell.page(), Page::Lock);

    // The question of Files that kept the computer on is in front then too.
    let (mut scene, mut damage) = fresh();
    scene.minimize(0, &mut damage).unwrap();
    scene.select(1).unwrap();
    scene.shell.hold();
    assert!(scene
        .stop_refused(
            true,
            &mut damage,
            [&mut None, &mut None],
            &mut [],
            &mut nieuw_os_window_session::clipboard::Broker::new(),
        )
        .unwrap());
    assert!(scene.release());
    assert_eq!((scene.shell.page(), scene.focused), (Page::Desktop, 0));
    assert!(scene.focused_visible());

    // An app that ended before leaves Search and not an empty desktop.
    let (mut scene, mut damage) = fresh();
    scene.shell.hold();
    for index in 0..2 {
        scene.close_leaf(index, &mut damage).unwrap();
    }
    assert_eq!(scene.shell.page(), Page::Lock);
    assert!(scene.release());
    assert_eq!(scene.shell.page(), Page::Search);
    scene.shell.open(Page::Desktop);
    assert!(!scene.release());
}

/// After a write that the disk did not confirm, the user reads so and can still stop.
#[test]
fn an_unconfirmed_write_asks_once_and_then_lets_the_session_stop() {
    let (mut scene, _) = fresh();
    scene.shell.connect_settings(9, 1, 100, 0);
    assert!(!scene.prepare_session_stop(2).unwrap());
    assert_eq!(scene.shell.page(), Page::Session);
    // A settings service that does not answer must not take the place of the notice.
    scene.shell.settings_tick(100);
    assert_eq!(scene.shell.notice(), UI.storage_unconfirmed());
    // A double click asks twice before the warning is on the screen, or just after.
    let at = |scene: &mut Scene, now, painted| {
        scene.shell.set_time(now);
        if painted {
            scene.question_painted(now);
        }
        scene.prepare_session_stop(2).unwrap()
    };
    assert!(!at(&mut scene, 100, false));
    assert!(!at(&mut scene, 1000, true));
    assert!(!at(&mut scene, 1099, true));
    // Going back withdraws the answer, and so does a request that still runs.
    scene.shell.open(Page::Desktop);
    assert!(!at(&mut scene, 1200, false));
    assert!(!at(&mut scene, 1200, true));
    assert!(!scene.prepare_session_stop(0).unwrap());
    assert!(!at(&mut scene, 1300, false));
    assert!(!at(&mut scene, 1300, true));
    scene.shell.set_time(1400);
    // The key that asked first can ask again on this page. Holding it down cannot.
    for (action, command) in [
        (KeyAction::Repeat, Command::None),
        (KeyAction::Press, Command::Shutdown),
    ] {
        let event = KeyboardEvent {
            key: PhysicalKey::F10,
            action,
            modifiers: Default::default(),
        };
        assert_eq!(scene.shell.key(event, 1280, 720, 1).command, command);
    }
    assert!(scene.prepare_session_stop(2).unwrap());
    assert!(scene.shell.notice().is_empty());
    assert_eq!(scene.shell.page(), Page::Desktop);
}

#[test]
fn session_entry_orders_keyboard_and_pointer_input_but_never_delays_lock() {
    use nieuw_os_input_core::Event;
    use ui_core::{MouseButtons, MouseEvent};
    let (scene, _) = fresh();
    let press = |key, modifiers| {
        Event::Key(KeyboardEvent {
            key,
            modifiers,
            action: KeyAction::Press,
        })
    };
    let super_key = KeyboardModifiers {
        left_super: true,
        ..Default::default()
    };
    assert!(scene.session_action(press(PhysicalKey::Menu, Default::default())));
    assert!(scene.session_action(press(PhysicalKey::I, super_key)));
    assert!(scene.session_action(press(PhysicalKey::F10, Default::default())));
    assert!(!scene.session_action(press(PhysicalKey::L, super_key)));
    assert!(!scene.session_action(press(
        PhysicalKey::F10,
        KeyboardModifiers {
            left_shift: true,
            ..Default::default()
        }
    )));
    let click = |x, y| Event::Mouse {
        input: MouseEvent {
            dx: 0,
            dy: 0,
            buttons: MouseButtons::checked(1).unwrap(),
            changed: MouseButtons::checked(1).unwrap(),
            x_overflow: false,
            y_overflow: false,
        },
        x,
        y,
    };
    assert!(scene.session_action(click(1275, 10)));
    let dock = nieuw_os_window_session::orbit::Orbit::new(scene.width, scene.height, scene.scale);
    for button in [dock.settings, dock.quick, dock.power] {
        assert!(scene.session_action(click(button.x as u32 + 1, button.y as u32 + 1)));
    }
    assert!(!scene.session_action(click(dock.status.x as u32, dock.status.y as u32)));
    assert!(!scene.session_action(click(500, 300)));
}

#[test]
fn stop_while_moving_is_deferred_until_the_trusted_key_closes_the_overlay() {
    let (mut scene, mut damage) = fresh();
    for action in [KeyAction::Press, KeyAction::Release] {
        assert!(route(
            &mut scene,
            &mut damage,
            PhysicalKey::F7,
            action,
            true
        ));
    }
    assert!(scene.keyboard_move_is_active());
    assert!(!scene.prepare_session_stop(1).unwrap());
    // False passes the trusted F10 through to the outer power route.
    assert!(!route(
        &mut scene,
        &mut damage,
        PhysicalKey::F10,
        KeyAction::Press,
        false
    ));
    assert!(!scene.keyboard_move_is_active());
    assert!(scene.prepare_session_stop(1).unwrap());
}

#[test]
fn an_app_that_asks_comes_to_the_front_only_in_place_of_files() {
    use nieuw_os_window_session::{clipboard::Broker, input::Queue};
    let desk = || {
        let scene = Scene::with_apps(1280, 720, 1, &[1, 2, 3]).unwrap();
        (scene, Damage::new(1280, 720).unwrap())
    };
    // The window in front and the app that holds the pointer afterwards.
    let show = |scene: &mut Scene, damage: &mut Damage, index| {
        let mut queues = [1, 2, 3].map(|i| Queue::new(i + 9, i, 1).unwrap());
        let (mut capture, mut hover) = (Some(0), Some(0));
        let owners = [&mut capture, &mut hover];
        let (before, input) = (scene.focused, queues[0].generation());
        *damage = Damage::new(1280, 720).unwrap();
        scene
            .show_app(index, damage, owners, &mut queues, &mut Broker::new())
            .unwrap();
        let moved = scene.focused != before;
        assert_eq!(capture, hover);
        assert_eq!(damage.has_pending(), moved);
        assert_eq!(queues[0].generation() != input, moved && before == 0);
        (scene.focused, capture)
    };
    let (mut scene, mut damage) = desk();
    scene.minimize(1, &mut damage).unwrap();
    assert_eq!(show(&mut scene, &mut damage, 1), (1, None));
    assert!(scene.focused_visible());

    // The person went on with another app, or opened something in front of the apps.
    let (mut scene, mut damage) = desk();
    scene.select(2).unwrap();
    assert_eq!(show(&mut scene, &mut damage, 1), (2, Some(0)));
    let (mut scene, mut damage) = desk();
    for page in [Page::Search, Page::Lock] {
        scene.shell.open(page);
        assert_eq!(show(&mut scene, &mut damage, 1), (0, Some(0)));
    }

    // Files is hidden, for example because the person looks at the desktop.
    let (mut scene, mut damage) = desk();
    for index in [1, 2, 0] {
        scene.minimize(index, &mut damage).unwrap();
    }
    assert_eq!(show(&mut scene, &mut damage, 1), (0, Some(0)));

    // An app that is not there, one that ended, and one that asks after Files ended.
    let (mut scene, mut damage) = desk();
    assert_eq!(show(&mut scene, &mut damage, 3), (0, Some(0)));
    scene.close_leaf(1, &mut damage).unwrap();
    assert_eq!(show(&mut scene, &mut damage, 1), (0, Some(0)));
    let (mut scene, mut damage) = desk();
    scene.close_leaf(0, &mut damage).unwrap();
    let other = 3 - scene.focused;
    assert_eq!(show(&mut scene, &mut damage, other).0, other);
}

#[test]
fn a_document_from_the_desktop_brings_files_to_the_front_but_never_over_a_cover() {
    use nieuw_os_window_session::{clipboard::Broker, input::Queue};
    for (locked, moving, front) in [(false, false, 0), (true, false, 1), (false, true, 1)] {
        let mut scene = Scene::with_apps(1280, 720, 1, &[1, 2, 3]).unwrap();
        scene.select(1).unwrap();
        if locked {
            scene.shell.lock();
        }
        if moving {
            let mut damage = Damage::new(1280, 720).unwrap();
            for action in [KeyAction::Press, KeyAction::Release] {
                route(&mut scene, &mut damage, PhysicalKey::F7, action, true);
            }
            assert!(scene.keyboard_move_is_active());
        }
        let mut damage = Damage::new(1280, 720).unwrap();
        let mut queues = [1, 2, 3].map(|i| Queue::new(i + 9, i, 1).unwrap());
        let (mut capture, mut hover) = (Some(1), Some(1));
        let left = queues[1].generation();
        let owners = [&mut capture, &mut hover];
        scene
            .show_files(&mut damage, owners, &mut queues, &mut Broker::new())
            .unwrap();
        let moved = front == 0;
        assert_eq!(scene.focused, front);
        assert_eq!(damage.has_pending(), moved);
        // The app that was in front loses its input.
        assert_eq!(
            (capture, hover),
            if moved {
                (None, None)
            } else {
                (Some(1), Some(1))
            }
        );
        assert_eq!(queues[1].generation() != left, moved);
    }
}
