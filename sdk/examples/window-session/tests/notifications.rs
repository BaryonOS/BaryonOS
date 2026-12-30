//! Real scene pixels and input policy on the host; not native execution.
use nieuw_os_graphics::{Font, Rect, Size, Weight};
use nieuw_os_window_session::{
    clipboard::Notice,
    scene::{Damage, Scene, MAX_PIXELS},
    shell::Page,
};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

fn tap(scene: &mut Scene, damage: &mut Damage, key: PhysicalKey, alt: bool) {
    for action in [KeyAction::Press, KeyAction::Release] {
        assert!(scene
            .palette_key(
                KeyboardEvent {
                    key,
                    action,
                    modifiers: KeyboardModifiers {
                        left_alt: alt,
                        ..Default::default()
                    },
                },
                damage
            )
            .unwrap());
    }
}
fn click(scene: &mut Scene, damage: &mut Damage, r: Rect) {
    for (down, held) in [(true, true), (false, false)] {
        assert_eq!(
            scene.mouse_with_damage((r.x + 2) as u32, (r.y + 2) as u32, down, held, damage),
            Ok(None)
        );
    }
}
fn repaint(scene: &Scene, damage: &mut Damage, screen: &mut [u32], backing: &[u32]) {
    while let Some(tile) = damage.next_tile() {
        let mut pixels = [0; 256];
        scene.render(tile, &mut pixels, backing).unwrap();
        for row in 0..tile.height as usize {
            let start = (tile.y as usize + row) * scene.width as usize + tile.x as usize;
            screen[start..start + tile.width as usize].copy_from_slice(
                &pixels[row * tile.width as usize..(row + 1) * tile.width as usize],
            );
        }
    }
    let mut reference = vec![0; screen.len()];
    scene
        .render_reference(
            Rect::new(0, 0, scene.width, scene.height),
            &mut reference,
            backing,
        )
        .unwrap();
    assert_eq!(
        screen, reference,
        "Panel changes must damage every composited pixel"
    );
}

#[test]
fn all_real_notice_states_keyboard_focus_and_dismissal_repaint_every_pixel() {
    for (w, h, s) in [
        (800, 500, 1),
        (1280, 720, 1),
        (1920, 1080, 1),
        (1600, 1000, 2),
        (1920, 1080, 2),
    ] {
        let mut scene = Scene::new(w, h, s, [17, 29]).unwrap();
        let contracts = scene
            .windows
            .map(|window| (window.body, window.geometry, window.offset));
        let mut damage = Damage::new(w, h).unwrap();
        let mut backing = vec![0xabcdef; MAX_PIXELS];
        backing[..scene.windows[1].offset].fill(0xc0ffee);
        let mut screen = vec![0; (w * h) as usize];
        damage.mark(Rect::new(0, 0, w, h));
        repaint(&scene, &mut damage, &mut screen, &backing);
        let original = screen.clone();
        tap(&mut scene, &mut damage, PhysicalKey::N, true);
        assert!(scene.notifications_are_open() && !scene.notification_is_present());
        repaint(&scene, &mut damage, &mut screen, &backing);
        tap(&mut scene, &mut damage, PhysicalKey::Enter, false);
        repaint(&scene, &mut damage, &mut screen, &backing);
        assert_eq!(screen, original);
        for notice in [
            Notice::Copied,
            Notice::Offered,
            Notice::Cleared,
            Notice::Empty,
            Notice::Denied,
        ] {
            assert!(scene.set_clipboard_notice(notice));
            damage.mark(scene.clipboard_notice_bounds());
            assert!(scene.notification_is_present());
            tap(&mut scene, &mut damage, PhysicalKey::N, true);
            assert!(!scene.palette_open());
            repaint(&scene, &mut damage, &mut screen, &backing);
            for key in [PhysicalKey::Tab, PhysicalKey::Up] {
                tap(&mut scene, &mut damage, key, false);
                repaint(&scene, &mut damage, &mut screen, &backing);
            }
            tap(&mut scene, &mut damage, PhysicalKey::Delete, false);
            assert!(!scene.notification_is_present());
            assert!(
                !scene.set_clipboard_notice(notice),
                "Polling the same status must not resurrect a dismissed message"
            );
            repaint(&scene, &mut damage, &mut screen, &backing);
            tap(&mut scene, &mut damage, PhysicalKey::Enter, false);
            repaint(&scene, &mut damage, &mut screen, &backing);
            assert!(!scene.overlay_is_open());
        }
        assert_eq!(
            scene
                .windows
                .map(|window| (window.body, window.geometry, window.offset)),
            contracts
        );
        assert_eq!((scene.focused, scene.moves, scene.switches), (0, 0, 0));
        assert!(backing[..scene.windows[1].offset]
            .iter()
            .all(|pixel| *pixel == 0xc0ffee));
    }
}

