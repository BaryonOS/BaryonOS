use nieuw_os_diagnostics_help::{
    help::TOPICS, App, Entry, Error, Severity, Source, Subsystem, Tab, MAX_ENTRIES, PRODUCT,
};
use nieuw_os_input_core::{CancelReason, Event};
use nieuw_os_surface_protocol::{Geometry, Rectangle};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, MouseButtons, MouseEvent, PhysicalKey};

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
    App::new(geometry(640, 400), 1).unwrap()
}
fn press(app: &mut App, key: PhysicalKey) {
    app.input(Event::Key(KeyboardEvent {
        key,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers::default(),
    }))
    .unwrap();
}
/// Left-button press at a logical position inside the assigned rectangle.
fn click(app: &mut App, x: u32, y: u32) {
    app.input(mouse(40 + x, 20 + y, false)).unwrap();
}
fn mouse(x: u32, y: u32, overflow: bool) -> Event {
    Event::Mouse {
        input: MouseEvent {
            dx: 0,
            dy: 0,
            buttons: MouseButtons::checked(1).unwrap(),
            changed: MouseButtons::checked(1).unwrap(),
            x_overflow: overflow,
            y_overflow: false,
        },
        x,
        y,
    }
}
fn entry(sequence: u64, severity: Severity) -> Entry {
    Entry {
        sequence,
        severity,
        subsystem: Subsystem::Storage,
        redacted: true,
    }
}
fn export(app: &App) -> String {
    let mut out = [0u8; 4096];
    let length = app.export(&mut out).unwrap();
    String::from_utf8(out[..length].to_vec()).unwrap()
}
fn present(app: &mut App) -> Vec<u32> {
    let geometry = geometry(640, 400);
    let mut frame = vec![0u32; 640 * 400];
    for index in 0..geometry.tiles() {
        let mut pixels = [0u32; 256];
        let tile = app.render_tile(index, &mut pixels).unwrap();
        let r = tile.rectangle();
        for row in 0..usize::from(r.height) {
            for col in 0..usize::from(r.width) {
                frame[(r.y as usize + row) * 640 + r.x as usize + col] =
                    pixels[row * usize::from(r.width) + col];
            }
        }
        app.acknowledge(tile).unwrap();
    }
    assert!(app.semantics().presented);
    frame
}

#[test]
fn help_is_built_in_dutch_text_with_the_exact_product_name() {
    assert!(TOPICS.len() >= 5);
    for (at, topic) in TOPICS.iter().enumerate() {
        assert!(!topic.title.is_empty() && !topic.lines.is_empty());
        assert!(TOPICS[at + 1..]
            .iter()
            .all(|other| other.title != topic.title));
        for text in core::iter::once(&topic.title).chain(topic.lines) {
            // Pre-wrapped for the body font; only glyphs the atlas covers.
            assert!(text.chars().count() <= 60, "{text}");
            assert!(
                text.chars().all(|ch| ch == ' ' || ch.is_ascii_graphic()),
                "{text}"
            );
            // Retired user-visible names must not come back (owner decisions).
            assert!(
                !text.contains("Materiaal") && !text.contains("Nieuw OS"),
                "{text}"
            );
        }
    }
    assert_eq!(PRODUCT, "Baryon OS");
    assert_eq!(TOPICS[0].title, "Welkom bij Baryon OS");
}

#[test]
fn without_a_granted_source_no_status_is_invented() {
    let mut app = app();
    press(&mut app, PhysicalKey::Tab);
    let semantics = app.semantics();
    assert_eq!(semantics.tab, Tab::Diagnostics);
    assert_eq!(semantics.source, Source::NotGranted);
    assert_eq!(semantics.status, "Geen diagnosebron toegekend");
    assert_eq!(app.entries().count(), 0);
    assert_eq!(
        export(&app),
        "Baryon OS diagnose (afgeschermd)\nbron: niet toegekend\n"
    );
}

