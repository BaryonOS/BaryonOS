//! Every text of the window is whole and readable, in every language, size and theme.
//! With any other state the previous frame stays.
use nieuw_os_graphics::probe;
use nieuw_os_image_codec::{Cancellation, Limits};
use nieuw_os_image_viewer::{Selection, Viewer};
use nieuw_os_input_core::Event;
use nieuw_os_surface_protocol::{Geometry, Rectangle};
use std::collections::BTreeSet;
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

const PNG: &[u8] = include_bytes!("../../../../services/image-codec/fixtures/alpha.png");
const SELECTION: Selection = Selection {
    object: 1,
    revision: 1,
    byte_budget: 64 * 1024,
    pixel_budget: 256 * 256,
};
const LIMITS: Limits = Limits {
    input_bytes: 64 * 1024,
    width: 256,
    height: 256,
    pixels: 256 * 256,
    work_bytes: 1 << 20,
    metadata_bytes: 4096,
    png_chunks: 1024,
    jpeg_scans: 100,
};

#[test]
fn every_text_is_whole_and_readable() {
    let mut wrong = BTreeSet::new();
    probe::in_every_language(|tag| {
        // The size of its window on every screen.
        for (scale, opened) in [(1, false), (2, false), (1, true), (2, true)] {
            let (width, height) = (320 * scale, 260 * scale);
            let geometry = Geometry {
                width: width.into(),
                height: height.into(),
                assigned: Rectangle {
                    x: 0,
                    y: 0,
                    width,
                    height,
                },
                epoch: 1,
            };
            for (high_contrast, light, percent) in [
                (false, false, 100),
                (false, true, 100),
                (true, false, 100),
                (true, true, 100),
                (false, false, 125),
                (false, true, 150),
                (true, false, 200),
            ] {
                let mut viewer = Viewer::new(geometry, scale.into()).unwrap();
                viewer
                    .input_with_theme(Event::Appearance { high_contrast }, light)
                    .unwrap();
                viewer.set_text_percent(percent).unwrap();
                if opened {
                    let load = viewer.begin(SELECTION).unwrap();
                    let never = Cancellation::default();
                    viewer.decode(load, SELECTION, PNG, LIMITS, &never).unwrap();
                    // With the mark of the focus around the first button.
                    let tab = KeyboardEvent {
                        key: PhysicalKey::Tab,
                        action: KeyAction::Press,
                        modifiers: KeyboardModifiers::default(),
                    };
                    viewer.input(Event::Key(tab)).unwrap();
                }
                for text in probe::unreadable(|| {
                    for index in 0..geometry.tiles() {
                        let back = viewer.window_matte();
                        viewer.render_tile(index, back, &mut [0; 256]).unwrap();
                    }
                }) {
                    wrong.insert(format!(
                        "{tag} @{scale} {percent}% {high_contrast} {light} {opened}: {text}"
                    ));
                }
            }
        }
    });
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}
