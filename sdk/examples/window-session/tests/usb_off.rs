//! Language selection is process-wide. Keep this check in its own test binary.
use nieuw_os_graphics::{probe, text::labels::UI, Rect};
use nieuw_os_window_session::{
    no_input::{NOTHING_CONNECTED, USB_OFF},
    scene::{sem1, Damage, Scene},
    shell::Page,
};
use ui_core::semantics::{Node, Role};

fn open_devices(scene: &mut Scene, (w, h, s): (u32, u32, u32)) {
    let controls = scene.shell.controls(w, h, s);
    let found = controls.iter().flatten().find(|c| c.label == UI.devices());
    let b = found.unwrap().bounds;
    let p = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
    scene.shell.mouse(p, true, true, w, h, s);
    scene.shell.mouse(p, false, false, w, h, s);
}

/// #1854: a computer with a keyboard that works, and USB that is off.
#[test]
fn settings_says_why_usb_is_off_in_every_language_at_every_size() {
    probe::in_every_language(|tag| {
        for (w, h, s) in [
            (800, 500, 1),
            (1280, 720, 1),
            (1920, 1080, 1),
            (1600, 1000, 2),
        ] {
            let (mut scene, mut damage) = (
                Scene::with_apps(w, h, s, &[1, 2]).unwrap(),
                Damage::new(w, h).unwrap(),
            );
            let mut pixels = vec![0; (w * h) as usize];
            let backing = vec![0; 8_000_000];
            // The bar gives the message whole, or it would show nothing at all.
            scene.follow_input(USB_OFF, 0, &mut damage);
            let bar = probe::record(|| {
                scene
                    .render(Rect::new(0, 0, w, h), &mut pixels, &backing)
                    .unwrap()
            });
            let whole = bar
                .iter()
                .any(|d| d.text == UI.usb_off_compact() && d.lost == 0);
            assert!(whole, "{tag} {w}x{h}");
            let mut before = None;
            for reason in 0..NOTHING_CONNECTED {
                let word = USB_OFF | u64::from(reason);
                assert_eq!(scene.follow_input(word, 5000, &mut damage), None);
                assert_eq!(scene.follow_input(word, 9000, &mut damage), None);
                assert_eq!(scene.no_input(), None);
                scene.shell.open(Page::Settings);
                open_devices(&mut scene, (w, h, s));
                let drawn = probe::record(|| {
                    scene
                        .render(Rect::new(0, 0, w, h), &mut pixels, &backing)
                        .unwrap()
                });
                assert!(drawn.iter().all(|d| d.lost == 0), "{tag} {w}x{h} U{reason}");
                let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
                let count = scene.sem1_nodes(&mut nodes).unwrap();
                let panel = nodes.iter().find(|n| n.id == sem1::PANEL).unwrap();
                let said: Vec<_> = panel
                    .description
                    .into_iter()
                    .chain(
                        nodes[..count]
                            .iter()
                            .filter(|n| n.parent == sem1::PANEL && n.role == Role::Text)
                            .map(|n| n.label),
                    )
                    .collect();
                assert!(said.contains(&&*format!("U{reason}")), "{tag} {said:?}");
                // The picture has each word that a screen reader gets.
                let picture: String = drawn.iter().map(|d| format!("{} ", d.text)).collect();
                for text in &said {
                    let words: Vec<_> = text.split(' ').collect();
                    assert!(
                        picture.contains(&words.join(" "))
                            || words.iter().all(|w| picture.contains(w)),
                        "{tag} {text}"
                    );
                }
                assert_ne!(before.replace(said.join("\n")), Some(said.join("\n")));
                scene.shell.open(Page::Desktop);
            }
        }
    });
}
