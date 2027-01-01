//! Every text of the window is whole and readable, in every language, size and theme.
use nieuw_os_calculator::{
    decimal,
    model::{Command, Model, Notice, LABELS},
    render::{render_tile, Layout, Rect, Viewport},
};
use nieuw_os_graphics::probe;
use std::collections::BTreeSet;
mod semantics;

/// The least size, the one below which the keys stand at the side, a taller one that has room at both scales, the sizes where the
/// layout changes, that of a large screen and a wider one.
const SIZES: [(u32, u32); 7] = [
    (320, 183),
    (320, 240),
    (320, 500),
    (320, 268),
    (320, 360),
    (320, 594),
    (640, 484),
];
/// Display and text size. A display at 2 and letters of 200 percent draw the same.
const SCALES: [(u32, u16); 5] = [(1, 100), (2, 100), (1, 125), (1, 150), (2, 150)];
const THEMES: [(bool, bool); 3] = [(false, false), (false, true), (true, false)];

fn draw(model: &Model, view: Viewport) {
    let mut out = [0; 32 * 8];
    for y in (0..view.height()).step_by(8) {
        for x in (0..view.width()).step_by(32) {
            let (width, height) = (32.min(view.width() - x), 8.min(view.height() - y));
            let tile = Rect {
                x,
                y,
                width,
                height,
            };
            render_tile(model, view, tile, &mut out).unwrap();
        }
    }
}
fn typed(formula: &str) -> Model {
    let mut model = Model::new();
    for byte in formula.bytes() {
        model.command(Command::Insert(byte));
    }
    model
}
fn states() -> Vec<(String, Model)> {
    let mut states = vec![("start".into(), Model::new())];
    let long = "123456789012*98765432109876";
    for formula in [
        "2+3",
        "1/3",
        long,
        "8/0",
        "2+",
        "(2",
        ")",
        "9999999999999999999999*99999999999999",
    ] {
        states.push((formula.into(), typed(formula)));
        let mut done = typed(formula);
        done.command(Command::Evaluate);
        states.push((format!("{formula} ="), done.clone()));
        done.command(Command::SelectResult);
        states.push((format!("{formula} = selected"), done));
    }
    let failed = {
        use decimal::Kind::*;
        [
            Empty,
            Syntax,
            DivideByZero,
            Range,
            TooLong,
            Nesting,
            Unsupported,
        ]
    };
    let failed = failed.map(|kind| Notice::Arithmetic(decimal::Error { kind, position: 0 }));
    use Notice::*;
    let others = [
        TooLong,
        InputLost,
        ClipboardCopied,
        ClipboardEmpty,
        ClipboardSelection,
        ClipboardTooLong,
        ClipboardUnavailable,
        ClipboardUnsupported,
        MemoryFull,
    ];
    for notice in failed.into_iter().chain(others) {
        let mut model = typed("12+34");
        model.clipboard_notice(notice);
        states.push((format!("{notice:?}"), model));
    }
    let mut undone = typed("12+34");
    undone.command(Command::Undo);
    states.push(("undo and redo".into(), undone.clone()));
    for _ in 0..5 {
        undone.command(Command::Undo);
    }
    states.push(("redo".into(), undone));
    // Every key and the history, each with the keyboard on it.
    let mut model = Model::new();
    let mut empty = model.clone();
    empty.pointer(Some(LABELS.len()), true, false);
    empty.pointer(Some(LABELS.len()), false, true);
    states.push(("empty history".into(), empty));
    for formula in ["2+3", "1/3", long, "4", "5", "6", "7*8", "9-10"] {
        for byte in formula.bytes() {
            model.command(Command::Insert(byte));
        }
        model.command(Command::Evaluate);
        model.command(Command::Reset);
    }
    states.push(("history".into(), model.clone()));
    let mut older = model.clone();
    older.command(Command::RecallOlder);
    states.push(("recall".into(), older));
    // The button of the history comes after the keys.
    let button = LABELS.len();
    for key in 0..=button {
        let mut held = model.clone();
        held.pointer(Some(key), true, false);
        states.push((format!("button {key}"), held));
        model.command(Command::Tab(false));
        states.push((format!("tab {key}"), model.clone()));
    }
    model.pointer(Some(button), true, false);
    model.pointer(Some(button), false, true);
    for row in 0..10 {
        assert!(model.history_focus().is_some());
        states.push((format!("history row {row}"), model.clone()));
        model.command(Command::Tab(false));
    }
    let mut warning = model.clone();
    warning.pointer(Some(warning.recent_count()), true, false);
    warning.pointer(Some(warning.recent_count()), false, true);
    assert!(warning.clearing_history());
    states.push(("clear warning".into(), warning));
    // The memory: empty, one value, and full with the keyboard on every row and button.
    for count in [0, 1, 8] {
        let mut model = Model::new();
        for formula in ["0", "2+3", "1/3", "-9999999999.123456789"]
            .iter()
            .cycle()
            .take(count)
        {
            model.command(Command::Reset);
            for byte in formula.bytes() {
                model.command(Command::Insert(byte));
            }
            model.command(Command::MemoryStore);
        }
        model.command(Command::Reset);
        assert_eq!(model.memory_count(), count);
        states.push((format!("{count} in memory"), model.clone()));
        model.pointer(Some(button + 1), true, false);
        model.pointer(Some(button + 1), false, true);
        for row in 0..count + 5 {
            assert!(model.memory_open() && model.history_focus().is_some());
            states.push((
                if row == 0 {
                    format!("{count} in memory, open")
                } else {
                    format!("tab {row} of {count} in memory")
                },
                model.clone(),
            ));
            model.command(Command::Tab(false));
        }
    }
    states
}

