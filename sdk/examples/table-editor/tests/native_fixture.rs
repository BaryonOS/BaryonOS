//! Host oracle for tools/run_table_editor.py --smoke: replays the smoke's key
//! script on the same model and view and, when OS_TABLE_FIXTURE_DIRECTORY is
//! set, writes the expected 320x484 RGB app bodies. A host-rendered reference
//! of this crate's own view, not native execution or an independent font check.
use nieuw_os_table_editor::editor::Editor;
use nieuw_os_table_editor::render::Frame;
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

/// Must match SCRIPT in tools/run_table_editor.py (QEMU qcodes there).
const SCRIPT: [PhysicalKey; 11] = {
    use PhysicalKey::*;
    [
        Down, Down, Right, Digit1, Digit2, Enter, Right, X, Enter, Escape, Insert,
    ]
};
const BODY: (u32, u32) = (320, 484);

/// As deep as the engine goes. Must match FORMULA in tools/run_table_editor.py.
fn formula() -> String {
    format!("={}12{}", "sum(".repeat(32), ")".repeat(32))
}

/// Cells that show `~`, `#`, quotes, a cut text and a row of `#` with its reason.
/// Must match SIGNS in tools/run_table_editor.py.
const SIGNS: [(&[PhysicalKey], &str); 4] = [
    (&[PhysicalKey::Down], "=1/3"),
    (&[PhysicalKey::Left], "=1/0"),
    (&[PhysicalKey::Left], "\"o'<>;*#123456"),
    (&[PhysicalKey::Right, PhysicalKey::Up], "=9999999999+0,9"),
];

/// A formula, and the row that is inserted above the cell it refers to. The cursor
/// ends on the formula. Must match MOVE in tools/run_table_editor.py.
const MOVE: (&str, [PhysicalKey; 5]) = {
    use PhysicalKey::*;
    ("=b2*2", [Up, Up, Insert, Down, Down])
};

/// Undoes that insert. Must match UNDO in tools/run_table_editor.py.
const UNDO: PhysicalKey = PhysicalKey::Z;

fn press(editor: &mut Editor, key: PhysicalKey, left_shift: bool) {
    editor.key(KeyboardEvent {
        key,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers {
            left_shift,
            ..KeyboardModifiers::default()
        },
    });
}
fn enter(editor: &mut Editor, text: &str) {
    use PhysicalKey::*;
    for ch in text.chars() {
        let (key, shift) = match ch {
            '=' => (Equal, false),
            '+' => (Equal, true),
            'b' => (B, false),
            's' => (S, false),
            'u' => (U, false),
            'm' => (M, false),
            'o' => (O, false),
            '0' => (Digit0, false),
            '1' => (Digit1, false),
            '2' => (Digit2, false),
            '3' => (Digit3, false),
            '4' => (Digit4, false),
            '5' => (Digit5, false),
            '6' => (Digit6, false),
            '9' => (Digit9, false),
            '#' => (Digit3, true),
            '*' => (Digit8, true),
            '(' => (Digit9, true),
            ')' => (Digit0, true),
            '/' => (Slash, false),
            ',' => (Comma, false),
            '<' => (Comma, true),
            '>' => (Period, true),
            ';' => (Semicolon, false),
            '\'' => (Quote, false),
            // A quote; the Python contract test reads this file for strings.
            '\u{22}' => (Quote, true),
            _ => panic!("no key for {ch}"),
        };
        press(editor, key, shift);
    }
    press(editor, Enter, false);
}

fn body(editor: &Editor) -> Vec<u8> {
    let frame = Frame::new(editor, BODY.0, BODY.1, 1);
    let mut out = Vec::with_capacity((BODY.0 * BODY.1 * 3) as usize);
    for y in 0..BODY.1 {
        for x in 0..BODY.0 {
            out.extend_from_slice(&frame.pixel(x, y).to_be_bytes()[1..]);
        }
    }
    out
}

#[test]
fn smoke_script_oracles() {
    let mut editor = Editor::sample().unwrap();
    let initial = body(&editor);
    for key in SCRIPT {
        for action in [KeyAction::Press, KeyAction::Release] {
            editor.key(KeyboardEvent {
                key,
                action,
                modifiers: KeyboardModifiers::default(),
            });
        }
    }
    // The smoke's evidence words must reach exactly these values.
    assert_eq!(editor.cursor(), (3, 2));
    assert_eq!((editor.edits(), editor.refusals()), (2, 1));
    assert_eq!((editor.table().rows(), editor.table().columns()), (5, 3));
    assert_eq!(editor.table().cell(2, 1), Some("12.00"));
    assert_eq!((editor.draft(), editor.refusal()), (None, None));
    let edited = body(&editor);
    assert_ne!(initial, edited);
    enter(&mut editor, &formula());
    assert_eq!((editor.edits(), editor.refusals()), (3, 1));
    assert_eq!(editor.cursor(), (3, 2));
    assert_eq!(editor.table().cell(3, 2), Some(formula().as_str()));
    let deepest = body(&editor);
    for (moves, text) in SIGNS {
        for key in moves {
            press(&mut editor, *key, false);
        }
        enter(&mut editor, text);
        let (row, column) = editor.cursor();
        assert_eq!(editor.table().cell(row, column), Some(text));
    }
    assert_eq!((editor.edits(), editor.refusals()), (7, 1));
    assert_eq!(editor.cursor(), (3, 1));
    let signs = body(&editor);
    press(&mut editor, PhysicalKey::Up, false);
    enter(&mut editor, MOVE.0);
    for key in MOVE.1 {
        press(&mut editor, key, false);
    }
    assert_eq!((editor.edits(), editor.refusals()), (9, 1));
    assert_eq!((editor.cursor(), editor.table().rows()), ((3, 1), 6));
    assert_eq!(editor.table().cell(3, 1), Some("=b3*2"));
    let moved = body(&editor);
    editor.key(KeyboardEvent {
        key: UNDO,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers {
            left_control: true,
            ..KeyboardModifiers::default()
        },
    });
    assert_eq!((editor.edits(), editor.refusals()), (10, 1));
    assert_eq!((editor.cursor(), editor.table().rows()), ((0, 1), 5));
    assert_eq!(editor.table().cell(2, 1), Some("=b2*2"));
    let undone = body(&editor);
    // Below the line that shows the formula, the grid is that of a plain 12.
    let mut plain = Editor::sample().unwrap();
    for key in SCRIPT {
        press(&mut plain, key, false);
    }
    plain.set(3, 2, "=12").unwrap();
    let grid = (BODY.0 * 24 * 3) as usize;
    assert_eq!(deepest[grid..], body(&plain)[grid..]);
    assert_ne!(deepest[grid..], edited[grid..]);
    if let Some(directory) = std::env::var_os("OS_TABLE_FIXTURE_DIRECTORY") {
        let directory = std::path::PathBuf::from(directory);
        std::fs::write(directory.join("initial.rgb"), &initial).unwrap();
        std::fs::write(directory.join("edited.rgb"), &edited).unwrap();
        std::fs::write(directory.join("formula.rgb"), &deepest).unwrap();
        std::fs::write(directory.join("signs.rgb"), &signs).unwrap();
        std::fs::write(directory.join("moved.rgb"), &moved).unwrap();
        std::fs::write(directory.join("undone.rgb"), &undone).unwrap();
    }
}