#[test]
fn loaded_pages_are_bounded_and_ordered_or_refused_unchanged() {
    let mut app = app();
    let page = [entry(4, Severity::Info), entry(9, Severity::Error)];
    app.load(&page, false).unwrap();
    let generation = app.generation();
    let too_many = [entry(1, Severity::Info); MAX_ENTRIES + 1];
    assert_eq!(app.load(&too_many, false), Err(Error::TooManyEntries));
    for bad in [
        [entry(9, Severity::Info), entry(4, Severity::Info)],
        [entry(5, Severity::Info), entry(5, Severity::Info)],
    ] {
        assert_eq!(app.load(&bad, true), Err(Error::Unordered));
    }
    assert_eq!(app.generation(), generation);
    assert_eq!(app.entries().collect::<Vec<_>>(), page);
    assert_eq!(
        app.semantics().source,
        Source::Granted {
            count: 2,
            overwritten: false
        }
    );
    let full: Vec<_> = (0..MAX_ENTRIES as u64)
        .map(|n| entry(n, Severity::Warning))
        .collect();
    app.load(&full, true).unwrap();
    assert_eq!(app.entries().count(), MAX_ENTRIES);
}

#[test]
fn denial_drops_everything_that_was_shown() {
    let mut app = app();
    app.load(&[entry(1, Severity::Critical)], false).unwrap();
    app.deny().unwrap();
    assert_eq!(app.entries().count(), 0);
    press(&mut app, PhysicalKey::Tab);
    assert_eq!(app.semantics().status, "Diagnose geweigerd");
    assert_eq!(
        export(&app),
        "Baryon OS diagnose (afgeschermd)\nbron: geweigerd\n"
    );
}

#[test]
fn export_holds_only_redacted_fields_and_never_writes_partially() {
    let mut app = app();
    app.load(
        &[
            entry(3, Severity::Warning),
            Entry {
                sequence: u64::MAX,
                severity: Severity::Critical,
                subsystem: Subsystem::Security,
                redacted: false,
            },
        ],
        true,
    )
    .unwrap();
    press(&mut app, PhysicalKey::Tab);
    let text = export(&app);
    assert_eq!(
        text,
        "Baryon OS diagnose (afgeschermd)\n\
         bron: toegekend; oudere meldingen overschreven\n\
         3\tWaarschuwing\tOpslag\tdetails weggelaten\n\
         18446744073709551615\tKritiek\tBeveiliging\tgeen details\n"
    );
    let mut short = vec![0xAAu8; text.len() - 1];
    assert_eq!(app.export(&mut short), Err(Error::Capacity));
    assert!(short.iter().all(|byte| *byte == 0xAA));
    let mut exact = vec![0u8; text.len()];
    assert_eq!(app.export(&mut exact), Ok(text.len()));

    press(&mut app, PhysicalKey::Tab);
    assert_eq!(app.export(&mut [0u8; 4096]), Err(Error::NothingToExport));
    press(&mut app, PhysicalKey::Enter);
    let help = export(&app);
    assert!(help.starts_with("Baryon OS hulp: Welkom bij Baryon OS\n\n"));
    assert!(help.ends_with("Met Tab wissel je tussen Hulp en Diagnose.\n"));
}

#[test]
fn keyboard_navigation_is_clamped_and_ignores_chords_and_releases() {
    let mut app = app();
    let start = app.generation();
    press(&mut app, PhysicalKey::Up);
    assert_eq!(app.generation(), start, "no change, no new frame");
    for _ in 0..TOPICS.len() + 3 {
        press(&mut app, PhysicalKey::Down);
    }
    assert_eq!(app.semantics().topic, TOPICS[TOPICS.len() - 1].title);
    press(&mut app, PhysicalKey::Home);
    press(&mut app, PhysicalKey::Down);
    let before = app.generation();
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
                right_alt: true,
                ..KeyboardModifiers::default()
            },
        ),
    ] {
        app.input(Event::Key(KeyboardEvent {
            key: PhysicalKey::Down,
            action,
            modifiers,
        }))
        .unwrap();
    }
    assert_eq!(app.generation(), before);
    assert_eq!(app.semantics().topic, TOPICS[1].title);
    press(&mut app, PhysicalKey::Space);
    assert!(app.semantics().open);
    // A short topic never scrolls past its last line.
    for key in [PhysicalKey::PageDown, PhysicalKey::End, PhysicalKey::Down] {
        press(&mut app, key);
    }
    press(&mut app, PhysicalKey::Escape);
    assert!(!app.semantics().open);
    press(&mut app, PhysicalKey::Escape);
    assert!(
        !app.semantics().open,
        "Escape in the list does not close the app"
    );
    app.input(Event::Cancel(CancelReason::Resync)).unwrap();
    assert!(!app.semantics().focused);
    press(&mut app, PhysicalKey::F1);
    assert_eq!(app.semantics().tab, Tab::Help);
}

