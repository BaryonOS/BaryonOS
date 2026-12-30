//! Search opens Session; only a second, separate press there locks or ends anything.
use nieuw_os_graphics::text::labels::UI;
use nieuw_os_window_session::{
    scene::{sem1, Scene},
    shell::{Command, Page},
};
use ui_core::semantics::{Node, States};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey, PhysicalKey::*};

const SCREENS: [(u32, u32, u32); 3] = [(800, 500, 1), (1280, 720, 1), (1920, 1080, 2)];

fn press(scene: &mut Scene, keys: &[PhysicalKey], (w, h, s): (u32, u32, u32)) -> Command {
    let mut last = Command::None;
    for &key in keys {
        for action in [KeyAction::Press, KeyAction::Release] {
            let command = scene.shell.key(
                KeyboardEvent {
                    key,
                    action,
                    modifiers: KeyboardModifiers::default(),
                },
                w,
                h,
                s,
            );
            if action == KeyAction::Press {
                last = command.command;
            }
        }
    }
    last
}

fn node(scene: &Scene, state: States) -> (String, ui_core::semantics::Rect) {
    let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
    let count = scene.sem1_nodes(&mut nodes).unwrap();
    let node = nodes[..count]
        .iter()
        .find(|n| n.states.contains(state))
        .unwrap();
    (node.label.to_string(), node.bounds)
}

#[test]
fn lock_in_search_opens_session_and_a_second_press_locks() {
    for screen in SCREENS {
        for click in [false, true] {
            let (w, h, s) = screen;
            let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
            press(&mut scene, &[F3, L, O, C, K], screen);
            let (label, b) = node(&scene, States::SELECTED);
            assert_eq!(label, UI.cover_screen());
            if click {
                let at = (b.x + b.width / 2, b.y + b.height / 2);
                scene.shell.mouse(at, true, true, w, h, s);
                scene.shell.mouse(at, false, false, w, h, s);
            } else {
                press(&mut scene, &[Enter], screen);
            }
            assert_eq!(scene.shell.page(), Page::Session, "{screen:?} {click}");
            assert_eq!(node(&scene, States::FOCUSED).0, UI.cover_preview());
            press(&mut scene, &[Escape], screen);
            assert_eq!(scene.shell.page(), Page::Desktop);
            press(&mut scene, &[F3, L, O, C, K, Enter, Enter], screen);
            assert_eq!(scene.shell.page(), Page::Lock);
        }
    }
}

#[test]
fn shut_down_and_restart_are_found_and_never_run_from_search() {
    let screen = SCREENS[1];
    for words in [
        &[S, H, U, T][..],
        &[R, E, S, T, A, R][..],
        &[A, F, S, L, U][..],
        &[S, E, S, S][..],
    ] {
        let mut scene = Scene::new(screen.0, screen.1, screen.2, [1, 2]).unwrap();
        press(&mut scene, &[F3], screen);
        press(&mut scene, words, screen);
        assert_eq!(node(&scene, States::SELECTED).0, UI.session(), "{words:?}");
        assert_eq!(press(&mut scene, &[Enter], screen), Command::None);
        assert_eq!(scene.shell.page(), Page::Session);
        assert_eq!(node(&scene, States::FOCUSED).0, UI.cover_preview());
    }
}

#[test]
fn a_double_click_on_the_result_presses_nothing_in_session() {
    for screen in SCREENS {
        let (w, h, s) = screen;
        for (wait, page) in [(200, Page::Session), (600, Page::Users)] {
            let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
            press(&mut scene, &[F3, L, O, C, K], screen);
            let click = |scene: &mut Scene, b: ui_core::semantics::Rect| {
                let at = (b.x + b.width / 2, b.y + b.height / 2);
                scene.shell.mouse(at, true, true, w, h, s);
                scene.shell.mouse(at, false, false, w, h, s);
            };
            let result = node(&scene, States::SELECTED).1;
            scene.shell.advance_time(10_000);
            click(&mut scene, result);
            assert_eq!(scene.shell.page(), Page::Session);
            scene.shell.advance_time(10_000 + wait);
            // The row that lies under the result at some sizes.
            let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
            let count = scene.sem1_nodes(&mut nodes).unwrap();
            let user = nodes[..count]
                .iter()
                .find(|n| n.label == UI.switch_user())
                .unwrap()
                .bounds;
            click(&mut scene, user);
            assert_eq!(scene.shell.page(), page, "{screen:?} {wait}");
        }
    }
}
