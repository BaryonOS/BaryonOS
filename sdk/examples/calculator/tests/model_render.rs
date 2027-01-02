use nieuw_os_calculator::{
    decimal::{Kind, SCALE},
    model::{Command, Model, Notice},
    render::{self, Layout, Rect, Viewport},
};
use nieuw_os_graphics::{theme::ORBITAAL_DARK, Font, Size, Weight};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

fn type_text(model: &mut Model, text: &str) {
    for byte in text.bytes() {
        model.command(Command::Insert(byte));
    }
}
#[test]
fn clipboard_paste_rejects_whole_invalid_values_without_partial_edit_or_evaluation() {
    use nieuw_os_calculator::model::PasteError;
    let mut model = Model::new();
    type_text(&mut model, "2+3");
    model.command(Command::Evaluate);
    model.command(Command::SelectAll);
    let before = (
        model.expression().to_owned(),
        model.caret(),
        model.selection(),
        model.answer(),
        model.current(),
        model.evaluations(),
    );
    for (value, error) in [
        ("123x456", PasteError::Unsupported),
        ("12\n3", PasteError::Unsupported),
        ("é", PasteError::Unsupported),
        ("", PasteError::Empty),
    ] {
        assert_eq!(model.paste_clipboard(value), Err(error));
        assert_eq!(
            (
                model.expression().to_owned(),
                model.caret(),
                model.selection(),
                model.answer(),
                model.current(),
                model.evaluations()
            ),
            before
        );
    }
    assert_eq!(model.clipboard_selection(), "2+3");
    model.paste_clipboard("6/2").unwrap();
    assert_eq!(model.expression(), "6/2");
    assert_eq!(model.caret(), 3);
    assert!(model.selection().is_empty());
    assert!(!model.current());
    assert_eq!(model.evaluations(), 1, "pasting never evaluates");
    assert_eq!(
        model.answer(),
        before.3,
        "old answer retained, marked stale"
    );
    assert_eq!(
        model.clipboard_selection(),
        "",
        "no whole-expression or answer fallback"
    );
}
#[test]
fn clipboard_paste_capacity_is_checked_before_replacing_selection_and_requires_field_focus() {
    use nieuw_os_calculator::model::PasteError;
    let mut model = Model::new();
    type_text(&mut model, &"1".repeat(256));
    model.command(Command::Left(true));
    let selection = model.selection();
    assert_eq!(model.paste_clipboard("22"), Err(PasteError::TooLong));
    assert_eq!(model.expression(), "1".repeat(256));
    assert_eq!(model.selection(), selection);
    model.paste_clipboard("2").unwrap();
    assert_eq!(model.expression(), format!("{}2", "1".repeat(255)));
    model.command(Command::SelectAll);
    model.command(Command::Tab(false));
    assert_eq!(model.clipboard_selection(), "");
    assert_eq!(model.paste_clipboard("3"), Err(PasteError::Inactive));
    assert_eq!(model.expression().len(), 256);
}
fn key(model: &mut Model, key: PhysicalKey, shift: bool) {
    model.keyboard(KeyboardEvent {
        key,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers {
            left_shift: shift,
            ..Default::default()
        },
    });
}
#[test]
fn error_keeps_expression_caret_and_previous_result_until_explicit_reset() {
    let mut m = Model::new();
    type_text(&mut m, "1+2");
    m.command(Command::Evaluate);
    assert_eq!(m.answer().unwrap().value.raw(), 3 * SCALE);
    m.command(Command::SelectAll);
    type_text(&mut m, "7/0");
    let caret = m.caret();
    m.command(Command::Evaluate);
    assert_eq!(m.expression(), "7/0");
    assert_eq!(m.caret(), caret);
    assert!(!m.current());
    assert_eq!(m.answer().unwrap().value.raw(), 3 * SCALE);
    assert!(matches!(m.notice(),Notice::Arithmetic(e)if e.kind==Kind::DivideByZero));
    m.command(Command::Backspace);
    type_text(&mut m, "2");
    m.command(Command::Evaluate);
    assert_eq!(m.answer().unwrap().value.raw(), 3_500_000_000);
    m.command(Command::Cancel);
    assert_eq!(m.expression(), "");
    assert!(!m.current());
    assert!(m.answer().is_some());
    m.command(Command::Reset);
    assert!(m.answer().is_none());
    assert_eq!(m.caret(), 0);
}
#[test]
fn long_input_selection_and_editing_are_atomic_and_recoverable() {
    let mut m = Model::new();
    type_text(&mut m, &"1".repeat(256));
    m.command(Command::Insert(b'2'));
    assert_eq!(m.expression(), "1".repeat(256));
    assert_eq!(m.caret(), 256);
    assert_eq!(m.notice(), Notice::TooLong);
    m.command(Command::SelectAll);
    m.command(Command::Insert(b'7'));
    assert_eq!(m.expression(), "7");
    assert_eq!(m.notice(), Notice::None);
    type_text(&mut m, "+42");
    m.command(Command::Home(false));
    m.command(Command::Right(false));
    m.command(Command::Right(true));
    m.command(Command::Delete);
    assert_eq!(m.expression(), "742");
    m.command(Command::Home(false));
    m.command(Command::Delete);
    assert_eq!(m.expression(), "42");
    m.command(Command::End(false));
    m.command(Command::Left(true));
    m.command(Command::Insert(b'3'));
    assert_eq!(m.expression(), "43");
}
#[test]
fn real_keyboard_semantics_include_modifiers_keypad_focus_and_press_only_actions() {
    let mut m = Model::new();
    key(&mut m, PhysicalKey::Digit2, false);
    key(&mut m, PhysicalKey::Equal, true);
    key(&mut m, PhysicalKey::Digit3, false);
    key(&mut m, PhysicalKey::Enter, false);
    assert_eq!(m.expression(), "2+3");
    assert_eq!(m.answer().unwrap().value.raw(), 5 * SCALE);
    let calls = m.evaluations();
    for action in [KeyAction::Release, KeyAction::Repeat] {
        m.keyboard(KeyboardEvent {
            key: PhysicalKey::Enter,
            action,
            modifiers: Default::default(),
        });
    }
    assert_eq!(m.evaluations(), calls);
    for id in [22, 21, 19] {
        // Memory, History, then the final keypad key (+).
        key(&mut m, PhysicalKey::Tab, true);
        assert_eq!(m.focus(), id);
    }
    for id in [21, 22, 0] {
        key(&mut m, PhysicalKey::Tab, false);
        assert_eq!(m.focus(), id);
    }
    m.command(Command::Reset);
    m.keyboard(KeyboardEvent {
        key: PhysicalKey::Keypad7,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers {
            num_lock: true,
            ..Default::default()
        },
    });
    assert_eq!(m.expression(), "7");
    m.keyboard(KeyboardEvent {
        key: PhysicalKey::A,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers {
            left_control: true,
            ..Default::default()
        },
    });
    key(&mut m, PhysicalKey::Digit4, false);
    assert_eq!(m.expression(), "4");
}
#[test]
fn pointer_capture_does_not_activate_after_outside_cancel_or_focus_loss() {
    let mut m = Model::new();
    m.pointer(Some(0), true, false);
    m.cancel_pointer();
    m.pointer(Some(0), false, true);
    assert_eq!(m.expression(), "");
    assert_eq!(m.hover(), Some(0));
    m.pointer(Some(1), true, false);
    m.cancel_focus();
    m.pointer(Some(1), false, true);
    assert_eq!(m.expression(), "");
    m.pointer(Some(2), true, false);
    m.pointer(Some(2), false, true);
    assert_eq!(m.expression(), "9");
    m.pointer(Some(usize::MAX), true, false);
    m.pointer(None, false, true);
    assert_eq!(m.expression(), "9");
    m.command(Command::Reset);
    type_text(&mut m, "12345");
    m.caret_at(1, true, true);
    m.caret_at(4, false, true);
    m.caret_at(4, false, false);
    assert_eq!(m.selection(), 1..4);
    m.command(Command::Insert(b'9'));
    assert_eq!(m.expression(), "195");
}
#[test]
fn every_control_is_inside_both_scales_and_hit_testing_never_clamps() {
    for (w, h, s) in [
        (320, 240, 1),
        (640, 608, 2),
        (768, 536, 1),
        (640, 480, 2),
        (768, 536, 2),
        (1920, 1080, 2),
    ] {
        let v = Viewport::new(w, h, s).unwrap();
        let l = Layout::new(v);
        for i in 0..20 {
            let b = l.button(i);
            assert!(b.width >= 27 && b.height >= 16);
            assert!(b.x + b.width <= w / s && b.y + b.height <= h / s);
            assert_eq!(l.hit(b.x + b.width / 2, b.y + b.height / 2), Some(i));
        }
        assert_eq!(l.hit(u32::MAX, u32::MAX), None);
        assert_eq!(l.button(usize::MAX).width, 0);
    }
    assert!(Viewport::new(319, 240, 1).is_none());
    assert!(Viewport::new(639, 480, 2).is_none());
    assert!(Viewport::new(800, 600, 0).is_none());
}
#[test]
fn renderer_is_bounded_tracks_real_state_and_scrolls_long_input_at_both_scales() {
    for scale in [1, 2] {
        let v = Viewport::new(320 * scale, 240 * scale, scale).unwrap();
        let mut m = Model::new();
        let mut before = 0u64;
        let mut after = 0u64;
        let checksum = |m: &Model| {
            let mut sum = 0u64;
            for y in (0..v.height()).step_by(8) {
                for x in (0..v.width()).step_by(32) {
                    let r = Rect {
                        x,
                        y,
                        width: 32.min(v.width() - x),
                        height: 8.min(v.height() - y),
                    };
                    let mut pixels = [0xfeed_beef; 258];
                    render::render_tile(m, v, r, &mut pixels[1..257]).unwrap();
                    assert_eq!(pixels[0], 0xfeed_beef);
                    assert_eq!(pixels[257], 0xfeed_beef);
                    for p in &pixels[1..1 + (r.width * r.height) as usize] {
                        assert_eq!(p >> 24, 0);
                        sum = sum.wrapping_mul(1099511628211) ^ u64::from(*p);
                    }
                }
            }
            sum
        };
        before = before.wrapping_add(checksum(&m));
        type_text(&mut m, "(12+3)*4");
        m.command(Command::Evaluate);
        after = after.wrapping_add(checksum(&m));
        assert_ne!(before, after);
        type_text(&mut m, &"+1".repeat(100));
        let l = Layout::new(v);
        let start = render::expression_start(&m, l, scale);
        assert!(start > 0 && start < m.caret());
        let _ = checksum(&m);
        let mut pixels = [0xabcdef; 256];
        assert!(render::render_tile(
            &m,
            v,
            Rect {
                x: v.width(),
                y: 0,
                width: 1,
                height: 1
            },
            &mut pixels
        )
        .is_err());
        assert!(pixels.iter().all(|p| *p == 0xabcdef));
    }
}

