use nieuw_os_diagnostics_help::{
    help::{Text, TOPICS},
    App, Entry, Error, Severity, Source, Subsystem, Tab, MAX_ENTRIES, PRODUCT,
};
use nieuw_os_graphics::cursor::Role;
use nieuw_os_graphics::text::labels::{following, DUTCH, ENGLISH, UI};
use nieuw_os_graphics::{theme, Canvas, Font, Rect, Size, Weight};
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
fn offline_help_in_both_languages_has_the_exact_product_name() {
    assert!(TOPICS.len() >= 5);
    for words in [&ENGLISH, &DUTCH] {
        for (at, topic) in TOPICS.iter().enumerate() {
            let title = (topic.title)(words);
            assert!(!title.is_empty() && !topic.lines.is_empty());
            assert!(TOPICS[at + 1..].iter().all(|t| (t.title)(words) != title));
            // Retired user-visible names must not come back (owner decisions).
            for text in core::iter::once(&topic.title).chain(topic.lines) {
                let text = text(words);
                assert!(
                    !text.contains("Materiaal") && !text.contains(concat!("Nieuw", " OS")),
                    "{text}"
                );
            }
        }
    }
    assert_eq!(PRODUCT, "Baryon OS");
    assert_eq!((TOPICS[0].title)(&DUTCH), "Welkom bij Baryon OS");
    assert_eq!((TOPICS[0].title)(&ENGLISH), "Welcome to Baryon OS");
}

