//! #1041: a clean app exit closes its window instead of showing a fallback.
use nieuw_os_window_session::scene::{Damage, Scene, WindowState, MAX_PIXELS};
use nieuw_os_window_session::shell::{Command, Page};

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
fn closed_dock_item_and_switcher_do_nothing() {
    use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};
    for gone in 0..2 {
        let (mut scene, mut damage) = fresh();
        scene.close_leaf(gone, &mut damage).unwrap();
        let x = [250, 400][gone];
        let effect = scene.shell.mouse((x, 690), true, true, 1280, 720, 1);
        assert_eq!(effect.command, Command::None);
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