#[test]
fn mouse_affordances_and_input_cancellation_cannot_click_or_type_through() {
    for (w, h, s) in [
        (800, 500, 1),
        (1280, 720, 1),
        (1920, 1080, 1),
        (1600, 1000, 2),
        (1920, 1080, 2),
    ] {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        let mut damage = Damage::new(w, h).unwrap();
        let mut backing = vec![0xabcdef; MAX_PIXELS];
        backing[..scene.windows[1].offset].fill(0xc0ffee);
        let mut screen = vec![0; (w * h) as usize];
        scene.set_clipboard_notice(Notice::Copied);
        damage.mark(Rect::new(0, 0, w, h));
        repaint(&scene, &mut damage, &mut screen, &backing);
        let button = scene.clipboard_notice_bounds();
        click(&mut scene, &mut damage, button);
        assert!(scene.notifications_are_open());
        repaint(&scene, &mut damage, &mut screen, &backing);
        for key in [
            PhysicalKey::A,
            PhysicalKey::F6,
            PhysicalKey::F7,
            PhysicalKey::F8,
            PhysicalKey::F9,
        ] {
            tap(&mut scene, &mut damage, key, false);
        }
        assert!(!scene.keyboard_move_is_active());
        assert_eq!((scene.focused, scene.moves, scene.switches), (0, 0, 0));
        let dismiss = scene.notification_dismiss_button();
        click(&mut scene, &mut damage, dismiss);
        assert!(!scene.notification_is_present());
        repaint(&scene, &mut damage, &mut screen, &backing);
        let close = scene.notification_close_button();
        click(&mut scene, &mut damage, close);
        assert!(!scene.notifications_are_open());
        repaint(&scene, &mut damage, &mut screen, &backing);
        click(&mut scene, &mut damage, button);
        repaint(&scene, &mut damage, &mut screen, &backing);
        let (x, y) = (100 * s, 200 * s);
        assert_eq!(
            scene.mouse_with_damage(x, y, true, true, &mut damage),
            Ok(None)
        );
        assert!(!scene.notifications_are_open());
        repaint(&scene, &mut damage, &mut screen, &backing);
        assert_eq!(
            scene.mouse_with_damage(x, y, false, false, &mut damage),
            Ok(None)
        );
        repaint(&scene, &mut damage, &mut screen, &backing);
        assert_eq!(
            scene.mouse_with_damage(x, y, false, false, &mut damage),
            Ok(Some(0))
        );
        tap(&mut scene, &mut damage, PhysicalKey::N, true);
        repaint(&scene, &mut damage, &mut screen, &backing);
        assert!(scene
            .palette_key(
                KeyboardEvent {
                    key: PhysicalKey::A,
                    action: KeyAction::Press,
                    modifiers: Default::default()
                },
                &mut damage,
            )
            .unwrap());
        scene.cancel_palette_input(&mut damage);
        repaint(&scene, &mut damage, &mut screen, &backing);
        for action in [KeyAction::Repeat, KeyAction::Release] {
            assert!(scene
                .palette_key(
                    KeyboardEvent {
                        key: PhysicalKey::A,
                        action,
                        modifiers: Default::default()
                    },
                    &mut damage,
                )
                .unwrap());
        }
        assert!(!scene.notifications_are_open());
    }
}

