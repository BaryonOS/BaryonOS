use nieuw_os_download_portal::{status, Action, App, Error, Failure, Phase, URL_MAX};
use nieuw_os_graphics::text::labels::UI;
use nieuw_os_input_core::{CancelReason, Event};
use nieuw_os_surface_protocol::{Geometry, Rectangle};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, MouseButtons, MouseEvent, PhysicalKey};

// Orbital dark `--color-focus`: the accent role of `theme::ORBITAAL_DARK`.
const ACCENT: u32 = nieuw_os_graphics::theme::rgb(nieuw_os_graphics::tokens::dark::COLOR_FOCUS);

fn geometry(width: u16, height: u16) -> Geometry {
    Geometry {
        width: u32::from(width) + 40,
        height: u32::from(height) + 20,
        assigned: Rectangle {
            x: 40,
            y: 20,
            width,
            height,
        },
        epoch: 7,
    }
}
fn app() -> App {
    App::new(geometry(320, 484), 1).unwrap()
}
fn key(app: &mut App, key: PhysicalKey, shift: bool) -> Action {
    let modifiers = KeyboardModifiers {
        left_shift: shift,
        ..KeyboardModifiers::default()
    };
    app.input(Event::Key(KeyboardEvent {
        key,
        action: KeyAction::Press,
        modifiers,
    }))
    .unwrap()
}
fn type_text(app: &mut App, text: &str) {
    use PhysicalKey::*;
    for byte in text.bytes() {
        let (k, shift) = match byte {
            b'a'..=b'z' => (
                [
                    A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z,
                ][usize::from(byte - b'a')],
                false,
            ),
            b'0'..=b'9' => (
                [
                    Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9,
                ][usize::from(byte - b'0')],
                false,
            ),
            b'.' => (Period, false),
            b'/' => (Slash, false),
            b'?' => (Slash, true),
            b':' => (Semicolon, true),
            b'=' => (Equal, false),
            b'-' => (Minus, false),
            _ => panic!("untyped {byte}"),
        };
        assert_eq!(key(app, k, shift), Action::None);
    }
}
fn clear(app: &mut App) {
    for _ in 0..URL_MAX {
        key(app, PhysicalKey::Backspace, false);
    }
}
fn click(app: &mut App, x: u32, y: u32) -> Action {
    app.input(Event::Mouse {
        input: MouseEvent {
            dx: 0,
            dy: 0,
            buttons: MouseButtons::checked(1).unwrap(),
            changed: MouseButtons::checked(1).unwrap(),
            x_overflow: false,
            y_overflow: false,
        },
        x: 40 + x,
        y: 20 + y,
    })
    .unwrap()
}
/// Every pixel of the current frame, row-major in the assigned rectangle.
fn frame(app: &mut App) -> Vec<u32> {
    frame_sized(app, 320, 484)
}

fn frame_sized(app: &mut App, w: usize, h: usize) -> Vec<u32> {
    let mut out = vec![0u32; w * h];
    let mut index = 0;
    let mut pixels = [0u32; 256];
    while let Ok(tile) = app.render_tile(index, &mut pixels) {
        let r = tile.rectangle();
        for row in 0..usize::from(r.height) {
            for col in 0..usize::from(r.width) {
                let (x, y) = (r.x as usize + col, r.y as usize + row);
                out[y * w + x] = pixels[row * usize::from(r.width) + col];
            }
        }
        app.acknowledge(tile).unwrap();
        index += 1;
    }
    assert!(app.semantics().presented);
    out
}

#[test]
fn starts_labelled_with_an_http_prefix() {
    let app = app();
    let s = app.semantics();
    assert_eq!(s.label, UI.downloads_label());
    assert_eq!(
        (s.url, s.phase, s.action),
        ("http://", Phase::Editing, UI.downloads_fetch())
    );
    assert!(!s.presented && !s.focused);
}

