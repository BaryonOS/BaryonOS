//! Undo and redo: every state comes back whole, with the spelling of its file.
use nieuw_os_table_editor::{
    editor::{Editor, Kind, Refusal, NATIVE_LIMITS},
    render::Frame,
    Error, Table,
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};
use PhysicalKey::*;

thread_local! {
    /// How many allocations this thread may still make; no limit if none.
    static LEFT: Cell<Option<usize>> = const { Cell::new(None) };
}
struct Limited;
#[global_allocator]
static LIMITED: Limited = Limited;
// SAFETY: every block comes from `System` and returns to it.
unsafe impl GlobalAlloc for Limited {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        match LEFT.get() {
            Some(0) => return core::ptr::null_mut(),
            Some(left) => LEFT.set(Some(left - 1)),
            None => {}
        }
        // SAFETY: the caller keeps the contract of `alloc`.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        // SAFETY: the caller keeps the contract of `dealloc`.
        unsafe { System.dealloc(block, layout) }
    }
}

/// A key with Shift and Ctrl.
type Chord = (PhysicalKey, bool, bool);
const UNDO: Chord = (Z, false, true);
const REDO: Chord = (Y, false, true);
const REDO_TOO: Chord = (Z, true, true);
const ROW: Chord = (Insert, false, false);
const COLUMN: Chord = (Insert, true, false);
const LESS_ROW: Chord = (Delete, false, true);
const LESS_COLUMN: Chord = (Delete, true, false);
const CLEAR: Chord = (Delete, false, false);

fn press(editor: &mut Editor, (key, left_shift, left_control): Chord) {
    editor.key(KeyboardEvent {
        key,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers {
            left_shift,
            left_control,
            ..KeyboardModifiers::default()
        },
    });
}

/// Whether the key changed the table.
fn changes(editor: &mut Editor, chord: Chord) -> bool {
    let edits = editor.edits();
    press(editor, chord);
    editor.edits() != edits
}

fn document(csv: &str) -> Editor {
    Editor::document(Table::import(csv.as_bytes(), NATIVE_LIMITS).unwrap()).unwrap()
}

fn select(editor: &mut Editor, (row, column): (usize, usize)) {
    press(editor, (Home, false, true));
    for _ in 0..row {
        press(editor, (Down, false, false));
    }
    for _ in 0..column {
        press(editor, (Right, false, false));
    }
}

#[derive(Clone, Debug, PartialEq)]
struct State {
    /// Texts, sizes, quotes, line endings and the count of the text.
    table: String,
    kinds: Vec<Option<Kind>>,
    cursor: (usize, usize),
}

fn state(editor: &Editor) -> State {
    State {
        table: format!("{:?}", editor.table()),
        kinds: (0..17).map(|column| editor.kind(column)).collect(),
        cursor: editor.cursor(),
    }
}

/// The body of the native app, with the results.
fn body(editor: &Editor) -> Vec<u32> {
    let frame = Frame::new(editor, 320, 484, 1);
    (0..320 * 484)
        .map(|at| frame.pixel(at % 320, at / 320))
        .collect()
}

#[test]
fn every_kind_of_change_is_undone_and_done_again() {
    let csv = "\u{feff}N,\"S\",T\r\n1,\"=A2+A3\",\"a,\"\"b\"\"\"\n2,=SUM(A2:A3),\r\n3,=A4,\"\"";
    for (at, action) in [
        ((1, 0), CLEAR),
        ((1, 0), ROW),
        ((3, 2), ROW),
        ((0, 0), COLUMN),
        ((0, 2), COLUMN),
        ((1, 2), LESS_ROW),
        ((3, 1), LESS_ROW),
        ((2, 0), LESS_COLUMN),
        ((1, 2), LESS_COLUMN),
    ] {
        let mut editor = document(csv);
        select(&mut editor, at);
        let (before, picture) = (state(&editor), body(&editor));
        press(&mut editor, action);
        let (after, changed) = (state(&editor), body(&editor));
        assert_ne!(before.table, after.table, "{at:?} {action:?}");
        for redo in [REDO, REDO_TOO] {
            select(&mut editor, (0, 0));
            press(&mut editor, UNDO);
            assert_eq!(state(&editor), before, "{at:?} {action:?}");
            assert!(body(&editor) == picture, "{at:?} {action:?}");
            assert_eq!(editor.table().export_kept().unwrap(), csv.as_bytes());
            select(&mut editor, (0, 0));
            press(&mut editor, redo);
            assert_eq!(state(&editor), after, "{at:?} {action:?}");
            assert!(body(&editor) == changed, "{at:?} {action:?}");
        }
        assert_eq!((editor.edits(), editor.refusals()), (5, 0));
    }
}

