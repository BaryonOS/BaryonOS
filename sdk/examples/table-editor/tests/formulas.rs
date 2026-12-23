//! Formulas in the grid: the cell shows a result, the table keeps the text as
//! typed. The pixels are read back as text. Host only.
use nieuw_os_graphics::text::labels::{DUTCH, ENGLISH, UI};
use nieuw_os_spreadsheet::{decimal, CellError};
use nieuw_os_table_editor::{
    editor::{Editor, Refusal, NATIVE_LIMITS},
    render::{self, Frame},
    Error, Table,
};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};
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

const SIZE: (u32, u32) = (320, 484);
/// Glyphs in a cell, and in the line above the grid at `SIZE`.
const CELL: usize = 11;
const LINE: usize = 52;

fn document(csv: &str) -> Editor {
    Editor::document(Table::import(csv.as_bytes(), NATIVE_LIMITS).unwrap()).unwrap()
}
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
fn shifted(editor: &mut Editor, key: PhysicalKey) {
    let modifiers = KeyboardModifiers {
        left_shift: true,
        ..Default::default()
    };
    press(editor, key, modifiers);
}
fn controlled(editor: &mut Editor, key: PhysicalKey) {
    let modifiers = KeyboardModifiers {
        left_control: true,
        ..Default::default()
    };
    press(editor, key, modifiers);
}
fn select(editor: &mut Editor, row: usize, column: usize) {
    keys(editor, &[Up; 256]);
    keys(editor, &[Home]);
    keys(editor, &vec![Down; row]);
    keys(editor, &vec![Right; column]);
    assert_eq!(editor.cursor(), (row, column));
}

type Glyph = [bool; 42];
fn glyph(byte: u8) -> Glyph {
    let mut bytes = [0; 6 * 7 * 4];
    let geometry = ui_core::Geometry::new(6, 7, 6, bytes.len(), ui_core::PixelFormat::Rgb).unwrap();
    let mut canvas = ui_core::Canvas::new(&mut bytes, geometry).unwrap();
    canvas.text(0, 0, &[byte], ui_core::Color::new(255, 0, 0), 1);
    core::array::from_fn(|at| bytes[at * 4] != 0)
}
/// Three dots on the line: the text goes on outside the cell. Read as an ellipsis.
const CUT: Glyph = {
    let mut picture = [false; 42];
    let mut at = 30;
    while at < 42 {
        picture[at] = at % 6 % 2 == 0 && at % 6 < 5;
        at += 1;
    }
    picture
};
/// The character with this picture, a letter as its capital.
fn character(picture: Glyph) -> Option<char> {
    if picture == CUT {
        return Some('…');
    }
    (b' '..=b'~')
        .find(|byte| glyph(*byte) == picture)
        .map(char::from)
}
/// `text` as `read` gives it back. Independent of the font: only the case of a
/// letter is lost, and what is not ASCII is a question mark.
fn drawn(text: &str) -> String {
    text.chars()
        .map(|ch| if ch.is_ascii() { ch } else { '?' })
        .map(|ch| ch.to_ascii_uppercase())
        .collect()
}

/// The text in `count` places from logical (`x`, `y`), if every place is a glyph.
fn read(frame: &Frame, scale: u32, x: u32, y: u32, count: usize) -> Option<String> {
    let ink = |x: u32, y: u32| {
        [render::TEXT, render::REFUSED].contains(&frame.pixel(x * scale, y * scale))
    };
    let text = (0..count as u32)
        .map(|at| {
            character(core::array::from_fn(|i| {
                ink(x + at * 6 + i as u32 % 6, y + i as u32 / 6)
            }))
        })
        .collect::<Option<String>>()?;
    Some(text)
}

#[derive(Debug, PartialEq)]
enum Side {
    Left,
    Right,
}

