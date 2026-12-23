//! FR-A14 first step (A-FMT-1): typed keyboard editing, row/column operations,
//! explicit refusals, bounded size and the shared pixel view. Host-only; the
//! native evidence is tools/run_table_editor.py --smoke.
use nieuw_os_table_editor::editor::{
    format_number, parse_number, Editor, Kind, Refusal, Value, NATIVE_LIMITS,
};
use nieuw_os_table_editor::render::{self, Frame};
use nieuw_os_table_editor::{Error, Limits, Table};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

fn press(editor: &mut Editor, key: PhysicalKey, modifiers: KeyboardModifiers) {
    editor.key(KeyboardEvent {
        key,
        action: KeyAction::Press,
        modifiers,
    });
}
fn keys(editor: &mut Editor, keys: &[PhysicalKey]) {
    for key in keys {
        press(editor, *key, KeyboardModifiers::default());
    }
}
fn shift() -> KeyboardModifiers {
    KeyboardModifiers {
        left_shift: true,
        ..Default::default()
    }
}
fn control() -> KeyboardModifiers {
    KeyboardModifiers {
        left_control: true,
        ..Default::default()
    }
}
fn export(editor: &Editor) -> String {
    String::from_utf8(editor.table().export().unwrap()).unwrap()
}

use PhysicalKey::*;

#[test]
fn numbers_parse_strictly_and_format_canonically() {
    for (text, hundredths) in [
        ("0", 0),
        ("12", 1200),
        ("12.5", 1250),
        ("12.05", 1205),
        ("-0.01", -1),
        ("92233720368547758.07", i64::MAX),
        ("-92233720368547758.08", i64::MIN),
    ] {
        assert_eq!(parse_number(text), Ok(hundredths), "{text}");
        let mut out = String::new();
        format_number(hundredths, &mut out).unwrap();
        assert_eq!(parse_number(&out), Ok(hundredths), "{out}");
    }
    let mut out = String::new();
    format_number(-1205, &mut out).unwrap();
    assert_eq!(out, "-12.05");
    for text in [
        "", "-", ".5", "5.", "1.234", "+1", "1e3", "1,5", " 1", "1 ", "--1", "x",
    ] {
        assert_eq!(parse_number(text), Err(Refusal::NotANumber), "{text:?}");
    }
    assert_eq!(
        parse_number("92233720368547758.08"),
        Err(Refusal::NumberTooLarge)
    );
    assert_eq!(
        parse_number("-92233720368547758.09"),
        Err(Refusal::NumberTooLarge)
    );
}

#[test]
fn constructor_accepts_only_canonical_numeric_cells_below_the_literal_header() {
    for text in ["1.5", "007", "01.00", "-0.00", "1", "1.0"] {
        let csv = format!("Header\n{text}\n");
        let table = Table::import(csv.as_bytes(), NATIVE_LIMITS).unwrap();
        assert!(
            matches!(
                Editor::new(table, vec![Kind::Number]),
                Err(Refusal::NotANumber)
            ),
            "{text}"
        );
    }
    for text in [
        "0.00",
        "-0.01",
        "7.00",
        "1.50",
        "92233720368547758.07",
        "-92233720368547758.08",
    ] {
        let csv = format!("007\n{text}\n");
        let table = Table::import(csv.as_bytes(), NATIVE_LIMITS).unwrap();
        let editor = Editor::new(table, vec![Kind::Number]).unwrap();
        assert_eq!(editor.table().cell(0, 0), Some("007"));
        assert_eq!(editor.table().cell(1, 0), Some(text));
        assert_eq!(
            editor.value(1, 0),
            Some(Value::Number(parse_number(text).unwrap()))
        );
    }
}

#[test]
fn shifted_space_and_punctuation_are_kept_as_the_actual_text_bytes() {
    let mut editor = Editor::sample().unwrap();
    keys(&mut editor, &[Down]);
    for key in [Space, Comma, Period, Slash] {
        press(&mut editor, key, shift());
    }
    assert_eq!(editor.draft(), Some(" <>?"));
    keys(&mut editor, &[Enter]);
    assert_eq!(editor.table().cell(1, 0), Some(" <>?"));
    assert_eq!(editor.refusal(), None);
}

#[test]
fn keyboard_edit_commits_typed_values_and_round_trips_through_csv() {
    let mut editor = Editor::sample().unwrap();
    assert_eq!((editor.table().rows(), editor.table().columns()), (4, 3));
    assert_eq!(editor.value(0, 1), Some(Value::Text("Qty")));
    assert_eq!(editor.value(1, 2), Some(Value::Number(450)));
    let start = editor.generation();
    // Typing starts a draft; Enter commits through the Number column type.
    keys(&mut editor, &[Down, Down, Right, Digit1, Digit2, Enter]);
    assert_eq!(editor.cursor(), (2, 1));
    assert_eq!(editor.draft(), None);
    assert_eq!(editor.table().cell(2, 1), Some("12.00"));
    assert_eq!(editor.value(2, 1), Some(Value::Number(1200)));
    assert_eq!((editor.edits(), editor.refusals()), (1, 0));
    assert!(editor.generation() > start);
    // Text column: shift gives capitals; Enter on a cell edits its current text.
    keys(
        &mut editor,
        &[Left, Enter, Backspace, Backspace, Backspace, Backspace],
    );
    press(&mut editor, M, shift());
    keys(&mut editor, &[A, R, K, E, R, S, Enter]);
    assert_eq!(editor.table().cell(2, 0), Some("Markers"));
    let csv = export(&editor);
    assert_eq!(
        csv,
        "Item,Qty,Price\r\nPaper,2.00,4.50\r\nMarkers,12.00,1.20\r\nInk,1.00,23.00\r\n"
    );
    let reopened = Table::import(csv.as_bytes(), NATIVE_LIMITS).unwrap();
    let reopened = Editor::new(reopened, vec![Kind::Text, Kind::Number, Kind::Number]).unwrap();
    assert_eq!(export(&reopened), csv);
    // Releases and unrelated modifier combinations change nothing.
    let generation = editor.generation();
    editor.key(KeyboardEvent {
        key: Digit5,
        action: KeyAction::Release,
        modifiers: KeyboardModifiers::default(),
    });
    press(&mut editor, Digit5, control());
    assert_eq!((editor.generation(), editor.draft()), (generation, None));
}

