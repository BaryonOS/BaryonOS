//! Host frames for tools/run_download_portal.py: the same library rendered at
//! the native calculator-slot body (320x484, scale 1). Writes binary PPMs only
//! when OS_PORTAL_FRAME_DIRECTORY is set. The test also freezes the typed
//! address and refusal text regions separately from the native comparison.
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

fn region_fingerprint(ppm: &[u8], x: usize, y: usize, w: usize, h: usize) -> u64 {
    let pixels = &ppm[ppm.len() - usize::from(WIDTH) * usize::from(HEIGHT) * 3..];
    let mut hash = 0xcbf29ce484222325u64;
    for row in y..y + h {
        for byte in
            &pixels[(row * usize::from(WIDTH) + x) * 3..(row * usize::from(WIDTH) + x + w) * 3]
        {
            hash = (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3);
        }
    }
    hash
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
    assert_eq!(app.url(), "http://a.b");
    assert_eq!(
        app.semantics().status,
        if cfg!(feature = "locale-nl") {
            "Deze app heeft geen netwerkrecht voor dit adres."
        } else {
            "This app has no network permission for this address."
        }
    );
    let denied = frame(&app);
    assert_ne!(open, denied);
    // Frozen from the source-bound 011082f0 frame, not regenerated from the
    // current renderer; re-frozen once for the Orbital v2 dark palette (slice 1,
    // one token source), checked against the native download-portal smoke. Blank output, a lost typed suffix or a different
    // refusal must fail even when the native and host renderers agree.
    // This is a pixel regression, not human/independent design acceptance.
    assert_eq!(
        region_fingerprint(&denied, 24, 152, 272, 36),
        0x888d_e991_b070_9edc
    );
    // Keep the original Dutch refusal and freeze the reviewed English crop separately.
    let refusal = if cfg!(feature = "locale-nl") {
        0x6f27_9c5c_89e6_c7e8
    } else {
        0x7bd4_793b_784b_132e
    };
    assert_eq!(region_fingerprint(&denied, 24, 256, 272, 72), refusal);
    if let Some(directory) = std::env::var_os("OS_PORTAL_FRAME_DIRECTORY") {
        let directory = std::path::PathBuf::from(directory);
        std::fs::write(directory.join("open.ppm"), open).unwrap();
        std::fs::write(directory.join("denied.ppm"), denied).unwrap();
    }
}