/// What the grid shows in a place of the grid, on which side, and if as an error.
fn place(frame: &Frame, scale: u32, row: u32, column: u32) -> (String, Side, bool) {
    let (x, y) = (24 + column * 72, 24 + 12 * (row + 1));
    let error = (0..72 * 12)
        .any(|i| frame.pixel((x + i % 72) * scale, (y + i / 72) * scale) == render::REFUSED);
    if let Some(text) = read(frame, scale, x + 3, y + 3, CELL) {
        return (text.trim_end().into(), Side::Left, error);
    }
    let text = read(frame, scale, x + 4, y + 3, CELL).expect("text in the cell");
    (text.trim_start().into(), Side::Right, error)
}
fn frame(editor: &Editor) -> Frame<'_> {
    Frame::new(editor, SIZE.0, SIZE.1, 1)
}
fn cell(editor: &Editor, row: u32, column: u32) -> (String, Side, bool) {
    place(&frame(editor), 1, row, column)
}
fn line(editor: &Editor) -> String {
    read(&frame(editor), 1, 4, 15, LINE)
        .unwrap()
        .trim_end()
        .into()
}
fn number(text: &str) -> (String, Side, bool) {
    (drawn(text), Side::Right, false)
}
fn typed(text: &str) -> (String, Side, bool) {
    (drawn(text), Side::Left, false)
}
/// `text` in a cell that has no room for the rest.
fn cut(text: &str) -> (String, Side, bool) {
    (drawn(text) + "…", Side::Left, false)
}
fn error() -> (String, Side, bool) {
    (drawn(UI.sheets_error()), Side::Left, true)
}

#[test]
fn a_formula_shows_its_result_and_keeps_its_text() {
    let csv = "Item,Total\n2,=A2*3\n4,=som(A2:A3)\n";
    let mut editor = document(csv);
    for scale in [1, 2] {
        let frame = Frame::new(&editor, SIZE.0 * scale, SIZE.1 * scale, scale);
        assert_eq!(place(&frame, scale, 1, 1), number("6"));
        assert_eq!(place(&frame, scale, 2, 1), number("6"));
        assert_eq!(place(&frame, scale, 1, 0), typed("2"));
    }
    // The line shows the formula, and so does the cell that is edited.
    select(&mut editor, 2, 1);
    assert_eq!(line(&editor), drawn("B3  =som(A2:A3)"));
    keys(&mut editor, &[F2]);
    assert_eq!(editor.draft(), Some("=som(A2:A3)"));
    assert_eq!(line(&editor), drawn("B3 > =som(A2:A3)_"));
    keys(&mut editor, &[Enter]);
    assert_eq!(editor.edits(), 0);
    // Another value counts at once, before any other key.
    select(&mut editor, 1, 0);
    keys(&mut editor, &[Digit5, Enter]);
    assert_eq!(cell(&editor, 1, 1), number("15"));
    assert_eq!(cell(&editor, 2, 1), number("9"));
    let kept = editor.table().export_kept().unwrap();
    assert_eq!(kept, csv.replace("\n2,", "\n5,").as_bytes());
}

#[test]
fn only_cells_below_the_header_of_a_document_calculate() {
    let editor = document("=1+1,Total\n=A1,=1+1\n");
    assert_eq!(cell(&editor, 0, 0), typed("=1+1"));
    assert_eq!(line(&editor), drawn("A1  =1+1"));
    // The header is text for a formula too.
    assert_eq!(cell(&editor, 1, 0), typed("=1+1"));
    assert_eq!(cell(&editor, 1, 1), number("2"));

    // In the sample only the columns with numbers calculate.
    let mut editor = Editor::sample().unwrap();
    editor.set(1, 0, "=1+1").unwrap();
    editor.set(1, 1, "=C2*2").unwrap();
    editor.set(0, 2, "=1+1").unwrap();
    assert_eq!(editor.table().cell(1, 1), Some("=C2*2"));
    assert_eq!(cell(&editor, 1, 0), typed("=1+1"));
    assert_eq!(cell(&editor, 1, 1), number("9"));
    assert_eq!(cell(&editor, 0, 2), typed("=1+1"));
    assert_eq!(cell(&editor, 1, 2), number("4.50"));
    // A number is still written with two decimals, and a word is refused.
    editor.set(1, 1, "7").unwrap();
    assert_eq!(editor.table().cell(1, 1), Some("7.00"));
    assert_eq!(editor.set(1, 1, "x=1"), Err(Refusal::NotANumber));
}

