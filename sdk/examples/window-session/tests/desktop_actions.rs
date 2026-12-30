//! Desktop actions through the shell's announced bounds and keyboard routes.
use nieuw_os_window_session::{
    scene::{sem1, Scene},
    shell::{Command, Page},
};
use ui_core::{
    semantics::{Node, Role, States},
    KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey,
};

const W: u32 = 1280;
const H: u32 = 720;

fn tap(scene: &mut Scene, key: PhysicalKey, left_super: bool) -> Command {
    let mut event = KeyboardEvent {
        key,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers {
            left_super,
            ..Default::default()
        },
    };
    let effect = scene.shell.key(event, W, H, 1);
    assert!(effect.consumed);
    event.action = KeyAction::Release;
    assert_eq!(scene.shell.key(event, W, H, 1).command, Command::None);
    effect.command
}

fn desktop() -> Scene {
    let mut scene = Scene::new(W, H, 1, [1, 2]).unwrap();
    assert!(scene.visible(0));
    let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
    let n = scene.sem1_nodes(&mut nodes).unwrap();
    assert!(!nodes[..n].iter().any(|node| matches!(
        node.id,
        sem1::DESKTOP_SEARCH | sem1::DESKTOP_FILES | sem1::RESTORE_DESKTOP
    )));
    assert_eq!(tap(&mut scene, PhysicalKey::D, true), Command::None);
    assert!(!scene.visible(0) && !scene.visible(1));
    scene
}

fn enabled_button<'a>(nodes: &'a [Node<'_>], id: u32) -> &'a Node<'a> {
    let node = nodes.iter().find(|node| node.id == id).unwrap();
    assert_eq!(node.role, Role::Button);
    assert!(node.states.contains(States::ENABLED));
    node
}

#[test]
fn desktop_tab_tracks_announced_actions_only_without_visible_windows() {
    use sem1::{DESKTOP_FILES, DESKTOP_SEARCH, RESTORE_DESKTOP};
    let actions = [DESKTOP_SEARCH, DESKTOP_FILES, RESTORE_DESKTOP];
    let cycle = [
        DESKTOP_SEARCH,
        DESKTOP_FILES,
        RESTORE_DESKTOP,
        sem1::DESKTOP_WINDOW,
        sem1::DESKTOP_WINDOW + 1,
    ];
    let check = |scene: &Scene, expected: Option<u32>| {
        let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
        let n = scene.sem1_nodes(&mut nodes).unwrap();
        for id in cycle {
            let node = enabled_button(&nodes[..n], id);
            assert_eq!(node.states.contains(States::FOCUSED), expected == Some(id));
        }
    };
    let mut tab = KeyboardEvent {
        key: PhysicalKey::Tab,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers::default(),
    };
    let mut scene = desktop();
    check(&scene, None);
    for id in cycle.into_iter().chain([DESKTOP_SEARCH]) {
        assert_eq!(tap(&mut scene, PhysicalKey::Tab, false), Command::None);
        check(&scene, Some(id));
    }
    tab.modifiers.left_shift = true;
    for id in cycle.into_iter().rev() {
        tab.action = KeyAction::Press;
        assert!(scene.shell.key(tab, W, H, 1).consumed);
        tab.action = KeyAction::Release;
        assert_eq!(scene.shell.key(tab, W, H, 1).command, Command::None);
        check(&scene, Some(id));
    }
    assert_eq!(tap(&mut scene, PhysicalKey::Escape, false), Command::None);
    check(&scene, None);
    for (steps, id) in actions.into_iter().enumerate() {
        if steps > 0 {
            scene = desktop();
        }
        for _ in 0..=steps {
            assert_eq!(tap(&mut scene, PhysicalKey::Tab, false), Command::None);
        }
        check(&scene, Some(id));
        let command = tap(&mut scene, PhysicalKey::Enter, false);
        match id {
            DESKTOP_SEARCH => {
                assert_eq!(command, Command::None);
                assert_eq!(scene.shell.page(), Page::Search);
            }
            DESKTOP_FILES => {
                assert_eq!(command, Command::Activate(0));
                assert!(scene.visible(0) && !scene.visible(1));
            }
            _ => {
                assert_eq!(command, Command::None);
                assert!(scene.visible(0) && scene.visible(1));
                tab.action = KeyAction::Press;
                tab.modifiers.left_shift = false;
                assert!(!scene.shell.key(tab, W, H, 1).consumed);
            }
        }
    }
}