#[test]
fn the_label_band_is_in_every_frame() {
    let mut app = app();
    let mut frames = vec![frame(&mut app)];
    type_text(&mut app, "example.org/file.zip");
    frames.push(frame(&mut app));
    assert_eq!(key(&mut app, PhysicalKey::Enter, false), Action::Fetch);
    frames.push(frame(&mut app));
    app.fetched(12_345).unwrap();
    frames.push(frame(&mut app));
    assert_eq!(key(&mut app, PhysicalKey::Enter, false), Action::Save);
    app.saved().unwrap();
    frames.push(frame(&mut app));
    for f in &frames {
        // The band's accent edge at the left, under the header.
        assert!((60..108).all(|y| f[y * 320 + 1] == ACCENT));
    }
    for pair in frames.windows(2) {
        assert_ne!(pair[0], pair[1]);
    }
}

#[test]
fn typing_builds_an_ascii_address_and_backspace_trims_it() {
    let mut app = app();
    type_text(&mut app, "host.test:8080/a?b=1");
    assert_eq!(app.url(), "http://host.test:8080/a?b=1");
    key(&mut app, PhysicalKey::Backspace, false);
    assert_eq!(app.url(), "http://host.test:8080/a?b=");
    // Upper case with shift; keys without a URL character change nothing.
    key(&mut app, PhysicalKey::X, true);
    let generation = app.generation();
    key(&mut app, PhysicalKey::F5, false);
    key(&mut app, PhysicalKey::Tab, false);
    assert_eq!(
        (app.url().ends_with('X'), app.generation()),
        (true, generation)
    );
}

#[test]
fn chords_and_releases_do_not_type() {
    let mut app = app();
    for (action, modifiers) in [
        (KeyAction::Release, KeyboardModifiers::default()),
        (
            KeyAction::Press,
            KeyboardModifiers {
                left_control: true,
                ..KeyboardModifiers::default()
            },
        ),
        (
            KeyAction::Press,
            KeyboardModifiers {
                left_alt: true,
                ..KeyboardModifiers::default()
            },
        ),
    ] {
        app.input(Event::Key(KeyboardEvent {
            key: PhysicalKey::A,
            action,
            modifiers,
        }))
        .unwrap();
    }
    assert_eq!(app.url(), "http://");
}

#[test]
fn the_address_is_bounded() {
    let mut app = app();
    for _ in 0..URL_MAX + 10 {
        key(&mut app, PhysicalKey::A, false);
    }
    assert_eq!(app.url().len(), URL_MAX);
}

#[test]
fn long_address_tail_and_caret_refresh_after_erasing_at_both_scales() {
    for scale in [1, 2] {
        let (width, height) = (320 * scale, 484 * scale);
        let mut app = App::new(geometry(width, height), u32::from(scale)).unwrap();
        let initial = frame_sized(&mut app, usize::from(width), usize::from(height));
        for _ in 0..URL_MAX {
            key(&mut app, PhysicalKey::W, false);
        }
        let long = frame_sized(&mut app, usize::from(width), usize::from(height));
        assert_ne!(initial, long);
        clear(&mut app);
        assert_eq!(app.url(), "");
        type_text(&mut app, "http://");
        // A stale clipped tail or caret must not survive the shorter address.
        assert_eq!(
            initial,
            frame_sized(&mut app, usize::from(width), usize::from(height))
        );
    }
}

#[test]
fn https_and_invalid_addresses_are_refused_visibly() {
    let mut app = app();
    assert_eq!(key(&mut app, PhysicalKey::Enter, false), Action::None);
    assert_eq!(app.phase(), Phase::Failed(Failure::Url));
    clear(&mut app);
    type_text(&mut app, "https://example.org/");
    assert_eq!(key(&mut app, PhysicalKey::Enter, false), Action::None);
    assert_eq!(app.phase(), Phase::Failed(Failure::Https));
    // The words themselves: they are a promise about security.
    assert_eq!(
        app.semantics().status,
        if cfg!(feature = "locale-nl") {
            "HTTPS is niet beschikbaar. Het portaal schakelt nooit over op HTTP."
        } else {
            "HTTPS is unavailable. The portal never switches to HTTP."
        }
    );
    // Typing again starts a new address from the failed one.
    key(&mut app, PhysicalKey::A, false);
    assert_eq!(app.phase(), Phase::Editing);
}

