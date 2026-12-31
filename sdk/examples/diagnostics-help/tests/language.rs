//! Changing the language while the app runs. The language belongs to the whole
//! process, so this file holds one test.
use nieuw_os_diagnostics_help::App;
use nieuw_os_graphics::text::labels::{next_language, set_language, UI};
use nieuw_os_surface_protocol::{Geometry, Rectangle};

fn present(app: &mut App, tiles: u64) -> Vec<u32> {
    let mut image = Vec::new();
    for index in 0..tiles {
        let mut pixels = [0; 256];
        let tile = app.render_tile(index, &mut pixels).unwrap();
        let r = tile.rectangle();
        image.extend_from_slice(&pixels[..usize::from(r.width) * usize::from(r.height)]);
        app.acknowledge(tile).unwrap();
    }
    assert!(app.semantics().presented);
    image
}

#[test]
fn another_language_draws_the_whole_window_again() {
    let (width, height) = (640, 400);
    let geometry = Geometry {
        width: u32::from(width),
        height: u32::from(height),
        assigned: Rectangle {
            x: 0,
            y: 0,
            width,
            height,
        },
        epoch: 7,
    };
    let own = UI.language_tag();
    let mut app = App::new(geometry, 1).unwrap();
    let first = present(&mut app, geometry.tiles());
    assert!(!set_language(Some(own)));
    assert!(set_language(Some(next_language())));
    app.language_changed().unwrap();
    assert!(!app.semantics().presented);
    // The same as a window that starts in this language.
    let changed = present(&mut app, geometry.tiles());
    assert!(changed != first);
    let mut fresh = App::new(geometry, 1).unwrap();
    assert!(changed == present(&mut fresh, geometry.tiles()));
    // Without a choice the app has the language of the image again.
    assert!(set_language(None));
    app.language_changed().unwrap();
    assert!(present(&mut app, geometry.tiles()) == first);
}
