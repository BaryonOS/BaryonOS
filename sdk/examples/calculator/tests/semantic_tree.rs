//! What the SEM1 tree says about results, errors, the history and the memory, and where
//! it says the keyboard is. `readable.rs` compares the tree in every language.
use nieuw_os_calculator::{
    model::{Command, Model, Notice, LABELS, MEMORY_CAPACITY, RECENT_CAPACITY},
    render::{render_tile, sem1, Rect, Viewport},
};
use nieuw_os_graphics::{probe, text::labels::UI};
use ui_core::semantics::{Live, Node, Role, States};
mod semantics;
use semantics::{matches_the_window, tree};

/// The least window, the sizes where the layout changes, one with the panel beside the
/// keys, and the largest; with the display and text size.
const VIEWS: [(u32, u32, u32, u16); 9] = [
    (320, 183, 1, 100),
    (320, 240, 1, 100),
    (320, 268, 1, 100),
    (400, 450, 1, 125),
    (481, 371, 1, 150),
    (640, 484, 1, 100),
    (801, 484, 1, 100),
    (1201, 603, 1, 150),
    (1920, 1080, 2, 100),
];
fn view((width, height, display, percent): (u32, u32, u32, u16)) -> Viewport {
    let view = Viewport::with_text(width, height, display, percent).unwrap();
    assert_eq!(view.text_scale().percent(), percent);
    view
}
const SMALL: (u32, u32, u32, u16) = VIEWS[0];

fn draw(model: &Model, view: Viewport) -> Vec<u32> {
    let width = view.width() as usize;
    let mut pixels = vec![0; width * view.height() as usize];
    let mut out = [0; 32 * 8];
    for y in (0..view.height()).step_by(8) {
        for x in (0..view.width()).step_by(32) {
            let tile = Rect {
                x,
                y,
                width: 32.min(view.width() - x),
                height: 8.min(view.height() - y),
            };
            render_tile(model, view, tile, &mut out).unwrap();
            let rows = out.chunks(tile.width as usize).take(tile.height as usize);
            for (row, line) in rows.enumerate() {
                let at = (y as usize + row) * width + x as usize;
                pixels[at..at + line.len()].copy_from_slice(line);
            }
        }
    }
    pixels
}
fn calculate(model: &mut Model, formula: &str) {
    model.command(Command::Cancel);
    for byte in formula.bytes() {
        model.command(Command::Insert(byte));
    }
    model.command(Command::Evaluate);
}
fn click(model: &mut Model, button: usize) {
    model.pointer(Some(button), true, false);
    model.pointer(Some(button), false, true);
}
const HISTORY: usize = LABELS.len();
const MEMORY: usize = LABELS.len() + 1;
fn node<'a>(nodes: &[Node<'a>], id: u32) -> Node<'a> {
    *nodes.iter().find(|node| node.id == id).unwrap()
}
fn focus(model: &Model, view: Viewport) -> Node<'static> {
    tree(model, view, |nodes| {
        let on = nodes.iter().find(|n| n.states.contains(States::FOCUSED));
        let on = on.unwrap();
        Node {
            id: on.id,
            bounds: on.bounds,
            ..Node::default()
        }
    })
}

/// The pixels that change when the keyboard moves on are exactly the two elements.
#[test]
fn the_focus_is_the_element_that_is_drawn_with_it() {
    let mut model = Model::new();
    for formula in ["2+3", "1/3", "4"] {
        calculate(&mut model, formula);
        model.command(Command::MemoryStore);
    }
    let mut history = model.clone();
    click(&mut history, HISTORY);
    let mut asks = history.clone();
    click(&mut asks, 3);
    assert!(asks.clearing_history());
    let mut memory = model.clone();
    click(&mut memory, MEMORY);
    for size in VIEWS {
        let view = view(size);
        for (start, stops) in [(&model, 23), (&history, 5), (&asks, 2), (&memory, 8)] {
            let mut model = start.clone();
            let mut before = (focus(&model, view), draw(&model, view));
            let first = before.0.id;
            for stop in 1..=stops {
                model.command(Command::Tab(false));
                let now = (focus(&model, view), draw(&model, view));
                assert_eq!(now.0.id == first, stop == stops, "{size:?} {stop}");
                let mut changed = [(u32::MAX, u32::MAX, 0, 0); 2];
                for (at, _) in
                    (before.1.iter().zip(&now.1).enumerate()).filter(|(_, (a, b))| a != b)
                {
                    let (x, y) = (at as u32 % view.width(), at as u32 / view.width());
                    let here = [&before.0, &now.0].map(|n| {
                        let b = n.bounds;
                        x >= b.x && y >= b.y && x < b.x + b.width && y < b.y + b.height
                    });
                    assert!(here[0] != here[1], "{size:?} {stop} {x},{y}");
                    let c = &mut changed[usize::from(here[1])];
                    *c = (c.0.min(x), c.1.min(y), c.2.max(x + 1), c.3.max(y + 1));
                }
                for (n, (left, top, right, bottom)) in [&before.0, &now.0].iter().zip(changed) {
                    let b = n.bounds;
                    let bounds = (b.x, b.y, b.x + b.width, b.y + b.height);
                    assert_eq!((left, top, right, bottom), bounds, "{size:?} {stop}");
                }
                before = now;
            }
        }
    }
    // Another window has the keyboard.
    model.cancel_focus();
    tree(&model, view(SMALL), |nodes| {
        assert!(!nodes.iter().any(|n| n.states.contains(States::FOCUSED)));
    });
}