#[test]
fn panel_controls_labels_and_modifier_scope_are_bounded_on_every_display() {
    for (w, h, s) in [
        (800, 500, 1),
        (1280, 720, 1),
        (1600, 1000, 2),
        (1920, 1080, 2),
    ] {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        let mut damage = Damage::new(w, h).unwrap();
        let r = scene.notifications_paint_bounds();
        assert!(
            r.x >= 0
                && r.y >= 0
                && r.x + r.width as i32 <= w as i32
                && r.y + r.height as i32 <= h as i32
        );
        let small = Font::new(Size::Small, Weight::Regular, s == 2);
        use nieuw_os_graphics::text::labels::{DUTCH, ENGLISH};
        assert_eq!(ENGLISH.no_notifications(), "No notifications");
        assert_eq!(DUTCH.no_notifications(), "Geen meldingen");
        for labels in [ENGLISH, DUTCH] {
            assert!(small.measure(labels.notice_hint()) <= 392 * s);
        }
        for shift in [false, true] {
            let key = KeyboardEvent {
                key: PhysicalKey::N,
                action: KeyAction::Press,
                modifiers: KeyboardModifiers {
                    left_alt: true,
                    left_control: !shift,
                    left_shift: shift,
                    ..Default::default()
                },
            };
            assert!(!scene.palette_key(key, &mut damage).unwrap());
            assert!(!scene.notifications_are_open());
        }
        tap(&mut scene, &mut damage, PhysicalKey::F7, true);
        tap(&mut scene, &mut damage, PhysicalKey::N, true);
        assert!(scene.keyboard_move_is_active() && !scene.notifications_are_open());
        tap(&mut scene, &mut damage, PhysicalKey::Escape, false);
    }
}

#[test]
fn a_stopped_app_and_the_clipboard_have_their_own_message() {
    for (w, h, s) in [(800, 500, 1), (1280, 720, 1), (1600, 1000, 2)] {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        let mut damage = Damage::new(w, h).unwrap();
        let backing = vec![0xabcdef; MAX_PIXELS];
        let mut screen = vec![0; (w * h) as usize];
        damage.mark(Rect::new(0, 0, w, h));
        repaint(&scene, &mut damage, &mut screen, &backing);
        let one = scene.notifications_bounds().height;
        scene.set_clipboard_notice(Notice::Copied);
        damage.mark(scene.clipboard_notice_bounds());
        tap(&mut scene, &mut damage, PhysicalKey::N, true);
        repaint(&scene, &mut damage, &mut screen, &backing);
        assert_eq!(scene.notifications_bounds().height, one);
        // Both apps stop while the panel is open: newer ones come above.
        for index in [1, 0, 0] {
            scene.retire_leaf(index, &mut damage).unwrap();
            repaint(&scene, &mut damage, &mut screen, &backing);
        }
        assert_eq!(scene.notifications_bounds().height, one + 2 * 64 * s);
        assert!(scene.notifications_bounds().y as u32 + one + 2 * 64 * s <= h);
        // The focus stayed at the clipboard, the last row, so Close comes next.
        tap(&mut scene, &mut damage, PhysicalKey::Delete, false);
        repaint(&scene, &mut damage, &mut screen, &backing);
        assert!(!scene.set_clipboard_notice(Notice::Copied));
        assert_eq!(scene.notifications_bounds().height, one + 64 * s);
        // The pointer chooses a row, and the button dismisses that one.
        let row = scene.notification_row(1);
        click(&mut scene, &mut damage, row);
        repaint(&scene, &mut damage, &mut screen, &backing);
        let dismiss = scene.notification_dismiss_button();
        click(&mut scene, &mut damage, dismiss);
        repaint(&scene, &mut damage, &mut screen, &backing);
        assert_eq!(scene.notifications_bounds().height, one);
        assert!(scene.notification_is_present());
        // A window that closes takes its message along.
        scene.close_leaf(1, &mut damage).unwrap();
        assert!(scene.notification_is_present());
        scene.close_leaf(0, &mut damage).unwrap();
        assert!(!scene.notification_is_present());
    }
}