#[test]
fn an_empty_table_and_the_kind_of_a_column_come_back() {
    for (csv, action) in [("", ROW), ("", COLUMN), ("\"a\",b", LESS_ROW)] {
        let mut editor = document(csv);
        let before = state(&editor);
        press(&mut editor, action);
        let after = state(&editor);
        press(&mut editor, UNDO);
        assert_eq!(state(&editor), before);
        press(&mut editor, REDO);
        assert_eq!(state(&editor), after);
    }
    let mut editor = Editor::sample().unwrap();
    select(&mut editor, (1, 1));
    press(&mut editor, LESS_COLUMN);
    press(&mut editor, LESS_COLUMN);
    press(&mut editor, UNDO);
    press(&mut editor, UNDO);
    assert_eq!(
        state(&editor).kinds,
        state(&Editor::sample().unwrap()).kinds
    );
}

#[test]
fn nothing_to_undo_changes_nothing_and_a_new_change_ends_redo() {
    let mut editor = document("a\n1\n");
    let generation = editor.generation();
    for key in [UNDO, REDO, REDO_TOO] {
        assert!(!changes(&mut editor, key));
    }
    assert_eq!(editor.generation(), generation);
    editor.set(1, 0, "2").unwrap();
    editor.set(1, 0, "3").unwrap();
    press(&mut editor, UNDO);
    // The same text and a refused change are no change, so redo stays.
    editor.set(1, 0, "2").unwrap();
    assert!(editor.set(1, 0, &"x".repeat(257)).is_err());
    press(&mut editor, LESS_COLUMN);
    assert_eq!(editor.refusal(), Some(Refusal::LastColumn));
    press(&mut editor, REDO);
    assert_eq!(editor.table().cell(1, 0), Some("3"));
    press(&mut editor, UNDO);
    editor.set(1, 0, "4").unwrap();
    assert!(!changes(&mut editor, REDO));
    // With other modifiers these are other keys.
    assert!(!changes(&mut editor, (Y, true, true)));
    press(&mut editor, UNDO);
    assert_eq!(editor.table().cell(1, 0), Some("2"));
}

#[test]
fn a_cell_that_is_being_typed_is_no_change_yet() {
    let mut editor = document("a\n1\n");
    editor.set(1, 0, "2").unwrap();
    press(&mut editor, (X, false, false));
    for key in [UNDO, REDO, REDO_TOO] {
        assert!(!changes(&mut editor, key));
        assert_eq!(editor.draft(), Some("x"));
    }
    press(&mut editor, (Escape, false, false));
    press(&mut editor, UNDO);
    assert_eq!(editor.table().cell(1, 0), Some("1"));
}

/// Four formulas of 204 bytes in each row, all with the first cell below the header.
fn formulas(rows: usize) -> String {
    let formula = format!(",=A2+{}", "0".repeat(200));
    format!(
        "a,b,c,d,e\n{}",
        format!("1{}\n", formula.repeat(4)).repeat(rows)
    )
}

#[test]
fn a_change_that_does_not_fit_happens_and_says_so() {
    let mut editor = document(&formulas(40));
    editor.set(1, 0, "2").unwrap();
    select(&mut editor, (40, 0));
    press(&mut editor, ROW);
    assert!(!editor.is_unrecorded());
    // Now 160 formulas change: 32 KiB of old text.
    select(&mut editor, (0, 0));
    press(&mut editor, ROW);
    assert_eq!((editor.refusal(), editor.edits()), (None, 3));
    assert_eq!(
        editor.table().cell(2, 1).map(|text| &text[..4]),
        Some("=A3+")
    );
    assert!(editor.is_unrecorded());
    let told = body(&editor);
    // Nothing older is left either, and the line stays for a person who tries.
    for key in [UNDO, REDO] {
        assert!(!changes(&mut editor, key));
        assert!(editor.is_unrecorded());
    }
    press(&mut editor, (Right, false, false));
    press(&mut editor, (Left, false, false));
    assert!(!editor.is_unrecorded());
    // Only the line above the grid was different.
    let plain = body(&editor);
    let (line, grid) = (12 * 320..24 * 320, 24 * 320);
    assert!(told[line.clone()] != plain[line] && told[grid..] == plain[grid..]);
    // From here on there is a history again.
    let before = state(&editor);
    editor.set(2, 0, "9").unwrap();
    assert!(!editor.is_unrecorded());
    press(&mut editor, UNDO);
    assert_eq!(state(&editor), before);
    assert!(!changes(&mut editor, UNDO));
}