/// Also beside an open panel, and with values that the window leaves out or cuts off.
#[test]
fn every_window_size_says_what_it_shows() {
    let mut full = Model::new();
    let long = "1-1+".repeat(30) + "1/3";
    for formula in ["-9999999999,123456789", "2+3", &long, "9999999998/3"] {
        for _ in 0..2 {
            calculate(&mut full, formula);
            // Different from the one before, so that the history keeps both.
            calculate(&mut full, &format!("{formula}+0"));
            full.command(Command::MemoryStore);
        }
    }
    assert_eq!(full.recent_count(), RECENT_CAPACITY);
    assert_eq!(full.memory_count(), MEMORY_CAPACITY);
    for mut model in [Model::new(), full] {
        let mut states = vec![model.clone()];
        for button in [HISTORY, MEMORY] {
            let mut open = model.clone();
            click(&mut open, button);
            states.push(open.clone());
            // In a wide window the panel stays while the keyboard is on the keys.
            open.command(Command::Cancel);
            states.push(open);
        }
        calculate(&mut model, "1/3");
        model.command(Command::SelectResult);
        states.push(model.clone());
        calculate(&mut model, "8/0");
        states.push(model);
        for size in VIEWS {
            for model in &states {
                let drawn = probe::record(|| drop(draw(model, view(size))));
                matches_the_window(model, view(size), &drawn);
            }
        }
    }
}

#[test]
fn the_keys_say_their_names_in_the_order_in_which_they_stand() {
    for size in VIEWS {
        tree(&Model::new(), view(size), |nodes| {
            let keys = (nodes.iter())
                .filter(|n| n.role == Role::Button && n.id < sem1::HISTORY)
                .inspect(|n| assert!(n.states.contains(States::ENABLED)));
            let names: Vec<_> = keys.map(|n| n.label).collect();
            let delete = UI.fs_delete();
            let open = UI.calculator_key_bracket_open();
            let close = UI.calculator_key_bracket_close();
            let (comma, equals) = (UI.calculator_key_comma(), UI.calculator_key_equals());
            let rows = [
                [UI.calculator_key_clear(), open, close, delete],
                ["7", "8", "9", UI.calculator_key_divide()],
                ["4", "5", "6", UI.calculator_key_times()],
                ["1", "2", "3", UI.calculator_key_minus()],
                ["0", comma, equals, UI.calculator_key_plus()],
            ];
            assert_eq!(names, rows.concat());
        });
    }
}

#[test]
fn a_result_says_the_fraction_and_whether_it_is_an_old_one() {
    let mut model = Model::new();
    let result = |model: &Model| {
        tree(model, view(SMALL), |nodes| {
            let n = nodes.iter().find(|n| n.id == sem1::RESULT)?;
            assert_eq!(n.label, UI.calculator_result());
            Some((n.value?.to_owned(), n.live, n.description.is_some()))
        })
    };
    assert_eq!(result(&model), None);
    for (formula, said) in [
        ("2*3", "6"),
        ("1/3", "= 1/3 ~ 0,333333333"),
        ("0,0000000001", "~ 0"),
    ] {
        calculate(&mut model, formula);
        assert_eq!(result(&model), Some((said.into(), Live::Polite, false)));
    }
    model.command(Command::SelectResult);
    tree(&model, view(SMALL), |nodes| {
        let n = node(nodes, sem1::RESULT);
        assert!(n.states.contains(States::SELECTED));
    });
    calculate(&mut model, "2*3");
    model.command(Command::Insert(b'1'));
    tree(&model, view(SMALL), |nodes| {
        let n = node(nodes, sem1::RESULT);
        assert_eq!((n.value, n.live), (Some("6"), Live::Off));
        assert_eq!(n.description, Some(UI.previous_result()));
        assert!(!n.states.contains(States::SELECTED));
    });
}

#[test]
fn the_expression_says_its_text_the_caret_and_the_selection() {
    let mut model = Model::new();
    for byte in b"12+34" {
        model.command(Command::Insert(*byte));
    }
    let field = |model: &Model| {
        tree(model, view(SMALL), |nodes| {
            let n = node(nodes, sem1::EXPRESSION);
            (n.value.unwrap().to_owned(), n.selection.unwrap())
        })
    };
    model.command(Command::Left(false));
    assert_eq!(field(&model), ("12+34".into(), (4, 4)));
    model.command(Command::Left(true));
    model.command(Command::Left(true));
    assert_eq!(field(&model), ("12+34".into(), (2, 4)));
}

