//! ADR-CURSOR-APP-ROLE-20261217: precedence (item 7), `hidden` (item 8),
//! damage and flooding (item 6) and lifetime (item 9). Host tests only; native
//! product-image evidence stays in slice 6.
use nieuw_os_graphics::{
    cursor::{self, Role},
    Rect,
};
use nieuw_os_surface_protocol::{Action, Header, Operation};
use nieuw_os_window_session::{
    scene::{Damage, Scene},
    settings::PointerSize,
    shell::Page,
    surface::TrackedReceiver,
};
use ui_core::Set1Keyboard;

const W: u32 = 1280;
const H: u32 = 720;

/// A fresh scene with the pointer resting inside the focused body.
fn fresh() -> (Scene, Damage) {
    let mut scene = Scene::new(W, H, 1, [1, 2]).unwrap();
    let body = scene.windows[scene.focused].body;
    scene.pointer = ((body.x + 10) as u32, (body.y + 10) as u32);
    (scene, Damage::new(W, H).unwrap())
}

fn keys(scene: &mut Scene, damage: &mut Damage, bytes: &[u8]) {
    let mut keyboard = Set1Keyboard::new();
    for byte in bytes {
        if let Some(event) = keyboard.feed(*byte).unwrap() {
            scene.switcher_key(event, damage).unwrap();
        }
    }
}

#[test]
fn first_stationary_press_hits_the_displayed_hotspot() {
    for (w, h, scale) in [(W, H, 1), (1920, 1080, 2)] {
        let mut scene = Scene::new(w, h, scale, [1, 2]).unwrap();
        let mut damage = Damage::new(w, h).unwrap();
        let (x, y) = ui_core::Cursor::new(w, h).unwrap().position();
        let displayed = scene.pointer;
        scene
            .mouse_with_damage(x, y, true, true, &mut damage)
            .unwrap();
        assert_eq!(scene.pointer, displayed);
        scene.cancel_pointer();
    }
}

#[test]
fn only_the_pointer_recipient_may_show_its_role_even_with_a_stationary_pointer() {
    let (scene, _) = fresh();
    assert_eq!(scene.pointer_recipient(), Some(scene.focused));
    let covers: [fn(&mut Scene, &mut Damage); 4] = [
        // Leaving the body.
        |s, _| s.pointer = (0, 0),
        // Switcher opened by keyboard (Alt+Tab), pointer not moved.
        |s, d| keys(s, d, &[0x38, 0x0f]),
        // An overlay opened without a pointer event.
        |s, _| assert!(s.palette_open()),
        // Lock screen, a trusted cover.
        |s, _| s.shell.lock(),
    ];
    for (case, cover) in covers.into_iter().enumerate() {
        let (mut scene, mut damage) = fresh();
        cover(&mut scene, &mut damage);
        assert_eq!(scene.pointer_recipient(), None, "case {case}");
    }
    // Focus moves to the other window: the old surface's role stops at once.
    let (mut scene, _) = fresh();
    let old = scene.focused;
    scene.select(1 - old).unwrap();
    assert_ne!(scene.pointer_recipient(), Some(old));
}

#[test]
fn a_role_of_the_compositor_never_waits_for_a_repaint() {
    // Search opens by keyboard under a pointer that an app had shaped.
    let (mut scene, mut damage) = fresh();
    scene.set_pointer_role(Role::Link, &mut damage);
    scene.shell.open(Page::Search);
    let over_field = (0..H).any(|y| {
        scene.pointer = (W / 2, y);
        scene.own_pointer_role() == Role::Text
    });
    assert!(over_field);
    damage.mark(Rect::new(0, 0, W, H));
    let role = scene.own_pointer_role();
    scene.set_pointer_role(role, &mut damage);
    assert_eq!(scene.pointer_role(), Role::Text);
}