#[test]
fn caret_delete_and_typed_insertion_follow_utf8_boundaries() {
    let mut editor = Editor::sample().unwrap();
    editor.set(0, 0, "aéz").unwrap();
    // F2 opens the draft with the caret at the end; Home and Right put the
    // caret between 'a' and the two-byte 'é'; Delete removes that whole
    // character and the next keystroke inserts at the caret.
    keys(&mut editor, &[F2, Home, Right, Delete, X, Enter]);
    assert_eq!(editor.table().cell(0, 0), Some("axz"));
    assert_eq!((editor.draft(), editor.refusal()), (None, None));
}

#[test]
fn backspace_removes_whole_characters_and_refusals_keep_the_caret() {
    let mut editor = Editor::sample().unwrap();
    editor.set(0, 0, "aéz").unwrap();
    // Backspace from the end removes whole UTF-8 characters: first 'z', then
    // the two-byte 'é', landing on the boundary after 'a'.
    keys(&mut editor, &[F2, Backspace, Backspace]);
    assert_eq!(editor.draft(), Some("a"));
    assert_eq!(editor.draft_caret(), 1);
    // Escape drops the draft; the cell keeps its committed value.
    keys(&mut editor, &[Escape]);
    assert_eq!((editor.draft(), editor.refusal()), (None, None));
    assert_eq!(editor.table().cell(0, 0), Some("aéz"));
    // A refused numeric commit keeps draft and caret for the correction.
    keys(&mut editor, &[Down, Right, Right, X, Enter]);
    assert_eq!(editor.refusal(), Some(Refusal::NotANumber));
    assert_eq!(editor.draft(), Some("x"));
    assert_eq!(editor.draft_caret(), 1);
}

#[test]
fn invalid_input_is_refused_visibly_and_changes_nothing() {
    let mut editor = Editor::sample().unwrap();
    let before = export(&editor);
    keys(&mut editor, &[Down, Right, Right, X, Enter]);
    assert_eq!(editor.refusal(), Some(Refusal::NotANumber));
    assert_eq!(editor.draft(), Some("x"), "draft kept for correction");
    assert_eq!((editor.edits(), editor.refusals()), (0, 1));
    assert_eq!(export(&editor), before);
    // Escape drops the draft and the notice; the cell keeps its old value.
    keys(&mut editor, &[Escape]);
    assert_eq!((editor.refusal(), editor.draft()), (None, None));
    assert_eq!(editor.table().cell(1, 2), Some("4.50"));
    // Direct commits use the same checks.
    assert_eq!(editor.set(1, 1, "1.234"), Err(Refusal::NotANumber));
    assert_eq!(
        editor.set(1, 1, "99999999999999999999"),
        Err(Refusal::NumberTooLarge)
    );
    assert_eq!(
        editor.set(9, 0, "x"),
        Err(Refusal::Table(Error::CellOutOfBounds))
    );
    assert_eq!(export(&editor), before);
    // The header row is always text, also in a Number column.
    editor.set(0, 1, "Quantity").unwrap();
    // Existing number columns must hold numbers.
    let table = Table::import(b"A\nnope\n", NATIVE_LIMITS).unwrap();
    assert!(matches!(
        Editor::new(table, vec![Kind::Number]),
        Err(Refusal::NotANumber)
    ));
    let table = Table::import(b"A\n", NATIVE_LIMITS).unwrap();
    assert!(Editor::new(table, vec![Kind::Text, Kind::Text]).is_err());
}

#[test]
fn draft_is_bounded_by_the_cell_limit() {
    let mut editor = Editor::sample().unwrap();
    keys(&mut editor, &[Down]);
    for _ in 0..NATIVE_LIMITS.field_bytes {
        keys(&mut editor, &[Z]);
    }
    assert_eq!(editor.refusal(), None);
    keys(&mut editor, &[Z]);
    assert_eq!(editor.refusal(), Some(Refusal::Table(Error::FieldLimit)));
    assert_eq!(editor.draft().unwrap().len(), NATIVE_LIMITS.field_bytes);
    keys(&mut editor, &[Enter]);
    assert_eq!(
        editor.table().cell(1, 0).unwrap().len(),
        NATIVE_LIMITS.field_bytes
    );
}

