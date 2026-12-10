//! Host frames for tools/run_download_portal.py: the same library rendered at
//! the native calculator-slot body (320x484, scale 1). Writes binary PPMs only
//! when OS_PORTAL_FRAME_DIRECTORY is set; otherwise it only checks sizes.
//! This proves the native shell shows the library's frame, not that the
//! library's drawing is independently correct.

use nieuw_os_download_portal::{Action, App, Failure, Phase};
use nieuw_os_input_core::Event;
use nieuw_os_surface_protocol::{Geometry, Rectangle};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

const WIDTH: u16 = 320;
const HEIGHT: u16 = 484;

fn frame(app: &App) -> Vec<u8> {
    let (w, h) = (usize::from(WIDTH), usize::from(HEIGHT));
    let mut rgb = vec![0u8; w * h * 3];
    let (mut index, mut pixels) = (0, [0u32; 256]);
    while let Ok(tile) = app.render_tile(index, &mut pixels) {
        let r = tile.rectangle();
        for row in 0..usize::from(r.height) {
            for col in 0..usize::from(r.width) {
                let pixel = pixels[row * usize::from(r.width) + col];
                let at = ((r.y as usize + row) * w + r.x as usize + col) * 3;
                rgb[at..at + 3].copy_from_slice(&pixel.to_be_bytes()[1..]);
            }
        }
        index += 1;
    }
    assert!(index > 0, "no tiles rendered");
    let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
    ppm.extend_from_slice(&rgb);
    ppm
}

#[test]
fn native_slot_frames() {
    let geometry = Geometry {
        width: u32::from(WIDTH),
        height: u32::from(HEIGHT),
        assigned: Rectangle {
            x: 0,
            y: 0,
            width: WIDTH,
            height: HEIGHT,
        },
        epoch: 1,
    };
    let mut app = App::new(geometry, 1).unwrap();
    let open = frame(&app);
    // The native runner types "a.b" and Enter; the slot has no NET1 session,
    // so the shell answers the fetch request with Denied, as here.
    for key in [
        PhysicalKey::A,
        PhysicalKey::Period,
        PhysicalKey::B,
        PhysicalKey::Enter,
    ] {
        let action = app
            .input(Event::Key(KeyboardEvent {
                key,
                action: KeyAction::Press,
                modifiers: KeyboardModifiers::default(),
            }))
            .unwrap();
        if key == PhysicalKey::Enter {
            assert_eq!(action, Action::Fetch);
        }
    }
    app.failed(Failure::Denied).unwrap();
    assert_eq!(app.phase(), Phase::Failed(Failure::Denied));
    let denied = frame(&app);
    assert_ne!(open, denied);
    if let Some(directory) = std::env::var_os("OS_PORTAL_FRAME_DIRECTORY") {
        let directory = std::path::PathBuf::from(directory);
        std::fs::write(directory.join("open.ppm"), open).unwrap();
        std::fs::write(directory.join("denied.ppm"), denied).unwrap();
    }
}
