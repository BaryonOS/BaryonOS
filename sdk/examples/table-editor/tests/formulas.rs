//! Formulas in the grid: the cell shows a result, the table keeps the text as
//! typed. The pixels are read back as text. Host only.
use nieuw_os_graphics::text::labels::{DUTCH, ENGLISH, UI};
use nieuw_os_spreadsheet::{
    decimal, Address, Calculation, Cell as Input, CellError, Error as FormulaError, Value,
};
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
/// The accented letters that the text of these tests has.
const ACCENTED: &str = "ÉË";
/// The character with this picture, a letter as its capital.
fn character(picture: Glyph) -> Option<char> {
    if picture == CUT {
        return Some('…');
    }
    let accented = |ch: &char| {
        let rows = ui_core::picture(*ch).unwrap();
        picture == core::array::from_fn(|at| at % 6 < 5 && rows[at / 6] >> (4 - at % 6) & 1 == 1)
    };
    (b' '..=b'~')
        .find(|byte| glyph(*byte) == picture)
        .map(char::from)
        .or_else(|| ACCENTED.chars().find(accented))
}
/// `text` as `read` gives it back. Independent of the font: only the case of a
/// letter is lost, and what the font does not have is a question mark.
fn drawn(text: &str) -> String {
    text.chars()
        .flat_map(char::to_uppercase)
        .map(|ch| match ch {
            ' '..='~' => ch,
            _ if ACCENTED.contains(ch) => ch,
            _ => '?',
        })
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
        ("=1+#REF!", "", CellError::Gone),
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
        let mut text = drawn(&text);
        if text.len() > LINE {
            text.replace_range(LINE - 1.., "…");
        }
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
        CellError::Gone,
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
fn the_line_above_the_grid_marks_and_reaches_all_of_a_long_text() {
    // Every ten places are different.
    let text: String = (0..64).map(|at| format!("{at:02}é")).collect();
    assert_eq!(text.len(), 256);
    let all = drawn(&text);
    let part = |from: usize, count: usize| all.chars().skip(from).take(count).collect::<String>();
    let mut editor = document(&format!("Head\n{text}\n"));
    select(&mut editor, 1, 0);
    assert_eq!(line(&editor), format!("A2  {}…", part(0, 47)));
    // A wide window shows all of it, without a mark.
    let wide = Frame::new(&editor, 1230, SIZE.1, 1);
    assert_eq!(read(&wide, 1, 4, 15, 196).unwrap(), format!("A2  {all}"));

    keys(&mut editor, &[F2]);
    assert_eq!(line(&editor), format!("A2 > …{}_", part(147, 45)));
    let mut seen = [false; 192];
    for caret in (0..=192).rev() {
        let line = line(&editor);
        let shown = line.strip_prefix("A2 > ").unwrap();
        assert_eq!(shown.chars().count(), 47);
        let place = shown.chars().position(|ch| ch == '_').unwrap();
        let first = caret - place;
        assert_eq!(shown.starts_with('…'), first > 0, "{line}");
        assert_eq!(shown.ends_with('…'), first + 46 < 192, "{line}");
        for (at, ch) in shown.chars().enumerate() {
            if at != place && ch != '…' {
                let at = first + at - usize::from(at > place);
                assert_eq!(Some(ch), all.chars().nth(at));
                seen[at] = true;
            }
        }
        keys(&mut editor, &[Left]);
    }
    assert_eq!(seen, [true; 192]);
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
    // A deleted row moves the other cells.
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

type Do = fn(&mut Editor);
const ROW: Do = |editor| keys(editor, &[Insert]);
const COLUMN: Do = |editor| shifted(editor, Insert);
const LESS_ROW: Do = |editor| controlled(editor, Delete);
const LESS_COLUMN: Do = |editor| shifted(editor, Delete);

/// The file after `action` with the cursor at a cell.
fn after(csv: &str, at: (usize, usize), action: Do) -> String {
    let mut editor = document(csv);
    select(&mut editor, at.0, at.1);
    action(&mut editor);
    assert_eq!((editor.refusal(), editor.edits()), (None, 1));
    String::from_utf8(editor.table().export_kept().unwrap()).unwrap()
}

#[test]
fn an_insert_or_a_delete_changes_only_the_references_in_formulas() {
    // The header is text, and so are the cells that only look like a formula.
    let csv = "=B2,\"=B3\"\r\n1,\"= sum( $b$3 ;1,50)&\"\n'=B3,B3\n =b2,\"\"\"B3\"\"\"\n";
    for (at, action, expected) in [
        (
            (1, 0),
            ROW,
            "=B2,\"=B3\"\r\n1,\"= sum( $b$4 ;1,50)&\"\n,\n'=B3,B3\n =b2,\"\"\"B3\"\"\"\n",
        ),
        (
            (0, 0),
            COLUMN,
            "=B2,,\"=B3\"\r\n1,,\"= sum( $c$3 ;1,50)&\"\n'=B3,,B3\n =c2,,\"\"\"B3\"\"\"\n",
        ),
        (
            (2, 0),
            LESS_ROW,
            "=B2,\"=B3\"\r\n1,\"= sum( #REF! ;1,50)&\"\n =b2,\"\"\"B3\"\"\"\n",
        ),
        (
            (0, 0),
            LESS_COLUMN,
            "\"=B3\"\r\n\"= sum( $a$3 ;1,50)&\"\nB3\n\"\"\"B3\"\"\"\n",
        ),
        // After the last row nothing refers to what moves.
        ((3, 0), ROW, &format!("{csv},\n")),
    ] {
        assert_eq!(after(csv, at, action), expected);
    }
}

#[test]
fn a_new_last_row_or_column_takes_the_place_that_formulas_refer_to() {
    // The place itself, a place after it, and ranges that end at and past it.
    let row = "N,Sum\n1,=A4+A9\n2,=SUM(A2:A3)+SUM(A2:A4)+SUM(A2:A256)\n";
    let column = "N,Sum\n1,=C2+P2\n2,=SUM(A2:B2)*0+SUM(C2:D2)+SUM(C2:P2)\n";
    let new_column = column.replace('\n', ",\n");
    for (csv, action, expected, place, results) in [
        (row, ROW, format!("{row},\n"), (3, 0), ["5", "19"]),
        (column, COLUMN, new_column, (1, 2), ["5", "10"]),
    ] {
        let mut editor = document(csv);
        select(&mut editor, 2, 1);
        action(&mut editor);
        assert_eq!((editor.refusal(), editor.edits()), (None, 1));
        let kept = editor.table().export_kept().unwrap();
        assert_eq!(String::from_utf8(kept).unwrap(), expected);
        editor.set(place.0, place.1, "5").unwrap();
        assert_eq!([1, 2].map(|row| cell(&editor, row, 1).0), results);
    }
    // Anywhere else the references past the end move too.
    assert_eq!(after("N\n=A4\n3\n", (1, 0), ROW), "N\n=A5\n\n3\n");
}

#[test]
fn a_formula_whose_cell_is_deleted_says_so_and_can_be_repaired() {
    let mut editor = document("N,Sum\n1,=A3*2\n2,=IFERROR(B2;0)\n3,=SUM(A2:A4)\n");
    assert_eq!(cell(&editor, 3, 1), number("6"));
    select(&mut editor, 2, 0);
    LESS_ROW(&mut editor);
    assert_eq!(cell(&editor, 1, 1), error());
    assert_eq!(cell(&editor, 2, 1), number("4"));
    select(&mut editor, 1, 1);
    assert_eq!(
        line(&editor),
        drawn(&format!("B2  {}  =#REF!*2", CellError::Gone))
    );
    keys(&mut editor, &[F2, Left, Left]);
    keys(&mut editor, &[Backspace; 5]);
    keys(&mut editor, &[A, Digit3, Enter]);
    assert_eq!(editor.table().cell(1, 1), Some("=a3*2"));
    assert_eq!(cell(&editor, 1, 1), number("6"));
}

/// `action` with the cursor at a cell is refused and nothing else changes.
fn refused(editor: &mut Editor, at: (usize, usize), action: Do, why: Refusal) {
    select(editor, at.0, at.1);
    let (before, edits) = (editor.table().export_kept().unwrap(), editor.edits());
    action(editor);
    assert_eq!(editor.refusal(), Some(why));
    assert_eq!((editor.cursor(), editor.edits()), (at, edits));
    assert!(editor.table().export_kept().unwrap() == before);
    let reason = render::reason(why, &UI);
    assert_eq!(line(editor), format!("{}: {reason}", UI.sheets_refused()));
}

#[test]
fn an_insert_or_a_delete_that_does_not_fit_changes_nothing() {
    // The first formula fits, the second one would get 257 bytes.
    let long = format!("={}A9", " ".repeat(253));
    let mut editor = document(&format!("N,M\n=A9,\n,{long}\n"));
    let why = Refusal::Table(Error::FieldLimit);
    refused(&mut editor, (0, 0), ROW, why);
    refused(&mut editor, (2, 0), LESS_COLUMN, why);
    // The cell that is too long goes itself.
    LESS_ROW(&mut editor);
    assert_eq!((editor.refusal(), editor.table().rows()), (None, 2));

    // The formulas fit, but the row or the column does not.
    let mut editor = document(&format!("N\n=A3+B3\n{}", "1\n".repeat(254)));
    let why = Refusal::Table(Error::RowLimit);
    refused(&mut editor, (1, 0), ROW, why);
    refused(&mut editor, (1, 0), LESS_COLUMN, Refusal::LastColumn);
    let mut editor = document(&format!("{}\n=C2{}\n", ",".repeat(15), ",".repeat(15)));
    let why = Refusal::Table(Error::ColumnLimit);
    refused(&mut editor, (1, 0), COLUMN, why);

    // A table that is full of text, with two formulas.
    let mut editor = document(&format!("N,M\n=A9,=A9\n{}", ",\n".repeat(200)));
    let mut left = NATIVE_LIMITS.text_bytes - 2 - 6;
    for at in 4.. {
        let length = left.min(256);
        editor.set(at / 2, at % 2, &"x".repeat(length)).unwrap();
        left -= length;
        if left == 0 {
            break;
        }
    }
    refused(&mut editor, (0, 0), ROW, Refusal::Table(Error::TextLimit));
    // The deleted text makes room for the marks.
    select(&mut editor, 8, 0);
    LESS_ROW(&mut editor);
    assert_eq!(editor.refusal(), None);
    assert_eq!(editor.table().cell(1, 1), Some("=#REF!"));
    // The count of the text is still exact.
    let left = 512 - 6;
    editor.set(150, 0, &"x".repeat(256)).unwrap();
    editor.set(150, 1, &"x".repeat(left - 256)).unwrap();
    let more = editor.set(151, 0, "x");
    assert_eq!(more, Err(Refusal::Table(Error::TextLimit)));
}

#[test]
fn an_insert_or_a_delete_without_memory_changes_nothing() {
    let csv = "N,Sum\n1,=A9+B9\n2,=SUM(A9:B9)\n3,=A4+A4\n";
    for action in [ROW, COLUMN, LESS_ROW, LESS_COLUMN] {
        let mut failed = 0;
        loop {
            let mut editor = document(csv);
            select(&mut editor, 2, 0);
            LEFT.set(Some(failed));
            action(&mut editor);
            LEFT.set(None);
            if editor.refusal().is_none() {
                assert_eq!(editor.edits(), 1);
                break;
            }
            let why = Refusal::Table(Error::OutOfMemory);
            assert_eq!((editor.refusal(), editor.edits()), (Some(why), 0));
            assert_eq!(editor.cursor(), (2, 0));
            assert_eq!(editor.table().export_kept().unwrap(), csv.as_bytes());
            failed += 1;
        }
        assert!(failed > 0);
    }
}

struct Random(u64);
impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 33) as usize % limit
    }
    /// A reference, sometimes outside the table, and its row and column from 0.
    fn reference(&mut self) -> (String, (usize, usize)) {
        let (row, column) = (self.below(9), self.below(7));
        let letter = b"Aa"[self.below(2)] + column as u8;
        let mut dollar = || ["", "$"][self.below(2)];
        let text = format!("{}{}{}{}", dollar(), letter as char, dollar(), row + 1);
        (text, (row, column))
    }
    /// The text of a cell, and the first and last cell of each reference in it.
    fn cell(&mut self) -> (String, Vec<[(usize, usize); 2]>) {
        let kind = self.below(9);
        let plain = ["", "7", "word", "-2,5"];
        if let Some(text) = plain.get(kind) {
            return (text.to_string(), vec![]);
        }
        let (a, a_at) = self.reference();
        let (b, b_at) = self.reference();
        let (c, c_at) = self.reference();
        let text = match kind {
            4 => format!("={a}+SUM({b}:{c})"),
            5 => format!("=IFERROR({a};MAX({b} : {c};1))"),
            6 => format!("=IF({a}<>1;SUM({b}:{c});\"A2\")"),
            7 => format!("=IFERROR(AVERAGE({b}:{c})/{a};0)"),
            _ => return (format!("={a}"), vec![[a_at; 2]]),
        };
        let corners = [
            (b_at.0.min(c_at.0), b_at.1.min(c_at.1)),
            (b_at.0.max(c_at.0), b_at.1.max(c_at.1)),
        ];
        (text, vec![[a_at; 2], corners])
    }
}