#[test]
fn manually_minimized_windows_offer_search_and_files_without_restore() {
    let mut scene = Scene::new(W, H, 1, [1, 2]).unwrap();
    let mut damage = nieuw_os_window_session::scene::Damage::new(W, H).unwrap();
    for index in [0, 1] {
        assert!(scene.visible(index));
        scene.minimize(index, &mut damage).unwrap();
    }
    let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
    let n = scene.sem1_nodes(&mut nodes).unwrap();
    let tree = &nodes[..n];
    assert!(!tree.iter().any(|node| node.id == sem1::RESTORE_DESKTOP));
    enabled_button(tree, sem1::DESKTOP_SEARCH);
    let b = enabled_button(tree, sem1::DESKTOP_FILES).bounds;
    let at = (b.x + b.width / 2, b.y + b.height / 2);
    assert_eq!(
        scene.shell.mouse(at, true, true, W, H, 1).command,
        Command::None
    );
    assert!(!scene.visible(0) && !scene.visible(1));
    assert_eq!(
        scene.shell.mouse(at, false, false, W, H, 1).command,
        Command::Activate(0)
    );
    assert!(scene.visible(0) && !scene.visible(1));
}

#[test]
fn desktop_actions_require_release_on_the_same_button() {
    for id in [sem1::DESKTOP_SEARCH, sem1::DESKTOP_FILES] {
        let mut scene = desktop();
        let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
        let n = scene.sem1_nodes(&mut nodes).unwrap();
        let button = |id| enabled_button(&nodes[..n], id).bounds;
        let b = button(id);
        let restore = button(sem1::RESTORE_DESKTOP);
        for other in [
            restore,
            button(if id == sem1::DESKTOP_SEARCH {
                sem1::DESKTOP_FILES
            } else {
                sem1::DESKTOP_SEARCH
            }),
        ] {
            assert!(
                b.x + b.width <= other.x
                    || other.x + other.width <= b.x
                    || b.y + b.height <= other.y
                    || other.y + other.height <= b.y
            );
        }
        let at = (b.x + b.width / 2, b.y + b.height / 2);
        let away = (
            restore.x + restore.width / 2,
            restore.y + restore.height / 2,
        );
        for end in [away, at] {
            let down = scene.shell.mouse(at, true, true, W, H, 1);
            assert!(down.consumed);
            assert_eq!(down.command, Command::None);
            assert_eq!(scene.shell.page(), Page::Desktop);
            assert!(!scene.visible(0));
            let up = scene.shell.mouse(end, false, false, W, H, 1);
            assert!(up.consumed);
            if end == away {
                assert_eq!(up.command, Command::None);
                assert_eq!(scene.shell.page(), Page::Desktop);
                assert!(!scene.visible(0) && !scene.visible(1));
            } else if id == sem1::DESKTOP_SEARCH {
                assert_eq!(up.command, Command::None);
                assert_eq!(scene.shell.page(), Page::Search);
            } else {
                assert_eq!(up.command, Command::Activate(0));
                assert!(scene.visible(0) && !scene.visible(1));
            }
        }
    }
}

#[test]
fn desktop_shortcuts_still_open_search_and_files() {
    let mut scene = desktop();
    assert_eq!(tap(&mut scene, PhysicalKey::F3, false), Command::None);
    assert_eq!(scene.shell.page(), Page::Search);
    assert_eq!(tap(&mut scene, PhysicalKey::Escape, false), Command::None);
    assert_eq!(scene.shell.page(), Page::Desktop);
    assert_eq!(tap(&mut scene, PhysicalKey::E, true), Command::Activate(0));
    assert!(scene.visible(0) && !scene.visible(1));
}

