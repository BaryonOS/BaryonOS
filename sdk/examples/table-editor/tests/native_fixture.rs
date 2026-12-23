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
    for ch in formula().chars() {
        use PhysicalKey::*;
        let (key, left_shift) = match ch {
            '=' => (Equal, false),
            's' => (S, false),
            'u' => (U, false),
            'm' => (M, false),
            '1' => (Digit1, false),
            '2' => (Digit2, false),
            '(' => (Digit9, true),
            _ => (Digit0, true),
        };
        editor.key(KeyboardEvent {
            key,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers {
                left_shift,
                ..KeyboardModifiers::default()
            },
        });
    }
    editor.key(KeyboardEvent {
        key: PhysicalKey::Enter,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers::default(),
    });
    assert_eq!((editor.edits(), editor.refusals()), (3, 1));
    assert_eq!(editor.cursor(), (3, 2));
    assert_eq!(editor.table().cell(3, 2), Some(formula().as_str()));
    let deepest = body(&editor);
    // Below the line that shows the formula, the grid is that of a plain 12.
    editor.set(3, 2, "=12").unwrap();
    let grid = (BODY.0 * 24 * 3) as usize;
    assert_eq!(deepest[grid..], body(&editor)[grid..]);
    assert_ne!(deepest[grid..], edited[grid..]);
    if let Some(directory) = std::env::var_os("OS_TABLE_FIXTURE_DIRECTORY") {
        let directory = std::path::PathBuf::from(directory);
        std::fs::write(directory.join("initial.rgb"), &initial).unwrap();
        std::fs::write(directory.join("edited.rgb"), &edited).unwrap();
        std::fs::write(directory.join("formula.rgb"), &deepest).unwrap();
    }
}