/// The result of a cell without positions in the text, which may move.
fn outcome(
    editor: &Editor,
    at: (usize, usize),
    place: impl Fn((usize, usize)) -> (usize, usize),
) -> String {
    let address = Address::new(at.1, at.0 + 1).unwrap();
    let mut calculation = Calculation::new(|at| -> Input { editor.input(at) }).unwrap();
    match calculation.value(address) {
        Ok(Value::Number(number)) => format!("{} {}", number.value.raw(), number.rounded),
        Err(FormulaError::Cell { address, kind, .. }) => {
            let at = place((address.row() - 1, address.column()));
            format!("{at:?} {kind:?}")
        }
        other => format!("{other:?}"),
    }
}

#[test]
fn results_stay_the_same_for_every_cell_that_does_not_need_a_deleted_one() {
    let mut random = Random(0x5EED_2026);
    let (mut compared, mut marked) = ([0; 4], 0);
    for round in 0..2000 {
        let (rows, columns) = (2 + random.below(6), 2 + random.below(4));
        let cells: Vec<Vec<_>> = (0..rows)
            .map(|_| (0..columns).map(|_| random.cell()).collect())
            .collect();
        let lines = cells.iter().map(|row| {
            let row = row
                .iter()
                .map(|cell| format!("\"{}\"", cell.0.replace('"', "\"\"")));
            row.collect::<Vec<_>>().join(",") + "\n"
        });
        let csv: String = lines.collect();
        let mut editor = document(&csv);
        let which = round % 4;
        let at = (1 + random.below(rows - 1), random.below(columns));
        select(&mut editor, at.0, at.1);
        // The row or column that comes or goes, and whether a cell is in it.
        let line = [at.0 + 1, at.1 + 1, at.0, at.1][which];
        let gone = |at: (usize, usize)| which >= 2 && [at.0, at.1][which - 2] == line;
        let next = |mut at: (usize, usize)| {
            let place = if which % 2 == 0 { &mut at.0 } else { &mut at.1 };
            match which {
                0 | 1 => *place += usize::from(*place >= line),
                _ => *place -= usize::from(*place > line),
            }
            at
        };
        // Every cell that needs a deleted one, directly or through others. The
        // header row only holds text.
        let mut needs = vec![vec![false; columns]; rows];
        loop {
            let before = needs.clone();
            for (row, column) in (1..rows).flat_map(|r| (0..columns).map(move |c| (r, c))) {
                let mut read = cells[row][column].1.iter().flat_map(|[first, last]| {
                    (first.0..=last.0).flat_map(|r| (first.1..=last.1).map(move |c| (r, c)))
                });
                needs[row][column] = read.any(|at| {
                    gone(at) || before.get(at.0).and_then(|row| row.get(at.1)) == Some(&true)
                });
            }
            if needs == before {
                break;
            }
        }
        let all = (0..rows).flat_map(|r| (0..columns).map(move |c| (r, c)));
        let all: Vec<_> = all.filter(|at| !gone(*at)).collect();
        let before: Vec<_> = all.iter().map(|at| outcome(&editor, *at, next)).collect();
        [ROW, COLUMN, LESS_ROW, LESS_COLUMN][which](&mut editor);
        assert_eq!((editor.refusal(), editor.edits()), (None, 1));
        for (at, before) in all.into_iter().zip(before) {
            let after = outcome(&editor, next(at), |at| at);
            let references = &cells[at.0][at.1].1;
            if at.0 > 0
                && references
                    .iter()
                    .any(|ends| ends.iter().all(|at| gone(*at)))
            {
                assert_eq!(
                    after,
                    format!("{:?} Gone", next(at)),
                    "{at:?} {line}\n{csv}"
                );
                marked += 1;
            } else if !needs[at.0][at.1] {
                assert_eq!(after, before, "{at:?} {line}\n{csv}");
                compared[which] += usize::from(at.0 > 0 && !references.is_empty());
            }
        }
    }
    println!("formulas compared: {compared:?}, marked: {marked}");
    assert!(compared.iter().all(|count| *count > 500) && marked > 500);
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
                    let caret = line.chars().position(|ch| ch == '_');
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
