//! Host frames for tools/run_diagnostics_help.py: the same library rendered at
//! the native calculator-slot body (320x484, scale 1) inside the 1280x720
//! surface and slot rectangle the kernel ABI assigns. Writes binary PPMs only
//! when OS_DIAGNOSTICS_FRAME_DIRECTORY is set; both modes verify dimensions,
//! complete non-overlapping tile coverage and distinct app states.
//! This proves the native shell shows the library's frame, not that the
//! library's drawing is independently correct.

use nieuw_os_diagnostics_help::{App, Tab};
use nieuw_os_input_core::Event;
use nieuw_os_surface_protocol::{Geometry, Rectangle};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

const WIDTH: u16 = 320;
const HEIGHT: u16 = 484;

fn frame(app: &App) -> Vec<u8> {
    let (w, h) = (usize::from(WIDTH), usize::from(HEIGHT));
    let mut rgb = vec![0u8; w * h * 3];
    let mut covered = vec![false; w * h];
    let (mut index, mut pixels) = (0, [0u32; 256]);
    while let Ok(tile) = app.render_tile(index, &mut pixels) {
        let r = tile.rectangle();
        for row in 0..usize::from(r.height) {
            for col in 0..usize::from(r.width) {
                let pixel = pixels[row * usize::from(r.width) + col];
                let at = ((r.y as usize + row) * w + r.x as usize + col) * 3;
                assert!(r.x as usize + col < w && r.y as usize + row < h);
                assert!(!covered[at / 3], "overlapping surface tiles");
                covered[at / 3] = true;
                rgb[at..at + 3].copy_from_slice(&pixel.to_be_bytes()[1..]);
            }
        }
        index += 1;
    }
    assert_eq!(index, (w.div_ceil(32) * h.div_ceil(8)) as u64);
    assert!(covered.iter().all(|pixel| *pixel), "incomplete native body");
    let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
    ppm.extend_from_slice(&rgb);
    ppm
}

#[test]
fn native_slot_frames() {
    // The exact surface and slot rectangle the kernel ABI assigns the app
    // natively, so host frames match the QEMU body crop pixel for pixel.
    let geometry = Geometry {
        width: 1280,
        height: 720,
        assigned: Rectangle {
            x: 932,
            y: 140,
            width: WIDTH,
            height: HEIGHT,
        },
        epoch: 1,
    };
    let mut app = App::new_with_abi(geometry, 1, Some((1, 11))).unwrap();
    let help = frame(&app);
    let press = |app: &mut App, key| {
        app.input(Event::Key(KeyboardEvent {
            key,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers::default(),
        }))
        .unwrap();
    };
    press(&mut app, PhysicalKey::Down);
    let selected = frame(&app);
    let topic = app.semantics().topic;
    press(&mut app, PhysicalKey::Enter);
    assert!(app.semantics().open);
    let reading = frame(&app);
    press(&mut app, PhysicalKey::Escape);
    assert!(!app.semantics().open);
    assert_eq!(app.semantics().topic, topic);
    assert!(frame(&app) == selected);
    assert!(help != selected && selected != reading);
    press(&mut app, PhysicalKey::Tab);
    assert_eq!(app.semantics().tab, Tab::Diagnostics);
    let diagnostics = frame(&app);
    press(&mut app, PhysicalKey::Tab);
    assert_eq!(app.semantics().tab, Tab::System);
    let system = frame(&app);
    let header = format!("P6\n{WIDTH} {HEIGHT}\n255\n");
    for image in [&help, &selected, &reading, &diagnostics, &system] {
        assert!(image.starts_with(header.as_bytes()));
        assert_eq!(
            image.len(),
            header.len() + usize::from(WIDTH) * usize::from(HEIGHT) * 3
        );
    }
    assert_ne!(help, diagnostics);
    assert_ne!(diagnostics, system);
    assert_ne!(help, system);
    if let Some(directory) = std::env::var_os("OS_DIAGNOSTICS_FRAME_DIRECTORY") {
        let directory = std::path::PathBuf::from(directory);
        std::fs::write(directory.join("help.ppm"), help).unwrap();
        std::fs::write(directory.join("selected.ppm"), selected).unwrap();
        std::fs::write(directory.join("reading.ppm"), reading).unwrap();
        std::fs::write(directory.join("diagnostics.ppm"), diagnostics).unwrap();
        std::fs::write(directory.join("system.ppm"), system).unwrap();
    }
}