#[test]
fn fetch_then_explicit_save() {
    let mut app = app();
    type_text(&mut app, "example.org/f");
    assert_eq!(key(&mut app, PhysicalKey::Enter, false), Action::Fetch);
    assert_eq!(app.phase(), Phase::Fetching);
    assert_eq!(app.semantics().action, UI.editor_cancel());
    assert_eq!(app.semantics().status, UI.downloads_fetching());
    // The address is fixed while fetching.
    key(&mut app, PhysicalKey::B, false);
    assert_eq!(app.url(), "http://example.org/f");
    assert_eq!(app.saved(), Err(Error::Unexpected));
    app.fetched(42).unwrap();
    assert_eq!(app.phase(), Phase::Fetched { bytes: 42 });
    assert_eq!(app.semantics().action, UI.downloads_save());
    assert_eq!(app.semantics().status, UI.downloads_fetched());
    key(&mut app, PhysicalKey::B, false);
    assert_eq!(app.url(), "http://example.org/f");
    assert_eq!(key(&mut app, PhysicalKey::Enter, false), Action::Save);
    assert_eq!(app.phase(), Phase::Saving { bytes: 42 });
    assert_eq!(app.fetched(1), Err(Error::Unexpected));
    app.saved().unwrap();
    assert_eq!(app.phase(), Phase::Saved { bytes: 42 });
    assert_eq!(app.semantics().status, UI.downloads_saved());
    assert_eq!(app.failed(Failure::Network), Err(Error::Unexpected));
}

#[test]
fn byte_counts_and_redirect_codes_remain_visible_at_minimum_size() {
    for scale in [1, 2] {
        let (width, height) = (320 * scale, 360 * scale);
        let render = |outcome| {
            let mut app = App::new(geometry(width, height), u32::from(scale)).unwrap();
            type_text(&mut app, "a.b");
            assert_eq!(key(&mut app, PhysicalKey::Enter, false), Action::Fetch);
            match outcome {
                Ok(bytes) => app.fetched(bytes).unwrap(),
                Err(code) => app.failed(Failure::Redirect(code)).unwrap(),
            }
            frame_sized(&mut app, usize::from(width), usize::from(height))
        };
        let two = render(Ok(2));
        assert!(render(Ok(1)) != two);
        assert!(render(Ok(3)) != two);
        assert!(render(Err(301)) != render(Err(302)));
    }
}

#[test]
fn a_failed_save_is_never_shown_as_saved() {
    let mut app = app();
    type_text(&mut app, "example.org/f");
    key(&mut app, PhysicalKey::Enter, false);
    app.fetched(9).unwrap();
    key(&mut app, PhysicalKey::Enter, false);
    app.failed(Failure::SaveUnavailable).unwrap();
    assert_eq!(app.phase(), Phase::Failed(Failure::SaveUnavailable));
    assert_eq!(app.saved(), Err(Error::Unexpected));
}

#[test]
fn escape_cancels_and_then_returns_to_editing() {
    let mut app = app();
    type_text(&mut app, "example.org/f");
    key(&mut app, PhysicalKey::Enter, false);
    assert_eq!(key(&mut app, PhysicalKey::Escape, false), Action::Discard);
    assert_eq!(app.phase(), Phase::Failed(Failure::Cancelled));
    assert_eq!(app.semantics().status, UI.downloads_cancelled());
    assert_eq!(app.fetched(1), Err(Error::Unexpected));
    assert_eq!(key(&mut app, PhysicalKey::Escape, false), Action::None);
    assert_eq!(app.phase(), Phase::Editing);
    // A held body is dropped by Escape as well.
    key(&mut app, PhysicalKey::Enter, false);
    app.fetched(3).unwrap();
    assert_eq!(key(&mut app, PhysicalKey::Escape, false), Action::Discard);
}