#[test]
fn the_name_of_a_stopped_app_waits_behind_the_lock() {
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    let mut damage = Damage::new(1280, 720).unwrap();
    scene.shell.open(Page::Lock);
    scene.retire_leaf(1, &mut damage).unwrap();
    assert!(!scene.notification_is_present());
    scene.set_clipboard_notice(Notice::Cleared);
    assert!(scene.notification_is_present());
    scene.set_clipboard_notice(Notice::None);
    assert!(!scene.notification_is_present());
    scene.shell.open(Page::Desktop);
    assert!(scene.notification_is_present());
}

#[test]
fn messages_never_run_out() {
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    for turn in 0..100 {
        let notice = [Notice::Copied, Notice::Cleared][turn % 2];
        assert!(scene.set_clipboard_notice(notice));
        assert!(scene.notification_is_present());
    }
}

#[test]
fn a_new_clipboard_message_keeps_the_focus_at_the_clipboard() {
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    let mut damage = Damage::new(1280, 720).unwrap();
    scene.set_clipboard_notice(Notice::Copied);
    tap(&mut scene, &mut damage, PhysicalKey::N, true);
    for index in [1, 0] {
        scene.retire_leaf(index, &mut damage).unwrap();
    }
    scene.set_clipboard_notice(Notice::Cleared);
    tap(&mut scene, &mut damage, PhysicalKey::Delete, false);
    // The clipboard message was the one that went, so without it nothing changes.
    let height = scene.notifications_bounds().height;
    scene.set_clipboard_notice(Notice::None);
    assert_eq!(scene.notifications_bounds().height, height);
    assert!(scene.notification_is_present());
}
/// The header as it is painted now, and the header with the message fully there.
fn header(scene: &Scene) -> Vec<u32> {
    let area = Rect::new(0, 0, scene.width, 44 * scene.scale);
    let mut pixels = vec![0; (area.width * area.height) as usize];
    scene
        .render_reference(area, &mut pixels, &vec![0; MAX_PIXELS])
        .unwrap();
    pixels
}
/// A message in a scene that has painted everything, just before it appears.
fn message(reduced: bool) -> (Scene, Damage, Vec<u32>, Vec<u32>) {
    let mut scene = Scene::new(1280, 720, 1, [17, 29]).unwrap();
    scene.shell.reduced_motion = reduced;
    let mut damage = Damage::new(1280, 720).unwrap();
    let backing = vec![0; MAX_PIXELS];
    let mut screen = vec![0; 1280 * 720];
    damage.mark(Rect::new(0, 0, 1280, 720));
    repaint(&scene, &mut damage, &mut screen, &backing);
    scene.appear(100, &mut damage);
    assert!(!scene.is_appearing(), "the resting title does not appear");
    assert!(scene.set_clipboard_notice(Notice::Copied));
    damage.mark(scene.clipboard_notice_bounds());
    (scene, damage, screen, backing)
}
#[test]
fn a_message_appears_in_time_and_every_frame_is_painted() {
    for (reduced, ticks) in [(true, 14), (false, 22)] {
        let (mut scene, mut damage, mut screen, backing) = message(reduced);
        let full = header(&scene);
        let mut seen = Vec::new();
        for now in 200..=200 + ticks {
            scene.appear(now, &mut damage);
            repaint(&scene, &mut damage, &mut screen, &backing);
            assert_eq!(scene.is_appearing(), now < 200 + ticks);
            seen.push(header(&scene));
        }
        assert_eq!(seen.last(), Some(&full));
        // The last steps are too small to see.
        assert!(seen[..ticks as usize / 2]
            .iter()
            .all(|frame| *frame != full));
        assert!(seen.windows(2).filter(|pair| pair[0] != pair[1]).count() >= 4);
        assert_eq!(scene.appearing_frames(), ticks);
        // Reduced motion changes no more pixels than the finished letters have.
        let resting = seen[0].clone();
        let stays = seen
            .iter()
            .all(|frame| (0..full.len()).all(|i| full[i] != resting[i] || frame[i] == full[i]));
        assert_eq!(stays, reduced);
        scene.appear(900, &mut damage);
        assert!(!damage.has_pending() && !scene.is_appearing());
    }
}
#[test]
fn a_message_is_there_at_once_when_frames_come_too_late() {
    for (reduced, late) in [(true, 4), (false, 6)] {
        let (mut scene, mut damage, mut screen, backing) = message(reduced);
        let full = header(&scene);
        scene.appear(200, &mut damage);
        repaint(&scene, &mut damage, &mut screen, &backing);
        scene.appear(200 + late, &mut damage);
        repaint(&scene, &mut damage, &mut screen, &backing);
        assert!(!scene.is_appearing());
        assert_eq!(header(&scene), full);
    }
}
#[test]
fn a_message_does_not_appear_behind_the_lock() {
    let (mut scene, mut damage, ..) = message(true);
    scene.appear(200, &mut damage);
    assert!(scene.is_appearing());
    scene.shell.open(Page::Lock);
    scene.appear(201, &mut damage);
    assert!(!scene.is_appearing());
}
#[test]
fn only_a_new_message_appears() {
    let (mut scene, mut damage, ..) = message(true);
    // A message that waited behind the lock is simply there after it.
    scene.shell.open(Page::Lock);
    scene.appear(200, &mut damage);
    scene.shell.open(Page::Desktop);
    scene.appear(201, &mut damage);
    assert!(!scene.is_appearing());
    let copied = header(&scene);
    // The one before it comes back in full when the newest goes.
    assert!(scene.set_clipboard_notice(Notice::None));
    scene.appear(202, &mut damage);
    assert!(!scene.is_appearing());
    assert_ne!(header(&scene), copied);
    // The app holds up closing: that is new each time.
    assert!(scene.set_app_is_busy(true));
    scene.appear(203, &mut damage);
    assert!(scene.is_appearing());
}
#[test]
fn a_new_message_with_the_same_words_appears_too() {
    let (mut scene, mut damage, ..) = message(true);
    let mut words = Vec::new();
    for (app, at) in [(0, 200), (1, 300)] {
        scene.retire_leaf(app, &mut damage).unwrap();
        scene.appear(at, &mut damage);
        assert!(scene.is_appearing(), "app {app}");
        while damage.next_tile().is_some() {}
        scene.appear(at + 50, &mut damage);
        assert!(!scene.is_appearing());
        words.push(header(&scene));
    }
    assert_eq!(words[0], words[1]);
}

