//! Every text of the window is whole and readable, in every language and every phase, on
//! the slot of the native test and at double scale.
use nieuw_os_download_portal::{App, Failure};
use nieuw_os_graphics::probe;
use nieuw_os_input_core::Event;
use nieuw_os_surface_protocol::{Geometry, Rectangle};
use std::collections::BTreeSet;
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

const FAILURES: [Failure; 15] = [
    Failure::Url,
    Failure::Https,
    Failure::NotFound,
    Failure::Denied,
    Failure::Timeout,
    Failure::Malformed,
    Failure::TooLarge,
    Failure::Quota,
    Failure::Truncated,
    Failure::Redirect(301),
    Failure::Status(404),
    Failure::Network,
    Failure::Cancelled,
    Failure::SaveUnavailable,
    Failure::SaveFailed,
];

fn press(app: &mut App, key: PhysicalKey) {
    for action in [KeyAction::Press, KeyAction::Release] {
        app.input(Event::Key(KeyboardEvent {
            key,
            action,
            modifiers: KeyboardModifiers::default(),
        }))
        .unwrap();
    }
}

#[test]
fn every_text_is_whole_and_readable() {
    let mut wrong = BTreeSet::new();
    probe::in_every_language(|tag| {
        for scale in [1, 2] {
            let (width, height) = (320 * scale, 484 * scale);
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
            let mut check = |app: &App| {
                let drawn = probe::record(|| {
                    for index in 0..geometry.tiles() {
                        app.render_tile(index, &mut [0; 256]).unwrap();
                    }
                });
                for text in probe::faults(&drawn) {
                    wrong.insert(format!("{tag} @{scale}: {text}"));
                }
            };
            let fetching = || {
                let mut app = App::new(geometry, scale.into()).unwrap();
                press(&mut app, PhysicalKey::A);
                press(&mut app, PhysicalKey::Enter);
                app
            };
            check(&App::new(geometry, scale.into()).unwrap());
            for failure in FAILURES {
                let mut app = fetching();
                app.failed(failure).unwrap();
                check(&app);
            }
            let mut app = fetching();
            check(&app);
            app.fetched(999_999_999_999).unwrap();
            check(&app);
            press(&mut app, PhysicalKey::Enter);
            check(&app);
            app.saved().unwrap();
            check(&app);
        }
    });
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}