#[test]
fn rows_and_columns_insert_and_delete_with_cursor_and_types() {
    let mut editor = Editor::sample().unwrap();
    keys(&mut editor, &[Down, Insert]);
    assert_eq!(editor.cursor(), (2, 0));
    assert_eq!(editor.table().rows(), 5);
    assert_eq!(editor.table().cell(2, 0), Some(""));
    keys(&mut editor, &[Right]);
    press(&mut editor, Insert, shift());
    assert_eq!(editor.cursor(), (2, 2));
    assert_eq!(editor.kind(2), Some(Kind::Text));
    assert_eq!(editor.kind(3), Some(Kind::Number));
    keys(&mut editor, &[P, Enter]);
    assert_eq!(
        export(&editor),
        "Item,Qty,\"\",Price\r\nPaper,2.00,\"\",4.50\r\n\"\",\"\",p,\"\"\r\nPens,10.00,\"\",1.20\r\nInk,1.00,\"\",23.00\r\n"
    );
    press(&mut editor, Delete, shift());
    press(&mut editor, Delete, control());
    assert_eq!(editor.kind(2), Some(Kind::Number));
    assert_eq!(editor.edits(), 5);
    assert_eq!(
        export(&editor),
        "Item,Qty,Price\r\nPaper,2.00,4.50\r\nPens,10.00,1.20\r\nInk,1.00,23.00\r\n"
    );
    // Delete without modifiers clears only the cell.
    keys(&mut editor, &[Delete]);
    assert_eq!(editor.table().cell(2, 2), Some(""));
    assert_eq!(editor.value(2, 2), Some(Value::Empty));
}

#[test]
fn rebuilding_a_table_after_deleting_every_row_and_column_restores_column_types() {
    let mut editor = Editor::sample().unwrap();
    for _ in 0..4 {
        keys(&mut editor, &[Down]);
        press(&mut editor, Delete, control());
    }
    for _ in 0..3 {
        press(&mut editor, Delete, shift());
    }
    assert_eq!((editor.table().rows(), editor.table().columns()), (0, 0));
    assert_eq!(editor.kind(0), None);

    keys(&mut editor, &[Insert, A, Enter]);
    assert_eq!(editor.kind(0), Some(Kind::Text));
    assert_eq!(editor.refusal(), None);
    assert_eq!(editor.table().cell(0, 0), Some("a"));
    press(&mut editor, Insert, shift());
    keys(&mut editor, &[B, Enter, Insert, C, Enter]);
    assert_eq!((editor.table().rows(), editor.table().columns()), (2, 2));
    assert_eq!(
        (editor.kind(0), editor.kind(1)),
        (Some(Kind::Text), Some(Kind::Text))
    );
    assert_eq!(editor.table().cell(0, 1), Some("b"));
    assert_eq!(editor.table().cell(1, 1), Some("c"));
    assert_eq!(editor.refusal(), None);
    assert_eq!(editor.refusals(), 0);
}

#[test]
fn first_row_of_an_imported_empty_table_has_an_editable_text_column() {
    let table = Table::import(b"", NATIVE_LIMITS).unwrap();
    let mut editor = Editor::new(table, vec![]).unwrap();
    keys(&mut editor, &[Insert, X, Enter]);
    assert_eq!(editor.kind(0), Some(Kind::Text));
    assert_eq!(editor.table().cell(0, 0), Some("x"));
    assert_eq!(editor.refusal(), None);
}

#[test]
fn table_row_and_column_operations_keep_budgets_and_refuse_at_limits() {
    let limits = Limits {
        rows: 2,
        columns: 2,
        text_bytes: 4,
        ..Limits::default()
    };
    let mut table = Table::import(b"ab\n", limits).unwrap();
    assert_eq!(table.insert_row(5), Err(Error::CellOutOfBounds));
    table.insert_row(0).unwrap();
    assert_eq!(table.insert_row(0), Err(Error::RowLimit));
    table.insert_column(1).unwrap();
    assert_eq!(table.insert_column(0), Err(Error::ColumnLimit));
    table.set_cell(0, 1, "cd").unwrap();
    assert_eq!(table.set_cell(0, 0, "e"), Err(Error::TextLimit));
    table.delete_column(1).unwrap();
    table.set_cell(0, 0, "ef").unwrap();
    assert_eq!(table.delete_column(0), Err(Error::ColumnLimit));
    assert_eq!(table.delete_column(1), Err(Error::CellOutOfBounds));
    table.delete_row(1).unwrap();
    assert_eq!(table.delete_row(1), Err(Error::CellOutOfBounds));
    table.set_cell(0, 0, "ghij").unwrap();
    assert_eq!(table.export().unwrap(), b"ghij\r\n");
    // A zero-row table gets a column with its first row.
    let mut empty = Table::import(b"", limits).unwrap();
    empty.insert_row(0).unwrap();
    assert_eq!((empty.rows(), empty.columns()), (1, 1));
    empty.delete_row(0).unwrap();
    assert_eq!(empty.export().unwrap(), b"");
}