#[test]
fn horizon_grid_hits_and_keyboard_traversal_share_the_visible_order() {
    // Stable model IDs in Horizon 1.2 tool-calc order, starting with Clear.
    let order = [
        4, 14, 19, 9, 0, 1, 2, 3, 5, 6, 7, 8, 10, 11, 12, 13, 15, 16, 17, 18,
    ];
    for (width, height) in [(320, 240), (320, 304), (320, 480), (320, 484), (768, 536)] {
        for scale in [1, 2] {
            let view = Viewport::new(width * scale, height * scale, scale).unwrap();
            let l = Layout::new(view);
            let mut model = Model::new();
            if height >= 480 {
                assert_eq!((l.expression.height, l.button_height, l.gap), (64, 54, 7));
                assert_eq!(l.width, (width - 48).min(458));
                assert!(l.result_bounds(scale).contains(l.x + 1, 90));
            }
            if width == 320 {
                assert!(l.expression.contains(40, 30));
            }
            let status = l.status_bounds(scale);
            let result = l.result_bounds(scale);
            assert!(result.y + result.height <= status.y);
            assert!(status.y + status.height <= l.grid_y);
            for (slot, &id) in order.iter().enumerate() {
                let column = slot as u32 % 4;
                let row = slot as u32 / 4;
                let x = l.x + (2 * column + 1) * l.width / 8;
                let y = l.grid_y + row * (l.button_height + l.gap) + l.button_height / 2;
                assert_eq!(l.hit(x, y), Some(id));
                let key = l.button(id);
                assert!(key.width >= 44 && key.height >= 24);
                assert_eq!(l.hit(key.x + key.width, y), None);
                assert_eq!(l.hit(x, key.y + key.height), None);
                if column == 3 {
                    assert_eq!(key.x + key.width, l.x + l.width);
                }
                model.command(Command::Tab(false));
                assert_eq!(model.focus(), id + 1);
            }
            for id in [21, 22, 0] {
                model.command(Command::Tab(false));
                assert_eq!(model.focus(), id);
            }
            for id in [22, 21] {
                model.command(Command::Tab(true));
                assert_eq!(model.focus(), id);
            }
            for id in order.into_iter().rev() {
                model.command(Command::Tab(true));
                assert_eq!(model.focus(), id + 1);
            }
            model.command(Command::Tab(true));
            assert_eq!(model.focus(), 0);
        }
    }
}