#[test]
fn a_cell_that_is_no_formula_stays_as_typed() {
    let cells = [
        "0012", "2026", "1.234,56", "+5", "'=1+1", " 7", "a=1", "€ 5", "-",
    ];
    let mut csv = String::from("Typed,Formula\n");
    for (at, text) in cells.iter().enumerate() {
        csv += &format!("\"{text}\",=A{}\n", at + 2);
    }
    let mut editor = document(&csv);
    for (at, text) in cells.iter().enumerate() {
        assert_eq!(cell(&editor, at as u32 + 1, 0), typed(text), "{text}");
    }
    let results = [
        number("12"),
        number("2026"),
        error(),
        number("5"),
        typed("=1+1"),
        number("7"),
        typed("a=1"),
        typed("€ 5"),
        typed("-"),
    ];
    for (at, result) in results.iter().enumerate() {
        assert_eq!(&cell(&editor, at as u32 + 1, 1), result);
    }
    // The error is in the number that was typed wrong.
    select(&mut editor, 4 - 1, 1);
    let kind = CellError::Arithmetic(decimal::Kind::Syntax);
    assert_eq!(line(&editor), drawn(&format!("B4  A4: {kind}  =A4")));
    select(&mut editor, 4 - 1, 0);
    assert_eq!(line(&editor), drawn("A4  1.234,56"));
}

#[test]
fn an_error_shows_a_word_and_the_line_says_why_and_where() {
    let zero = CellError::Arithmetic(decimal::Kind::DivideByZero);
    let rows = [
        ("=1/0", "", zero),
        ("=A2+1", "A2: ", zero),
        ("=A5", "", CellError::Cycle),
        ("=A4", "", CellError::Cycle),
        ("=B2+1", "", CellError::Text),
        ("=MAX(B2)", "", CellError::NoNumbers),
        ("=nope(1)", "", CellError::UnknownName),
        ("=Q1", "", CellError::InvalidReference),
        ("=SUM(1,5)", "", CellError::AmbiguousComma),
        ("=", "", CellError::Arithmetic(decimal::Kind::Empty)),
        (
            "=9999999999+1",
            "",
            CellError::Arithmetic(decimal::Kind::Range),
        ),
    ];
    let mut csv = String::from("Formula,Text\n");
    for (formula, ..) in rows {
        csv += &format!("\"{formula}\",word\n");
    }
    let mut editor = document(&csv);
    for (at, (formula, place, kind)) in rows.iter().enumerate() {
        let row = at + 1;
        assert_eq!(cell(&editor, row as u32, 0), error(), "{formula}");
        select(&mut editor, row, 0);
        let text = format!("A{}  {place}{kind}  {formula}", row + 1);
        let text: String = drawn(&text).chars().take(LINE).collect();
        assert_eq!(line(&editor), text.trim_end());
    }
    // A repaired cell repairs the cells that use it.
    select(&mut editor, 1, 0);
    keys(&mut editor, &[Digit8, Enter]);
    assert_eq!(cell(&editor, 2, 0), number("9"));
}

#[test]
fn every_word_and_reason_fits() {
    for labels in [&ENGLISH, &DUTCH] {
        let word = labels.sheets_error();
        assert!(word.is_ascii() && word.len() <= CELL, "{word}");
        for refusal in [
            Refusal::NotANumber,
            Refusal::NumberTooLarge,
            Refusal::HeaderInUse,
            Refusal::LastColumn,
            Refusal::Formulas,
            Refusal::Table(Error::RowLimit),
            Refusal::Table(Error::ColumnLimit),
            Refusal::Table(Error::FieldLimit),
            Refusal::Table(Error::TextLimit),
            Refusal::Table(Error::OutOfMemory),
            Refusal::Table(Error::CellOutOfBounds),
        ] {
            let reason = render::reason(refusal, labels);
            let text = format!("{}: {reason}", labels.sheets_refused());
            assert!(text.is_ascii() && text.len() <= LINE, "{text}");
        }
    }
    use decimal::Kind::*;
    let arithmetic = [
        Empty,
        Syntax,
        DivideByZero,
        Range,
        TooLong,
        Nesting,
        Unsupported,
    ];
    let reasons = [
        CellError::Cycle,
        CellError::UnknownName,
        CellError::InvalidReference,
        CellError::AmbiguousComma,
        CellError::Text,
        CellError::NoNumbers,
        CellError::TooMuchWork,
    ];
    for reason in reasons
        .into_iter()
        .chain(arithmetic.map(CellError::Arithmetic))
    {
        let text = format!("P256  P255: {reason}");
        assert!(text.is_ascii() && text.len() <= LINE, "{text}");
    }
}

#[test]
fn a_refusal_is_said_in_the_language_of_the_app() {
    let dutch = cfg!(feature = "locale-nl");
    let mut editor = Editor::sample().unwrap();
    select(&mut editor, 1, 1);
    keys(&mut editor, &[X, Enter]);
    let said = ["REFUSED: NOT A NUMBER", "GEWEIGERD: GEEN GETAL"];
    assert_eq!(line(&editor), said[usize::from(dutch)]);
}