#[test]
fn every_text_is_whole_and_readable() {
    let states = states();
    let mut wrong = BTreeSet::new();
    probe::in_every_language(|tag| {
        // Language selection is process-wide. Check rounding under each stable
        // language before drawing the rest of the window in that language.
        rounding_stays_visible_when_selection_and_copy_replace_the_status(tag);
        // Adjacent states often have similar cost. Join both lanes before changing the language.
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| check_states(tag, &states, 0));
            wrong.extend(check_states(tag, &states, 1));
            wrong.extend(worker.join().unwrap());
        });
    });
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

fn check_states(tag: &str, states: &[(String, Model)], first: usize) -> BTreeSet<String> {
    let mut wrong = BTreeSet::new();
    // The width decides whether a word fits: the narrowest in all three layouts.
    for (width, height) in &SIZES[..if tag == "en" { 7 } else { 3 }] {
        for (display, percent) in SCALES {
            // Letters and room grow together, so between the steps only the rounding
            // differs: every language at one step, English and German at all.
            let one = percent == 100 || (display, percent) == (1, 150);
            if !one && !["en", "de"].contains(&tag) {
                continue;
            }
            let scale = format!("{display}x{percent}");
            let grown = |length: u32| (length * display * u32::from(percent)).div_ceil(100);
            let (w, h) = (grown(*width), grown(*height));
            let Some(view) = Viewport::with_text(w, h, display, percent) else {
                continue;
            };
            assert_eq!(view.text_scale().percent(), percent);
            for (name, model) in states.iter().skip(first).step_by(2) {
                // The keys and their colours do not depend on the language.
                let key = name.starts_with("button") || name.starts_with("tab");
                if key && tag != "en" {
                    continue;
                }
                let mut model = model.clone();
                for (contrast, light) in &THEMES[..if tag == "en" { 3 } else { 1 }] {
                    model.system_theme(*contrast, *light);
                    if model.clearing_history() {
                        let layout = Layout::new(view);
                        let clear = layout.history_action(&model, 0);
                        assert!(clear.y + clear.height <= *height);
                        let mut history = model.clone();
                        history.command(Command::Cancel);
                        assert!(!history.clearing_history());
                        let original = layout.history_action(&history, history.recent_count());
                        assert!(
                            clear.y >= original.y + original.height
                                || original.y >= clear.y + clear.height
                        );
                    }
                    let drawn = probe::record(|| draw(&model, view));
                    semantics::matches_the_window(&model, view, &drawn);
                    let mut faults = probe::faults(&drawn);
                    faults.extend(probe::overlaps(&drawn));
                    for text in faults {
                        wrong.insert(format!("{tag} {width}x{height}@{scale} {name}: {text}"));
                    }
                    if model.history_focus().is_some() {
                        continue;
                    }
                    // Of the status, a sentence that does not fit may be left out.
                    let (status, mut shown) = (model.status(), 0);
                    for t in &drawn {
                        let rest = status[shown..].trim_start();
                        if rest.starts_with(&t.text) {
                            shown = status.len() - rest.len() + t.text.len();
                        }
                    }
                    if shown < status.len() && !status[..shown].ends_with('.') {
                        let shown = &status[..shown];
                        wrong.insert(format!(
                            "{tag} {width}x{height}@{scale} {name}: {shown:?} of {status:?}"
                        ));
                    }
                }
            }
        }
    }
    wrong
}

fn rounding_stays_visible_when_selection_and_copy_replace_the_status(tag: &str) {
    for (expression, decimal) in [
        ("0.0000000001", "0"),
        ("9999999998/3", "3333333332,666666667"),
        ("-9999999999.9999999989", "-9999999999,999999999"),
    ] {
        let mut model = typed(expression);
        model.command(Command::Evaluate);
        assert!(model.answer().unwrap().rounded);
        model.command(Command::SelectResult);
        assert_eq!(model.clipboard_selection(), decimal);
        for copied in [false, true] {
            if copied {
                model.clipboard_notice(Notice::ClipboardCopied);
            }
            for (display, percent) in SCALES {
                let grown = |length: u32| (length * display * u32::from(percent)).div_ceil(100);
                let view = Viewport::with_text(grown(320), grown(360), display, percent).unwrap();
                for (contrast, light) in THEMES {
                    model.system_theme(contrast, light);
                    let drawn = probe::record(|| draw(&model, view));
                    assert!(
                        probe::faults(&drawn).is_empty(),
                        "{tag} {expression} at {display}x{percent}: {:?}",
                        probe::faults(&drawn)
                    );
                    assert!(probe::overlaps(&drawn).is_empty());
                    let area = Layout::new(view).result_bounds(view.text_scale());
                    let result = |text: &str| {
                        drawn
                            .iter()
                            .find(|t| {
                                t.text.trim() == text
                                    && t.ink.y >= (area.y * view.text_scale()) as i32
                                    && t.ink.y < ((area.y + area.height) * view.text_scale()) as i32
                            })
                            .unwrap()
                    };
                    let marker = result("~");
                    let value = result(decimal);
                    assert!(marker.ink.x < value.ink.x);
                    assert!(
                        marker.ink.y >= value.ink.y
                            && marker.ink.y < value.ink.y + value.ink.height as i32
                    );
                }
            }
        }
    }
}