#[test]
fn next_reaches_each_message_and_keeps_the_selected_source_visible() {
    use nieuw_os_graphics::{probe, text::labels::UI};
    use nieuw_os_settings_core::{Settings, Theme};
    use nieuw_os_settings_volume_example::{encode, proto};
    use nieuw_os_window_session::scene::sem1::MAX_SHELL_NODES;
    use ui_core::semantics::{Node, States};

    let selected = |scene: &Scene| {
        let mut out = [Node::default(); MAX_SHELL_NODES];
        let count = scene.sem1_nodes(&mut out).unwrap();
        let mut selected = out[..count]
            .iter()
            .filter(|n| n.states.contains(States::SELECTED));
        let id = selected.next().unwrap().id;
        assert!(selected.next().is_none());
        id
    };
    for (s, percent) in [(1, 100), (1, 200), (2, 200)] {
        let (w, h) = (800 * s, 500 * s);
        let mut scene = Scene::with_apps(w, h, s, &[1, 2, 3]).unwrap();
        if percent != 100 {
            scene.shell.connect_settings(31, 1, 100, 0);
            let mut reply = scene.shell.take_settings_request().unwrap();
            let value = encode(Settings::new(Theme::Dark, percent, false).unwrap());
            reply[6..8].copy_from_slice(&(proto::OP_GET | proto::REPLY).to_le_bytes());
            reply[24..32].copy_from_slice(&proto::COMMITTED.to_le_bytes());
            reply[32..40].copy_from_slice(&value.to_le_bytes());
            assert!(scene.shell.settings_reply(31, 0, proto::TAG, &reply));
            assert_eq!(scene.shell.text_percent(), percent);
        }
        let mut damage = Damage::new(w, h).unwrap();
        scene.set_clipboard_notice(Notice::Copied);
        tap(&mut scene, &mut damage, PhysicalKey::N, true);
        let oldest = selected(&scene);
        for index in 0..3 {
            scene.retire_leaf(index, &mut damage).unwrap();
            assert_eq!(selected(&scene), oldest);
        }
        let full = Rect::new(0, 0, w, h);
        let panel = scene.notifications_bounds();
        let backing = vec![0xabcdef; MAX_PIXELS];
        let mut screen = vec![0; (w * h) as usize];
        let labels = probe::record(|| scene.render(full, &mut screen, &backing).unwrap());
        let next = labels.iter().find(|t| t.text == UI.setup_next()).unwrap();
        assert_eq!(next.lost, 0);
        let dismiss = scene.notification_dismiss_button();
        assert!(next.ink.x + (next.ink.width as i32) < dismiss.x);
        assert!(
            next.ink.y >= dismiss.y
                && next.ink.y + next.ink.height as i32 <= dismiss.y + dismiss.height as i32
        );
        damage.mark(full);
        let mut seen = Vec::new();
        for _ in 0..4 {
            click(&mut scene, &mut damage, next.ink);
            assert_eq!(scene.notifications_bounds(), panel);
            let id = selected(&scene);
            assert!(!seen.contains(&id));
            seen.push(id);
        }
        assert_eq!(seen.last(), Some(&oldest));
        // A click in the scrolled range selects the visible source, not rank zero.
        let row = scene.notification_row(0);
        click(&mut scene, &mut damage, row);
        let chosen = selected(&scene);
        assert_ne!(chosen, seen[0]);
        repaint(&scene, &mut damage, &mut screen, &backing);
        click(&mut scene, &mut damage, dismiss);
        repaint(&scene, &mut damage, &mut screen, &backing);
        tap(&mut scene, &mut damage, PhysicalKey::Escape, false);
        tap(&mut scene, &mut damage, PhysicalKey::N, true);
        for id in seen.into_iter().filter(|id| *id != chosen) {
            assert_eq!(selected(&scene), id);
            tap(&mut scene, &mut damage, PhysicalKey::Tab, false);
        }
    }
}