#[test]
fn large_table_fills_to_the_native_row_limit_then_refuses_clearly() {
    let mut editor = Editor::sample().unwrap();
    while editor.table().rows() < NATIVE_LIMITS.rows {
        keys(&mut editor, &[Insert]);
        assert_eq!(editor.refusal(), None);
    }
    keys(&mut editor, &[Digit7, Enter]);
    // Each Insert lands below the cursor, so the three sample rows stay last.
    let row = editor.cursor().0;
    assert_eq!(row, NATIVE_LIMITS.rows - 4);
    keys(&mut editor, &[Insert]);
    assert_eq!(editor.refusal(), Some(Refusal::Table(Error::RowLimit)));
    assert_eq!(editor.table().rows(), NATIVE_LIMITS.rows);
    for _ in editor.table().columns()..NATIVE_LIMITS.columns {
        press(&mut editor, Insert, shift());
    }
    press(&mut editor, Insert, shift());
    assert_eq!(editor.refusal(), Some(Refusal::Table(Error::ColumnLimit)));
    let csv = editor.table().export().unwrap();
    assert!(csv.len() <= NATIVE_LIMITS.output_bytes);
    let reopened = Table::import(&csv, NATIVE_LIMITS).unwrap();
    assert_eq!(reopened.rows(), NATIVE_LIMITS.rows);
    assert_eq!(reopened.cell(row, 0), Some("7"));
    assert_eq!(reopened.cell(NATIVE_LIMITS.rows - 1, 0), Some("Ink"));
    // The view scrolls so the cursor row stays visible at the bottom.
    let frame = Frame::new(&editor, 320, 484, 1);
    // 37 data bands below the letter band; the cursor sits in the last one.
    let bottom = 24 + 12 * 37 + 6;
    assert!((24..320).any(|x| frame.pixel(x, bottom) == render::CURSOR));
}

#[test]
fn view_marks_the_sample_cursor_and_refusals_deterministically() {
    let mut editor = Editor::sample().unwrap();
    let draw = |editor: &Editor, scale| {
        let frame = Frame::new(editor, 320 * scale, 484 * scale, scale);
        let mut pixels = vec![0u32; (320 * 484 * scale * scale) as usize];
        frame.tile(0, 0, 320 * scale, 484 * scale, &mut pixels);
        pixels
    };
    let first = draw(&editor, 1);
    assert_eq!(first, draw(&editor, 1));
    assert_eq!(first[0], render::TITLE_BACKGROUND);
    assert!(
        first[..320 * 12].contains(&render::TITLE_TEXT),
        "sample label drawn"
    );
    // Cursor starts on A1, the header cell under the column-letter band.
    let a1 = (24 + 12 + 1) * 320 + 24 + 1;
    assert_eq!(first[a1 as usize], render::CURSOR);
    // Scale 2 doubles each logical pixel.
    let doubled = draw(&editor, 2);
    assert_eq!(doubled[(2 * (37 * 640) + 2 * 25) as usize], render::CURSOR);
    keys(&mut editor, &[Down, Right, X, Enter]);
    let refused = draw(&editor, 1);
    assert!(refused[320 * 12..320 * 24].contains(&render::REFUSED));
    assert!(!first[320 * 12..320 * 24].contains(&render::REFUSED));
    // A partial tile writes only its own pixels.
    let frame = Frame::new(&editor, 320, 484, 1);
    let mut tile = [7u32; 256];
    frame.tile(312, 480, 8, 4, &mut tile);
    assert!(tile[32..].iter().all(|pixel| *pixel == 7));
}

#[test]
fn deleting_header_cannot_promote_a_data_row() {
    let mut editor = Editor::sample().unwrap();
    let before = export(&editor);
    press(&mut editor, Delete, control());
    assert_eq!(export(&editor), before);
    assert_eq!(editor.cursor(), (0, 0));
    assert_eq!(editor.edits(), 0);
    assert_eq!(editor.refusal(), Some(Refusal::HeaderInUse));
    keys(&mut editor, &[Down]);
    press(&mut editor, Delete, control());
    assert_eq!(editor.table().cell(0, 0), Some("Item"));
    assert_eq!(editor.table().cell(1, 0), Some("Pens"));
    assert_eq!(editor.edits(), 1);
}

#[test]
fn refused_last_column_delete_keeps_the_current_cell_editable() {
    let table = Table::import(b"Name\nAda\n", NATIVE_LIMITS).unwrap();
    let mut editor = Editor::new(table, vec![Kind::Text]).unwrap();
    keys(&mut editor, &[Down]);
    press(&mut editor, Delete, shift());
    assert_eq!(editor.refusal(), Some(Refusal::LastColumn));
    assert_eq!(editor.table().columns(), 1);
    assert_eq!(editor.edits(), 0);
    keys(&mut editor, &[X, Enter]);
    assert_eq!(editor.table().cell(1, 0), Some("x"));
    assert_eq!(editor.edits(), 1);
    assert_eq!(editor.refusal(), None);
}