#[test]
fn fetch_errors_map_to_visible_failures() {
    use net_fetch::{Error as E, SinkError as S, TransportError as T};
    for (error, failure) in [
        (E::Unsupported, Failure::Https),
        (E::Transport(T::Denied), Failure::Denied),
        (E::Denied, Failure::Denied),
        (E::Transport(T::NotFound), Failure::NotFound),
        (E::Sink(S::Full), Failure::TooLarge),
        (E::Sink(S::Quota), Failure::Quota),
        (E::Redirect(301), Failure::Redirect(301)),
        (E::Status(404), Failure::Status(404)),
        (E::Transport(T::Closed), Failure::Network),
    ] {
        assert_eq!(Failure::from(error), failure);
        assert!(!status(Phase::Failed(failure)).is_empty());
    }
}

#[test]
fn the_button_activates_and_clicks_elsewhere_do_not() {
    let mut app = app();
    type_text(&mut app, "example.org/f");
    assert_eq!(click(&mut app, 100, 30), Action::None);
    assert_eq!(app.phase(), Phase::Editing);
    // Button row: FIELD (152) + 36 + 12 = 200 .. 236.
    assert_eq!(click(&mut app, 100, 210), Action::Fetch);
}

#[test]
fn cancel_events_only_drop_focus() {
    let mut app = app();
    key(&mut app, PhysicalKey::A, false);
    let generation = app.generation();
    app.input(Event::Cancel(CancelReason::Resync)).unwrap();
    assert!(!app.semantics().focused);
    assert_eq!(app.generation(), generation);
}

#[test]
fn tiles_are_acknowledged_in_order_for_the_current_frame_only() {
    let mut app = app();
    let mut pixels = [0u32; 256];
    let first = app.render_tile(0, &mut pixels).unwrap();
    let second = app.render_tile(1, &mut pixels).unwrap();
    assert_eq!(app.acknowledge(second), Err(Error::ObsoleteFrame));
    app.acknowledge(first).unwrap();
    key(&mut app, PhysicalKey::A, false);
    assert_eq!(app.acknowledge(second), Err(Error::ObsoleteFrame));
    assert_eq!(app.render_tile(0, &mut [0u32; 8]), Err(Error::Capacity));
}

#[test]
fn small_or_invalid_configurations_are_refused() {
    assert!(App::new(geometry(319, 484), 1).is_err());
    assert!(App::new(geometry(320, 200), 1).is_err());
    assert!(App::new(geometry(640, 968), 3).is_err());
    assert!(App::new(geometry(640, 968), 2).is_ok());
}

#[test]
fn holding_enter_does_not_authorise_a_second_action() {
    for enter in [PhysicalKey::Enter, PhysicalKey::KeypadEnter] {
        let mut app = app();
        type_text(&mut app, "example.org/f");
        let repeat = |app: &mut App| {
            let frame = app.generation();
            let event = Event::Key(KeyboardEvent {
                key: enter,
                action: KeyAction::Repeat,
                modifiers: KeyboardModifiers::default(),
            });
            assert_eq!(app.input(event).unwrap(), Action::None);
            assert_eq!(app.generation(), frame);
        };
        repeat(&mut app);
        assert_eq!(key(&mut app, enter, false), Action::Fetch);
        repeat(&mut app);
        app.fetched(42).unwrap();
        repeat(&mut app);
        assert_eq!(key(&mut app, enter, false), Action::Save);
        repeat(&mut app);
        app.saved().unwrap();
        repeat(&mut app);
        assert_eq!(app.phase(), Phase::Saved { bytes: 42 });
    }
}

