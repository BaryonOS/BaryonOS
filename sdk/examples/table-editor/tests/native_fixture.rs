//! Host oracle for tools/run_table_editor.py --smoke: replays the smoke's key
//! script on the same model and view and, when OS_TABLE_FIXTURE_DIRECTORY is
//! set, writes the expected 320x484 RGB app bodies. A host-rendered reference
//! of this crate's own view, not native execution or an independent font check.
use nieuw_os_catalog_client::Transport;
use nieuw_os_document_session::volume::Buffers;
use nieuw_os_sdk_runtime::{Error, Handle, Outgoing, ReceiveEndpoint, Received, SendEndpoint};
use nieuw_os_table_editor::document::{Action, Document, Target};
use nieuw_os_table_editor::document_view::{sem1, View};
use nieuw_os_table_editor::editor::Editor;
use ui_core::semantics::{encode, wire, Node, MAX_NODES};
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

/// Longer than the line above the grid, with two accents. Must match TEXT in
/// tools/run_table_editor.py.
const TEXT: &str = "a café with a naïve menu and a very long list of meals";

/// Clicks in the body: another cell, the cell with the text, the right button on a
/// cell of the first data row, and a choice of its menu. Must match CLICKS in
/// tools/run_table_editor.py.
const CLICKS: [(u32, u32); 4] = [(266, 172), (173, 124), (80, 148), (80, 306)];

#[path = "../src/full_tree.rs"]
mod full_tree;

/// The sample build has no volume, so nothing is sent.
struct NoVolume;
impl Transport for NoVolume {
    fn send(&mut self, _: SendEndpoint, _: &Outgoing) -> Result<(), Error> {
        unreachable!()
    }
    fn receive(&mut self, _: ReceiveEndpoint) -> Result<Received, Error> {
        unreachable!()
    }
    fn yield_now(&mut self) -> Result<(), Error> {
        unreachable!()
    }
    fn close(&mut self, _: Handle) -> Result<(), Error> {
        unreachable!()
    }
}

