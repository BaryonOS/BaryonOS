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

#[test]
fn desktop_actions_require_release_on_the_same_button() {
    for id in [sem1::DESKTOP_SEARCH, sem1::DESKTOP_FILES] {
        let mut scene = desktop();
        let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
        let n = scene.sem1_nodes(&mut nodes).unwrap();
        let button = |id| {
            let node = nodes[..n].iter().find(|node| node.id == id).unwrap();
            assert_eq!(node.role, Role::Button);
            assert!(node.states.contains(States::ENABLED));
            node.bounds
        };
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