#[test]
fn the_oldest_changes_go_first() {
    // Small changes end at the number of steps, large ones at the bytes.
    for (length, least) in [(1, 128), (250, 45)] {
        let mut editor = document("a\n1\n");
        let mut states = vec![state(&editor)];
        for change in 0..300 {
            let text = char::from(b'a' + (change % 26) as u8).to_string();
            editor.set(1, 0, &text.repeat(length)).unwrap();
            states.push(state(&editor));
        }
        let mut undone = 0;
        while changes(&mut editor, UNDO) {
            undone += 1;
            assert_eq!(state(&editor), states[300 - undone]);
        }
        assert!((least..200).contains(&undone), "{length}: {undone}");
        for left in (0..undone).rev() {
            press(&mut editor, REDO);
            assert_eq!(state(&editor), states[300 - left]);
        }
        assert!(!changes(&mut editor, REDO));
    }
}

/// With any allocation failing, a change, an undo and a redo happen whole or not
/// at all, and the history still belongs to the table.
#[test]
fn a_lack_of_memory_never_separates_the_table_from_its_history() {
    let csv = "a,b\n1,=A2+A3+A9\n\"text\",=SUM(A2:A3)\n";
    let memory = Some(Refusal::Table(Error::OutOfMemory));
    for (at, action) in [
        ((1, 0), CLEAR),
        ((1, 0), ROW),
        ((1, 0), COLUMN),
        ((2, 0), LESS_ROW),
        ((1, 0), LESS_COLUMN),
    ] {
        let keys = [action, UNDO, REDO];
        let mut refused = 0;
        for (failing, key) in keys.into_iter().enumerate() {
            for left in 0.. {
                let mut editor = document(csv);
                editor.set(2, 1, "=A2*7").unwrap();
                select(&mut editor, at);
                let first = state(&editor);
                for key in &keys[..failing] {
                    press(&mut editor, *key);
                }
                let before = state(&editor);
                LEFT.set(Some(left));
                press(&mut editor, key);
                let enough = LEFT.replace(None) != Some(0);
                if editor.refusal().is_some() {
                    assert_eq!(editor.refusal(), memory);
                    assert_eq!(state(&editor), before, "{key:?} {left}");
                    refused += 1;
                    press(&mut editor, key);
                }
                assert!(editor.refusal().is_none() && !editor.is_unrecorded());
                let done = state(&editor);
                if failing == 1 {
                    press(&mut editor, REDO);
                    press(&mut editor, UNDO);
                } else {
                    press(&mut editor, UNDO);
                    press(&mut editor, REDO);
                    assert_eq!(state(&editor), done, "{key:?} {left}");
                    press(&mut editor, UNDO);
                }
                assert_eq!(state(&editor), first, "{action:?} {failing} {left}");
                if enough {
                    break;
                }
            }
        }
        assert!(refused > 0, "{action:?}");
    }
    // A cell that was typed after a delete and undone has no room for its older text.
    let long = format!("a\n1\n={}A100\n", "A100+".repeat(20));
    for left in 0..40 {
        let mut editor = document(&long);
        let first = state(&editor);
        select(&mut editor, (1, 0));
        press(&mut editor, LESS_ROW);
        editor.set(1, 0, "x").unwrap();
        press(&mut editor, UNDO);
        let before = state(&editor);
        LEFT.set(Some(left));
        press(&mut editor, UNDO);
        LEFT.set(None);
        if editor.refusal().is_some() {
            assert_eq!(state(&editor), before);
            press(&mut editor, UNDO);
        }
        assert_eq!(state(&editor).table, first.table);
    }
    // No memory for the history itself: the same rule as a change that does not fit.
    let mut unrecorded = 0;
    for left in 0..12 {
        let mut editor = document(csv);
        select(&mut editor, (1, 0));
        let before = state(&editor);
        LEFT.set(Some(left));
        press(&mut editor, ROW);
        LEFT.set(None);
        let after = state(&editor);
        assert_eq!(editor.refusal().is_some(), before == after);
        let lost = editor.is_unrecorded();
        unrecorded += usize::from(lost);
        press(&mut editor, UNDO);
        assert_eq!(state(&editor), if lost { after } else { before });
    }
    assert!(unrecorded > 0);
}