#[test]
fn a_number_that_is_too_wide_loses_decimals_but_no_digits() {
    for (formula, shown) in [
        ("=1234567,25", "1234567,25"),
        ("=-9999999999", "-9999999999"),
        // Rounded by the engine, by the cell, and by both.
        ("=1/8", "0,125"),
        ("=1/3", "~0,33333333"),
        ("=2/3", "~0,66666667"),
        ("=1234567,123456789", "~1234567,12"),
        ("=1000-0,000000001", "~1000"),
        ("=-0,0000000004*1", "0"),
        ("=1234567890+0,5", "~1234567891"),
        ("=-1234567890-0,25", "###########"),
        ("=9999999999+0,9", "###########"),
    ] {
        let editor = document(&format!("Head\n\"{formula}\"\n"));
        let expected = if formula == "=-0,0000000004*1" {
            // Below nine decimals nothing is left but the mark.
            number("~0")
        } else {
            number(shown)
        };
        assert_eq!(cell(&editor, 1, 0), expected, "{formula}");
    }
}

#[test]
fn a_cell_with_only_signs_gives_the_reason() {
    let said = ["NUMBER TOO WIDE FOR THE CELL", "GETAL TE BREED VOOR DE CEL"]
        [usize::from(cfg!(feature = "locale-nl"))];
    let mut editor = document("Head,Text\n\"=9999999999+0,9\",\"=\"\"##\"\"\"\n=1/3,x\n");
    assert_eq!(cell(&editor, 1, 0), number("###########"));
    select(&mut editor, 1, 0);
    assert_eq!(line(&editor), format!("A2  {said}  =9999999999+0,9"));
    // Signs that are the text itself, and a rounded number, need no reason.
    keys(&mut editor, &[Right]);
    assert_eq!(cell(&editor, 1, 1), typed("##"));
    assert_eq!(line(&editor), "B2  =\"##\"");
    select(&mut editor, 2, 0);
    assert_eq!(line(&editor), "A3  =1/3");
}

#[test]
fn a_text_result_is_drawn_as_text() {
    let editor = document(concat!(
        "Text,Result\n",
        "Zoë and more words,=A2\n",
        "1,\"=IF(A3=1;\"\"yes\"\";\"\"no\"\")\"\n",
        "1,\"=IF(1;\"\"\"\";2)\"\n",
        "1,=C9\n",
    ));
    let cut = cut("Zoë and mo");
    assert_eq!(cell(&editor, 1, 0), cut);
    assert_eq!(cell(&editor, 1, 1), cut);
    assert_eq!(cell(&editor, 2, 1), typed("yes"));
    assert_eq!(cell(&editor, 3, 1), typed(""));
    // An empty cell counts as zero, also outside the table.
    assert_eq!(cell(&editor, 4, 1), number("0"));
}

#[test]
fn text_that_does_not_fit_is_marked() {
    // Nothing that can be typed looks like the mark.
    assert!((0..=255).all(|byte| glyph(byte) != CUT));
    let editor = document(concat!(
        "123456789012,Result\n",
        "12345678901,=A1\n",
        "123456789012,\n",
        "ééééééééééé,\n",
        "éééééééééééé,\n",
        "~#~#~#~#~#~#,\n",
        "a\x7f,\n",
    ));
    // The header, typed text and results; eleven characters fit.
    assert_eq!(cell(&editor, 0, 0), cut("1234567890"));
    assert_eq!(cell(&editor, 1, 0), typed("12345678901"));
    assert_eq!(cell(&editor, 2, 0), cut("1234567890"));
    assert_eq!(cell(&editor, 3, 0), typed("ééééééééééé"));
    assert_eq!(cell(&editor, 4, 0), cut("éééééééééé"));
    assert_eq!(cell(&editor, 5, 0), cut("~#~#~#~#~#"));
    // Nothing is cut off here, whatever the byte.
    assert_eq!(cell(&editor, 6, 0), typed("a?"));
    assert_eq!(cell(&editor, 1, 1), cut("1234567890"));
    // A number of the sample is right-aligned.
    let mut editor = Editor::sample().unwrap();
    for (text, shown) in [
        ("12345678.90", "12345678.90"),
        ("123456789.01", "123456789.…"),
    ] {
        editor.set(1, 1, text).unwrap();
        assert_eq!(cell(&editor, 1, 1), (shown.into(), Side::Right, false));
    }
}

