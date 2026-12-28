//! The memory of Calculator: values that stay while the expression changes.
use nieuw_os_calculator::{
    model::{Command, Model, Notice, MEMORY_CAPACITY},
    render::{Layout, Viewport},
};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

fn write(model: &mut Model, formula: &str) {
    model.command(Command::Reset);
    for byte in formula.bytes() {
        model.command(Command::Insert(byte));
    }
}
fn press(model: &mut Model, key: PhysicalKey, control: bool) {
    model.keyboard(KeyboardEvent {
        key,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers {
            left_control: control,
            ..Default::default()
        },
    });
}
fn values(model: &Model) -> Vec<String> {
    (0..model.memory_count())
        .map(|row| {
            let answer = model.memory_value(row).unwrap();
            let sign = if answer.rounded { "~" } else { "" };
            format!("{sign}{}", answer.value.format().as_str())
        })
        .collect()
}

#[test]
fn a_calculation_without_an_answer_leaves_the_memory_as_it_is() {
    for memory in [None, Some("5")] {
        for (formula, key) in [
            ("1/0", PhysicalKey::P),
            ("1/0", PhysicalKey::Q),
            ("2+", PhysicalKey::M),
            ("", PhysicalKey::P),
        ] {
            let mut model = Model::new();
            if let Some(value) = memory {
                write(&mut model, value);
                model.command(Command::MemoryStore);
            }
            let before = values(&model);
            write(&mut model, formula);
            press(&mut model, key, true);
            assert_eq!(values(&model), before, "{formula}");
            assert!(matches!(model.notice(), Notice::Arithmetic(_)));
            assert_eq!(model.expression(), formula);
        }
    }
    // From the panel the reason is in view: the panel closes.
    let mut model = Model::new();
    write(&mut model, "1/0");
    press(&mut model, PhysicalKey::M, false);
    assert!(model.memory_open() && model.history_focus() == Some(0));
    press(&mut model, PhysicalKey::Enter, false);
    assert_eq!(model.history_focus(), None);
    assert!(matches!(model.notice(), Notice::Arithmetic(_)));
}

#[test]
fn adding_and_subtracting_change_the_newest_value_and_stay_exact() {
    let mut model = Model::new();
    write(&mut model, "7");
    model.command(Command::MemoryStore);
    write(&mut model, "1/3");
    model.command(Command::MemoryStore);
    assert_eq!(values(&model), ["~0,333333333", "7"]);
    model.command(Command::MemoryAdd);
    model.command(Command::MemoryAdd);
    assert_eq!(values(&model), ["1", "7"]);
    write(&mut model, "2*3");
    model.command(Command::MemorySubtract);
    assert_eq!(values(&model), ["-5", "7"]);
    // Clearing the calculation is not clearing the memory.
    model.command(Command::Reset);
    model.command(Command::Undo);
    assert_eq!(values(&model), ["-5", "7"]);
    model.command(Command::MemoryClear);
    assert_eq!(model.memory_count(), 0);
    // With nothing in memory, M- starts from zero.
    write(&mut model, "4");
    model.command(Command::MemorySubtract);
    assert_eq!(values(&model), ["-4"]);
}

#[test]
fn a_value_that_was_rounded_never_becomes_exact() {
    let mut model = Model::new();
    write(&mut model, "1/9999999999/7");
    model.command(Command::MemoryStore);
    let answer = model.memory_value(0).unwrap();
    assert!(answer.rounded && answer.fraction.is_none());
    write(&mut model, "1");
    model.command(Command::MemoryAdd);
    assert!(model.memory_value(0).unwrap().rounded);
}

#[test]
fn a_sum_out_of_range_changes_nothing() {
    let mut model = Model::new();
    write(&mut model, "9999999999");
    model.command(Command::MemoryStore);
    model.command(Command::MemoryAdd);
    assert_eq!(values(&model), ["9999999999"]);
    assert!(matches!(model.notice(), Notice::Arithmetic(_)));
}