fn image(model: &Model, view: Viewport) -> Vec<u32> {
    let mut pixels = vec![0; (view.width() * view.height()) as usize];
    for y in (0..view.height()).step_by(8) {
        for x in (0..view.width()).step_by(32) {
            let rect = Rect {
                x,
                y,
                width: 32.min(view.width() - x),
                height: 8.min(view.height() - y),
            };
            let mut tile = [0; 256];
            render::render_tile(model, view, rect, &mut tile).unwrap();
            for row in 0..rect.height {
                let from = (row * rect.width) as usize;
                let to = ((rect.y + row) * view.width() + rect.x) as usize;
                pixels[to..to + rect.width as usize]
                    .copy_from_slice(&tile[from..from + rect.width as usize]);
            }
        }
    }
    pixels
}

#[test]
fn tiled_primary_edges_match_full_coverage_sampling() {
    use nieuw_os_graphics::{
        blend, rounded_coverage,
        tokens::{component::button::RADIUS, dark},
        Rect as GraphicRect,
    };
    for (width, height, scale) in [(481, 183, 1), (640, 480, 2)] {
        let view = Viewport::new(width, height, scale).unwrap();
        let key = Layout::new(view).button(17);
        let r = GraphicRect::new(
            (key.x * scale) as i32,
            (key.y * scale) as i32,
            key.width * scale,
            key.height * scale,
        );
        let pixels = image(&Model::new(), view);
        let radius = RADIUS * scale;
        for dy in 0..r.height {
            let y = r.y + dy as i32;
            let face = blend(
                dark::COLOR_BUTTON_PRIMARY_BG_END,
                dark::COLOR_BUTTON_PRIMARY_BG_START,
                (255 * dy / (r.height - 1)) as u8,
            );
            // Both edges and their first straight column, clear of the label.
            for dx in (0..=radius).chain(r.width - radius - 1..r.width) {
                let x = r.x + dx as i32;
                let expected = blend(
                    face,
                    ORBITAAL_DARK.surface,
                    rounded_coverage(r, radius, x, y),
                );
                assert_eq!(
                    pixels[(y as u32 * width + x as u32) as usize],
                    expected,
                    "{x},{y}"
                );
            }
        }
    }
}

#[test]
fn orbitaal_primary_focus() {
    use nieuw_os_graphics::tokens::dark;
    for (width, height, scale) in [(320, 240, 1), (640, 480, 2)] {
        let view = Viewport::new(width, height, scale).unwrap();
        let mut model = Model::new();
        let layout = render::Layout::new(view);
        let rect = layout.button(17);
        let mid_x = (rect.x + rect.width / 2) * scale;
        let top_y = rect.y * scale;
        let index = (top_y * view.width() + mid_x) as usize;
        let default_pixels = image(&model, view);
        assert_eq!(
            default_pixels[(top_y * width + rect.x * scale) as usize],
            ORBITAAL_DARK.surface
        );
        assert_eq!(
            default_pixels[index],
            dark::COLOR_BUTTON_PRIMARY_BG_START & 0x00ff_ffff
        );
        let bottom = ((rect.y + rect.height) * scale - 1) * width + mid_x;
        assert_eq!(
            default_pixels[bottom as usize],
            dark::COLOR_BUTTON_PRIMARY_BG_END & 0x00ff_ffff
        );
        let digit = layout.button(0);
        let sample =
            |x, y| default_pixels[(((digit.y + y) * width + digit.x + x) * scale) as usize];
        let face = nieuw_os_graphics::blend(
            dark::COLOR_BUTTON_SECONDARY_BG,
            ORBITAAL_DARK.surface,
            (dark::COLOR_BUTTON_SECONDARY_BG >> 24) as u8,
        );
        assert_eq!(sample(digit.width - 12, digit.height - 4), face);
        assert_ne!(sample(12, 4), face);
        for _ in 0..19 {
            model.command(Command::Tab(false));
        }
        let focused_pixels = image(&model, view);
        assert_eq!(
            focused_pixels[index],
            dark::COLOR_BUTTON_PRIMARY_TEXT & 0x00ff_ffff
        );
    }
}

#[test]
fn high_contrast_preserves_calculation_selection_and_exact_default_pixels() {
    for (width, height, scale) in [(320, 240, 1), (640, 480, 2), (320, 484, 1), (640, 608, 2)] {
        let view = Viewport::new(width, height, scale).unwrap();
        let mut model = Model::new();
        type_text(&mut model, "2+3");
        model.command(Command::Evaluate);
        model.command(Command::SelectAll);
        let state = (
            model.expression().to_owned(),
            model.selection(),
            model.answer(),
            model.caret(),
            model.focus(),
            model.active(),
            model.notice(),
            model.evaluations(),
        );
        let default = image(&model, view);
        assert!(model.presented(model.generation()));
        let generation = model.generation();
        model.set_high_contrast(false);
        assert_eq!(model.generation(), generation);
        assert!(!model.paint_damage(view).intersects(0, 0, width, height));
        model.set_high_contrast(true);
        assert!(model.high_contrast());
        for (x, y) in [
            (0, 0),
            (width - 1, 0),
            (0, height - 1),
            (width - 1, height - 1),
        ] {
            assert!(model.paint_damage(view).intersects(x, y, 1, 1));
        }
        let contrast = image(&model, view);
        assert_ne!(default, contrast);
        for color in [0, 0xffffff, 0xffff00, 0x00ffff] {
            assert!(
                contrast.contains(&color),
                "Missing real role color {color:x}"
            );
        }
        assert_eq!(
            (
                model.expression().to_owned(),
                model.selection(),
                model.answer(),
                model.caret(),
                model.focus(),
                model.active(),
                model.notice(),
                model.evaluations()
            ),
            state
        );
        model.set_high_contrast(false);
        assert_eq!(image(&model, view), default);
    }
}