#[test]
fn header_row_and_first_column_stay_in_view_while_the_rest_scrolls() {
    let csv: String = (0..60)
        .map(|row| {
            let cells: Vec<_> = (0..10).map(|column| format!("{row}.{column}")).collect();
            cells.join(",") + "\n"
        })
        .collect();
    let at = |row: usize, column: usize| {
        let table = Table::import(csv.as_bytes(), Limits::default()).unwrap();
        let mut editor = Editor::new(table, vec![Kind::Text; 10]).unwrap();
        for _ in 0..row {
            keys(&mut editor, &[Down]);
        }
        for _ in 0..column {
            keys(&mut editor, &[Right]);
        }
        editor
    };
    let (home, last_row, last_column, last_cell) = (at(1, 1), at(59, 1), at(1, 9), at(59, 9));
    let row_before = at(58, 1);
    // Three columns and nine rows fit: gutter 24, cells of 72 by 12, grid at 24.
    let (width, height) = (24 + 3 * 72, 24 + 10 * 12);
    for scale in [1, 2] {
        let frame = |editor| Frame::new(editor, width * scale, height * scale, scale);
        let (home, rows, columns, corner) = (
            frame(&home),
            frame(&last_row),
            frame(&last_column),
            frame(&last_cell),
        );
        let mut scrolled = [false; 2];
        for y in 24 * scale..height * scale {
            for x in 0..width * scale {
                let (header, first) = (y < 48 * scale, x < 96 * scale);
                if header {
                    assert_eq!(rows.pixel(x, y), home.pixel(x, y), "{x},{y} {scale}x");
                    assert_eq!(corner.pixel(x, y), columns.pixel(x, y));
                } else {
                    scrolled[0] |= rows.pixel(x, y) != home.pixel(x, y);
                }
                if first {
                    assert_eq!(columns.pixel(x, y), home.pixel(x, y), "{x},{y} {scale}x");
                    assert_eq!(corner.pixel(x, y), rows.pixel(x, y));
                } else {
                    scrolled[1] |= columns.pixel(x, y) != home.pixel(x, y);
                }
            }
        }
        assert_eq!(scrolled, [true; 2]);
        // The cursor is in the last visible cell, not under the pinned ones.
        let (x, y) = ((width - 2) * scale, (height - 2) * scale);
        assert_eq!(corner.pixel(x, y), render::CURSOR);
        // Between the pinned row and the cursor the rows follow each other.
        let before = frame(&row_before);
        for y in 48 * scale..120 * scale {
            for x in 0..width * scale {
                assert_eq!(rows.pixel(x, y), before.pixel(x, y + 12 * scale));
            }
        }
        // Two rows and two columns: one pinned, one with the cursor.
        let two = Frame::new(&last_cell, (24 + 2 * 72) * scale, 60 * scale, scale);
        assert_eq!(two.pixel(166 * scale, 58 * scale), render::CURSOR);
        for y in 36 * scale..48 * scale {
            for x in 0..96 * scale {
                assert_eq!(two.pixel(x, y), home.pixel(x, y));
            }
        }
        // A window with one cell keeps showing the cursor.
        let small = Frame::new(&last_cell, (24 + 72) * scale, 48 * scale, scale);
        assert_eq!(small.pixel(88 * scale, 46 * scale), render::CURSOR);
    }
}

#[test]
fn last_row_number_is_legible_at_both_scales() {
    let table = Table::import(&b"x\n".repeat(4096), Limits::default()).unwrap();
    let mut editor = Editor::new(table, vec![Kind::Text]).unwrap();
    for _ in 1..4096 {
        keys(&mut editor, &[Down]);
    }
    for scale in [1, 2] {
        let frame = Frame::new(&editor, 320 * scale, 48 * scale, scale);
        // Rightmost ink of the fourth digit of "4096", then padding and a divider.
        assert!((39..46).any(|y| frame.pixel(25 * scale, y * scale) == render::TEXT));
        assert_eq!(frame.pixel(29 * scale, 40 * scale), render::GRID);
        assert_eq!(frame.pixel(31 * scale, 40 * scale), render::CURSOR);
    }
}

#[test]
fn control_home_end_and_arrows_jump_to_the_sheet_edges_without_editing() {
    let mut editor = Editor::sample().unwrap();
    let before = export(&editor);
    let (edits, refusals) = (editor.edits(), editor.refusals());
    press(&mut editor, Down, control());
    assert_eq!(editor.cursor(), (3, 0), "Ctrl+Down keeps the column");
    press(&mut editor, Right, control());
    assert_eq!(editor.cursor(), (3, 2), "Ctrl+Right keeps the row");
    press(&mut editor, Up, control());
    assert_eq!(editor.cursor(), (0, 2));
    press(&mut editor, Left, control());
    assert_eq!(editor.cursor(), (0, 0));
    press(&mut editor, End, control());
    assert_eq!(editor.cursor(), (3, 2));
    press(&mut editor, Home, control());
    assert_eq!(editor.cursor(), (0, 0));
    // Plain Home and End still only move within the row.
    keys(&mut editor, &[Down, Down, Right, End]);
    assert_eq!(editor.cursor(), (2, 2));
    keys(&mut editor, &[Home]);
    assert_eq!(editor.cursor(), (2, 0));
    // The draft stays uncommitted: Ctrl+Home is ignored while editing.
    keys(&mut editor, &[Down, Right, Digit5]);
    assert_eq!(editor.draft(), Some("5"));
    press(&mut editor, Home, control());
    assert_eq!(editor.draft(), Some("5"));
    keys(&mut editor, &[Escape]);
    // Shift and Alt chords are not navigation.
    let cursor = editor.cursor();
    let mut ctrl_shift = control();
    ctrl_shift.left_shift = true;
    press(&mut editor, Home, ctrl_shift);
    let mut ctrl_alt = control();
    ctrl_alt.left_alt = true;
    press(&mut editor, End, ctrl_alt);
    assert_eq!(editor.cursor(), cursor);
    // Movement changes no CSV and counts no edit or refusal.
    assert_eq!(export(&editor), before);
    assert_eq!((editor.edits(), editor.refusals()), (edits, refusals));
    assert_eq!(editor.draft(), None);
    assert_eq!(editor.refusal(), None);
}

#[test]
fn control_edge_navigation_is_safe_on_an_empty_table() {
    let table = Table::import(b"", NATIVE_LIMITS).unwrap();
    let mut editor = Editor::new(table, vec![]).unwrap();
    assert_eq!((editor.table().rows(), editor.table().columns()), (0, 0));
    for key in [Home, End, Up, Down, Left, Right] {
        press(&mut editor, key, control());
        assert_eq!(editor.cursor(), (0, 0));
    }
    assert_eq!(export(&editor), "");
    assert_eq!((editor.edits(), editor.refusals()), (0, 0));
    assert_eq!(editor.refusal(), None);
}