/// The window as the native app has it; reads go to its cells.
struct Sheets(Document<'static, NoVolume>);
impl core::ops::Deref for Sheets {
    type Target = Editor;
    fn deref(&self) -> &Editor {
        self.0.cells()
    }
}
impl Sheets {
    fn key(&mut self, event: KeyboardEvent) {
        self.0.key(event);
    }
    fn click(&mut self, (x, y): (u32, u32), right: bool) -> Option<Target> {
        let target = View::new(&self.0, BODY.0, BODY.1, 1).hit(x, y);
        self.0.click(target, right);
        target
    }
}
fn sample() -> Sheets {
    let buffer = || vec![0; volume_core::MAX_LENGTH].leak();
    let buffers = Buffers {
        draft: buffer(),
        original: buffer(),
        staging: buffer(),
    };
    Sheets(Document::sample(buffers).unwrap())
}

fn press(editor: &mut Sheets, key: PhysicalKey, left_shift: bool) {
    editor.key(KeyboardEvent {
        key,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers {
            left_shift,
            ..KeyboardModifiers::default()
        },
    });
}
/// Right Alt with a quote holds the accent of the next letter.
fn accent(editor: &mut Sheets, left_shift: bool) {
    editor.key(KeyboardEvent {
        key: PhysicalKey::Quote,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers {
            right_alt: true,
            left_shift,
            ..KeyboardModifiers::default()
        },
    });
}
fn write(editor: &mut Sheets, text: &str) {
    use PhysicalKey::*;
    const LETTERS: [PhysicalKey; 26] = [
        A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z,
    ];
    for ch in text.chars() {
        let letter = match ch {
            '\u{e9}' => {
                accent(editor, false);
                'e'
            }
            '\u{ef}' => {
                accent(editor, true);
                'i'
            }
            ch => ch,
        };
        let key = match letter {
            ' ' => Space,
            letter => LETTERS[usize::from(letter as u8 - b'a')],
        };
        press(editor, key, false);
    }
}
fn enter(editor: &mut Sheets, text: &str) {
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

fn body(sheets: &Sheets) -> Vec<u8> {
    let mut pixels = vec![0; (BODY.0 * BODY.1) as usize];
    View::new(&sheets.0, BODY.0, BODY.1, 1).tile(0, 0, BODY.0, BODY.1, &mut pixels);
    pixels
        .iter()
        .flat_map(|pixel| pixel.to_be_bytes()[1..].to_vec())
        .collect()
}

/// The compositor counts on it to know which pieces are from before (`Desk::show`).
#[test]
fn a_queue_of_the_kernel_holds_what_the_rules_of_trees_expect() {
    assert_eq!(usize::from(wire::QUEUE), capability_core::QUEUE_CAPACITY);
}

/// What the app sends with `send-trees`.
fn tree(sheets: &Sheets) -> Vec<u8> {
    let view = View::new(&sheets.0, BODY.0, BODY.1, 1);
    let mut text = vec![0; sem1::TEXT_BYTES];
    let mut nodes = vec![Node::default(); MAX_NODES];
    let mut out = vec![0; wire::ROOM];
    let count = view.sem1_nodes(&mut text, &mut nodes).unwrap();
    let length = encode(&nodes[..count], BODY, &mut out).unwrap();
    out.truncate(length);
    out
}

/// What the app sends for `--measure` is as large as the fullest window, and no rule refuses it.
#[test]
fn a_full_tree_has_the_size_of_the_fullest_window() {
    let mut editor = sample();
    write(&mut editor, "full");
    for letters in [0, 40] {
        write(&mut editor, &"a".repeat(letters));
        let view = View::new(&editor.0, BODY.0, BODY.1, 1);
        let (mut text, mut out) = (vec![0; sem1::TEXT_BYTES], vec![0; wire::ROOM]);
        let mut nodes = vec![Node::default(); MAX_NODES];
        let count = view.sem1_nodes(&mut text, &mut nodes).unwrap();
        let length = encode(&nodes[..count], BODY, &mut out).unwrap();
        let count = full_tree::fill(&mut nodes, count, length);
        let length = encode(&nodes[..count], BODY, &mut out).unwrap();
        assert_eq!((count, length), (full_tree::NODES, full_tree::BYTES));
    }
}

#[test]
fn smoke_script_oracles() {
    let mut editor = sample();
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
    let edited_tree = tree(&editor);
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
    write(&mut editor, TEXT);
    assert_eq!(editor.draft(), Some(TEXT));
    let typed = body(&editor);
    let typed_tree = tree(&editor);
    // The text is kept, and then its cell is selected again.
    let cell = |target| match target {
        Some(Target::Cell(at, _)) => Some(at),
        _ => None,
    };
    assert_eq!(cell(editor.click(CLICKS[0], false)), Some((2, 2)));
    assert_eq!((editor.edits(), editor.refusals()), (11, 1));
    assert_eq!((editor.cursor(), editor.table().rows()), ((2, 2), 5));
    assert_eq!(cell(editor.click(CLICKS[1], false)), Some((0, 1)));
    assert_eq!(editor.table().cell(0, 1), Some(TEXT));
    let mouse = body(&editor);
    assert_eq!(cell(editor.click(CLICKS[2], true)), Some((1, 0)));
    assert_eq!((editor.cursor(), editor.table().rows()), ((1, 0), 5));
    let menu = body(&editor);
    let menu_tree = tree(&editor);
    let choice = editor.click(CLICKS[3], false);
    assert_eq!(choice, Some(Target::Action(Action::InsertRow)));
    assert_eq!((editor.edits(), editor.refusals()), (12, 1));
    assert_eq!((editor.cursor(), editor.table().rows()), ((2, 0), 6));
    let chosen = body(&editor);
    let chosen_tree = tree(&editor);
    // Below the line that shows the formula, the grid is that of a plain 12.
    let mut plain = sample();
    for key in SCRIPT {
        press(&mut plain, key, false);
    }
    enter(&mut plain, "=12");
    let grid = (BODY.0 * (52 + 36) * 3) as usize;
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
        std::fs::write(directory.join("typed.rgb"), &typed).unwrap();
        std::fs::write(directory.join("mouse.rgb"), &mouse).unwrap();
        std::fs::write(directory.join("menu.rgb"), &menu).unwrap();
        std::fs::write(directory.join("chosen.rgb"), &chosen).unwrap();
        std::fs::write(directory.join("edited.sem1"), &edited_tree).unwrap();
        std::fs::write(directory.join("typed.sem1"), &typed_tree).unwrap();
        std::fs::write(directory.join("menu.sem1"), &menu_tree).unwrap();
        std::fs::write(directory.join("chosen.sem1"), &chosen_tree).unwrap();
    }
}