#[test]
fn scrolling_stops_at_the_last_page_of_entries() {
    let mut app = App::new(geometry(640, 200), 1).unwrap();
    let page: Vec<_> = (0..20).map(|n| entry(n, Severity::Info)).collect();
    app.load(&page, false).unwrap();
    press(&mut app, PhysicalKey::Tab);
    press(&mut app, PhysicalKey::End);
    let end = app.generation();
    press(&mut app, PhysicalKey::Down);
    press(&mut app, PhysicalKey::PageDown);
    assert_eq!(app.generation(), end);
    press(&mut app, PhysicalKey::PageUp);
    assert!(app.generation() > end);
}

#[test]
fn pointer_selects_tabs_and_topics_only_inside_the_window() {
    let mut app = app();
    click(&mut app, 150, 70);
    assert_eq!(app.semantics().tab, Tab::Diagnostics);
    click(&mut app, 30, 70);
    assert_eq!(app.semantics().tab, Tab::Help);
    click(&mut app, 100, 108 + 2 * 36 + 10);
    assert!(app.semantics().open);
    assert_eq!(app.semantics().topic, TOPICS[2].title);
    click(&mut app, 30, 112);
    assert!(!app.semantics().open, "the back line closes the topic");
    let before = app.generation();
    for event in [
        mouse(10, 90, false),
        mouse(40 + 640, 90, false),
        mouse(80, 20 + 400, false),
        mouse(150 + 40, 70 + 20, true),
    ] {
        app.input(event).unwrap();
    }
    assert_eq!(app.generation(), before);
    assert_eq!(app.semantics().tab, Tab::Help);
    // Below the topic list nothing opens.
    click(&mut app, 100, 108 + TOPICS.len() as u32 * 36 + 4);
    assert!(!app.semantics().open);
}

#[test]
fn tiles_are_drawn_and_acknowledged_in_order_for_the_current_frame_only() {
    let mut app = app();
    let frame = present(&mut app);
    let background = frame[200 * 640 + 630];
    assert!(
        frame.iter().any(|pixel| *pixel != background),
        "text was drawn"
    );
    assert!(frame.iter().all(|pixel| pixel & 0xff00_0000 == 0));

    let mut pixels = [0u32; 256];
    let first = app.render_tile(0, &mut pixels).unwrap();
    assert_eq!(
        app.acknowledge(first),
        Err(Error::ObsoleteFrame),
        "already presented"
    );
    press(&mut app, PhysicalKey::Down);
    assert!(!app.semantics().presented);
    assert_eq!(
        app.acknowledge(first),
        Err(Error::ObsoleteFrame),
        "old frame"
    );
    let second = app.render_tile(1, &mut pixels).unwrap();
    assert_eq!(
        app.acknowledge(second),
        Err(Error::ObsoleteFrame),
        "out of order"
    );
    let tiles = geometry(640, 400).tiles();
    assert_eq!(app.render_tile(tiles, &mut pixels), Err(Error::Tile));
    assert_eq!(app.render_tile(0, &mut [0u32; 255]), Err(Error::Capacity));

    // The diagnostics tab differs from the help list it replaced.
    press(&mut app, PhysicalKey::Tab);
    assert_ne!(present(&mut app), frame);
}

#[test]
fn unsupported_scale_or_cramped_geometry_is_refused() {
    assert!(App::new(geometry(1280, 800), 2).is_ok());
    for (geometry, scale) in [
        (geometry(640, 400), 0),
        (geometry(640, 400), 3),
        (geometry(319, 400), 1),
        (geometry(640, 200), 2),
        (
            Geometry {
                epoch: 0,
                ..geometry(640, 400)
            },
            1,
        ),
    ] {
        assert_eq!(App::new(geometry, scale).err(), Some(Error::Configuration));
    }
}