/// 100 tables, with a copy of every state.
#[test]
fn random_changes_are_undone_and_done_again_step_by_step() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut random = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 33) as usize % below
    };
    let (mut undone, mut redone, mut forgotten, mut lost) = (0, 0, 0, 0);
    for round in 0..100 {
        let mut editor = match round % 5 {
            0 => Editor::sample().unwrap(),
            1 => document("\u{feff}a,\"b\",c\r\n1,\"=A2*2\",\"x,y\"\n\"\",=SUM(A2:B3),\"q\"\"\""),
            2 => document(""),
            3 if round % 4 == 0 => document(&formulas(40)),
            _ => document("a,b\n1,=A2\n2,=A3+B2\n3,=IFERROR(A4;B2)\n"),
        };
        // Each state as it began, and the cursor at the change that ended it.
        let first = state(&editor);
        let mut states = vec![(first.clone(), first.cursor)];
        let (mut at, mut oldest) = (0, 0);
        let mut check = |editor: &Editor, (began, ended): &(State, _), undo: bool| {
            let mut expected = began.clone();
            if undo {
                expected.cursor = *ended;
                undone += 1;
            } else {
                redone += 1;
            }
            assert_eq!(state(editor), expected, "round {round}");
        };
        for _ in 0..if round % 7 == 0 { 400 } else { 60 } {
            for _ in 0..random(4) {
                let key = [Up, Down, Left, Right][random(4)];
                press(&mut editor, (key, false, false));
            }
            let (row, column) = editor.cursor();
            let edits = editor.edits();
            let action = random(14);
            match action {
                0 | 1 => press(&mut editor, UNDO),
                2 => press(&mut editor, REDO),
                3 | 4 => press(&mut editor, ROW),
                5 => press(&mut editor, COLUMN),
                6 => press(&mut editor, LESS_ROW),
                7 => press(&mut editor, LESS_COLUMN),
                8 => press(&mut editor, CLEAR),
                _ => {
                    let text = match random(5) {
                        0 => format!("={}{}", ["A", "$b", "C"][random(3)], random(9) + 1),
                        1 => format!("=sum(A{}:$C${})", random(5) + 1, random(9) + 1),
                        2 => "\u{e9}\"long\", ".repeat(random(18)),
                        3 => format!("{}", random(1000)),
                        _ => String::new(),
                    };
                    let _ = editor.set(row, column, &text);
                }
            }
            if editor.edits() == edits {
                continue;
            }
            if action > 2 {
                states.truncate(at + 1);
                states[at].1 = (row, column);
                let new = state(&editor);
                states.push((new.clone(), new.cursor));
                at += 1;
                if editor.is_unrecorded() {
                    oldest = at;
                    lost += 1;
                }
            } else {
                at = if action < 2 { at - 1 } else { at + 1 };
                check(&editor, &states[at], action < 2);
            }
        }
        // To the end, all the way back, and to the end again.
        for key in [REDO, UNDO, REDO_TOO] {
            while changes(&mut editor, key) {
                at = if key == UNDO { at - 1 } else { at + 1 };
                check(&editor, &states[at], key == UNDO);
            }
            if key == UNDO {
                assert!(at >= oldest);
                forgotten += usize::from(at > oldest);
            } else {
                assert_eq!(at, states.len() - 1);
            }
        }
    }
    println!("{undone} undone, {redone} done again, {forgotten} too old, {lost} too large");
    assert!(undone > 2_000 && redone > 2_000 && forgotten > 0 && lost > 0);
}
