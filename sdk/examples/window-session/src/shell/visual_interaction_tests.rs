use super::*;
fn press(s: &mut Shell, key: PhysicalKey) -> Command {
    s.key(
        KeyboardEvent {
            key,
            action: KeyAction::Press,
            modifiers: Default::default(),
        },
        1280,
        720,
        1,
    )
    .command
}
#[test]
fn menu_detail_never_underflows_on_narrow_panels() {
    let shell = Shell::new(false);
    for scale in [1, 2] {
        for width in [0u32, 1, 47, 48, 95] {
            let panel = Rect::new(0, 0, width * scale, 100 * scale);
            let detail = shell.menu_detail_bounds(panel, scale);
            assert_eq!(detail.width, width.saturating_sub(48) * scale);
        }
    }
}
#[test]
fn search_controls_collapse_without_wrapping_on_narrow_panels() {
    let mut shell = Shell::new(false);
    shell.open(Page::Search);
    for scale in [1, 2] {
        for width in [1u32, 48, 71, 72, 73, 120] {
            let controls = shell.controls(width * scale, 720 * scale, scale);
            assert!(controls[0].is_some() && controls[1].is_some());
            for control in controls.into_iter().flatten() {
                assert_eq!(control.bounds.width, width.saturating_sub(72) * scale);
            }
        }
    }
}

#[test]
fn compact_search_keeps_the_first_action_and_notice_clear_of_the_keyboard() {
    for s in [1, 2] {
        for h in [500, 520, 521, 540, 720, 900] {
            let (w, h) = (800 * s, h * s);
            let mut shell = Shell::new(false);
            shell.open(Page::Search);
            shell.keyboard = Some(Layout::Abc);
            let p = shell.panel(w, h, s);
            let close = search_close(p, s);
            let rows = shell.controls(w, h, s);
            assert!(rows[1].is_some());
            let mut bottom = close.y as u32 + close.height;
            for row in rows.into_iter().flatten() {
                let r = row.bounds;
                assert!(r.y as u32 >= bottom);
                bottom = r.y as u32 + r.height;
            }
            assert!(bottom + 26 * s <= p.y as u32 + p.height);
            assert!(
                p.y as u32 + p.height + 44 * s
                    <= shell.keyboard(w, h, s).unwrap().bounds().y as u32
            );
            let xy = (close.x as u32 + 22 * s, close.y as u32 + 22 * s);
            shell.mouse(xy, true, true, w, h, s);
            shell.mouse(xy, false, false, w, h, s);
            assert_eq!(shell.page(), Page::Desktop);
            assert!(shell.keyboard(w, h, s).is_none());
        }
    }
}

#[test]
fn search_field_click_edits_and_enter_launches_current_result() {
    let mut shell = Shell::new(false);
    shell.open(Page::Search);
    let field = shell.controls(1280, 720, 1)[0].unwrap();
    let point = ((field.bounds.x + 8) as u32, (field.bounds.y + 8) as u32);
    assert_eq!(
        shell.mouse(point, true, true, 1280, 720, 1).command,
        Command::None
    );
    assert_eq!(
        shell.mouse(point, false, false, 1280, 720, 1).command,
        Command::None
    );
    assert_eq!(shell.page(), Page::Search);
    for key in [PhysicalKey::R, PhysicalKey::E, PhysicalKey::K] {
        press(&mut shell, key);
    }
    assert_eq!(shell.query(), "rek");
    assert_eq!(press(&mut shell, PhysicalKey::Enter), Command::Activate(1));
    assert_eq!(shell.page(), Page::Desktop);
}
#[test]
fn session_rows_shut_down_and_restart() {
    let mut shell = Shell::new(false);
    shell.open(Page::Session);
    for (row, command) in [(3, Command::Shutdown), (4, Command::Restart)] {
        shell.focus = row;
        assert_eq!(press(&mut shell, PhysicalKey::Enter), command);
    }
}
#[test]
fn search_result_for_a_closed_app_does_not_activate_it() {
    let mut shell = Shell::new(false);
    shell.closed[1] = true;
    shell.open(Page::Search);
    for key in [PhysicalKey::R, PhysicalKey::E, PhysicalKey::K] {
        press(&mut shell, key);
    }
    assert_eq!(press(&mut shell, PhysicalKey::Enter), Command::None);
    assert_eq!(shell.page(), Page::Search);
    assert_eq!(shell.notice.as_str(), UI.closed());
}
#[test]
fn search_tab_reaches_results_and_reverse_tab_returns_to_field() {
    let mut shell = Shell::new(false);
    shell.open(Page::Search);
    assert_eq!(shell.focus, 0);
    press(&mut shell, PhysicalKey::Tab);
    assert_eq!(shell.focus, 1);
    shell.key(
        KeyboardEvent {
            key: PhysicalKey::Tab,
            action: KeyAction::Press,
            modifiers: ui_core::KeyboardModifiers {
                left_shift: true,
                ..Default::default()
            },
        },
        1280,
        720,
        1,
    );
    assert_eq!(shell.focus, 0);
    assert_eq!(press(&mut shell, PhysicalKey::Enter), Command::Activate(0));
}
#[test]
fn header_zones_open_search_and_session_only() {
    // The status band between them belongs to the Alt+N panel
    // (Scene::desktop_control_at); the shell consumes a stray press there.
    for (w, h, sc) in [(800, 500, 1), (1280, 720, 1), (1920, 1080, 2)] {
        for (x, page, changed) in [
            (179 * sc, Page::Search, true),
            (180 * sc, Page::Desktop, false),
            (299 * sc, Page::Desktop, false),
            (w - 100 * sc, Page::Desktop, false),
            (w - 60 * sc + 1, Page::Session, true),
            (w - 1, Page::Session, true),
        ] {
            let mut shell = Shell::new(false);
            let effect = shell.mouse((x, 20 * sc), true, true, w, h, sc);
            assert_eq!(
                (
                    effect.consumed,
                    effect.changed,
                    effect.command,
                    shell.page()
                ),
                (true, changed, Command::None, page),
                "x={x} at {w}x{h}@{sc}"
            );
        }
    }
}
#[test]
fn repeat_moves_focus_but_never_activates() {
    let repeat = |s: &mut Shell, key| {
        s.key(
            KeyboardEvent {
                key,
                action: KeyAction::Repeat,
                modifiers: Default::default(),
            },
            1280,
            720,
            1,
        )
    };
    let mut shell = Shell::new(false);
    shell.open(Page::Search);
    // A held Tab keeps moving focus (B8 keeps navigation repeat).
    repeat(&mut shell, PhysicalKey::Tab);
    assert_eq!(shell.focus, 1);
    // A repeated Enter is consumed without activating or leaving the page.
    let effect = repeat(&mut shell, PhysicalKey::Enter);
    assert_eq!(effect, Effect::take(true, Command::None));
    assert_eq!(shell.page(), Page::Search);
    assert_eq!(shell.focus, 1);
}