#[test]
fn files_closing_during_a_press_cannot_trigger_another_action() {
    let mut scene = desktop();
    let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
    let n = scene.sem1_nodes(&mut nodes).unwrap();
    let b = nodes[..n]
        .iter()
        .find(|node| node.id == sem1::DESKTOP_FILES)
        .unwrap()
        .bounds;
    let at = (b.x + b.width / 2, b.y + b.height / 2);
    assert!(scene.shell.mouse(at, true, true, W, H, 1).consumed);
    scene
        .close_leaf(
            0,
            &mut nieuw_os_window_session::scene::Damage::new(W, H).unwrap(),
        )
        .unwrap();
    let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
    let n = scene.sem1_nodes(&mut nodes).unwrap();
    assert!(!nodes[..n].iter().any(|node| node.id == sem1::DESKTOP_FILES));
    assert_eq!(
        scene.shell.mouse(at, false, false, W, H, 1).command,
        Command::None
    );
    assert_eq!(scene.shell.page(), Page::Desktop);
    assert!(!scene.visible(1));
}

#[test]
fn desktop_tiles_match_full_paint_even_after_files_closes() {
    use nieuw_os_graphics::Rect;
    use nieuw_os_window_session::scene::{Damage, MAX_PIXELS};

    let mut scene = desktop();
    let backing = vec![0; MAX_PIXELS];
    for closed in [false, true] {
        if closed {
            scene
                .close_leaf(0, &mut Damage::new(W, H).unwrap())
                .unwrap();
        }
        let mut full = vec![0; (W * H) as usize];
        let drawn = nieuw_os_graphics::probe::record(|| {
            scene
                .render_reference(Rect::new(0, 0, W, H), &mut full, &backing)
                .unwrap();
        });
        let heading = drawn
            .iter()
            .find(|d| d.text == nieuw_os_graphics::text::labels::UI.desktop() && d.ink.y < 120)
            .unwrap();
        assert_eq!(heading.lost, 0);
        assert!(heading.contrast >= 450, "{}", heading.contrast);
        let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
        let n = scene.sem1_nodes(&mut nodes).unwrap();
        for button in nodes[..n].iter().filter(|node| {
            matches!(
                node.id,
                sem1::DESKTOP_SEARCH | sem1::DESKTOP_FILES | sem1::RESTORE_DESKTOP
            ) || (sem1::DESKTOP_WINDOW..sem1::DESKTOP_WINDOW + 2).contains(&node.id)
        }) {
            let b = button.bounds;
            for y in (b.y / 8 * 8..b.y + b.height).step_by(8) {
                for x in (b.x / 32 * 32..b.x + b.width).step_by(32) {
                    let mut tile = [0; 256];
                    scene
                        .render(Rect::new(x as i32, y as i32, 32, 8), &mut tile, &backing)
                        .unwrap();
                    for (dy, row) in tile.as_chunks::<32>().0.iter().enumerate() {
                        let start = (y as usize + dy) * W as usize + x as usize;
                        assert_eq!(
                            row,
                            &full[start..start + 32],
                            "tile {x},{y}, closed={closed}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn closing_files_repaints_actions_outside_both_window_frames() {
    check_repaint(desktop(), |scene, damage| {
        scene.close_leaf(0, damage).unwrap()
    });
}

#[test]
fn minimizing_the_last_window_paints_the_new_actions_above_the_old_frame() {
    check_repaint(Scene::new(W, H, 1, [1, 2]).unwrap(), |scene, damage| {
        scene.minimize(0, damage).unwrap();
        scene.minimize(1, damage).unwrap();
    });
}

fn check_repaint(
    mut scene: Scene,
    change: impl FnOnce(&mut Scene, &mut nieuw_os_window_session::scene::Damage),
) {
    use nieuw_os_graphics::Rect;
    use nieuw_os_window_session::scene::{Damage, MAX_PIXELS};

    for window in &mut scene.windows[..2] {
        window.body.y = 220;
        window.body.height = 300;
    }
    let backing = vec![0; MAX_PIXELS];
    let screen = Rect::new(0, 0, W, H);
    let mut painted = vec![0; (W * H) as usize];
    scene
        .render_reference(screen, &mut painted, &backing)
        .unwrap();
    let mut damage = Damage::new(W, H).unwrap();
    while damage.next_tile().is_some() {}
    change(&mut scene, &mut damage);
    while let Some(tile) = damage.next_tile() {
        let mut pixels = vec![0; (tile.width * tile.height) as usize];
        scene.render(tile, &mut pixels, &backing).unwrap();
        for (dy, row) in pixels.chunks_exact(tile.width as usize).enumerate() {
            let at = (tile.y as usize + dy) * W as usize + tile.x as usize;
            painted[at..at + row.len()].copy_from_slice(row);
        }
    }
    let mut full = vec![0; painted.len()];
    scene.render_reference(screen, &mut full, &backing).unwrap();
    assert_eq!(painted.iter().zip(full).position(|(a, b)| *a != b), None);
}

#[test]
#[cfg(not(feature = "project-keys"))]
fn desktop_files_reopens_only_on_a_fresh_click_with_a_document_link() {
    let mut scene = Scene::with_apps(W, H, 1, &[1, 2, 3, 4, 5]).unwrap();
    let mut damage = nieuw_os_window_session::scene::Damage::new(W, H).unwrap();
    tap(&mut scene, PhysicalKey::D, true);
    let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
    let n = scene.sem1_nodes(&mut nodes).unwrap();
    let b = enabled_button(&nodes[..n], sem1::DESKTOP_FILES).bounds;
    let at = (b.x + b.width / 2, b.y + b.height / 2);
    assert!(scene.shell.mouse(at, true, true, W, H, 1).consumed);
    scene.close_leaf(0, &mut damage).unwrap();
    assert_eq!(
        scene.shell.mouse(at, false, false, W, H, 1).command,
        Command::None
    );
    let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
    let n = scene.sem1_nodes(&mut nodes).unwrap();
    let b = enabled_button(&nodes[..n], sem1::DESKTOP_FILES).bounds;
    let at = (b.x + b.width / 2, b.y + b.height / 2);
    assert!(scene.shell.mouse(at, true, true, W, H, 1).consumed);
    assert_eq!(
        scene.shell.mouse(at, false, false, W, H, 1).command,
        Command::Open(0)
    );
    scene.ask_open(0);
    assert_eq!(scene.take_open_request(&mut damage), Some([25, 0]));
    let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
    let n = scene.sem1_nodes(&mut nodes).unwrap();
    assert!(!nodes[..n].iter().any(|node| node.id == sem1::DESKTOP_FILES));
}

#[test]
fn escape_restores_the_original_search_button_pixels() {
    use nieuw_os_graphics::Rect;
    use nieuw_os_window_session::scene::MAX_PIXELS;
    let mut scene = desktop();
    let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
    let n = scene.sem1_nodes(&mut nodes).unwrap();
    let b = enabled_button(&nodes[..n], sem1::DESKTOP_SEARCH).bounds;
    let backing = vec![0; MAX_PIXELS];
    let edge = |scene: &mut Scene| {
        let mut tile = [0; 256];
        scene
            .render(
                Rect::new((b.x + b.width / 2) as i32 - 16, b.y as i32, 32, 8),
                &mut tile,
                &backing,
            )
            .unwrap();
        tile
    };
    let original = edge(&mut scene);
    tap(&mut scene, PhysicalKey::Tab, false);
    assert_ne!(edge(&mut scene), original);
    tap(&mut scene, PhysicalKey::Escape, false);
    assert_eq!(edge(&mut scene), original);
}

#[test]
#[cfg(not(feature = "project-keys"))]
fn closing_focused_files_requires_a_fresh_keyboard_selection() {
    use nieuw_os_window_session::scene::Damage;
    let mut scene = Scene::with_apps(W, H, 1, &[1, 2, 3, 4, 5]).unwrap();
    tap(&mut scene, PhysicalKey::D, true);
    let select = |scene: &mut Scene| {
        tap(scene, PhysicalKey::Tab, false);
        tap(scene, PhysicalKey::Tab, false);
        let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
        let n = scene.sem1_nodes(&mut nodes).unwrap();
        assert!(enabled_button(&nodes[..n], sem1::DESKTOP_FILES)
            .states
            .contains(States::FOCUSED));
    };
    select(&mut scene);
    scene
        .close_leaf(0, &mut Damage::new(W, H).unwrap())
        .unwrap();
    let mut enter = KeyboardEvent {
        key: PhysicalKey::Enter,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers::default(),
    };
    assert_eq!(scene.shell.key(enter, W, H, 1).command, Command::None);
    enter.action = KeyAction::Release;
    scene.shell.key(enter, W, H, 1);
    select(&mut scene);
    enter.action = KeyAction::Press;
    assert_eq!(scene.shell.key(enter, W, H, 1).command, Command::Open(0));
    enter.action = KeyAction::Repeat;
    assert_eq!(scene.shell.key(enter, W, H, 1).command, Command::None);
    enter.action = KeyAction::Release;
    assert!(scene.shell.key(enter, W, H, 1).consumed);
}

#[test]
fn desktop_window_cards_restore_the_arrangement_and_reveal_only_the_chosen_peer() {
    use nieuw_os_graphics::text::labels::UI;
    let mut scene = Scene::new(W, H, 1, [1, 2]).unwrap();
    let mut damage = nieuw_os_window_session::scene::Damage::new(W, H).unwrap();
    scene.minimize(1, &mut damage).unwrap();
    let calculator = |scene: &Scene| {
        let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
        let n = scene.sem1_nodes(&mut nodes).unwrap();
        let tree = &nodes[..n];
        let files = enabled_button(tree, sem1::DESKTOP_WINDOW);
        assert_eq!(files.description, Some(UI.switch_open()));
        let calc = enabled_button(tree, sem1::DESKTOP_WINDOW + 1);
        assert_eq!(calc.description, Some(UI.minimized()));
        let b = calc.bounds;
        (b.x + b.width / 2, b.y + b.height / 2)
    };
    tap(&mut scene, PhysicalKey::D, true);
    calculator(&scene);
    for _ in 0..4 {
        tap(&mut scene, PhysicalKey::Tab, false);
    }
    assert_eq!(
        tap(&mut scene, PhysicalKey::Enter, false),
        Command::Activate(0)
    );
    assert!(scene.visible(0) && !scene.visible(1));
    tap(&mut scene, PhysicalKey::D, true);
    let at = calculator(&scene);
    assert_eq!(
        scene.shell.mouse(at, true, true, W, H, 1).command,
        Command::None
    );
    assert_eq!(
        scene.shell.mouse(at, false, false, W, H, 1).command,
        Command::Activate(1)
    );
    assert!(scene.visible(0) && scene.visible(1));
}

#[test]
fn closing_a_pressed_desktop_window_card_cancels_the_click() {
    let mut scene = desktop();
    let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
    let n = scene.sem1_nodes(&mut nodes).unwrap();
    let b = enabled_button(&nodes[..n], sem1::DESKTOP_WINDOW).bounds;
    let at = (b.x + b.width / 2, b.y + b.height / 2);
    assert!(scene.shell.mouse(at, true, true, W, H, 1).consumed);
    scene
        .close_leaf(
            0,
            &mut nieuw_os_window_session::scene::Damage::new(W, H).unwrap(),
        )
        .unwrap();
    assert_eq!(
        scene.shell.mouse(at, false, false, W, H, 1).command,
        Command::None
    );
    assert!(!scene.visible(1));
}

#[test]
fn compact_desktop_arranges_running_windows_in_reading_order() {
    for (scale, count) in [(1, 5u32), (2, 3)] {
        let (w, h) = (800 * scale, 500 * scale);
        let mut scene = Scene::with_apps(w, h, scale, &[1, 2, 3, 4, 5][..count as usize]).unwrap();
        let event = KeyboardEvent {
            key: PhysicalKey::D,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers {
                left_super: true,
                ..Default::default()
            },
        };
        assert!(scene.shell.key(event, w, h, scale).consumed);
        let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
        let n = scene.sem1_nodes(&mut nodes).unwrap();
        let tree = &nodes[..n];
        let top = enabled_button(tree, sem1::RESTORE_DESKTOP).bounds;
        let mut last = None;
        for i in 0..count {
            let b = enabled_button(tree, sem1::DESKTOP_WINDOW + i).bounds;
            assert!(b.y >= top.y + top.height && b.x + b.width <= w && b.y + b.height < h);
            if let Some((x, y, bottom)) = last {
                assert!(b.y >= bottom || (b.y == y && b.x >= x));
            }
            last = Some((b.x + b.width, b.y, b.y + b.height));
        }
        let first = enabled_button(tree, sem1::DESKTOP_WINDOW).bounds;
        let end = enabled_button(tree, sem1::DESKTOP_WINDOW + count - 1).bounds;
        assert_eq!(end.y > first.y, count == 5);
        let mut press = |key| {
            let mut event = KeyboardEvent {
                key,
                action: KeyAction::Press,
                modifiers: Default::default(),
            };
            let command = scene.shell.key(event, w, h, scale).command;
            event.action = KeyAction::Release;
            scene.shell.key(event, w, h, scale);
            command
        };
        for _ in 0..(count + 3) {
            assert_eq!(press(PhysicalKey::Tab), Command::None);
        }
        let mut focused = [Node::default(); sem1::MAX_SHELL_NODES];
        let n = scene.sem1_nodes(&mut focused).unwrap();
        assert!(
            enabled_button(&focused[..n], sem1::DESKTOP_WINDOW + count - 1)
                .states
                .contains(States::FOCUSED)
        );
        let at = (end.x + end.width / 2, end.y + end.height / 2);
        scene.shell.mouse(at, true, true, w, h, scale);
        assert_eq!(
            scene.shell.mouse(at, false, false, w, h, scale).command,
            Command::Activate((count - 1) as usize)
        );
    }
}

#[test]
fn desktop_arrows_follow_visible_rows_without_opening_a_window() {
    use PhysicalKey::{Down, Enter, Left, Right, Tab, Up, D};
    let (w, h) = (800, 500);
    let mut scene = Scene::with_apps(w, h, 1, &[1, 2, 3, 4, 5]).unwrap();
    let press = |scene: &mut Scene, key| {
        let mut event = KeyboardEvent {
            key,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers {
                left_super: key == D,
                ..Default::default()
            },
        };
        let effect = scene.shell.key(event, w, h, 1);
        event.action = KeyAction::Release;
        scene.shell.key(event, w, h, 1);
        effect
    };
    assert!(press(&mut scene, D).consumed);
    assert!(!press(&mut scene, Left).consumed);
    for _ in 0..4 {
        assert_eq!(press(&mut scene, Tab).command, Command::None);
    }
    // Three cards above two centered cards. Edges do not wrap.
    for (key, target) in [
        (Left, 0),
        (Down, 3),
        (Right, 4),
        (Down, 4),
        (Right, 4),
        (Up, 1),
        (Left, 0),
        (Down, 3),
    ] {
        let effect = press(&mut scene, key);
        assert!(effect.consumed, "{key:?}");
        assert_eq!(effect.command, Command::None);
        let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
        let n = scene.sem1_nodes(&mut nodes).unwrap();
        assert!(
            enabled_button(&nodes[..n], sem1::DESKTOP_WINDOW + target)
                .states
                .contains(States::FOCUSED),
            "{key:?} to {target}"
        );
    }
    assert!((0..5).all(|i| !scene.visible(i)));
    assert_eq!(press(&mut scene, Enter).command, Command::Activate(3));
}