/// #1862: somebody who never opens Files also learns that a saved change may be missing.
#[test]
fn a_change_that_may_be_missing_is_said_once_and_behind_the_lock() {
    use nieuw_os_graphics::{probe, text::labels::UI};
    use nieuw_os_settings_volume_example::proto;
    use nieuw_os_window_session::scene::sem1::{MAX_SHELL_NODES, MESSAGE};
    use ui_core::semantics::Node;

    let answer = |scene: &mut Scene, lost: u8| {
        scene.shell.connect_settings(31, 1, 100, 0);
        let mut reply = scene.shell.take_settings_request().unwrap();
        reply[6..8].copy_from_slice(&(proto::OP_GET | proto::REPLY).to_le_bytes());
        reply[24..32].copy_from_slice(&proto::UNAVAILABLE.to_le_bytes());
        reply[40] = lost;
        scene.shell.settings_reply(31, 0, proto::TAG, &reply);
        scene.note_lost_change()
    };
    for s in [1, 2] {
        let (w, h) = (800 * s, 500 * s);
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        let mut damage = Damage::new(w, h).unwrap();
        assert!(!answer(&mut scene, 0));
        assert!(!scene.notification_is_present());
        scene.shell.open(Page::Lock);
        assert!(answer(&mut scene, 1));
        assert!(!scene.notification_is_present());
        scene.shell.open(Page::Desktop);
        // In the bar without opening anything, and in the panel with its source.
        let backing = vec![0xabcdef; MAX_PIXELS];
        let mut screen = vec![0; (w * h) as usize];
        let mut shown = |scene: &Scene, area: Rect| {
            probe::record(|| {
                scene
                    .render(Rect::new(0, 0, w, h), &mut screen, &backing)
                    .unwrap()
            })
            .iter()
            .any(|t| {
                t.text == UI.fs_change_lost_compact()
                    && t.lost == 0
                    && area.contains(t.ink.x, t.ink.y)
            })
        };
        assert!(shown(&scene, scene.clipboard_notice_bounds()));
        tap(&mut scene, &mut damage, PhysicalKey::N, true);
        assert!(shown(&scene, scene.notifications_bounds()));
        let mut out = [Node::default(); MAX_SHELL_NODES];
        let count = scene.sem1_nodes(&mut out).unwrap();
        let row = out[..count].iter().find(|n| n.id == MESSAGE).unwrap();
        assert_eq!(row.label, UI.files());
        assert_eq!(row.description, Some(UI.fs_change_lost_compact()));
        // A dismissed message stays away.
        scene.set_clipboard_notice(Notice::Copied);
        tap(&mut scene, &mut damage, PhysicalKey::Delete, false);
        assert!(!answer(&mut scene, 1));
        scene.set_clipboard_notice(Notice::None);
        assert!(!scene.notification_is_present());
    }
}