#[test]
fn pending_damage_never_keeps_the_previous_windows_role_after_focus_moves() {
    for (old, new) in [(Role::Text, Role::Link), (Role::Hidden, Role::Hidden)] {
        let (mut scene, mut damage) = fresh();
        let next = 1 - scene.focused;
        scene.windows[next].body.x = scene.windows[scene.focused].body.x;
        scene.windows[next].body.y = scene.windows[scene.focused].body.y;
        assert_eq!(scene.pointer_recipient(), Some(scene.focused));
        scene.set_pointer_role(old, &mut damage);
        assert_eq!(scene.pointer_role(), old);
        scene.select(next).unwrap();
        assert_eq!(scene.pointer_recipient(), Some(next));
        assert!(damage.has_pending());
        scene.set_pointer_role(new, &mut damage);
        assert_eq!(scene.pointer_role(), Role::Default);
        while damage.next_tile().is_some() {}
        scene.set_pointer_role(new, &mut damage);
        assert_eq!(scene.pointer_role(), new);
    }
}

#[test]
fn role_changes_damage_only_on_change_and_never_starve_other_damage() {
    let (mut scene, mut damage) = fresh();
    let default_bounds = scene.pointer_bounds();
    scene.set_pointer_role(Role::Default, &mut damage);
    assert!(!damage.has_pending(), "an unchanged role marks nothing");
    scene.set_pointer_role(Role::Text, &mut damage);
    assert_eq!(scene.pointer_role(), Role::Text);
    assert!(damage.has_pending());
    // Movement damage follows the drawn role's own bounds.
    assert_ne!(scene.pointer_bounds(), default_bounds);
    // While damage is pending another app role waits; default returns at once.
    scene.set_pointer_role(Role::Link, &mut damage);
    assert_eq!(scene.pointer_role(), Role::Text);
    scene.set_pointer_role(Role::Default, &mut damage);
    assert_eq!(scene.pointer_role(), Role::Default);
    while damage.next_tile().is_some() {}
    // An alternating flood still lets unrelated damage drain, 32 tiles a pass.
    damage.mark(Rect::new(0, H as i32 - 120, W, 120));
    let mut passes = 0;
    while damage.has_pending() {
        let role = if passes % 2 == 0 {
            Role::Text
        } else {
            Role::Link
        };
        scene.set_pointer_role(role, &mut damage);
        for _ in 0..32 {
            damage.next_tile();
        }
        passes += 1;
        assert!(passes < 200, "flood starved the repaint");
    }
}

#[test]
fn the_stored_role_lives_and_dies_with_its_receiver() {
    let (scene, _) = fresh();
    let geometry = scene.windows[0].geometry;
    let mut surface = TrackedReceiver::new(7, geometry, 200).unwrap();
    let cursor = |request, code| {
        Header {
            operation: Operation::Cursor,
            request,
            epoch: geometry.epoch,
            frame: 0,
            tile: 0,
            arg0: code,
            arg1: 0,
        }
        .encode()
    };
    assert_eq!(surface.cursor(), Role::Default);
    assert!(matches!(
        surface.accept(7, 1, &cursor(1, 18)),
        Ok(Action::Cursor(18, _))
    ));
    assert_eq!(surface.cursor(), Role::Link);
    // A foreign sender, a replay and a compositor-owned role change nothing.
    assert!(surface.accept(8, 1, &cursor(2, 1)).is_err());
    assert!(surface.accept(7, 1, &cursor(1, 1)).is_err());
    assert!(surface.accept(7, 1, &cursor(3, 14)).is_err());
    assert_eq!(surface.cursor(), Role::Link);
    // Unknown codes become default; `hidden` is stored as asked and the
    // scene decides whether it may show (see the keep-visible test).
    surface.accept(7, 1, &cursor(4, 9999)).unwrap();
    assert_eq!(surface.cursor(), Role::Default);
    surface.accept(7, 1, &cursor(5, 41)).unwrap();
    assert_eq!(surface.cursor(), Role::Hidden);
    // Cursor never starts a frame or leaves work pending.
    assert!(!surface.has_pending());
    assert_eq!(surface.completed_frame(), None);
    surface.accept(7, 1, &cursor(6, 1)).unwrap();
    surface.retire();
    assert_eq!(surface.cursor(), Role::Default);
    // A restarted process gets a fresh receiver, starting at default.
    assert_eq!(
        TrackedReceiver::new(7, geometry, 200).unwrap().cursor(),
        Role::Default
    );
}