#[test]
fn edits_count_stored_changes_and_held_enter_never_toggles_the_draft() {
    for enter in [Enter, KeypadEnter] {
        let mut editor = Editor::sample().unwrap();
        let before = export(&editor);
        let repeat = KeyboardEvent {
            key: enter,
            action: KeyAction::Repeat,
            modifiers: KeyboardModifiers::default(),
        };
        keys(&mut editor, &[enter, enter]);
        assert_eq!(editor.edits(), 0);
        editor.key(repeat);
        assert_eq!(editor.draft(), None);
        keys(&mut editor, &[Down, Right, Digit2]);
        editor.key(repeat);
        assert_eq!(editor.draft(), Some("2"));
        keys(&mut editor, &[enter]);
        assert_eq!(editor.draft(), None);
        assert_eq!(editor.edits(), 0);
        assert_eq!(export(&editor), before);
        keys(&mut editor, &[Digit3, enter, Delete, Delete]);
        assert_eq!(editor.edits(), 2);
        assert_eq!(editor.table().cell(1, 1), Some(""));
        keys(&mut editor, &[X, enter]);
        editor.key(repeat);
        assert_eq!(editor.draft(), Some("x"));
        assert_eq!(editor.refusals(), 1);
        assert_eq!(editor.edits(), 2);
    }
}

#[test]
fn direct_set_invalidates_the_frame_only_on_a_stored_change() {
    let mut editor = Editor::sample().unwrap();
    let before = editor.generation();
    editor.set(1, 2, "8").unwrap();
    assert_eq!(editor.generation(), before + 1);
    assert_eq!(editor.table().cell(1, 2), Some("8.00"));
    editor.set(1, 2, "8.00").unwrap();
    assert_eq!(editor.set(1, 2, "oops"), Err(Refusal::NotANumber));
    assert_eq!(editor.generation(), before + 1);
    assert_eq!(editor.table().cell(1, 2), Some("8.00"));
}

#[test]
fn oversized_tiles_fill_only_the_available_output_without_wrapping() {
    let editor = Editor::sample().unwrap();
    let frame = Frame::new(&editor, 320, 240, 1);
    let mut tile = [7; 8];
    frame.tile(0, 0, 65536, 65536, &mut tile);
    assert_eq!(tile, [render::TITLE_BACKGROUND; 8]);
    frame.tile(u32::MAX, u32::MAX, 2, 2, &mut tile);
    assert_eq!(tile[..4], [render::BACKGROUND; 4]);
    assert_eq!(tile[4..], [render::TITLE_BACKGROUND; 4]);
    frame.tile(0, 0, 0, u32::MAX, &mut tile);
    assert_eq!(tile[..4], [render::BACKGROUND; 4]);
}

#[test]
fn a_clicked_cell_is_the_cell_under_the_pointer_and_stays_there() {
    let csv: String = (0..60).map(|row| format!("{row},b,c,d,e,f\n")).collect();
    for scale in [1, 2] {
        // Four columns and nine rows; the last column is cut off by the window.
        let (width, height) = ((24 + 4 * 72 + 20) * scale, (24 + 10 * 12) * scale);
        let table = Table::import(csv.as_bytes(), Limits::default()).unwrap();
        let mut editor = Editor::new(table, vec![Kind::Text; 6]).unwrap();
        for _ in 0..40 {
            keys(&mut editor, &[Down]);
        }
        keys(&mut editor, &[End]);
        let shown = |editor: &Editor| {
            let frame = Frame::new(editor, width, height, scale);
            let mut cells = Vec::new();
            for y in 0..height {
                for x in 0..width {
                    if let Some(cell) = frame.cell(x, y) {
                        cells.push((x, y, cell, frame.pixel(x, y) == render::CURSOR));
                    }
                }
            }
            (cells, frame.view())
        };
        let (before, view) = shown(&editor);
        assert_eq!(before.len() as u32, 4 * 72 * 9 * 12 * scale * scale);
        for row in [35, 40, 33, 0, 36] {
            for column in [0, 3, 5] {
                editor.select((row, column), view);
                let (cells, _) = shown(&editor);
                for (old, new) in before.iter().zip(&cells) {
                    assert_eq!(old.2, new.2, "the view moved");
                    assert!(!new.3 || new.2 == (row, column));
                }
                assert!(cells.iter().any(|cell| cell.3), "no cursor");
            }
        }
        // The keyboard still brings the cursor into view, at both ends.
        for key in [Up, Down] {
            for _ in 0..45 {
                keys(&mut editor, &[key]);
                assert!(shown(&editor).0.iter().any(|cell| cell.3));
            }
        }
        // With one place for a cell, that place is the cursor.
        let one = Frame::new(&editor, (24 + 72) * scale, 48 * scale, scale);
        assert_eq!(one.cell(30 * scale, 40 * scale), Some(editor.cursor()));
    }
}