#[test]
fn separators_and_text_of_a_formula_can_be_typed() {
    let mut editor = document("Head\nx\n");
    select(&mut editor, 1, 0);
    keys(&mut editor, &[Equal, I, F]);
    shifted(&mut editor, Digit9);
    keys(&mut editor, &[Digit0, Semicolon, Digit1, Semicolon]);
    shifted(&mut editor, Quote);
    keys(&mut editor, &[O]);
    shifted(&mut editor, Quote);
    shifted(&mut editor, Digit0);
    keys(&mut editor, &[Enter]);
    assert_eq!(editor.table().cell(1, 0), Some("=if(0;1;\"o\")"));
    assert_eq!(cell(&editor, 1, 0), typed("o"));
    keys(&mut editor, &[Quote, Equal, Enter]);
    assert_eq!(cell(&editor, 1, 0), typed("'="));
}

#[test]
fn every_change_of_the_table_and_the_window_gives_new_results() {
    let mut csv = String::from("A,B,C,D,E,F\n");
    for row in 2..=60 {
        csv += &format!("{row},=A{row}+0,=A{row}+1,=A{row}+2,=A{row}+3,=A{row}+4\n");
    }
    let mut editor = document(&csv);
    assert_eq!(cell(&editor, 1, 1), number("2"));
    editor.set(1, 0, "70").unwrap();
    assert_eq!(cell(&editor, 1, 1), number("70"));
    // Down and to the right; the header row and the first column stay.
    select(&mut editor, 59, 5);
    let bottom = (SIZE.1 - 24) / 12 - 2;
    assert_eq!(cell(&editor, bottom, 0), typed("60"));
    assert_eq!(cell(&editor, bottom, 3), number("64"));
    assert_eq!(cell(&editor, bottom - 1, 2), number("62"));
    // Another size of the window, from the same editor.
    let small = Frame::new(&editor, SIZE.0, 24 + 12 * 4, 1);
    assert_eq!(place(&small, 1, 2, 3), number("64"));
    assert_eq!(place(&small, 1, 1, 3), number("63"));
    assert_eq!(cell(&editor, bottom, 3), number("64"));
    // A deleted row moves the other cells, which are no formulas here.
    let mut editor = document("A\n2\n3\n");
    assert_eq!(cell(&editor, 1, 0), typed("2"));
    select(&mut editor, 1, 0);
    controlled(&mut editor, Delete);
    assert_eq!(cell(&editor, 1, 0), typed("3"));
    // An inserted column of a document calculates too.
    shifted(&mut editor, Insert);
    keys(&mut editor, &[Equal, A, Digit2, Enter]);
    assert_eq!(cell(&editor, 1, 1), number("3"));
}

#[test]
fn rows_and_columns_do_not_move_under_a_formula() {
    type Do = fn(&mut Editor);
    let row: Do = |editor| keys(editor, &[Insert]);
    let column: Do = |editor| shifted(editor, Insert);
    let less_row: Do = |editor| controlled(editor, Delete);
    let less_column: Do = |editor| shifted(editor, Delete);
    // The range ends at the last row, and B2 also reads outside the table.
    let csv = "N,Sum,Last\n1,=SUM(A2:A4)+D9+A5,x\n2,=MAX(A2:A4),y\n3, =A4,z\n";
    let results = |editor: &Editor| [1, 2, 3].map(|row| cell(editor, row, 1).0);
    for (at, action) in [
        ((0, 0), row),
        ((2, 2), row),
        ((1, 0), column),
        ((3, 1), column),
        ((0, 0), less_row),
        ((3, 0), less_row),
        ((2, 2), less_column),
        ((2, 0), less_column),
    ] {
        let mut editor = document(csv);
        select(&mut editor, at.0, at.1);
        action(&mut editor);
        assert_eq!(editor.refusal(), Some(Refusal::Formulas), "{at:?}");
        assert_eq!((editor.cursor(), editor.edits()), (at, 0));
        assert_eq!(editor.table().export_kept().unwrap(), csv.as_bytes());
        let reason = render::reason(Refusal::Formulas, &UI);
        assert_eq!(line(&editor), format!("{}: {reason}", UI.sheets_refused()));
    }
    // A new row or column at the end moves nothing, and is empty.
    let mut editor = document(csv);
    let before = results(&editor);
    assert_eq!(before, ["6", "3", "3"]);
    select(&mut editor, 3, 0);
    row(&mut editor);
    assert_eq!((editor.refusal(), editor.table().rows()), (None, 5));
    assert_eq!(results(&editor), before);
    select(&mut editor, 4, 2);
    column(&mut editor);
    assert_eq!((editor.refusal(), editor.table().columns()), (None, 4));
    assert_eq!(results(&editor), before);
    // Without a formula below the header everything moves again.
    for at in 1..4 {
        editor.set(at, 1, "").unwrap();
    }
    editor.set(0, 0, "=1").unwrap();
    select(&mut editor, 2, 0);
    for (action, size) in [
        (row, (6, 4)),
        (column, (6, 5)),
        (less_column, (6, 4)),
        (less_row, (5, 4)),
    ] {
        action(&mut editor);
        assert_eq!(editor.refusal(), None);
        assert_eq!((editor.table().rows(), editor.table().columns()), size);
    }
}