#[test]
fn an_error_is_announced_and_a_hint_is_not() {
    let status = |model: &Model| {
        tree(model, view(SMALL), |nodes| {
            let n = node(nodes, sem1::STATUS);
            assert_eq!(n.label, model.status());
            let field = node(nodes, sem1::EXPRESSION);
            assert_eq!(field.described_by.is_some(), n.role == Role::Alert);
            (n.role, n.live, field.states.contains(States::INVALID))
        })
    };
    let mut model = Model::new();
    calculate(&mut model, "8/2");
    assert_eq!(status(&model), (Role::Text, Live::Off, false));
    calculate(&mut model, "8/0");
    assert_eq!(model.status(), UI.calc_zero());
    assert_eq!(status(&model), (Role::Alert, Live::Assertive, true));
    // The text on the clipboard was refused, not the expression.
    model.clipboard_notice(Notice::ClipboardUnsupported);
    assert_eq!(status(&model), (Role::Alert, Live::Assertive, false));
    model.clipboard_notice(Notice::ClipboardCopied);
    assert_eq!(status(&model), (Role::Status, Live::Polite, false));
}

#[test]
fn the_history_and_the_memory_say_each_value_and_what_is_open() {
    let (small, wide) = (view(SMALL), view((1200, 600, 1, 100)));
    let mut model = Model::new();
    calculate(&mut model, "2*3");
    calculate(&mut model, "1/3");
    model.command(Command::MemoryStore);
    let bars = |model: &Model, view| {
        tree(model, view, |nodes| {
            [sem1::HISTORY, sem1::MEMORY].map(|id| {
                let n = node(nodes, id);
                assert_eq!(n.value, Some("~0,333333333"));
                let open = n.states.contains(States::EXPANDED);
                assert_ne!(open, n.states.contains(States::COLLAPSED));
                open
            })
        })
    };
    assert_eq!(bars(&model, small), [false, false]);
    assert_eq!(bars(&model, wide), [true, false]);
    click(&mut model, HISTORY);
    tree(&model, small, |nodes| {
        let panel = node(nodes, sem1::PANEL);
        assert_eq!(
            (panel.role, panel.label),
            (Role::Region, UI.editor_history())
        );
        let (new, old) = (
            node(nodes, sem1::CALCULATION),
            node(nodes, sem1::CALCULATION + 1),
        );
        assert_eq!(
            (new.label, new.description, new.position),
            ("~0,333333333", Some("1/3"), Some((0, 2)))
        );
        assert_eq!((old.label, old.description), ("6", Some("2*3")));
        assert!(!nodes.iter().any(|n| n.id == sem1::EXPRESSION));
    });
    click(&mut model, 2);
    tree(&model, small, |nodes| {
        let panel = node(nodes, sem1::PANEL);
        assert_eq!(panel.role, Role::AlertDialog);
        assert!(panel.states.contains(States::MODAL));
        assert_eq!(panel.description, Some(UI.sheets_no_undo()));
        let close = node(nodes, sem1::CLOSE);
        assert!(close.states.contains(States::FOCUSED));
        let clear = node(nodes, sem1::CLEAR);
        assert_eq!(clear.label, UI.calculator_history_clear());
    });
    model.command(Command::Cancel);
    click(&mut model, MEMORY);
    assert_eq!(bars(&model, wide), [false, true]);
    tree(&model, small, |nodes| {
        let value = node(nodes, sem1::VALUE);
        assert_eq!((value.label, value.description), ("~0,333333333", None));
        let buttons = (sem1::STORE..).take(4).map(|id| node(nodes, id).label);
        let words = [
            UI.calculator_memory_store(),
            UI.calculator_key_memory_add(),
            UI.calculator_key_memory_subtract(),
            UI.calculator_key_memory_clear(),
        ];
        assert!(buttons.eq(words));
    });
}

#[test]
fn too_little_room_is_refused() {
    let mut model = Model::new();
    calculate(&mut model, "1/3");
    let view = view(SMALL);
    let count = |text: usize, nodes: usize| {
        let (mut text, mut nodes) = (vec![0; text], vec![Node::default(); nodes]);
        sem1::sem1_nodes(&model, view, &mut text, &mut nodes)
    };
    let all = count(sem1::TEXT_BYTES, sem1::NODES).unwrap();
    assert_eq!(all, 26);
    assert!(count(sem1::TEXT_BYTES, all).is_ok());
    assert!(count(sem1::TEXT_BYTES, all - 1).is_err());
    assert!(count(20, all).is_err());
}