#[test]
fn a_click_keeps_the_draft_or_stays_with_the_reason() {
    let mut editor = Editor::sample().unwrap();
    editor.select((1, 1), (0, 0));
    keys(&mut editor, &[X]);
    editor.select((2, 0), (0, 0));
    assert_eq!(editor.cursor(), (1, 1));
    assert_eq!(editor.draft(), Some("x"));
    assert_eq!(editor.refusal(), Some(Refusal::NotANumber));
    keys(&mut editor, &[Backspace, Digit7]);
    let before = (editor.edits(), editor.generation());
    editor.select((2, 0), (0, 0));
    assert_eq!((editor.cursor(), editor.draft()), ((2, 0), None));
    assert_eq!(editor.table().cell(1, 1), Some("7.00"));
    assert_eq!(editor.edits(), before.0 + 1);
    assert!(editor.generation() > before.1);
    // The same cell again, or no cell, is no change; an accent ends.
    accent(&mut editor, false, &[]);
    let before = editor.generation();
    editor.select((2, 0), (0, 0));
    editor.select((99, 0), (0, 0));
    assert_eq!((editor.cursor(), editor.generation()), ((2, 0), before));
    keys(&mut editor, &[E]);
    assert_eq!(editor.draft(), Some("e"));
}

#[test]
fn narrow_draft_tracks_the_caret_at_both_scales() {
    let mut editor = Editor::sample().unwrap();
    editor
        .set(0, 0, "                                ")
        .unwrap();
    keys(&mut editor, &[F2]);
    for scale in [1, 2] {
        let caret = |editor: &Editor| {
            let frame = Frame::new(editor, 120 * scale, 240 * scale, scale);
            // After the five-character A1 prefix, only the caret and the dots of a
            // mark have ink. A dot is one pixel wide.
            let ink = |x: u32| frame.pixel(x * scale, 21 * scale) == render::TEXT;
            (34..120).find(|x| ink(*x) && ink(x + 1))
        };
        assert_eq!(caret(&editor), Some(112));
        keys(&mut editor, &[Home]);
        assert_eq!(caret(&editor), Some(34));
        keys(&mut editor, &[Right]);
        assert_eq!(caret(&editor), Some(40));
        keys(&mut editor, &[End]);
    }
    assert_eq!(editor.draft_caret(), 32);
}

#[test]
fn committed_cell_displays_one_glyph_per_scalar_at_both_scales() {
    let mut actual = Editor::sample().unwrap();
    let mut fallback = Editor::sample().unwrap();
    actual.set(0, 0, "Aß界🦀Z").unwrap();
    fallback.set(0, 0, "A???Z").unwrap();
    for scale in [1, 2] {
        let a = Frame::new(&actual, 320 * scale, 484 * scale, scale);
        let b = Frame::new(&fallback, 320 * scale, 484 * scale, scale);
        for y in 12 * scale..24 * scale {
            for x in 0..320 * scale {
                assert_eq!(a.pixel(x, y), b.pixel(x, y), "status {scale}x ({x}, {y})");
            }
        }
        for y in 36 * scale..48 * scale {
            for x in 24 * scale..120 * scale {
                assert_eq!(a.pixel(x, y), b.pixel(x, y), "{scale}x ({x}, {y})");
            }
        }
    }
    assert_eq!(actual.table().cell(0, 0), Some("Aß界🦀Z"));
}

/// Right Alt with `'` or `"`, and then `keys`.
fn accent(editor: &mut Editor, left_shift: bool, then: &[PhysicalKey]) {
    let modifiers = KeyboardModifiers {
        right_alt: true,
        left_shift,
        ..KeyboardModifiers::default()
    };
    press(editor, RightAlt, modifiers);
    press(editor, Quote, modifiers);
    keys(editor, then);
}

fn repeat(editor: &mut Editor, key: PhysicalKey) {
    editor.key(KeyboardEvent {
        key,
        action: KeyAction::Repeat,
        modifiers: KeyboardModifiers::default(),
    });
}

#[test]
fn accents_are_typed_as_in_the_text_editor_of_files() {
    let mut editor = Editor::sample().unwrap();
    // The first character opens the cell, as any other does.
    accent(&mut editor, false, &[E]);
    assert_eq!((editor.draft(), editor.draft_caret()), (Some("é"), 2));
    accent(&mut editor, true, &[LeftShift]);
    press(&mut editor, O, shift());
    accent(&mut editor, false, &[Q]);
    accent(&mut editor, true, &[Space]);
    assert_eq!(editor.draft(), Some("éÖ'q\""));
    keys(&mut editor, &[Backspace, Backspace, Backspace, Backspace]);
    assert_eq!(editor.draft(), Some("é"));
    // Escape and Backspace drop only the accent, also when they are held.
    for key in [Escape, Backspace] {
        accent(&mut editor, false, &[key]);
        repeat(&mut editor, key);
        assert_eq!(editor.draft(), Some("é"));
        keys(&mut editor, &[A, Backspace]);
        assert_eq!(editor.draft(), Some("é"));
    }
    accent(&mut editor, false, &[]);
    repeat(&mut editor, Quote);
    keys(&mut editor, &[I, Enter]);
    assert_eq!(editor.table().cell(0, 0), Some("éí"));
    // Any other key ends the accent; without a table there is nothing to type in.
    accent(&mut editor, false, &[Right, Left, E]);
    assert_eq!(editor.draft(), Some("e"));
    keys(&mut editor, &[Escape]);
    accent(&mut editor, false, &[]);
    editor.drop_accent();
    keys(&mut editor, &[E]);
    assert_eq!(editor.draft(), Some("e"));
    let mut empty = Editor::new(Table::import(b"", Limits::default()).unwrap(), vec![]).unwrap();
    accent(&mut empty, false, &[Insert, E]);
    assert_eq!(empty.draft(), Some("e"));
}