#[test]
fn selected_result_high_contrast_uses_legible_black_text_on_cyan_fill() {
    use nieuw_os_graphics::theme::HIGH_CONTRAST;
    for (width, height, scale) in [(320, 240, 1), (640, 480, 2), (320, 484, 1), (640, 608, 2)] {
        let view = Viewport::new(width, height, scale).unwrap();
        let mut model = Model::new();
        type_text(&mut model, "2+3");
        model.command(Command::Evaluate);
        model.command(Command::SelectResult);
        assert!(model.result_selected());
        model.set_high_contrast(true);
        let pixels = image(&model, view);
        let bounds = Layout::new(view).result_bounds(scale);
        let mut black_glyphs = 0;
        let mut cyan_background = 0;
        for y in (bounds.y * scale)..((bounds.y + bounds.height) * scale) {
            for x in (bounds.x * scale)..((bounds.x + bounds.width) * scale) {
                let pixel = pixels[(y * width + x) as usize];
                black_glyphs += u32::from(pixel == 0x000000);
                cyan_background += u32::from(pixel == HIGH_CONTRAST.accent_soft);
            }
        }
        assert!(
            black_glyphs > 0 && cyan_background > 0,
            "selected result contrast pixels missing"
        );
    }
}

fn contrast_ratio(foreground: u32, background: u32) -> f64 {
    let luminance = |color: u32| {
        let channel = |shift: u32| {
            let value = f64::from((color >> shift) & 255u32) / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
    };
    let a = luminance(foreground);
    let b = luminance(background);
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn high_contrast_role_pairs_exceed_text_and_focus_thresholds() {
    use nieuw_os_graphics::theme::{HIGH_CONTRAST as p, HIGH_CONTRAST_DANGER};
    for (foreground, background, minimum) in [
        (p.text, p.background, 7.0),
        (p.muted, p.background, 7.0),
        (HIGH_CONTRAST_DANGER, p.background, 7.0),
        (0, p.accent, 7.0),
        (0, p.accent_soft, 7.0),
        (p.border, p.background, 3.0),
        (p.accent, p.background, 3.0),
    ] {
        let ratio = contrast_ratio(foreground, background);
        assert!(
            ratio >= minimum,
            "Contrast {foreground:x}/{background:x}: {ratio}"
        );
    }
}

#[test]
fn high_contrast_hotkey_is_exact_and_never_toggles_on_release_or_repeat() {
    let mut model = Model::new();
    type_text(&mut model, "7/0");
    model.command(Command::Evaluate);
    let notice = model.notice();
    let evaluations = model.evaluations();
    let failures = model.failures();
    let chord = KeyboardEvent {
        key: PhysicalKey::H,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers {
            left_control: true,
            left_alt: true,
            ..Default::default()
        },
    };
    for action in [KeyAction::Release, KeyAction::Repeat, KeyAction::Pulse] {
        model.keyboard(KeyboardEvent { action, ..chord });
        assert!(!model.high_contrast());
    }
    for modifiers in [
        KeyboardModifiers {
            left_control: true,
            ..Default::default()
        },
        KeyboardModifiers {
            left_alt: true,
            ..Default::default()
        },
        KeyboardModifiers {
            left_shift: true,
            ..chord.modifiers
        },
        KeyboardModifiers {
            left_super: true,
            ..chord.modifiers
        },
    ] {
        model.keyboard(KeyboardEvent { modifiers, ..chord });
        assert!(!model.high_contrast());
    }
    model.keyboard(chord);
    assert!(model.high_contrast());
    assert_eq!(model.expression(), "7/0");
    assert_eq!(model.notice(), notice);
    assert_eq!(model.evaluations(), evaluations);
    assert_eq!(model.failures(), failures);
    for scale in [1, 2] {
        let pixels = image(
            &model,
            Viewport::new(320 * scale, 484 * scale, scale).unwrap(),
        );
        assert!(pixels.contains(&0xffb4b4), "Error must remain visible");
        assert!(
            !model.notice().label().is_empty(),
            "Error is not color-only"
        );
    }
    model.keyboard(chord);
    assert!(!model.high_contrast());
}

#[test]
fn proportional_formula_hit_testing_and_caret_follow_exact_visible_advances() {
    for scale in [1, 2] {
        let view = Viewport::new(320 * scale, 484 * scale, scale).unwrap();
        let layout = Layout::new(view);
        let font = Font::new(Size::Body, Weight::Regular, scale == 2);
        assert_ne!(font.advance('.'), font.advance('1'));
        let mut model = Model::new();
        type_text(&mut model, "1.1+(8/2)");
        let mut advance = 0u64;
        for caret in 0..=model.expression().len() {
            model.command(Command::Home(false));
            for _ in 0..caret {
                model.command(Command::Right(false));
            }
            assert_eq!(render::expression_start(&model, layout, scale), 0);
            let right = (layout.expression.x + layout.expression.width - 13) * scale;
            let total: u32 = model.expression().chars().map(|ch| font.advance(ch)).sum();
            let physical = right - total / 64 + (advance / 64) as u32;
            let logical = (physical + scale / 2) / scale;
            assert_eq!(
                render::expression_caret_at(&model, layout, scale, logical),
                caret
            );
            if caret < model.expression().len() {
                advance += u64::from(font.advance(model.expression().as_bytes()[caret] as char));
            }
        }
        assert_eq!(render::expression_caret_at(&model, layout, scale, 0), 0);
        assert_eq!(
            render::expression_caret_at(&model, layout, scale, u32::MAX),
            model.expression().len()
        );
        model.command(Command::Reset);
        type_text(&mut model, &"1.".repeat(128));
        let start = render::expression_start(&model, layout, scale);
        assert!(start > 0 && start < model.caret());
        assert_eq!(
            render::expression_caret_at(&model, layout, scale, layout.expression.x),
            start
        );
        assert_eq!(
            render::expression_caret_at(&model, layout, scale, u32::MAX),
            256
        );
        model.command(Command::Home(false));
        let end = render::expression_caret_at(&model, layout, scale, u32::MAX);
        assert!(end > 0 && end < 256);
    }
}

#[test]
fn selected_narrow_glyph_and_caret_use_same_pixel_edges_at_both_scales() {
    for scale in [1, 2] {
        let view = Viewport::new(320 * scale, 484 * scale, scale).unwrap();
        let layout = Layout::new(view);
        let font = Font::new(Size::Body, Weight::Regular, scale == 2);
        let mut model = Model::new();
        type_text(&mut model, "1.1");
        model.command(Command::Home(false));
        model.command(Command::Right(false));
        model.command(Command::Right(true));
        assert_eq!(model.selection(), 1..2);
        let pixels = image(&model, view);
        let origin = (layout.expression.x + layout.expression.width - 13) * scale
            - (font.advance('1') * 2 + font.advance('.')) / 64;
        let left = origin + font.advance('1') / 64;
        let right = origin + (font.advance('1') + font.advance('.')) / 64;
        let row =
            layout.expression.y * scale + (layout.expression.height * scale - font.height()) / 2;
        for x in left..right {
            assert_eq!(
                pixels[(row * view.width() + x) as usize],
                ORBITAAL_DARK.accent_soft
            );
        }
        assert_eq!(
            pixels[(row * view.width() + right) as usize],
            ORBITAAL_DARK.text
        );
        assert_eq!(
            pixels[(row * view.width() + left - 1) as usize],
            nieuw_os_graphics::tokens::dark::COLOR_SURFACE_INSET & 0x00ff_ffff
        );
    }
}

#[test]
fn longest_signed_answer_raster_uses_body_at_1x_and_title_at_2x() {
    use nieuw_os_graphics::{Canvas, Rect as GraphicRect};
    // Measured with the Inter atlas: at 1x the answer is 287 px at title size
    // against 272 px, so it falls back to body; at 2x it is 569 px against 576.
    for (width, height, scale, title_fits) in [(320, 484, 1, false), (640, 608, 2, true)] {
        let view = Viewport::new(width, height, scale).unwrap();
        let layout = Layout::new(view);
        let mut model = Model::new();
        type_text(&mut model, "-9999999999,999999999");
        model.command(Command::Evaluate);
        let answer = model.answer().unwrap().value.format();
        let body = Font::new(Size::Body, Weight::Semibold, scale == 2);
        let title = Font::new(Size::Title, Weight::Semibold, scale == 2);
        assert_eq!(
            title.measure(answer.as_str()) <= layout.width * scale,
            title_fits
        );
        let font = if title_fits { title } else { body };
        assert!(font.measure(answer.as_str()) <= layout.width * scale);
        let pixels = image(&model, view);
        let region = GraphicRect::new(
            (layout.x * scale) as i32,
            (layout.result_y * scale) as i32,
            layout.width * scale,
            font.height(),
        );
        let mut expected = vec![ORBITAAL_DARK.surface; (region.width * region.height) as usize];
        Canvas::new(region, &mut expected).unwrap().text(
            region.x + region.width as i32 - font.measure(answer.as_str()) as i32,
            region.y,
            answer.as_str(),
            font,
            ORBITAAL_DARK.text,
        );
        for row in 0..region.height {
            let actual = ((region.y as u32 + row) * width + region.x as u32) as usize;
            let from = (row * region.width) as usize;
            assert_eq!(
                &pixels[actual..actual + region.width as usize],
                &expected[from..from + region.width as usize]
            );
        }
    }
}

#[test]
fn paper_calculator_host_fixtures_use_the_real_bounded_renderer() {
    use std::io::Write;
    let Some(directory) = std::env::var_os("OS_CALCULATOR_RENDER_FIXTURE_DIRECTORY") else {
        return;
    };
    let directory = std::path::PathBuf::from(directory);
    for (width, height, scale) in [
        (320, 480, 1),
        (320, 484, 1),
        (640, 608, 2),
        (640, 968, 2),
        (320, 240, 1),
    ] {
        let view = Viewport::new(width, height, scale).unwrap();
        let mut model = Model::new();
        type_text(&mut model, "12,5 * (8 - 3)");
        model.command(Command::Evaluate);
        let pixels = image(&model, view);
        let path = directory.join(format!("calculator-{width}x{height}-s{scale}.ppm"));
        let mut file = std::fs::File::create_new(path).unwrap();
        write!(file, "P6\n{width} {height}\n255\n").unwrap();
        for color in pixels {
            file.write_all(&[(color >> 16) as u8, (color >> 8) as u8, color as u8])
                .unwrap();
        }
        file.sync_all().unwrap();
    }
}

fn assert_damage_covers_changes(before: &Model, after: &Model, view: Viewport) {
    let damage = after.paint_damage(view);
    for y in (0..view.height()).step_by(8) {
        for x in (0..view.width()).step_by(32) {
            let tile = Rect {
                x,
                y,
                width: 32.min(view.width() - x),
                height: 8.min(view.height() - y),
            };
            if !damage.intersects(x, y, tile.width, tile.height) {
                let mut old = [0; 256];
                let mut new = [0; 256];
                render::render_tile(before, view, tile, &mut old).unwrap();
                render::render_tile(after, view, tile, &mut new).unwrap();
                assert!(old == new, "changed pixels outside damage at {tile:?}");
            }
        }
    }
}

#[test]
fn damage_covers_selection_scroll_results_notices_and_each_button_transition() {
    for (width, height, scale) in [(320, 240, 1), (640, 480, 2), (768, 536, 1)] {
        let view = Viewport::new(width, height, scale).unwrap();
        let mut model = Model::new();
        assert!(model.presented(model.generation()));
        for command in [
            Command::Insert(b'2'),
            Command::Evaluate,
            Command::Insert(b'3'),
            Command::Home(false),
            Command::Right(true),
            Command::End(true),
            Command::Delete,
            Command::Evaluate,
            Command::Reset,
            Command::Tab(false),
            Command::Activate,
            Command::Tab(false),
            Command::Tab(true),
            Command::Tab(true),
        ] {
            let before = model.clone();
            model.command(command);
            assert_damage_covers_changes(&before, &model, view);
            assert!(model.presented(model.generation()));
        }
        for index in 0..20 {
            for (down, up) in [(false, false), (true, false), (false, true)] {
                let before = model.clone();
                model.pointer(Some(index), down, up);
                assert_damage_covers_changes(&before, &model, view);
                assert!(model.presented(model.generation()));
            }
        }
        for transition in 0..8 {
            let before = model.clone();
            match transition {
                0 => type_text(&mut model, &"1+".repeat(70)),
                1 => model.command(Command::Home(false)),
                2 => model.command(Command::End(true)),
                3 => model.cancel_focus(),
                4 => model.focus_gained(),
                5 => model.clipboard_notice(Notice::ClipboardUnavailable),
                6 => model.input_lost(),
                _ => model.command(Command::Delete),
            }
            assert_damage_covers_changes(&before, &model, view);
            assert!(model.presented(model.generation()));
        }
    }
}

#[test]
fn superseded_frames_and_rebind_cannot_acknowledge_away_pending_damage() {
    for scale in [1, 2] {
        let view = Viewport::new(320 * scale, 240 * scale, scale).unwrap();
        let mut model = Model::new();
        assert!(model.presented(model.generation()));
        let base = model.clone();
        model.pointer(Some(0), false, false);
        let partial = model.clone();
        let old_generation = model.generation();
        let button = Layout::new(view).button(0);
        assert!(model.paint_damage(view).intersects(
            button.x * scale,
            button.y * scale,
            button.width * scale,
            button.height * scale
        ));
        model.pointer(None, false, false);
        model.command(Command::Insert(b'8'));
        assert!(!model.presented(old_generation));
        assert!(!model.presented(model.generation() + 1));
        assert_damage_covers_changes(&base, &model, view);
        assert_damage_covers_changes(&partial, &model, view);
        assert!(model.paint_damage(view).intersects(
            button.x * scale,
            button.y * scale,
            button.width * scale,
            button.height * scale
        ));
        assert!(!model.paint_damage(view).intersects(0, 0, 1, 1));
        assert!(model.presented(model.generation()));
        assert!(!model
            .paint_damage(view)
            .intersects(0, 0, view.width(), view.height()));
        let previous = model.generation();
        model.force_full_repaint();
        assert!(!model.presented(previous));
        let full = model.paint_damage(view);
        assert!(full.intersects(0, 0, 1, 1));
        assert!(full.intersects(view.width() - 1, view.height() - 1, 1, 1));
        assert!(!full.intersects(view.width(), 0, 1, 1));
        assert!(!full.intersects(u32::MAX, u32::MAX, u32::MAX, u32::MAX));
        assert!(!full.intersects(0, 0, 0, 1));
        assert!(model.presented(model.generation()));
    }
}

#[test]
fn expression_hit_testing_uses_the_rendered_scroll_origin_at_both_scales() {
    for scale in [1, 2] {
        let view = Viewport::new(320 * scale, 240 * scale, scale).unwrap();
        let layout = Layout::new(view);
        let mut model = Model::new();
        type_text(&mut model, &"1234567890".repeat(12));
        let step = render::character_width(scale);
        let left = layout.expression.x + 12;
        let start = render::expression_start(&model, layout, scale);
        assert!(start > 0);
        for column in 0..5 {
            assert_eq!(
                render::expression_caret_at(&model, layout, scale, left + column * step),
                start + column as usize
            );
        }

        assert_eq!(render::expression_caret_at(&model, layout, scale, 0), start);
        assert_eq!(
            render::expression_caret_at(&model, layout, scale, left + step - 1),
            start + 1
        );
        assert_eq!(
            render::expression_caret_at(&model, layout, scale, u32::MAX),
            model.expression().len()
        );
        model.command(Command::Home(false));
        assert_eq!(render::expression_start(&model, layout, scale), 0);
        assert_eq!(render::expression_caret_at(&model, layout, scale, left), 0);
        model.command(Command::Reset);
        assert_eq!(
            render::expression_caret_at(&model, layout, scale, u32::MAX),
            0
        );
    }
}

#[test]
fn reverted_partial_scroll_and_noop_focus_regain_still_repaint_changed_pixels() {
    for scale in [1, 2] {
        let view = Viewport::new(320 * scale, 240 * scale, scale).unwrap();
        let mut model = Model::new();
        type_text(&mut model, &"1234567890".repeat(12));
        assert!(model.presented(model.generation()));
        model.command(Command::Home(false));
        let partial = model.clone();
        let superseded = model.generation();
        model.command(Command::End(false));
        assert!(!model.presented(superseded));
        assert_damage_covers_changes(&partial, &model, view);
        assert!(model.presented(model.generation()));
        for pointer in [true, false] {
            model.cancel_focus();
            assert!(model.presented(model.generation()));
            let inactive = model.clone();
            if pointer {
                model.pointer(None, false, false);
            } else {
                model.command(Command::Delete);
            }
            assert!(model.active());
            assert!(model.generation() > inactive.generation());
            assert_damage_covers_changes(&inactive, &model, view);
            assert!(model.presented(model.generation()));
        }
    }
}

#[test]
fn previous_result_caption_matches_the_compiled_locale_at_both_scales() {
    use nieuw_os_graphics::{theme::HIGH_CONTRAST, Canvas, Rect as GraphicRect};

    let caption = if cfg!(feature = "locale-nl") {
        "Vorig resultaat"
    } else {
        "Previous result"
    };
    for scale in [1, 2] {
        let view = Viewport::new(320 * scale, 484 * scale, scale).unwrap();
        let layout = Layout::new(view);
        let mut model = Model::new();
        model.set_high_contrast(true);
        type_text(&mut model, "2+3");
        model.command(Command::Evaluate);
        assert!(model.current());
        let current = image(&model, view);
        model.command(Command::Insert(b'+'));
        assert!(model.answer().is_some() && !model.current());
        let stale = image(&model, view);

        let top = (layout.result_y - 18) * scale;
        let width = view.width();
        let area = (top * width) as usize..(layout.result_y * scale * width) as usize;
        let mut expected = current[area.clone()].to_vec();
        let mut canvas =
            Canvas::new(GraphicRect::new(0, 0, width, 18 * scale), &mut expected).unwrap();
        let font = Font::new(Size::Small, Weight::Regular, scale == 2);
        canvas.text(
            (layout.x * scale) as i32,
            0,
            caption,
            font,
            HIGH_CONTRAST.muted,
        );
        assert!(current[area.clone()] != expected);
        assert!(stale[area] == expected);
    }
}

#[test]
fn system_contrast_wins_on_change_and_keeps_the_hotkey_choice_on_repeats() {
    let mut model = Model::new();
    let chord = KeyboardEvent {
        key: PhysicalKey::H,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers {
            left_control: true,
            left_alt: true,
            ..Default::default()
        },
    };
    model.system_appearance(true);
    assert!(model.high_contrast());
    // Ctrl+Alt+H stays a local choice while the system value repeats.
    model.keyboard(chord);
    assert!(!model.high_contrast());
    model.system_appearance(true);
    assert!(!model.high_contrast());
    // A changed system value replaces the local choice.
    model.system_appearance(false);
    assert!(!model.high_contrast());
    model.keyboard(chord);
    model.system_appearance(false);
    assert!(model.high_contrast());
    model.system_appearance(true);
    model.system_appearance(false);
    assert!(!model.high_contrast());
}

#[test]
fn base_changes_preserve_local_contrast_and_repaint_once_without_editing() {
    let view = Viewport::new(320, 484, 1).unwrap();
    let mut model = Model::new();
    type_text(&mut model, "12+5");
    model.command(Command::Evaluate);
    model.command(Command::SelectResult);
    model.system_theme(false, false);
    let dark = image(&model, view);
    model.set_high_contrast(true);
    let contrast = image(&model, view);
    model.system_theme(false, true);
    assert!(model.high_contrast());
    assert_eq!(image(&model, view), contrast);
    model.set_high_contrast(false);
    let light = image(&model, view);
    assert_ne!(light, dark);
    assert!(model.presented(model.generation()));
    let generation = model.generation();
    model.system_theme(false, true);
    assert_eq!(model.generation(), generation);
    assert!(!model.paint_damage(view).intersects(0, 0, 320, 484));
    model.system_theme(true, false);
    assert_eq!(model.generation(), generation + 1);
    assert!(model.paint_damage(view).intersects(0, 0, 1, 1));
    assert!(model.paint_damage(view).intersects(319, 483, 1, 1));
    assert_eq!(image(&model, view), contrast);
    model.set_high_contrast(false);
    assert_eq!(image(&model, view), dark);
    model.system_theme(true, true);
    assert_eq!(image(&model, view), light);
    model.system_appearance(true);
    assert!(!model.high_contrast());
    model.system_appearance(false);
    assert_eq!(image(&model, view), light);
    assert_eq!(model.expression(), "12+5");
    assert!(model.result_selected());
    assert_eq!(model.clipboard_selection(), "17");
    assert_eq!(model.evaluations(), 1);
}

#[test]
fn light_field_selection_key_states_and_error_use_the_generated_roles() {
    use nieuw_os_calculator::model::PasteError;
    use nieuw_os_graphics::{
        blend,
        theme::{rgb, ORBITAAL_LIGHT as p},
        tokens::light,
    };
    for (width, height, scale) in [
        (320, 240, 1),
        (320, 484, 1),
        (640, 608, 2),
        (640, 968, 2),
        (768, 536, 1),
    ] {
        let view = Viewport::new(width, height, scale).unwrap();
        let layout = Layout::new(view);
        let field = layout.expression;
        let digit = layout.button(0);
        let primary = layout.button(17);
        let at = |x: u32, y: u32| ((y * width + x) * scale) as usize;
        let top = |r: Rect| at(r.x + r.width / 2, r.y);
        let face = at(digit.x + digit.width - 12, digit.y + digit.height - 4);
        let mut model = Model::new();
        model.cancel_focus();
        model.system_theme(false, true);
        let idle = image(&model, view);
        assert_eq!(idle[0], p.surface);
        assert_eq!(idle[top(field)], rgb(light::HORIZON_LINE_STRONG));
        assert_eq!(
            idle[at(field.x + 12, field.y + 5)],
            rgb(light::COLOR_SURFACE_INSET)
        );
        assert_eq!(
            idle[top(primary)],
            rgb(light::COLOR_BUTTON_PRIMARY_BG_START)
        );
        assert_eq!(idle[face], rgb(light::COLOR_BUTTON_SECONDARY_BG));
        assert_eq!(model.paste_clipboard("9"), Err(PasteError::Inactive));
        assert!(!model.active());
        model.pointer(Some(0), false, false);
        let hover = light::COLOR_HOVER_STRONG;
        let hover_face = image(&model, view)[face];
        assert_eq!(hover_face, blend(hover, p.surface, (hover >> 24) as u8));
        assert!(contrast_ratio(p.text, hover_face) >= 4.5);
        model.pointer(Some(0), true, false);
        let pressed = image(&model, view);
        assert_eq!(pressed[face], rgb(light::COLOR_SURFACE_INSET));
        assert_eq!(pressed[top(digit)], p.accent);
        model.pointer(Some(0), false, true);
        assert_eq!(model.expression(), "7");
        model.pointer(Some(17), false, false);
        let hover_equals = image(&model, view)[top(primary)];
        assert_eq!(
            hover_equals,
            rgb(light::COLOR_BUTTON_PRIMARY_BG_HOVER_START)
        );
        assert!(contrast_ratio(rgb(light::COLOR_BUTTON_PRIMARY_TEXT), hover_equals) >= 4.5);
        type_text(&mut model, "/0");
        model.command(Command::Evaluate);
        assert!(matches!(model.notice(),Notice::Arithmetic(e) if e.kind == Kind::DivideByZero));
        let error = image(&model, view);
        assert!(
            error[at(0, layout.status_y)..at(0, layout.grid_y)].contains(&rgb(light::COLOR_DANGER))
        );
        model.command(Command::SelectAll);
        let selected = image(&model, view);
        let expression = &selected[at(0, field.y)..at(0, field.y + field.height)];
        assert!(expression.contains(&p.accent_soft));
        assert!(expression.contains(&p.text));
        assert!(contrast_ratio(p.text, p.accent_soft) >= 4.5);
        assert_eq!(model.selection(), 0..3);
    }
}

#[test]
fn history_tiles_show_successful_results_and_cover_focus_changes_at_both_scales() {
    use nieuw_os_graphics::{
        theme::rgb,
        tokens::{dark, light},
        Canvas, Rect as GraphicRect,
    };
    for (width, height, scale, light, contrast) in [
        (320, 240, 1, false, false),
        (328, 484, 1, true, false),
        (640, 608, 2, false, true),
    ] {
        let view = Viewport::new(width, height, scale).unwrap();
        let layout = Layout::new(view);
        let mut model = Model::new();
        model.system_theme(contrast, light);
        let last = layout.button(18);
        assert!(last.y + last.height <= layout.history.y);
        assert!(layout.history.y + layout.history.height <= height / scale);
        let empty = image(&model, view);
        for n in 1..=7 {
            model.command(Command::Reset);
            type_text(&mut model, &format!("{n}/3"));
            model.command(Command::Evaluate);
        }
        model.command(Command::Reset);
        type_text(&mut model, &format!("{}6*7", "0+".repeat(125)));
        model.command(Command::Evaluate);
        assert_eq!(model.recent_count(), 8);
        let filled = image(&model, view);
        let start = (layout.history.y * scale * width) as usize;
        assert_ne!(&filled[start..], &empty[start..]);
        model.command(Command::Reset);
        type_text(&mut model, "1/0");
        model.command(Command::Evaluate);
        assert_eq!(&image(&model, view)[start..], &filled[start..]);
        key(&mut model, PhysicalKey::H, false);
        assert_eq!(model.history_focus(), Some(0));
        let row = layout.history_action(&model, 0);
        let oldest = layout.history_action(&model, 7);
        assert!(oldest.y + oldest.height <= layout.history.y);
        assert!(oldest.height >= 24);

        // Compare the actual result glyphs in the first row with the atlas.
        let font = Font::new(Size::Body, Weight::Semibold, scale == 2);
        let x = (row.x + 12) * scale;
        let y = (row.y + (row.height - if row.height >= 48 { 44 } else { 22 }) / 2) * scale;
        let region = GraphicRect::new(x as i32, y as i32, font.measure("42"), font.height());
        let (surface, ink) = if contrast {
            (0, dark::contrast_increased::COLOR_TEXT)
        } else if light {
            (light::COLOR_SURFACE_INSET, light::COLOR_TEXT)
        } else {
            (dark::COLOR_SURFACE_INSET, dark::COLOR_TEXT)
        };
        let mut expected = vec![0; (region.width * region.height) as usize];
        let mut canvas = Canvas::new(region, &mut expected).unwrap();
        let pixels = image(&model, view);
        canvas.clear(rgb(surface));
        canvas.text(region.x, region.y, "42", font, rgb(ink));
        for dy in 3..region.height - 3 {
            let at = ((y + dy) * width + x) as usize;
            let from = (dy * region.width) as usize;
            assert_eq!(
                &pixels[at..at + region.width as usize],
                &expected[from..from + region.width as usize]
            );
        }
        assert!(model.presented(model.generation()));
        let before = model.clone();
        key(&mut model, PhysicalKey::Down, false);
        assert_damage_covers_changes(&before, &model, view);
        assert!(!model.paint_damage(view).intersects(0, 0, 1, 1));
    }
}

#[test]
fn tab_reaches_both_panels_and_escape_returns_to_the_visible_opener() {
    use PhysicalKey::*;
    for (width, height, scale) in [(320, 183, 1), (320, 240, 1), (640, 480, 2)] {
        let view = Viewport::new(width, height, scale).unwrap();
        let layout = Layout::new(view);
        let mut m = Model::new();
        type_text(&mut m, "12");
        for (memory, bounds, activation) in [
            (true, layout.memory_button(), Space),
            (false, layout.history_button(), Enter),
        ] {
            assert!(m.presented(m.generation()));
            let before = m.clone();
            key(&mut m, Tab, true);
            let opener = m.focus();
            assert_eq!(opener, if memory { 22 } else { 21 });
            assert_damage_covers_changes(&before, &m, view);
            let (old, new) = (image(&before, view), image(&m, view));
            assert!(old.iter().zip(new.iter()).enumerate().any(|(i, (a, b))| {
                let i = i as u32;
                a != b && bounds.contains((i % width) / scale, (i / width) / scale)
            }));
            key(&mut m, activation, false);
            assert_eq!(m.history_focus(), Some(0));
            assert_eq!(m.memory_open(), memory);
            key(&mut m, Escape, false);
            assert_eq!(m.history_focus(), None);
            assert_eq!(m.focus(), opener);
            assert_eq!(m.expression(), "12");
            assert_eq!(m.evaluations(), 0);
        }
    }
}

#[test]
fn wide_panels_leave_the_keypad_visible_and_repaint_rows_at_both_scales() {
    for scale in [1, 2] {
        let view = Viewport::new(801 * scale, 470 * scale, scale).unwrap();
        let layout = Layout::new(view);
        let mut model = Model::new();
        type_text(&mut model, "12");
        model.command(Command::Evaluate);
        for opener in [PhysicalKey::H, PhysicalKey::M] {
            let before = image(&model, view);
            key(&mut model, opener, false);
            let narrow = Layout::new(Viewport::new(800 * scale, 470 * scale, scale).unwrap());
            assert_eq!(narrow.history_action(&model, 0).x, narrow.expression.x);
            let row = layout.history_action(&model, 0);
            assert!(row.x >= layout.expression.x + layout.expression.width + 22);
            let after = image(&model, view);
            let button = layout.button(1);
            for (i, (&a, &b)) in before.iter().zip(&after).enumerate() {
                let i = i as u32;
                if button.contains(i % view.width() / scale, i / view.width() / scale) {
                    assert_eq!(a, b);
                }
            }
            assert!(model.presented(model.generation()));
            let focused = model.clone();
            key(&mut model, PhysicalKey::Tab, false);
            assert_damage_covers_changes(&focused, &model, view);
            key(&mut model, PhysicalKey::Escape, false);
        }
    }
}