/// #1854
#[test]
fn one_message_says_that_usb_is_off() {
    use nieuw_os_graphics::text::labels::UI;
    use nieuw_os_window_session::no_input::{MISSING, NOTHING_CONNECTED, USB_OFF};
    use nieuw_os_window_session::scene::sem1::{MAX_SHELL_NODES, USB_MESSAGE};
    use ui_core::semantics::Node;

    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    let mut damage = Damage::new(1280, 720).unwrap();
    let off = |reason: u64| USB_OFF | reason;
    // A controller that starts, and one that works without any device.
    for word in [0, MISSING | u64::from(NOTHING_CONNECTED), USB_OFF | 12] {
        scene.follow_input(word, 100, &mut damage);
        assert!(!scene.notification_is_present());
        assert_eq!(scene.shell.usb_off(), None);
    }
    // No ports of a known kind: only Settings says so.
    scene.follow_input(off(9), 100, &mut damage);
    assert!(!scene.notification_is_present());
    assert_eq!(scene.shell.usb_off(), Some(9));
    scene.follow_input(off(1), 100, &mut damage);
    assert!(scene.notification_is_present());
    tap(&mut scene, &mut damage, PhysicalKey::N, true);
    let mut nodes = [Node::default(); MAX_SHELL_NODES];
    let count = scene.sem1_nodes(&mut nodes).unwrap();
    let row = nodes[..count].iter().find(|n| n.id == USB_MESSAGE).unwrap();
    assert_eq!(row.label, UI.devices());
    assert_eq!(row.description, Some(UI.usb_off_compact()));
    // The same reason again, also when the last keyboard goes away, is no news.
    tap(&mut scene, &mut damage, PhysicalKey::Delete, false);
    assert!(!scene.notification_is_present());
    for word in [off(1), MISSING | 1, off(1)] {
        scene.follow_input(word, 200, &mut damage);
        assert!(!scene.notification_is_present());
    }
}
