//! Host fixture for the installer portion of the native compositor loop.
use nieuw_os_graphics::Rect;
use nieuw_os_window_session::{
    install::{self, Control, Message, Progress, Stage},
    scene::Damage,
    shell::Shell,
};

include!(concat!(env!("OUT_DIR"), "/frame.rs"));

struct Screen {
    shell: Shell,
    scale: u32,
}

struct Geometry {
    width: u32,
    height: u32,
}

enum Event {
    Report,
    Pending,
    Press,
    Release,
}

#[test]
fn progress_waits_for_the_frame_and_controls_repaint_the_panel() {
    use Event::*;
    for scale in [1, 2] {
        let mut scene = Screen {
            shell: Shell::new(false),
            scale,
        };
        let geometry = Geometry {
            width: 800 * scale,
            height: 500 * scale,
        };
        scene.shell.connect_installer(geometry.width, geometry.height, scale);
        let mut installer_drawn = ((0, 0), Rect::default());
        let mut progress_frame = None;
        let mut damage = Damage::new(geometry.width, geometry.height).unwrap();
        let mut update = |stage, done, total, event| {
            let installer = scene.shell.installer().unwrap();
            installer.hear(Message::Working(Progress { stage, done, total }));
            installer.painted(100, true);
            if matches!(event, Press | Release) {
                let up = matches!(event, Release);
                installer.pointer(Some(Control::Stop), !up, up, 100);
                assert_eq!(installer.stopping(), up);
            }
            if matches!(event, Pending) {
                damage.mark(Rect::new(0, 0, 1, 1));
            }
            include!(concat!(env!("OUT_DIR"), "/update.rs"));
            let tiles: Vec<_> = std::iter::from_fn(|| damage.next_tile()).collect();
            if done == 500 && !tiles.is_empty() && matches!(event, Report) {
                // In this fixture the first text is the single-line amount.
                use install::render::Kind;
                let view = install::render::view(
                    scene.shell.installer().unwrap(),
                    geometry.width,
                    geometry.height,
                    scale,
                )
                .unwrap();
                let mut expected = Damage::new(geometry.width, geometry.height).unwrap();
                let mut amount = false;
                view.items(&mut |item| match item.kind {
                    Kind::Progress { .. } => expected.mark(item.bounds),
                    Kind::Text { .. } if !amount => {
                        expected.mark(item.bounds);
                        amount = true;
                    }
                    _ => {}
                });
                assert!(amount);
                assert!(tiles
                    .iter()
                    .copied()
                    .eq(std::iter::from_fn(|| expected.next_tile())));
            }
            tiles.len()
        };
        let full = update(Stage::Scan, 1, 1000, Report);
        assert_eq!(update(Stage::Scan, 500, 1000, Pending), 1);
        let partial = update(Stage::Scan, 500, 1000, Report);
        assert!(partial > 0 && partial < full);
        assert_eq!(update(Stage::Scan, 500, 1000, Report), 0);
        assert_eq!(update(Stage::Scan, 501, 2000, Report), full);
        assert_eq!(update(Stage::Write, 1, 2000, Report), full);
        assert_eq!(update(Stage::Write, 2, 2000, Press), full);
        assert_eq!(update(Stage::Write, 3, 2000, Release), full);
    }
}
