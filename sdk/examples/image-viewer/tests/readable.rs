//! Every text of the window is whole and readable, in every language, size and theme.
//! A picture has no text, and with any other state the previous frame stays.
use nieuw_os_graphics::{probe, theme};
use nieuw_os_image_viewer::Viewer;
use nieuw_os_input_core::Event;
use nieuw_os_surface_protocol::{Geometry, Rectangle};
use std::collections::BTreeSet;

#[test]
fn every_text_is_whole_and_readable() {
    let mut wrong = BTreeSet::new();
    probe::in_every_language(|tag| {
        // The size of its window on every screen.
        for scale in [1, 2] {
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
            for high_contrast in [false, true] {
                let mut viewer = Viewer::new(geometry, scale.into()).unwrap();
                viewer.input(Event::Appearance { high_contrast }).unwrap();
                for text in probe::unreadable(|| {
                    for index in 0..geometry.tiles() {
                        let back = theme::ORBITAAL_DARK.background;
                        viewer.render_tile(index, back, &mut [0; 256]).unwrap();
                    }
                }) {
                    wrong.insert(format!("{tag} @{scale} {high_contrast}: {text}"));
                }
            }
        }
    });
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}