#[test]
fn hidden_shows_only_while_keep_pointer_visible_is_off() {
    let (mut scene, mut damage) = fresh();
    scene.set_pointer_role(Role::Hidden, &mut damage);
    assert_eq!(scene.pointer_role(), Role::Hidden);
    let (mut scene, mut damage) = fresh();
    scene.shell.pointer.1 = true;
    scene.set_pointer_role(Role::Hidden, &mut damage);
    assert_eq!(scene.pointer_role(), Role::Default);
    // Turning the setting on while hidden restores the pointer on the next
    // frame, without the app sending a new role: every frame the compositor
    // re-applies the recipient's unchanged stored role (main.rs, ADR item 7),
    // which the second `set_pointer_role(Hidden)` below models.
    let (mut scene, mut damage) = fresh();
    scene.set_pointer_role(Role::Hidden, &mut damage);
    while damage.next_tile().is_some() {}
    scene.shell.pointer.1 = true;
    scene.set_pointer_role(Role::Hidden, &mut damage);
    assert_eq!(scene.pointer_role(), Role::Default);
    assert!(damage.has_pending());
}

#[test]
fn a_pointer_size_change_erases_the_old_pointer_anywhere() {
    let (mut scene, mut damage) = fresh();
    scene.shell.pointer.0 = PointerSize::ExtraLarge;
    scene.set_pointer_role(Role::Default, &mut damage);
    while damage.next_tile().is_some() {}
    // Shrinking marks the whole frame once, so no larger pointer remains.
    scene.shell.pointer.0 = PointerSize::Standard;
    scene.set_pointer_role(Role::Default, &mut damage);
    let mut tiles = 0;
    while damage.next_tile().is_some() {
        tiles += 1;
    }
    assert_eq!(tiles, W.div_ceil(32) * H.div_ceil(8));
    scene.set_pointer_role(Role::Default, &mut damage);
    assert!(!damage.has_pending(), "only once per change");
}

#[test]
fn the_pointer_size_multiplies_the_display_scale() {
    let (mut scene, _) = fresh();
    let mut previous = scene.pointer_bounds();
    assert_eq!(scene.pointer_scale(), cursor::SCALE_ONE);
    for (size, factor) in [(PointerSize::Large, 2), (PointerSize::ExtraLarge, 3)] {
        scene.shell.pointer.0 = size;
        assert_eq!(scene.pointer_scale(), cursor::SCALE_ONE * factor);
        let bounds = scene.pointer_bounds();
        assert!(
            bounds.width > previous.width && bounds.height > previous.height,
            "{size:?}"
        );
        previous = bounds;
    }
}

#[test]
fn the_compositor_shows_a_moved_window_and_its_own_text_fields() {
    let (mut scene, mut damage) = fresh();
    assert_eq!(scene.own_pointer_role(), Role::Default);
    let body = scene.windows[scene.focused].body;
    let title = (body.x as u32 + 200, body.y as u32 - 10);
    for (down, held, role) in [
        (true, true, Role::Grabbing),
        (false, true, Role::Grabbing),
        (false, false, Role::Default),
    ] {
        scene
            .mouse_with_damage(title.0, title.1, down, held, &mut damage)
            .unwrap();
        assert_eq!(scene.own_pointer_role(), role, "{down} {held}");
    }
    // A cover takes the pointer from the drag at once.
    scene
        .mouse_with_damage(title.0, title.1, true, true, &mut damage)
        .unwrap();
    scene.shell.lock();
    assert_ne!(scene.own_pointer_role(), Role::Grabbing);
    for page in [Page::Search, Page::Settings] {
        scene.shell.open(page);
        let field = scene.shell.controls(W, H, 1)[0].unwrap().bounds;
        scene.pointer = (field.x as u32 + 5, field.y as u32 + 5);
        assert_eq!(scene.own_pointer_role(), Role::Text, "{page:?}");
        scene.pointer = (1, 1);
        assert_eq!(scene.own_pointer_role(), Role::Default, "{page:?}");
    }
}