#[test]
fn submitted_save_waits_for_the_actual_result() {
    for success in [true, false] {
        let mut app = app();
        type_text(&mut app, "example.org/f");
        assert_eq!(key(&mut app, PhysicalKey::Enter, false), Action::Fetch);
        app.fetched(42).unwrap();
        assert_eq!(click(&mut app, 100, 210), Action::Save);
        let frame = app.generation();
        for input in [
            PhysicalKey::Escape,
            PhysicalKey::Enter,
            PhysicalKey::KeypadEnter,
        ] {
            assert_eq!(key(&mut app, input, false), Action::None);
        }
        assert_eq!(click(&mut app, 100, 210), Action::None);
        assert_eq!(app.generation(), frame);
        assert_eq!(app.phase(), Phase::Saving { bytes: 42 });
        assert!(app.semantics().action.is_empty());
        if success {
            app.saved().unwrap();
            assert_eq!(app.phase(), Phase::Saved { bytes: 42 });
        } else {
            app.failed(Failure::SaveUnavailable).unwrap();
            assert_eq!(app.phase(), Phase::Failed(Failure::SaveUnavailable));
        }
    }
}

#[test]
fn system_contrast_switches_to_the_high_contrast_palette_and_back() {
    use nieuw_os_graphics::theme::ORBITAAL_CONTRAST as p;
    // WCAG 2.x contrast ratio of two opaque 0xRRGGBB colours.
    fn ratio(a: u32, b: u32) -> f64 {
        let luminance = |c: u32| {
            let lin = |v: u32| {
                let s = f64::from(v & 255) / 255.0;
                if s <= 0.040_45 {
                    s / 12.92
                } else {
                    ((s + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * lin(c >> 16) + 0.7152 * lin(c >> 8) + 0.0722 * lin(c)
        };
        let (x, y) = (luminance(a), luminance(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }
    assert!(ratio(p.text, p.accent_soft) >= 7.0);
    let mut app = app();
    let default = frame(&mut app);
    let generation = app.generation();
    assert_eq!(
        app.input(Event::Appearance {
            high_contrast: true
        })
        .unwrap(),
        Action::None
    );
    assert!(app.generation() > generation);
    let contrast = frame(&mut app);
    assert_eq!(contrast[0], p.surface);
    // The band text is Orbital contrast text on the Orbital contrast selection.
    let band: Vec<_> = (0..484)
        .filter(|y| contrast[y * 320 + 300] == p.accent_soft)
        .collect();
    assert!(!band.is_empty());
    let ink = band
        .iter()
        .flat_map(|y| contrast[y * 320 + 4..y * 320 + 300].iter());
    assert!(ink.clone().any(|pixel| *pixel == p.text));
    // A repeated value starts no frame; the default value restores the default frame.
    let generation = app.generation();
    app.input(Event::Appearance {
        high_contrast: true,
    })
    .unwrap();
    assert_eq!(app.generation(), generation);
    app.input(Event::Appearance {
        high_contrast: false,
    })
    .unwrap();
    assert_eq!(frame(&mut app), default);
}

#[test]
fn light_is_a_separate_appearance_and_contrast_takes_priority() {
    use nieuw_os_graphics::theme::{ORBITAAL_CONTRAST, ORBITAAL_LIGHT};
    let mut app = app();
    let dark = frame(&mut app);
    let normal = Event::Appearance {
        high_contrast: false,
    };
    app.input_with_theme(normal, true).unwrap();
    let light = frame(&mut app);
    assert_eq!(light[0], ORBITAAL_LIGHT.surface);
    assert!(light.contains(&ORBITAAL_LIGHT.text));
    let generation = app.generation();
    app.input_with_theme(normal, true).unwrap();
    assert_eq!(app.generation(), generation);
    app.input_with_theme(
        Event::Appearance {
            high_contrast: true,
        },
        true,
    )
    .unwrap();
    assert_eq!(frame(&mut app)[0], ORBITAAL_CONTRAST.surface);
    app.input(normal).unwrap();
    assert_eq!(frame(&mut app), dark);
}