/// 256 bytes of formula: 32 functions deep, as deep as the engine goes.
fn deepest() -> String {
    let mut formula = format!("={}1{}", "SUM(".repeat(32), ")".repeat(32));
    formula.insert_str(1, &" ".repeat(NATIVE_LIMITS.field_bytes - formula.len()));
    formula
}

#[test]
fn cells_of_256_bytes_stay_inside_their_place_at_both_scales() {
    let wide = "W".repeat(256);
    let words = format!("=\"{}\"", "W".repeat(253));
    let mut editor = document(&format!(
        "Head,Next\n{wide},\n{},\n\"{}\",\n",
        deepest(),
        words.replace('"', "\"\"")
    ));
    assert_eq!(editor.table().cell(3, 0).unwrap().len(), 256);
    for (row, shown) in [
        (1, cut(&wide[..CELL - 1])),
        (2, number("1")),
        (3, cut(&wide[..CELL - 1])),
    ] {
        select(&mut editor, row, 0);
        for draft in [false, true] {
            if draft {
                keys(&mut editor, &[F2]);
                assert_eq!(editor.draft().map(str::len), Some(256));
            }
            for end in [Home, End] {
                if draft {
                    keys(&mut editor, &[end]);
                }
                for scale in [1, 2] {
                    let frame = Frame::new(&editor, SIZE.0 * scale, SIZE.1 * scale, scale);
                    assert_eq!(place(&frame, scale, row as u32, 0), shown);
                    assert_eq!(place(&frame, scale, row as u32, 1), typed(""));
                    let line = read(&frame, scale, 4, 15, LINE).unwrap();
                    assert!(line.starts_with(&drawn(&format!("A{}", row + 1))));
                    let caret = line.find('_');
                    assert_eq!(
                        caret,
                        draft.then_some(if end == Home { 5 } else { LINE - 1 })
                    );
                }
            }
        }
        keys(&mut editor, &[X]);
        assert!(editor.refusal().is_some());
        keys(&mut editor, &[Escape]);
    }
}

#[test]
fn moving_the_cursor_does_not_calculate_again() {
    const CSV: &str = "N,Sum\n1,=SUM(A2:A3)\n2,=B2*2\n";
    let pixels = |frame: Frame| -> Vec<u32> {
        (0..SIZE.0 * SIZE.1)
            .map(|at| frame.pixel(at % SIZE.0, at / SIZE.0))
            .collect()
    };
    // Room for the copy of the results that a frame keeps, not for a calculation.
    let limited = |editor: &Editor| {
        LEFT.set(Some(1));
        let frame = frame(editor);
        LEFT.set(None);
        pixels(frame)
    };
    let mut editor = document(CSV);
    keys(&mut editor, &[Down]);
    let first = pixels(frame(&editor));
    assert_eq!(limited(&editor), first);
    let moves = [Down, Right, F2, Left, X, Escape, Up];
    for count in 1..=moves.len() {
        keys(&mut editor, &moves[count - 1..count]);
        let mut fresh = document(CSV);
        keys(&mut fresh, &[Down]);
        keys(&mut fresh, &moves[..count]);
        assert!(limited(&editor) == pixels(frame(&fresh)), "{count}");
    }
    // The limit does stop a calculation.
    keys(&mut editor, &[Digit7, Enter]);
    limited(&editor);
    assert!(line(&editor).contains(UI.sheets_out_of_memory()));
}