#[test]
fn a_value_comes_back_at_the_caret() {
    let mut model = Model::new();
    for value in ["12", "2-5"] {
        write(&mut model, value);
        model.command(Command::MemoryStore);
    }
    write(&mut model, "8*");
    press(&mut model, PhysicalKey::M, false);
    press(&mut model, PhysicalKey::Enter, false);
    assert_eq!(model.expression(), "8*(-3)");
    assert_eq!((model.history_focus(), model.memory_count()), (None, 2));
    model.command(Command::Undo);
    assert_eq!(model.expression(), "8*");
    press(&mut model, PhysicalKey::M, false);
    press(&mut model, PhysicalKey::Down, false);
    press(&mut model, PhysicalKey::Enter, false);
    assert_eq!(model.expression(), "8*12");
    // Without room nothing changes, and the reason stands there.
    let full = "1".repeat(256);
    write(&mut model, &full);
    press(&mut model, PhysicalKey::M, false);
    press(&mut model, PhysicalKey::Enter, false);
    assert_eq!(model.expression(), full);
    assert_eq!(model.notice(), Notice::TooLong);
}

#[test]
fn a_full_memory_refuses_and_one_value_can_go() {
    let mut model = Model::new();
    for value in 0..MEMORY_CAPACITY + 1 {
        write(&mut model, &value.to_string());
        press(&mut model, PhysicalKey::M, true);
    }
    assert_eq!(model.notice(), Notice::MemoryFull);
    assert_eq!(values(&model), ["7", "6", "5", "4", "3", "2", "1", "0"]);
    press(&mut model, PhysicalKey::M, false);
    press(&mut model, PhysicalKey::Down, false);
    press(&mut model, PhysicalKey::Delete, false);
    assert_eq!(values(&model), ["7", "5", "4", "3", "2", "1", "0"]);
    for _ in 0..MEMORY_CAPACITY {
        press(&mut model, PhysicalKey::Delete, false);
    }
    // The keyboard is on Store now; Delete removes values only.
    assert_eq!(values(&model), ["7"]);
}

#[test]
fn history_and_memory_open_beside_each_other() {
    let mut model = Model::new();
    write(&mut model, "6");
    model.command(Command::Evaluate);
    press(&mut model, PhysicalKey::H, false);
    assert!(!model.memory_open());
    press(&mut model, PhysicalKey::M, false);
    assert!(model.memory_open() && model.history_focus() == Some(0));
    press(&mut model, PhysicalKey::M, false);
    assert_eq!(model.history_focus(), None);
    press(&mut model, PhysicalKey::M, false);
    press(&mut model, PhysicalKey::H, false);
    assert!(!model.memory_open() && model.history_focus() == Some(0));
    press(&mut model, PhysicalKey::Escape, false);
    assert_eq!(model.history_focus(), None);
}