#[test]
fn without_a_granted_source_no_status_is_invented() {
    let mut app = app();
    press(&mut app, PhysicalKey::Tab);
    let semantics = app.semantics();
    assert_eq!(semantics.tab, Tab::Diagnostics);
    assert_eq!(semantics.source, Source::NotGranted);
    assert_eq!(semantics.status, UI.help_no_source());
    assert_eq!(app.entries().count(), 0);
    assert_eq!(
        export(&app),
        format!("{PRODUCT}\n{}\n{}\n", UI.help_title(), UI.help_no_source())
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
fn an_empty_source_exports_that_there_are_no_messages() {
    let mut app = app();
    app.load(&[], false).unwrap();
    press(&mut app, PhysicalKey::Tab);
    assert_eq!(
        export(&app),
        format!("{PRODUCT}\n{}\nNo messages\n", UI.help_title())
    );
}

#[test]
fn denial_drops_everything_that_was_shown() {
    let mut app = app();
    app.load(&[entry(1, Severity::Critical)], false).unwrap();
    app.deny().unwrap();
    assert_eq!(app.entries().count(), 0);
    press(&mut app, PhysicalKey::Tab);
    assert_eq!(app.semantics().status, UI.help_denied());
    assert_eq!(
        export(&app),
        format!("{PRODUCT}\n{}\n{}\n", UI.help_title(), UI.help_denied())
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
        format!(
            "{PRODUCT}\n{}\n{}\n3\t{}\t{}\t{}\n18446744073709551615\t{}\t{}\t{}\n",
            UI.help_title(),
            UI.help_overwritten(),
            UI.help_severity_warning(),
            UI.help_area_storage(),
            UI.help_details_omitted(),
            UI.help_severity_critical(),
            UI.help_area_security(),
            UI.help_no_details(),
        )
    );
    let mut short = vec![0xAAu8; text.len() - 1];
    assert_eq!(app.export(&mut short), Err(Error::Capacity));
    assert!(short.iter().all(|byte| *byte == 0xAA));
    let mut exact = vec![0u8; text.len()];
    assert_eq!(app.export(&mut exact), Ok(text.len()));

    press(&mut app, PhysicalKey::Tab);
    assert_eq!(app.semantics().tab, Tab::System);
    let mut buffer = [0xAA; 64];
    assert_eq!(app.export(&mut buffer), Err(Error::NothingToExport));
    assert_eq!(buffer, [0xAA; 64]);
    press(&mut app, PhysicalKey::Tab);
    assert_eq!(app.export(&mut [0u8; 4096]), Err(Error::NothingToExport));
    press(&mut app, PhysicalKey::Enter);
    let help = export(&app);
    assert!(help.starts_with(&format!("{PRODUCT}\n{}\n\n", UI.help_welcome())));
    assert!(help.ends_with(&format!("{}\n", UI.help_welcome_choose())));
}

#[test]
fn help_focus_outline_follows_the_selected_topic_and_survives_return() {
    for (light, high_contrast, palette) in [
        (false, false, theme::ORBITAAL_DARK),
        (true, false, theme::ORBITAAL_LIGHT),
        (true, true, theme::ORBITAAL_CONTRAST),
    ] {
        let mut app = app();
        app.input_with_theme(Event::Appearance { high_contrast }, light)
            .unwrap();
        press(&mut app, PhysicalKey::End);
        let selected = (TOPICS[TOPICS.len() - 1].title)(&UI);
        assert_eq!(app.semantics().topic, selected);
        let focused = present(&mut app);
        // All topics fit at 640 × 400. Probe both edges clear of the text.
        let top = (108 + (TOPICS.len() - 1) * 36) * 640;
        for row in [0, 1, 30, 31] {
            assert_eq!(focused[top + row * 640 + 320], palette.accent);
        }
        assert_eq!(focused[top + 2 * 640 + 320], palette.accent_soft);

        press(&mut app, PhysicalKey::Enter);
        assert!(app.semantics().open);
        press(&mut app, PhysicalKey::Escape);
        assert_eq!(present(&mut app), focused);

        app.input(Event::Cancel(CancelReason::Resync)).unwrap();
        assert!(!app.semantics().presented);
        assert_eq!(app.semantics().topic, selected);
        let inactive = present(&mut app);
        assert_eq!(inactive[top + 320], palette.accent_soft);
        assert_eq!(inactive[top + 16 * 640 + 17], palette.accent);
        app.set_visual_focus(false).unwrap();
        assert!(app.semantics().presented);
        app.set_visual_focus(true).unwrap();
        assert_eq!(app.semantics().topic, selected);
        assert_eq!(present(&mut app), focused);
        app.set_visual_focus(true).unwrap();
        assert!(app.semantics().presented);
        app.set_visual_focus(false).unwrap();
        assert_eq!(present(&mut app), inactive);
        press(&mut app, PhysicalKey::F1);
        assert!(!app.semantics().presented);
        assert_eq!(present(&mut app), focused);
    }
}

#[test]
fn keyboard_navigation_is_clamped_and_ignores_chords_and_releases() {
    let mut app = app();
    press(&mut app, PhysicalKey::Up);
    assert!(app.semantics().focused);
    assert_eq!(app.semantics().topic, (TOPICS[0].title)(&UI));
    let start = app.generation();
    press(&mut app, PhysicalKey::Up);
    assert_eq!(app.generation(), start, "no change, no new frame");
    for _ in 0..TOPICS.len() + 3 {
        press(&mut app, PhysicalKey::Down);
    }
    assert_eq!(app.semantics().topic, (TOPICS[TOPICS.len() - 1].title)(&UI));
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
    assert_eq!(app.semantics().topic, (TOPICS[1].title)(&UI));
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
    let cancelled = app.semantics();
    app.input(Event::Key(KeyboardEvent {
        key: PhysicalKey::Escape,
        action: KeyAction::Release,
        modifiers: KeyboardModifiers::default(),
    }))
    .unwrap();
    assert_eq!(app.semantics(), cancelled);
    press(&mut app, PhysicalKey::F1);
    assert!(app.semantics().focused);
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

fn motion(x: u32, y: u32, overflow: bool) -> Event {
    Event::Mouse {
        input: MouseEvent {
            dx: 1,
            dy: 0,
            buttons: MouseButtons::default(),
            changed: MouseButtons::default(),
            x_overflow: overflow,
            y_overflow: false,
        },
        x: 40 + x,
        y: 20 + y,
    }
}

#[test]
fn help_cursor_tracks_targets_without_redrawing_or_clicking() {
    let mut app = app();
    assert_eq!(app.cursor_role(), Role::Default);
    let first = app.generation();
    app.input(motion(30, 112, false)).unwrap();
    assert_eq!(app.cursor_role(), Role::Link);
    assert!(!app.semantics().focused);
    assert_eq!(app.generation(), first);
    press(&mut app, PhysicalKey::Down);
    let frame = app.generation();
    for (x, y, role) in [
        (30, 70, Role::Default), // Already on Help
        (150, 70, Role::Link),   // Diagnostics tab
        (400, 70, Role::Default),
        (600, 380, Role::Link), // Language switch
        (100, 380, Role::Default),
        (100, 154, Role::Link), // Selected second topic
    ] {
        app.input(motion(x, y, false)).unwrap();
        assert_eq!(app.cursor_role(), role);
        assert_eq!(app.generation(), frame);
    }
    assert!(!app.semantics().open);
    press(&mut app, PhysicalKey::Enter);
    assert!(app.semantics().open);
    assert_eq!(app.cursor_role(), Role::Default);
    press(&mut app, PhysicalKey::Escape);
    assert_eq!(app.cursor_role(), Role::Link);
    press(&mut app, PhysicalKey::Enter);
    app.input(motion(30, 112, false)).unwrap();
    assert_eq!(app.cursor_role(), Role::Link);
    assert!(app.semantics().open);
    click(&mut app, 30, 112);
    assert!(!app.semantics().open);
}

#[test]
fn help_cursor_discards_stale_pointer_positions() {
    let mut app = app();
    for event in [
        Event::PointerLeave,
        Event::Cancel(CancelReason::Resync),
        motion(150, 70, true),
        motion(640, 70, false),
    ] {
        app.input(motion(150, 70, false)).unwrap();
        assert_eq!(app.cursor_role(), Role::Link);
        app.input(event).unwrap();
        assert_eq!(app.cursor_role(), Role::Default);
    }
    app.input(motion(150, 70, false)).unwrap();
    assert_eq!(app.cursor_role(), Role::Link);
    let mut next = geometry(640, 400);
    next.epoch += 1;
    app.rebind(next).unwrap();
    assert_eq!(app.cursor_role(), Role::Default);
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
    assert_eq!(app.semantics().topic, (TOPICS[2].title)(&UI));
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
fn replacing_a_surface_keeps_the_help_page_but_rejects_stale_tiles() {
    let mut app = app();
    press(&mut app, PhysicalKey::Down);
    press(&mut app, PhysicalKey::Enter);
    let topic = app.semantics().topic;
    let stale = app.render_tile(0, &mut [0; 256]).unwrap();
    let mut next = geometry(640, 400);
    assert_eq!(app.rebind(next), Err(Error::Configuration));
    next.epoch += 1;
    let mut invalid = next;
    invalid.assigned.width = 0;
    assert_eq!(app.rebind(invalid), Err(Error::Configuration));
    app.acknowledge(stale).unwrap();
    app.rebind(next).unwrap();
    assert!(app.semantics().open);
    assert_eq!(app.semantics().topic, topic);
    assert!(!app.semantics().focused);
    assert!(!app.semantics().presented);
    assert_eq!(app.acknowledge(stale), Err(Error::ObsoleteFrame));
    present(&mut app);
    assert!(app.semantics().presented);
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

// Compares one rendered text line against the app tiles using an
// independently positioned font. Layout assertions (viewport width, footer
// clearance) stay with the callers; this helper only does the pixel comparison.
fn check_line(
    app: &App,
    (width, height): (u32, u32),
    (left, top): (u32, u32),
    text: &str,
    font: Font,
    background: u32,
    color: u32,
) {
    let (w, h) = (font.measure(text), font.height());
    let mut expected = vec![background; (w * h) as usize];
    Canvas::new(Rect::new(0, 0, w, h), &mut expected)
        .unwrap()
        .text(0, 0, text, font, color);
    let mut actual = vec![0; expected.len()];
    let mut pixels = [0; 256];
    for row in top / 8..(top + h).div_ceil(8) {
        for column in left / 32..(left + w).div_ceil(32) {
            let tile = app
                .render_tile(u64::from(row * width.div_ceil(32) + column), &mut pixels)
                .unwrap();
            let r = tile.rectangle();
            for y in top.max(r.y)..(top + h).min(r.y + u32::from(r.height)) {
                for x in left.max(r.x)..(left + w).min(r.x + u32::from(r.width)) {
                    actual[((y - top) * w + x - left) as usize] =
                        pixels[((y - r.y) * u32::from(r.width) + x - r.x) as usize];
                }
            }
        }
    }
    if let Some((at, (actual, expected))) = actual
        .iter()
        .zip(&expected)
        .enumerate()
        .find(|(_, (a, e))| a != e)
    {
        panic!("visible line differs: {text}, width={width}, height={height}, pixel={at}, actual={actual:06x}, expected={expected:06x}");
    }
}

fn visible_text(
    app: &App,
    (width, height): (u32, u32),
    scale: u32,
    (x, y): (u32, u32),
    text: &str,
    background: u32,
    color: u32,
) {
    if text.is_empty() {
        return;
    }
    let font = Font::new(Size::Body, Weight::Regular, scale == 2);
    let (left, top, w, h) = (x * scale, y * scale, font.measure(text), font.height());
    assert!(left + w <= width, "line is wider than its viewport: {text}");
    assert!(
        top + h <= height - 32 * scale,
        "line is hidden under the footer: {text}"
    );
    check_line(
        app,
        (width, height),
        (left, top),
        text,
        font,
        background,
        color,
    );
}

#[test]
fn compact_help_shows_a_scroll_hint_clear_of_the_language_switch() {
    for scale in [1u16, 2] {
        let mut app = App::new(geometry(320 * scale, 176 * scale), scale.into()).unwrap();
        let scale = u32::from(scale);
        let hint = UI.help_hint_scroll();
        for key in [PhysicalKey::Enter, PhysicalKey::End] {
            press(&mut app, key);
            assert!(app.semantics().open);
            let font = Font::new(Size::Small, Weight::Regular, scale == 2);
            assert!(24 * scale + font.measure(hint) < (320 - 144) * scale);
            check_line(
                &app,
                (320 * scale, 176 * scale),
                (24 * scale, (176 - 24) * scale),
                hint,
                font,
                theme::ORBITAAL_DARK.surface,
                theme::ORBITAAL_DARK.muted,
            );
        }
    }
}

#[test]
fn every_topic_stays_visible_and_pointer_opens_the_scrolled_row() {
    for scale in [1, 2] {
        for height in [176, 200, 248, 262, 319, 320, 400] {
            let width = 320;
            let mut app = App::new(
                geometry((width * scale) as u16, (height * scale) as u16),
                scale,
            )
            .unwrap();
            let top = if height < 320 { 68 } else { 108 };
            let page = ((height - 32 - top) / 36) as usize;
            for (topic, item) in TOPICS.iter().enumerate() {
                let title = (item.title)(&UI);
                if topic > 0 {
                    press(&mut app, PhysicalKey::Down);
                }
                let first = (topic + 1).saturating_sub(page);
                let row_y = top + (topic - first) as u32 * 36;
                visible_text(
                    &app,
                    (width * scale, height * scale),
                    scale,
                    (24, row_y + 7),
                    title,
                    theme::ORBITAAL_DARK.accent_soft,
                    theme::ORBITAAL_DARK.text,
                );
                app.input(mouse(40 + 40 * scale, 20 + (row_y + 10) * scale, false))
                    .unwrap();
                assert!(app.semantics().open);
                assert_eq!(app.semantics().topic, title);
                press(&mut app, PhysicalKey::Escape);
                visible_text(
                    &app,
                    (width * scale, height * scale),
                    scale,
                    (24, row_y + 7),
                    title,
                    theme::ORBITAAL_DARK.accent_soft,
                    theme::ORBITAAL_DARK.text,
                );
            }
            // Footer pixels are never a hidden topic's hit target.
            app.input(mouse(40 + 40 * scale, 20 + (height - 24) * scale, false))
                .unwrap();
            assert!(!app.semantics().open);
        }
    }
}

fn wrapped_test_lines(lines: &[Text], scale: u32) -> Vec<String> {
    let font = Font::new(Size::Body, Weight::Regular, scale == 2);
    let mut wrapped = Vec::new();
    for line in lines {
        let mut current = String::new();
        for word in line(&UI).split_whitespace() {
            let joined = if current.is_empty() {
                word.to_owned()
            } else {
                format!("{current} {word}")
            };
            if font.measure(&joined) <= 272 * scale {
                current = joined;
            } else {
                wrapped.push(current);
                current = word.to_owned();
            }
        }
        wrapped.push(current);
    }
    wrapped
}

#[test]
fn compact_help_text_and_diagnostic_rows_reach_the_last_visible_page() {
    for scale in [1, 2] {
        for height in [176, 200, 262, 319] {
            let mut app = App::new(
                geometry((320 * scale) as u16, (height * scale) as u16),
                scale,
            )
            .unwrap();
            let page = ((height - 32 - 112) / 24) as usize;
            let lines = wrapped_test_lines(TOPICS[0].lines, scale);
            press(&mut app, PhysicalKey::Enter);
            for (key, first) in [
                (PhysicalKey::Home, 0),
                (PhysicalKey::End, lines.len().saturating_sub(page)),
            ] {
                press(&mut app, key);
                for (row, line) in lines.iter().skip(first).take(page).enumerate() {
                    visible_text(
                        &app,
                        (320 * scale, height * scale),
                        scale,
                        (24, 112 + row as u32 * 24),
                        line,
                        theme::ORBITAAL_DARK.background,
                        theme::ORBITAAL_DARK.text,
                    );
                }
            }
            press(&mut app, PhysicalKey::Tab);
            press(&mut app, PhysicalKey::End);
            let lines = wrapped_test_lines(
                &[
                    |l| l.help_no_source_log(),
                    |l| l.help_no_source_status(),
                    |l| l.help_no_source_help(),
                ],
                scale,
            );
            for (row, line) in lines
                .iter()
                .skip(lines.len().saturating_sub(page))
                .enumerate()
            {
                visible_text(
                    &app,
                    (320 * scale, height * scale),
                    scale,
                    (24, 112 + row as u32 * 24),
                    line,
                    theme::ORBITAAL_DARK.background,
                    theme::ORBITAAL_DARK.text,
                );
            }
            let entries: Vec<_> = (1..=8)
                .map(|sequence| entry(sequence, Severity::Info))
                .collect();
            app.load(&entries, false).unwrap();
            for (key, sequence) in [(PhysicalKey::Home, 1), (PhysicalKey::End, 9 - page)] {
                press(&mut app, key);
                visible_text(
                    &app,
                    (320 * scale, height * scale),
                    scale,
                    (24, 112),
                    &sequence.to_string(),
                    theme::ORBITAAL_DARK.background,
                    theme::ORBITAAL_DARK.muted,
                );
                visible_text(
                    &app,
                    (320 * scale, height * scale),
                    scale,
                    (96, 112),
                    "Info",
                    theme::ORBITAAL_DARK.background,
                    theme::ORBITAAL_DARK.text,
                );
            }
        }
    }
}

#[test]
fn assigned_origin_offsets_input_but_surface_tiles_remain_local() {
    // Surface Geometry::rectangle explicitly returns local tile coordinates.
    // Only global pointer coordinates include the compositor's assigned origin.
    for scale in [1, 2] {
        let offset = geometry((320 * scale) as u16, (176 * scale) as u16);
        let local = Geometry {
            width: u32::from(offset.assigned.width),
            height: u32::from(offset.assigned.height),
            assigned: Rectangle {
                x: 0,
                y: 0,
                ..offset.assigned
            },
            ..offset
        };
        let mut a = App::new(local, scale).unwrap();
        let mut b = App::new(offset, scale).unwrap();
        a.input(mouse(40 * scale, 78 * scale, false)).unwrap();
        b.input(mouse(40 + 40 * scale, 20 + 78 * scale, false))
            .unwrap();
        assert!(a.semantics().open);
        assert_eq!(a.semantics(), b.semantics());
        for index in 0..local.tiles() {
            let (mut ap, mut bp) = ([0; 256], [0; 256]);
            let ar = a.render_tile(index, &mut ap).unwrap().rectangle();
            let br = b.render_tile(index, &mut bp).unwrap().rectangle();
            assert_eq!(ar, br);
            assert_eq!(
                ap, bp,
                "assigned origin changed local pixels at tile {index}"
            );
        }
    }
}

#[test]
fn system_reports_only_the_app_surface_and_runtime_and_refreshes_after_rebind() {
    let mut app = App::new_with_abi(geometry(640, 400), 1, Some((1, 11))).unwrap();
    click(&mut app, 248, 70);
    assert_eq!(app.semantics().tab, Tab::System);
    assert_eq!(app.semantics().source, Source::NotGranted);
    let info = app.system_info();
    assert_eq!(info.kernel_abi, Some((1, 11)));
    assert_eq!(info.surface, (680, 420));
    assert_eq!(info.window, (640, 400));
    assert_eq!(info.scale_percent, 100);
    let frame = present(&mut app);
    let mut changed = geometry(480, 300);
    changed.epoch += 1;
    app.rebind(changed).unwrap();
    assert!(!app.semantics().presented);
    assert_eq!(app.system_info().window, (480, 300));
    assert_eq!(app.system_info().surface, (520, 320));
    assert_eq!(app.system_info().kernel_abi, info.kernel_abi);
    assert_eq!(app.semantics().tab, Tab::System);
    assert_ne!(frame, present(&mut system_without_abi()));
}

fn system_without_abi() -> App {
    let mut app = app();
    click(&mut app, 248, 70);
    assert_eq!(app.system_info().kernel_abi, None);
    app
}

#[test]
fn compact_system_tab_is_reachable_in_both_directions_at_both_scales() {
    for scale in [1u16, 2] {
        let mut app = App::new(geometry(320 * scale, 176 * scale), scale.into()).unwrap();
        app.input(Event::Key(KeyboardEvent {
            key: PhysicalKey::Tab,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers {
                left_shift: true,
                ..Default::default()
            },
        }))
        .unwrap();
        assert_eq!(app.semantics().tab, Tab::System);
        assert_eq!(app.system_info().scale_percent, u32::from(scale) * 100);
        let s = u32::from(scale);
        let width = 320 * s;
        let (x, y) = (209 * s, 62 * s);
        let mut pixels = [0; 256];
        app.render_tile(u64::from(y / 8 * (width / 32) + x / 32), &mut pixels)
            .unwrap();
        assert_eq!(
            pixels[((y % 8) * 32 + x % 32) as usize],
            theme::ORBITAAL_DARK.accent
        );
        let check_page = |app: &App, labels: [&str; 2]| {
            for (row, label) in labels.into_iter().enumerate() {
                visible_text(
                    app,
                    (width, 176 * s),
                    s,
                    (24, 71 + row as u32 * 28),
                    label,
                    theme::ORBITAAL_DARK.background,
                    theme::ORBITAAL_DARK.text,
                );
            }
        };
        check_page(&app, [UI.help_work_area(), UI.help_window()]);
        let start = app.generation();
        press(&mut app, PhysicalKey::End);
        assert!(app.generation() > start);
        check_page(&app, [UI.help_scale(), UI.help_kernel_abi()]);
        let last = app.generation();
        press(&mut app, PhysicalKey::PageDown);
        assert_eq!(app.generation(), last);
        press(&mut app, PhysicalKey::Tab);
        assert_eq!(app.semantics().tab, Tab::Help);
        app.input(mouse(
            40 + 250 * u32::from(scale),
            20 + 48 * u32::from(scale),
            false,
        ))
        .unwrap();
        assert_eq!(app.semantics().tab, Tab::System);
        press(&mut app, PhysicalKey::F1);
        assert_eq!(app.semantics().tab, Tab::Help);
    }
}

#[test]
fn language_change_preserves_topic_and_invalidates_only_once() {
    for scale in [1, 2] {
        let mut app = App::new(geometry(320 * scale, 176 * scale), scale.into()).unwrap();
        press(&mut app, PhysicalKey::Down);
        press(&mut app, PhysicalKey::Enter);
        press(&mut app, PhysicalKey::End);
        let before = export(&app);
        let generation = app.generation();
        let change = |action| {
            Event::Key(KeyboardEvent {
                key: PhysicalKey::F1,
                action,
                modifiers: KeyboardModifiers {
                    left_shift: true,
                    ..Default::default()
                },
            })
        };
        app.input(change(KeyAction::Press)).unwrap();
        app.input(change(KeyAction::Repeat)).unwrap();
        assert_eq!(app.generation(), generation + 1);
        assert!(app.semantics().open);
        assert_eq!(app.semantics().topic, following(&UI).help_keys());
        assert_ne!(before, export(&app));
        click(&mut app, 260 * u32::from(scale), 160 * u32::from(scale));
        assert_eq!(export(&app), before);
        assert_eq!(app.generation(), generation + 2);
        // The other tabs keep the language of the desktop.
        app.input(change(KeyAction::Press)).unwrap();
        press(&mut app, PhysicalKey::Tab);
        assert_eq!(app.semantics().status, UI.help_no_source());
        visible_text(
            &app,
            (320 * u32::from(scale), 176 * u32::from(scale)),
            u32::from(scale),
            (24, 112),
            &wrapped_test_lines(&[|l| l.help_no_source_log()], u32::from(scale))[0],
            theme::ORBITAAL_DARK.background,
            theme::ORBITAAL_DARK.text,
        );
    }
}

#[test]
fn system_contrast_switches_to_the_high_contrast_palette_and_back() {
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
    let p = theme::ORBITAAL_CONTRAST;
    assert!(ratio(p.text, p.accent_soft) >= 7.0);
    let mut app = app();
    let default = present(&mut app);
    let generation = app.generation();
    app.input(Event::Appearance {
        high_contrast: true,
    })
    .unwrap();
    assert!(app.generation() > generation);
    let contrast = present(&mut app);
    assert_eq!(contrast[0], p.surface);
    // The selected topic is Orbital contrast text on the Orbital contrast selection.
    let selected: Vec<_> = (0..400)
        .filter(|y| contrast[y * 640 + 600] == p.accent_soft)
        .collect();
    assert!(!selected.is_empty());
    let ink = selected
        .iter()
        .flat_map(|y| contrast[y * 640 + 24..y * 640 + 600].iter());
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
    assert_eq!(present(&mut app), default);
}

#[test]
fn light_is_a_separate_appearance_and_contrast_takes_priority() {
    use nieuw_os_graphics::theme::{ORBITAAL_CONTRAST, ORBITAAL_LIGHT};
    let mut app = app();
    let dark = present(&mut app);
    let normal = Event::Appearance {
        high_contrast: false,
    };
    app.input_with_theme(normal, true).unwrap();
    let light = present(&mut app);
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
    assert_eq!(present(&mut app)[0], ORBITAAL_CONTRAST.surface);
    app.input(normal).unwrap();
    assert_eq!(present(&mut app), dark);
}

#[test]
fn the_open_topic_regains_its_text_size_when_the_window_grows_back() {
    let mut app = app();
    press(&mut app, PhysicalKey::Down);
    press(&mut app, PhysicalKey::Enter);
    let original = present(&mut app);
    app.set_text_percent(200).unwrap();
    let large = present(&mut app);
    assert_ne!(original, large);
    let generation = app.generation();
    app.set_text_percent(200).unwrap();
    assert_eq!(app.generation(), generation);
    let mut small = geometry(320, 240);
    small.epoch += 1;
    app.rebind(small).unwrap();
    assert!(app.semantics().open);
    assert_eq!(app.system_info().scale_percent, 100);
    let mut wide = geometry(640, 400);
    wide.epoch += 2;
    app.rebind(wide).unwrap();
    assert_eq!(large, present(&mut app));
}

#[test]
fn resize_minimum_is_in_logical_pixels_at_double_display_scale() {
    let mut app = App::new(geometry(800, 600), 2).unwrap();
    let mut small = geometry(320, 240);
    small.epoch += 1;
    assert_eq!(app.rebind(small), Err(Error::Configuration));
    let mut minimum = geometry(640, 480);
    minimum.epoch = small.epoch;
    app.rebind(minimum).unwrap();
    for index in 0..minimum.tiles() {
        let tile = app.render_tile(index, &mut [0; 256]).unwrap();
        app.acknowledge(tile).unwrap();
    }
    assert!(app.semantics().presented);
}