#[test]
fn the_cell_limit_counts_bytes_and_caps_lock_counts() {
    let mut editor = Editor::sample().unwrap();
    editor.set(0, 0, &"x".repeat(255)).unwrap();
    keys(&mut editor, &[F2]);
    for second in [E, Q] {
        accent(&mut editor, false, &[second]);
        assert_eq!(editor.refusal(), Some(Refusal::Table(Error::FieldLimit)));
        assert_eq!(editor.draft().map(str::len), Some(255));
    }
    keys(&mut editor, &[Backspace]);
    accent(&mut editor, false, &[E]);
    assert_eq!(
        (editor.refusal(), editor.draft().map(str::len)),
        (None, Some(256))
    );
    keys(&mut editor, &[Escape]);
    let caps_lock = KeyboardModifiers {
        caps_lock: true,
        ..KeyboardModifiers::default()
    };
    press(&mut editor, A, caps_lock);
    press(&mut editor, Digit1, caps_lock);
    press(&mut editor, LeftBracket, caps_lock);
    assert_eq!(editor.draft(), Some("A1["));
}

#[test]
fn an_accented_letter_is_drawn_and_another_character_replaced() {
    let line = |text: &str| {
        let mut editor = Editor::sample().unwrap();
        editor.set(1, 0, text).unwrap();
        let frame = Frame::new(&editor, 320, 484, 1);
        // The cell A2, without the lines around it.
        (0..11 * 71)
            .map(|at| frame.pixel(25 + at % 71, 49 + at / 71))
            .collect::<Vec<_>>()
    };
    assert_eq!(line("é"), line("É"));
    for other in ["e", "?", "è", "ë"] {
        assert!(line("é") != line(other), "{other}");
    }
    assert!(line("€ß") == line("??"));
}

#[test]
fn blocked_movement_dismisses_one_notice_and_invalidates_only_once() {
    let mut editor = Editor::sample().unwrap();
    let before = export(&editor);
    press(&mut editor, Delete, control());
    assert_eq!(editor.refusal(), Some(Refusal::HeaderInUse));
    let refused = editor.generation();
    keys(&mut editor, &[Left, Left]);
    assert_eq!(editor.refusal(), None);
    assert_eq!(editor.generation(), refused + 1);
    assert_eq!((editor.edits(), editor.refusals()), (0, 1));
    assert_eq!(export(&editor), before);
}

#[test]
fn unsupported_edit_chords_preserve_the_draft_and_any_notice() {
    for modifiers in [
        control(),
        KeyboardModifiers {
            left_alt: true,
            ..Default::default()
        },
        KeyboardModifiers {
            right_super: true,
            ..Default::default()
        },
    ] {
        for refused in [false, true] {
            let mut editor = Editor::sample().unwrap();
            let csv = export(&editor);
            if refused {
                keys(&mut editor, &[Down, Right, Right, X, Enter]);
            } else {
                keys(&mut editor, &[X]);
            }
            let cursor = editor.cursor();
            let generation = editor.generation();
            for key in [Enter, KeypadEnter, Escape, Home, Backspace] {
                press(&mut editor, key, modifiers);
                assert_eq!(editor.draft(), Some("x"));
                assert_eq!(editor.draft_caret(), 1);
                assert_eq!(editor.cursor(), cursor);
                assert_eq!(editor.refusal(), refused.then_some(Refusal::NotANumber));
                assert_eq!(editor.generation(), generation);
                assert_eq!(export(&editor), csv);
            }
        }
    }
}

#[test]
fn column_headers_match_status_addresses_through_iv() {
    // At 96 logical pixels only the selected column fits in the viewport.
    let csv = ",".repeat(255) + "x\n";
    let table = Table::import(csv.as_bytes(), Limits::default()).unwrap();
    let mut editor = Editor::new(table, vec![Kind::Text; 256]).unwrap();
    for (column, label) in [(25, "Z"), (26, "AA"), (51, "AZ"), (52, "BA"), (255, "IV")] {
        while editor.cursor().1 < column {
            let previous = editor.cursor().1;
            keys(&mut editor, &[Right]);
            assert_eq!(editor.cursor().1, previous + 1);
        }
        for scale in [1, 2] {
            let frame = Frame::new(&editor, 96 * scale, 120 * scale, scale);
            for (x, y, expected) in [(27, 27, label.to_owned()), (4, 15, format!("{label}1"))] {
                let mut bytes = [0; 18 * 7 * 4];
                let geometry =
                    ui_core::Geometry::new(18, 7, 18, bytes.len(), ui_core::PixelFormat::Rgb)
                        .unwrap();
                ui_core::Canvas::new(&mut bytes, geometry).unwrap().text(
                    0,
                    0,
                    expected.as_bytes(),
                    ui_core::Color::new(255, 0, 0),
                    1,
                );
                for i in 0..expected.len() as u32 * 6 {
                    for j in 0..7 {
                        assert_eq!(
                            frame.pixel((x + i) * scale, (y + j) * scale) == render::TEXT,
                            bytes[((j * 18 + i) * 4) as usize] != 0,
                            "{expected} {scale}x"
                        );
                    }
                }
            }
        }
    }
    assert!(matches!(
        Table::import(format!(",{csv}").as_bytes(), Limits::default()),
        Err(Error::ColumnLimit)
    ));
}

#[test]
fn shifted_digits_commit_as_literal_symbols() {
    let mut editor = Editor::sample().unwrap();
    keys(&mut editor, &[Down]);
    for digit in [
        Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9, Digit0,
    ] {
        press(&mut editor, digit, shift());
    }
    keys(&mut editor, &[Enter]);
    assert_eq!(editor.table().cell(1, 0), Some("!@#$%^&*()"));
}