#[test]
fn every_part_of_the_panel_can_be_pressed_and_none_overlap() {
    for (width, height) in [(320, 240), (320, 484), (640, 600)] {
        let layout = Layout::new(Viewport::new(width, height, 1).unwrap());
        for y in layout.history.y..layout.history.y + layout.history.height {
            let hits = (0..width).filter_map(|x| layout.bar_hit(x, y));
            assert_eq!(hits.collect::<std::collections::BTreeSet<_>>().len(), 2);
        }
        for count in [0, 1, MEMORY_CAPACITY] {
            let mut model = Model::new();
            write(&mut model, "3");
            for _ in 0..count {
                model.command(Command::MemoryStore);
            }
            press(&mut model, PhysicalKey::M, false);
            let rows: Vec<_> = (0..count + 4 + usize::from(count != 0))
                .map(|index| layout.history_action(&model, index))
                .collect();
            for (i, a) in rows.iter().enumerate() {
                assert!(a.width >= 24 && a.height >= 24, "{i} {a:?}");
                assert!(a.x + a.width <= width && a.y + a.height <= height);
                for b in &rows[i + 1..] {
                    assert!(
                        a.x + a.width <= b.x
                            || b.x + b.width <= a.x
                            || a.y + a.height <= b.y
                            || b.y + b.height <= a.y,
                        "{a:?} {b:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_third_comes_back_as_a_third() {
    for (formula, back, thrice) in [("1/3", "(1/3)", "1"), ("0-2/3", "(-2/3)", "-2")] {
        let mut model = Model::new();
        write(&mut model, formula);
        press(&mut model, PhysicalKey::M, true);
        model.command(Command::Reset);
        press(&mut model, PhysicalKey::M, false);
        press(&mut model, PhysicalKey::Enter, false);
        assert_eq!(model.expression(), back);
        for byte in "*3".bytes() {
            model.command(Command::Insert(byte));
        }
        press(&mut model, PhysicalKey::M, true);
        assert_eq!(values(&model)[0], thrice);
    }
}

#[test]
fn a_value_comes_back_while_the_result_is_selected() {
    let mut model = Model::new();
    write(&mut model, "5");
    press(&mut model, PhysicalKey::M, true);
    press(&mut model, PhysicalKey::Enter, false);
    model.command(Command::SelectResult);
    assert!(model.result_selected());
    press(&mut model, PhysicalKey::M, false);
    press(&mut model, PhysicalKey::Enter, false);
    assert_eq!(model.expression(), "55");
    assert_eq!(model.notice(), Notice::None);
}

#[test]
fn a_reason_goes_when_the_next_command_works() {
    let mut model = Model::new();
    write(&mut model, "5");
    for _ in 0..=MEMORY_CAPACITY {
        press(&mut model, PhysicalKey::M, true);
    }
    assert_eq!(model.notice(), Notice::MemoryFull);
    press(&mut model, PhysicalKey::L, true);
    assert_eq!((model.memory_count(), model.notice()), (0, Notice::None));
}

#[test]
fn a_held_key_or_button_never_reaches_another_value() {
    let mut model = Model::new();
    for value in ["1", "2", "3"] {
        write(&mut model, value);
        press(&mut model, PhysicalKey::M, true);
    }
    press(&mut model, PhysicalKey::M, false);
    model.pointer(Some(1), true, false);
    press(&mut model, PhysicalKey::Delete, false);
    assert_eq!(values(&model), ["3", "1"]);
    model.keyboard(KeyboardEvent {
        key: PhysicalKey::Delete,
        action: KeyAction::Repeat,
        modifiers: KeyboardModifiers::default(),
    });
    assert_eq!(values(&model), ["3", "1"]);
    model.pointer(Some(1), false, true);
    assert_eq!(model.expression(), "3");
    assert_eq!(model.history_focus(), Some(1));
}

#[test]
fn memory_and_formula_steps_share_one_branch_without_restoring_calculations() {
    let mut m = Model::new();
    write(&mut m, "5");
    press(&mut m, PhysicalKey::M, true);
    m.command(Command::Insert(b'0'));
    press(&mut m, PhysicalKey::P, true);
    assert_eq!(values(&m), ["55"]);
    press(&mut m, PhysicalKey::Z, true);
    assert_eq!(values(&m), ["5"]);
    assert_eq!(m.expression(), "50");
    press(&mut m, PhysicalKey::M, false);
    press(&mut m, PhysicalKey::Z, true);
    assert_eq!(m.expression(), "50", "a panel never edits hidden text");
    press(&mut m, PhysicalKey::Escape, false);
    m.command(Command::Undo);
    assert_eq!(m.expression(), "5");
    m.command(Command::Undo);
    assert_eq!(m.memory_count(), 0);
    for _ in 0..3 {
        m.command(Command::Redo);
    }
    assert_eq!(m.expression(), "50");
    assert_eq!(values(&m), ["55"]);
    m.command(Command::Undo);
    m.command(Command::MemorySubtract);
    assert_eq!(values(&m), ["-45"]);
    assert!(!m.can_redo());
    assert_eq!(m.recent_count(), 0);
}

#[test]
fn a_panel_can_restore_exact_values_after_delete_and_clear() {
    let mut m = Model::new();
    for formula in ["1/3", "2", "3", "4", "5", "6", "7", "8"] {
        write(&mut m, formula);
        m.command(Command::MemoryStore);
    }
    let before = values(&m);
    press(&mut m, PhysicalKey::M, false);
    press(&mut m, PhysicalKey::Tab, false);
    press(&mut m, PhysicalKey::Delete, false);
    assert_eq!(m.memory_count(), 7);
    press(&mut m, PhysicalKey::L, true);
    assert!(values(&m).is_empty());
    press(&mut m, PhysicalKey::Z, true);
    assert_eq!(m.memory_count(), 7);
    press(&mut m, PhysicalKey::Z, true);
    assert_eq!(values(&m), before);
    assert!(m.memory_value(7).unwrap().fraction.is_some());
    m.command(Command::MemoryStore); // full: must not truncate redo
    press(&mut m, PhysicalKey::Y, true);
    assert_eq!(m.memory_count(), 7);
    press(&mut m, PhysicalKey::Y, true);
    assert!(values(&m).is_empty());
}

#[test]
fn eviction_never_splits_a_memory_step() {
    let mut m = Model::new();
    write(&mut m, "1");
    for i in 0..80 {
        m.command(Command::MemoryAdd);
        if i % 3 == 0 {
            m.command(Command::Insert(b' '));
        }
    }
    for _ in 0..3 {
        let mut count = 0;
        while m.can_undo() {
            let before = values(&m);
            let expression = m.expression().to_owned();
            m.command(Command::Undo);
            assert_ne!(before == values(&m), expression == m.expression());
            count += 1;
        }
        assert!(count >= 10);
        for _ in 0..count {
            m.command(Command::Redo);
        }
        assert_eq!(values(&m), ["80"]);
        assert!(!m.can_redo());
    }
}

#[test]
fn held_panel_keys_cannot_edit_the_formula_after_close() {
    use PhysicalKey::*;
    for panel in [M, H] {
        let mut model = Model::new();
        write(&mut model, "123");
        model.command(Command::Evaluate);
        press(&mut model, M, true);
        press(&mut model, Home, false);
        press(&mut model, panel, false);
        // Panel navigation takes one step per press, even when held.
        for (key, row) in [(Down, 1), (Up, 0)] {
            press(&mut model, key, false);
            model.keyboard(KeyboardEvent {
                key,
                action: KeyAction::Repeat,
                modifiers: KeyboardModifiers::default(),
            });
            assert_eq!(model.history_focus(), Some(row));
        }
        press(&mut model, Delete, false);
        press(&mut model, Digit4, false);
        press(&mut model, Escape, false);
        assert!(model.history_focus().is_none());
        for key in [Delete, Digit4] {
            model.keyboard(KeyboardEvent {
                key,
                action: KeyAction::Repeat,
                modifiers: KeyboardModifiers::default(),
            });
            assert_eq!(model.expression(), "123");
        }
        if panel == M {
            assert!(values(&model).is_empty());
            press(&mut model, Z, true);
            assert_eq!(values(&model), ["123"]);
        }
        model.keyboard(KeyboardEvent {
            key: Digit4,
            action: KeyAction::Release,
            modifiers: KeyboardModifiers::default(),
        });
        press(&mut model, Digit4, false);
        model.keyboard(KeyboardEvent {
            key: Digit4,
            action: KeyAction::Repeat,
            modifiers: KeyboardModifiers::default(),
        });
        assert_eq!(model.expression(), "44123");
    }
}

#[test]
fn opening_a_panel_ends_formula_repeats_until_a_fresh_press() {
    use PhysicalKey::*;
    for panel in [M, H] {
        let mut model = Model::new();
        press(&mut model, Digit5, false);
        press(&mut model, panel, false);
        assert!(model.history_focus().is_some());
        press(&mut model, Escape, false);
        let repeat = KeyboardEvent {
            key: Digit5,
            action: KeyAction::Repeat,
            modifiers: KeyboardModifiers::default(),
        };
        model.keyboard(repeat);
        assert_eq!(model.expression(), "5");
        press(&mut model, Digit5, false);
        model.keyboard(repeat);
        assert_eq!(model.expression(), "555");
    }
}
