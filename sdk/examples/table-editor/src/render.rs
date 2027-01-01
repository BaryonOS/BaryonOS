//! The table of an [`Editor`] in the shared font and colours of `ui/graphics`. Pure
//! and deterministic, so the native shell and the host oracle draw the same bytes.
use crate::editor::{parse_number, Editor, FormulaGap, Kind, Refusal};
use crate::Error;
use alloc::vec::Vec;
use core::fmt::Write;
use nieuw_os_graphics::{
    icon::orbital::Symbol,
    scale::Scale,
    text::{
        labels::{Labels, UI},
        Font, Size, Weight,
    },
    theme::{rgb, Palette, ORBITAAL_CONTRAST, ORBITAAL_DARK, ORBITAAL_LIGHT},
    tokens::{self, component::field},
    Canvas, Rect,
};
use nieuw_os_spreadsheet::{
    decimal::{self, Evaluation},
    reference_ranges, typed_number, Address, Calculation, Cell, Error as CalculationError, Value,
    MAX_ROWS,
};

/// The colours of one theme: the shared palette and the tokens that it lacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub palette: Palette,
    pub raised: u32,
    pub line_strong: u32,
    pub disabled: u32,
    pub danger: u32,
    pub primary: u32,
    pub primary_text: u32,
    /// With its alpha.
    pub secondary: u32,
}
macro_rules! look {
    ($palette:expr, $theme:ident) => {
        Look {
            palette: $palette,
            raised: rgb(tokens::$theme::COLOR_SURFACE_RAISED),
            line_strong: rgb(tokens::$theme::COLOR_LINE_STRONG),
            disabled: rgb(tokens::$theme::COLOR_TEXT_DISABLED),
            danger: rgb(tokens::$theme::COLOR_DANGER),
            primary: rgb(tokens::$theme::COLOR_BUTTON_PRIMARY_BG_START),
            primary_text: rgb(tokens::$theme::COLOR_BUTTON_PRIMARY_TEXT),
            secondary: tokens::$theme::COLOR_BUTTON_SECONDARY_BG,
        }
    };
}
impl Look {
    /// Keep custom palettes legible without requiring a new struct field.
    pub fn reference(&self) -> u32 {
        match self.palette {
            ORBITAAL_DARK => rgb(tokens::dark::HORIZON_ENTRY_SIGNAL),
            ORBITAAL_LIGHT => rgb(tokens::light::HORIZON_ENTRY_SIGNAL),
            ORBITAAL_CONTRAST => rgb(tokens::contrast::HORIZON_ENTRY_SIGNAL),
            _ => self.palette.text,
        }
    }

    pub const DARK: Self = look!(ORBITAAL_DARK, dark);
    pub const LIGHT: Self = look!(ORBITAAL_LIGHT, light);
    pub const CONTRAST: Self = look!(ORBITAAL_CONTRAST, contrast);
}

/// Between the edge of a cell and its text.
const PAD: u32 = tokens::SPACE_1;
/// The widest number that always fits in a cell.
const WIDEST: &str = "0000000000";
/// The place where a text is cut off.
pub(crate) const MARK: &str = "…";
const CARET: u32 = 2;

/// Display-only text; a character that does not fit ends it.
#[derive(Clone, Copy)]
pub(crate) struct Line<const N: usize> {
    bytes: [u8; N],
    length: u8,
}
impl<const N: usize> Line<N> {
    pub(crate) const fn new() -> Self {
        Self {
            bytes: [0; N],
            length: 0,
        }
    }
    pub(crate) fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.length.into()]).unwrap_or("")
    }
}
impl<const N: usize> Write for Line<N> {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        for ch in text.chars() {
            let (start, size) = (usize::from(self.length), ch.len_utf8());
            let room = self.bytes.get_mut(start..start + size);
            ch.encode_utf8(room.ok_or(core::fmt::Error)?);
            self.length += size as u8;
        }
        Ok(())
    }
}

/// The part of `text` that fits in `room`, and whether [`MARK`] follows it.
pub(crate) fn fit(text: &str, font: Font, room: u32) -> (&str, bool) {
    let mark = font.measure(MARK);
    let (mut width, mut end) = (0u32, 0);
    for (at, ch) in text.char_indices() {
        if width.div_ceil(64) + mark <= room {
            end = at;
        }
        width += font.advance(ch);
        if width.div_ceil(64) > room {
            return (&text[..end], true);
        }
    }
    (text, false)
}

/// Draw what [`fit`] gives, with its mark; the width that it takes.
pub(crate) fn write(
    canvas: &mut Canvas<'_>,
    (x, y): (i32, i32),
    (text, cut): (&str, bool),
    font: Font,
    color: u32,
) -> u32 {
    canvas.text(x, y, text, font, color);
    let width = font.measure(text);
    if cut {
        canvas.text(x + width as i32, y, MARK, font, color);
    }
    width + u32::from(cut) * font.measure(MARK)
}

/// The part of `text` in `room` with the caret and the character after it. A side
/// that is cut off has [`MARK`], for which this leaves room.
fn window(text: &str, caret: usize, font: Font, room: u32) -> (usize, usize) {
    let ends = |from: usize| {
        let rest = text[from..].char_indices();
        rest.map(move |(at, ch)| from + at + ch.len_utf8())
    };
    let fits = |start: usize, end: usize| {
        let cuts = u32::from(start > 0) + u32::from(end < text.len());
        font.measure(&text[start..end]) + cuts * font.measure(MARK) <= room
    };
    if fits(0, text.len()) {
        return (0, text.len());
    }
    let next = ends(caret).next().unwrap_or(caret);
    let mut starts = text[..caret].char_indices().map(|(at, _)| at);
    let start = starts.find(|at| fits(*at, next)).unwrap_or(caret);
    let end = ends(next).rfind(|end| fits(start, *end));
    (start, end.unwrap_or(next))
}

/// What a formula cell shows instead of the formula.
#[derive(Clone, Copy)]
pub(crate) struct Shown {
    /// Row and column in the table.
    at: (u16, u16),
    /// Room for every number, and for more text than fits in a cell of most widths.
    pub(crate) text: Line<48>,
    pub(crate) cut: bool,
    number: bool,
    /// Not one digit is shown: the whole part of the number is too wide.
    pub(crate) too_wide: bool,
    pub(crate) error: Option<CalculationError>,
}

impl Shown {
    /// Keep both values in the existing display buffer, only when they fit
    /// without further rounding. Formatted numbers never contain spaces.
    fn show_previous(&mut self, old: &Self, font: Font, room: u32) {
        if !self.number || !old.number || self.too_wide || old.too_wide {
            return;
        }
        let arrow = if font.supports('→') {
            " →"
        } else if font.supports('›') {
            " ›"
        } else {
            " ->"
        };
        let mut pair = old.text;
        if pair.write_str(arrow).is_err() {
            return;
        }
        let after = self.text.as_str();
        let width = font.measure(pair.as_str()) + font.measure(" ") + font.measure(after);
        if width <= room && write!(pair, " {after}").is_ok() {
            self.text = pair;
        }
    }

    fn new(
        at: (usize, usize),
        result: Result<Value<'_>, CalculationError>,
        font: Font,
        room: u32,
    ) -> Self {
        let mut line = Line::new();
        let (mut cut, mut too_wide) = (false, false);
        match result {
            Ok(Value::Number(number)) => too_wide = !write_number(&mut line, number, font, room),
            Ok(Value::Text(result)) => {
                let text;
                (text, cut) = fit(result, font, room);
                // shortcut: 48 bytes, so very narrow letters can be cut off earlier.
                cut |= line.write_str(text).is_err();
            }
            Ok(Value::Empty) => {}
            Err(_) => {
                let _ = line.write_str(UI.sheets_error());
            }
        }
        Self {
            at: (at.0 as u16, at.1 as u16),
            text: line,
            cut,
            number: matches!(result, Ok(Value::Number(_))),
            too_wide,
            error: result.err(),
        }
    }
}

/// A number that is too wide loses decimals, never digits before the comma, and
/// gets the `~` that the calculator puts before a rounded number. False if even
/// that does not fit: the cell is then full of `#`.
fn write_number<const N: usize>(
    line: &mut Line<N>,
    number: Evaluation,
    font: Font,
    room: u32,
) -> bool {
    let raw = number.value.raw();
    let mut unit = 1;
    while unit <= decimal::SCALE {
        let nearest = (raw + raw.signum() * (unit / 2)) / unit * unit;
        let mark = if number.rounded || nearest != raw {
            "~"
        } else {
            ""
        };
        if let Some(value) = decimal::Value::from_raw(nearest).map(decimal::Value::format) {
            *line = Line::new();
            let written = write!(line, "{mark}{}", value.as_str());
            if written.is_ok() && font.measure(line.as_str()) <= room {
                return true;
            }
        }
        unit *= 10;
    }
    *line = too_wide(font, room);
    false
}
/// Stands for a number that does not fit: a part of it would look like another number.
fn too_wide<const N: usize>(font: Font, room: u32) -> Line<N> {
    let mut line = Line::new();
    for _ in 0..room / font.measure("#") {
        let _ = line.write_str("#");
    }
    line
}

/// The formula cells in view, kept between frames because one calculation can
/// take long. `Editor::edits` counts every change of the table and a new table
/// comes with a new editor, so results with the same key are never stale. The key has
/// the language and font too: errors are words and numbers are rounded to fit.
#[derive(Default)]
pub(crate) struct Results {
    key: Option<(u64, [usize; 4], u32, Font, &'static str)>,
    /// In reading order; none if memory ran out.
    cells: Option<Vec<Shown>>,
}

/// `first` and `visible` are a row and a column count, as in [`shown`].
fn calculate(
    editor: &Editor,
    first: (usize, usize),
    visible: (usize, usize),
    font: Font,
    room: u32,
    draft: Option<(Address, &str)>,
) -> Result<Vec<Shown>, CalculationError> {
    let mut cells = Vec::new();
    let formulas = || {
        let rows = (0..visible.0).map(|slot| shown(slot, first.0, visible.0));
        let columns =
            move |row| (0..visible.1).map(move |slot| (row, shown(slot, first.1, visible.1)));
        // Cells outside A1:P256 do not calculate.
        rows.flat_map(columns).filter_map(|(row, column)| {
            let at = Address::new(column, row + 1).filter(|at| editor.has_formula(*at))?;
            Some(((row, column), at))
        })
    };
    let count = formulas().count();
    if count == 0 {
        return Ok(cells);
    }
    let mut calculation = Calculation::new(|at| match draft {
        Some((source, text)) if source == at => Cell::Input(text),
        _ => editor.input(at),
    })?;
    cells.try_reserve_exact(count)?;
    for (place, at) in formulas() {
        let result = calculation.value(at);
        if result == Err(CalculationError::OutOfMemory) {
            return Err(CalculationError::OutOfMemory);
        }
        cells.push(Shown::new(place, result, font, room));
    }
    Ok(cells)
}

/// Only valid numeric drafts in an editable input can stand in for the
/// original. Do not predict a rejected edit or a change to a literal header.
fn proposal(editor: &Editor) -> Option<(Address, &str)> {
    let (row, column) = editor.cursor();
    let at = Address::new(column, row + 1)?;
    let Cell::Input(original) = editor.input(at) else {
        return None;
    };
    let text = editor.draft()?;
    if text == original
        || editor.refusal().is_some()
        || (editor.kind(column) == Some(Kind::Number) && parse_number(text).is_err())
    {
        return None;
    }
    typed_number(text)?.ok()?;
    Some((at, text))
}

/// A copy, so that a frame does not keep the results of the editor borrowed.
fn results(
    editor: &Editor,
    first: (usize, usize),
    visible: (usize, usize),
    font: Font,
    room: u32,
    marks: &mut [u16; MAX_ROWS],
) -> Option<Vec<Shown>> {
    let mut results = editor.results.borrow_mut();
    let key = Some((
        editor.edits(),
        [first.0, first.1, visible.0, visible.1],
        room,
        font,
        UI.language_tag(),
    ));
    if results.key != key {
        // The old results free their memory first.
        *results = Results::default();
        results.cells = calculate(editor, first, visible, font, room, None).ok();
        results.key = key;
    }
    let cells = results.cells.as_ref()?;
    // The preview takes the place of the frame copy. Same visible formulas
    // and order, only the input to the calculation changes. The cache keeps
    // the committed cells, also when the preview runs out of memory.
    if let Some(draft) = proposal(editor) {
        if let Ok(mut preview) = calculate(editor, first, visible, font, room, Some(draft)) {
            for (new, old) in preview.iter_mut().zip(cells) {
                let (row, column) = old.at;
                if (usize::from(row), usize::from(column)) == editor.cursor() {
                    *new = *old;
                } else if new.text.as_str() != old.text.as_str()
                    || new.number != old.number
                    || new.cut != old.cut
                    || new.error != old.error
                {
                    marks[usize::from(row)] |= 1 << column;
                    new.show_previous(old, font, room);
                }
            }
            return Some(preview);
        }
    }
    let mut copy = Vec::new();
    copy.try_reserve_exact(cells.len()).ok()?;
    copy.extend_from_slice(cells);
    Some(copy)
}

/// The words of a refusal on the line above the grid.
pub fn reason(refusal: Refusal, l: &Labels) -> &'static str {
    match refusal {
        Refusal::HeaderInUse => l.sheets_header_in_use(),
        Refusal::NotANumber => l.sheets_not_a_number(),
        Refusal::NumberTooLarge => l.sheets_number_too_large(),
        Refusal::Table(Error::RowLimit) => l.sheets_row_limit(),
        Refusal::Table(Error::ColumnLimit) => l.sheets_column_limit(),
        Refusal::Table(Error::FieldLimit) => l.sheets_cell_too_long(),
        Refusal::Table(Error::TextLimit) => l.sheets_text_limit(),
        Refusal::LastColumn => l.sheets_last_column(),
        Refusal::Table(Error::OutOfMemory) => l.sheets_out_of_memory(),
        Refusal::Table(_) => l.sheets_not_allowed(),
    }
}

// The table limit is 256 columns, so labels end at IV.
fn column_label(column: usize, bytes: &mut [u8; 2]) -> &str {
    bytes[1] = b'A' + (column % 26) as u8;
    let start = if column < 26 {
        1
    } else {
        bytes[0] = b'A' + (column / 26 - 1) as u8;
        0
    };
    core::str::from_utf8(&bytes[start..]).unwrap_or("?")
}

/// The result in a cell, if it is a formula cell in view.
fn result(results: &Option<Vec<Shown>>, at: (usize, usize)) -> Option<&Shown> {
    let cells = results.as_ref()?;
    let index = cells
        .binary_search_by_key(&at, |cell| (cell.at.0.into(), cell.at.1.into()))
        .ok()?;
    cells.get(index)
}

/// The row or column in a slot of the grid. The first slot keeps the header row
/// or the first column while the others scroll; a grid of one slot shows the
/// cursor instead.
fn shown(slot: usize, first: usize, visible: usize) -> usize {
    if slot == 0 && visible > 1 {
        0
    } else {
        first + slot
    }
}

/// The first row or column in view: that of the last click as far as the cursor
/// stays in view, so that a clicked cell does not move away.
pub(crate) fn first(clicked: usize, cursor: usize, count: usize, visible: usize) -> usize {
    let last = count.saturating_sub(visible);
    let high = if cursor == 0 && visible > 1 {
        last
    } else {
        // The first slot of more is taken, see `shown`.
        last.min((cursor + 1).saturating_sub(visible.min(2)))
    };
    clicked.min(high).max((cursor + 1).saturating_sub(visible))
}

/// Explain a successful calculation without evaluating it again. A column
/// name alone would hide a change of row, or be ambiguous if repeated.
fn named_expression(editor: &Editor, formula: &str, font: Font) -> Option<Line<128>> {
    let mut expression = formula.trim_start().strip_prefix('=')?;
    let table = editor.table();
    let address = |operand: &str| {
        let mut name = Line::<4>::new();
        for ch in operand.trim().chars().filter(|&ch| ch != '$') {
            name.write_char(ch.to_ascii_uppercase()).ok()?;
        }
        Address::parse(name.as_str()).ok()
    };
    let header = |operand: &str| {
        let at = address(operand)?;
        if at.row() != editor.cursor().0 + 1 {
            return None;
        }
        let label = table.cell(0, at.column())?.trim();
        if address(label).is_some()
            || !label.starts_with(char::is_alphabetic)
            || !label.chars().all(|ch| ch == ' ' || ch.is_alphanumeric())
            || (0..table.columns()).any(|col| {
                col != at.column()
                    && table.cell(0, col).is_some_and(|s| {
                        s.trim()
                            .chars()
                            .flat_map(char::to_uppercase)
                            .eq(label.chars().flat_map(char::to_uppercase))
                    })
            })
        {
            return None;
        }
        Some(label)
    };
    let mut line = Line::new();
    // Copy grouping as written. Between two operators, only a single
    // reference with surrounding parentheses is eligible. A unary sign
    // leaves that reference missing, so the entire reading is omitted.
    let mut calculation = false;
    loop {
        let end = expression
            .find(['+', '-', '*', '/'])
            .unwrap_or(expression.len());
        let (term, tail) = expression.split_at(end);
        let mut term = term.trim();
        while let Some(rest) = term.strip_prefix('(') {
            line.write_char('(').ok()?;
            term = rest.trim_start();
        }
        let (operand, mut closing) = term.split_at(term.find(')').unwrap_or(term.len()));
        line.write_str(header(operand)?).ok()?;
        while !closing.is_empty() {
            closing = closing.strip_prefix(')')?.trim_start();
            line.write_char(')').ok()?;
        }
        let Some(&operator) = tail.as_bytes().first() else {
            break;
        };
        line.write_str(match operator {
            b'+' => " + ",
            b'-' => " - ",
            b'*' => " × ",
            b'/' => " ÷ ",
            _ => return None,
        })
        .ok()?;
        calculation = true;
        expression = &tail[1..];
    }
    if !calculation {
        return None;
    }
    line.as_str()
        .chars()
        .all(|ch| font.supports(ch))
        .then_some(line)
}

/// The line above the grid: an address or a warning, a reason, and the text of the
/// cell or the draft with its caret.
pub(crate) struct Status<'a> {
    address: Line<8>,
    pub(crate) warning: bool,
    pub(crate) reason: Line<128>,
    text: &'a str,
    pub(crate) reading: Option<Line<128>>,
    caret: Option<usize>,
}

impl<'a> Status<'a> {
    fn new(editor: &'a Editor, results: &Option<Vec<Shown>>, font: Font) -> Self {
        let (row, column) = editor.cursor();
        let mut status = Self {
            address: Line::new(),
            warning: false,
            reason: Line::new(),
            text: "",
            reading: None,
            caret: None,
        };
        let reason_line = &mut status.reason;
        // The longest reason is shorter than its line.
        let _ = match (editor.refusal(), editor.draft()) {
            (Some(refusal), _) => {
                status.warning = true;
                let reason = reason(refusal, &UI);
                write!(reason_line, "{}: {reason}", UI.sheets_refused())
            }
            (None, Some(draft)) => {
                status.text = draft;
                status.caret = Some(editor.draft_caret());
                Ok(())
            }
            (None, None) if editor.is_unrecorded() => {
                status.warning = true;
                reason_line.write_str(UI.sheets_no_undo())
            }
            (None, None) if editor.table().rows() == 0 => {
                reason_line.write_str(UI.sheets_add_row())
            }
            (None, None) => {
                status.text = editor.table().cell(row, column).unwrap_or("");
                // The reason comes first: the formula can be longer than the line.
                let cell = result(results, (row, column));
                match cell.and_then(|cell| cell.error) {
                    _ if results.is_none() => reason_line.write_str(UI.sheets_out_of_memory()),
                    Some(CalculationError::Cell { address, kind, .. })
                        if (address.row(), address.column()) == (row + 1, column) =>
                    {
                        write!(reason_line, "{kind}")
                    }
                    Some(CalculationError::Cell { address, kind, .. }) => {
                        write!(reason_line, "{address}: {kind}")
                    }
                    Some(error) => write!(reason_line, "{error}"),
                    None if cell.is_some_and(|cell| cell.too_wide) => {
                        reason_line.write_str(UI.sheets_too_wide())
                    }
                    None => {
                        if cell.is_some_and(|cell| cell.number) {
                            status.reading = named_expression(editor, status.text, font);
                        }
                        Ok(())
                    }
                }
            }
        };
        if !status.warning && editor.table().rows() > 0 {
            let mut label = [0; 2];
            let label = column_label(column, &mut label);
            let _ = write!(status.address, "{label}{}", row + 1);
        }
        status
    }
}

/// A complete proposal in physical grid coordinates. It adds no rows and
/// shares its hit rectangles with the visible controls.
pub(crate) struct Gap {
    cell: Rect,
    x: u32,
    pub result: Line<64>,
    labels: [Line<48>; 2],
    pub buttons: [Rect; 2],
}

/// One rendered state. Every length and place is in physical pixels, from the top
/// left of the line above the grid.
pub struct Frame<'a> {
    pub(crate) editor: &'a Editor,
    /// None if memory ran out: every cell then shows its own text.
    results: Option<Vec<Shown>>,
    /// A bit per column, computed once per frame, never per repaint tile.
    references: [u16; MAX_ROWS],
    pub(crate) status: Status<'a>,
    font: Font,
    scale: Scale,
    width: u32,
    /// Height of the line above the grid, of a row, and widths of the row names and
    /// of a column.
    pub(crate) line: u32,
    pub(crate) row: u32,
    gutter: u32,
    column: u32,
    rows_visible: usize,
    columns_visible: usize,
    first_row: usize,
    first_column: usize,
}

/// A proposed result has gaps on every side, unlike an input reference.
fn dashed(canvas: &mut Canvas<'_>, place: Rect, edge: u32, color: u32) {
    let dash = 4 * edge;
    for x in (0..place.width).step_by((2 * dash) as usize) {
        for y in [0, place.height - edge] {
            canvas.fill_rect(
                Rect::new(
                    place.x + x as i32,
                    place.y + y as i32,
                    dash.min(place.width - x),
                    edge,
                ),
                color,
            );
        }
    }
    for y in (0..place.height).step_by((2 * dash) as usize) {
        for x in [0, place.width - edge] {
            canvas.fill_rect(
                Rect::new(
                    place.x + x as i32,
                    place.y + y as i32,
                    edge,
                    dash.min(place.height - y),
                ),
                color,
            );
        }
    }
}

/// Shared by drawing and keyboard navigation before the first frame.
pub(crate) fn row_layout(height: u32, scale: Scale) -> (Font, u32, u32, usize) {
    let font = scale.font(Size::Small, Weight::Regular);
    let still = scale.display();
    let line = field::HEIGHT * scale;
    let row = (font.height() + tokens::SPACE_1 * still).max(tokens::SPACE_TARGET_MIN * still);
    // The names of the columns take one row.
    let rows_visible = (height.saturating_sub(line) / row).saturating_sub(1).max(1) as usize;
    (font, line, row, rows_visible)
}

impl<'a> Frame<'a> {
    /// `width`/`height`/`scale` are the physical size and what one logical pixel is in it.
    pub fn new(editor: &'a Editor, width: u32, height: u32, scale: impl Into<Scale>) -> Self {
        let scale = scale.into();
        let (font, line, row, rows_visible) = row_layout(height, scale);
        // Between the cells only the letters and the rows grow, so that more cells stay in
        // view. A value that no longer fits stands whole in the line above.
        let still = Scale::from(scale.display());
        let pad = PAD * still;
        let room = still
            .font(Size::Small, Weight::Regular)
            .measure(WIDEST)
            .max(font.measure(UI.sheets_error()));
        let column = room + 2 * pad;
        let table = editor.table();
        let digits = (table.rows().max(1).ilog10() + 1).max(3) as usize;
        let gutter = font.measure(&WIDEST[..digits]) + 2 * pad;
        let columns_visible = (width.saturating_sub(gutter) / column).max(1) as usize;
        let cursor = editor.cursor();
        let first_row = first(editor.view().0, cursor.0, table.rows(), rows_visible);
        let first_column = first(editor.view().1, cursor.1, table.columns(), columns_visible);
        let mut references = [0u16; MAX_ROWS];
        let results = results(
            editor,
            (first_row, first_column),
            (rows_visible, columns_visible),
            font,
            room,
            &mut references,
        );
        const _: () = assert!(nieuw_os_spreadsheet::MAX_COLUMNS == u16::BITS as usize);
        if editor.draft().is_none()
            && Address::new(cursor.1, cursor.0 + 1).is_some_and(|at| editor.has_formula(at))
        {
            let formula = table.cell(cursor.0, cursor.1).unwrap_or("");
            reference_ranges(formula, |a, b| {
                let left = a.column().min(b.column());
                let right = a.column().max(b.column());
                let mask = (u16::MAX << left) & (u16::MAX >> (15 - right));
                for row in &mut references[a.row().min(b.row()) - 1..a.row().max(b.row())] {
                    *row |= mask;
                }
            });
        }
        Self {
            references,
            status: Status::new(editor, &results, font),
            editor,
            results,
            font,
            scale,
            width,
            line,
            row,
            gutter,
            column,
            rows_visible,
            columns_visible,
            first_row,
            first_column,
        }
    }

    /// Reserve the original address and number first. Never shorten either
    /// value, the formula or a warning to make room for a suggestion.
    pub(crate) fn gap(&self, proposal: &FormulaGap) -> Option<Gap> {
        let status = &self.status;
        if !self.editor.gap_is_current(proposal)
            || status.warning
            || !status.reason.as_str().is_empty()
            || status.caret.is_some()
        {
            return None;
        }
        let (_, cell) = self.cells().find(|(at, _)| *at == self.editor.cursor())?;
        let mut pad = tokens::SPACE_2 * self.scale;
        let inset = field::INSET * self.scale;
        let font = self.font;
        let x = 3 * inset + font.measure(status.address.as_str()) + font.measure(status.text);
        let mut result = Line::new();
        let value = proposal.proposed();
        let arrow = if font.supports('→') {
            "→"
        } else if font.supports('›') {
            "›"
        } else {
            "->"
        };
        let mark = if value.rounded { "~" } else { "" };
        write!(
            result,
            "{arrow} {mark}{}  ({})",
            value.value.format().as_str(),
            proposal.formula()
        )
        .ok()?;

        let mut labels = [Line::new(); 2];
        let available = self
            .width
            .checked_sub(inset + x + font.measure(result.as_str()))?;
        for (label, text) in labels.iter_mut().zip([UI.sheet_use(), UI.sheet_leave()]) {
            label.write_str(text).ok()?;
        }
        let mut hints = labels;
        if hints[0].write_str("  Ctrl+Enter").is_ok()
            && hints[1].write_str("  Esc").is_ok()
            && font.measure(hints[0].as_str()) + font.measure(hints[1].as_str()) + 6 * pad
                <= available
        {
            labels = hints;
        } else {
            pad = tokens::SPACE_1 * self.scale;
        }
        let mut right = self.width.checked_sub(inset)?;
        let mut buttons = [Rect::new(0, 0, 0, 0); 2];
        let edge = 2 * self.scale;
        if font.height() + 4 * edge > self.line {
            return None;
        }
        for (bounds, label) in buttons.iter_mut().zip(labels.iter()).rev() {
            let width = font.measure(label.as_str()) + 2 * pad;
            let left = right.checked_sub(width)?;
            *bounds = Rect::new(left as i32, edge as i32, width, self.line - 2 * edge);
            right = left.checked_sub(pad)?;
        }
        if x + font.measure(result.as_str()) > right {
            return None;
        }
        Some(Gap {
            cell,
            x,
            result,
            labels,
            buttons,
        })
    }

    pub(crate) fn draw_gap(&self, canvas: &mut Canvas<'_>, top: u32, look: &Look, gap: &Gap) {
        let cell = gap.cell;
        // An L on the selected cell's own border keeps the number clear.
        let ink = look.reference();
        let edge = 3 * self.scale.display();
        let y = cell.y + top as i32;
        for (w, h) in [(edge * 4, edge), (edge, edge * 4)] {
            canvas.fill_rect(Rect::new(cell.x, y, w, h), ink);
        }
        if !canvas
            .bounds()
            .intersects(Rect::new(0, top as i32, self.width, self.line))
        {
            return;
        }
        let y = (top + (self.line - self.font.height()) / 2) as i32;
        let color = look.palette.text;
        canvas.text(gap.x as i32, y, gap.result.as_str(), self.font, color);
        for (mut bounds, label) in gap.buttons.into_iter().zip(&gap.labels) {
            bounds.y += top as i32;
            canvas.stroke_rounded_rect(
                bounds,
                tokens::RADIUS_KEYCAP * self.scale,
                1 * self.scale,
                look.line_strong,
            );
            canvas.text(
                bounds.x + ((bounds.width - self.font.measure(label.as_str())) / 2) as i32,
                y,
                label.as_str(),
                self.font,
                color,
            );
        }
    }

    /// The cells in view with their places. Drawing and clicks both use these.
    pub fn cells(&self) -> impl Iterator<Item = ((usize, usize), Rect)> + '_ {
        let table = self.editor.table();
        let rows = (0..self.rows_visible).map(|slot| {
            let top = self.line + (slot as u32 + 1) * self.row;
            (shown(slot, self.first_row, self.rows_visible), top)
        });
        rows.filter(|(row, _)| *row < table.rows())
            .flat_map(move |(row, top)| {
                self.columns()
                    .map(move |(column, left)| ((row, column), self.rect(left, top)))
            })
    }
    pub(crate) fn columns(&self) -> impl Iterator<Item = (usize, u32)> + '_ {
        (0..self.columns_visible)
            .map(|slot| {
                let left = self.gutter + slot as u32 * self.column;
                (shown(slot, self.first_column, self.columns_visible), left)
            })
            .filter(|(column, _)| *column < self.editor.table().columns())
    }
    fn rect(&self, left: u32, top: u32) -> Rect {
        Rect::new(left as i32, top as i32, self.column, self.row)
    }
    /// The result that a cell in view shows instead of its formula.
    pub(crate) fn result(&self, at: (usize, usize)) -> Option<&Shown> {
        result(&self.results, at)
    }
    /// The cell at physical pixel (`x`, `y`).
    pub fn cell(&self, x: u32, y: u32) -> Option<(usize, usize)> {
        let hit = |(_, rect): &(_, Rect)| rect.contains(x as i32, y as i32);
        self.cells().find(hit).map(|(at, _)| at)
    }
    /// First row and column of the scrolled part, for [`Editor::select`].
    pub fn view(&self) -> (usize, usize) {
        (self.first_row, self.first_column)
    }

    /// Draw the part in `canvas`, with the line above the grid at `top`.
    pub fn draw(&self, canvas: &mut Canvas<'_>, top: u32, look: &Look) {
        let palette = &look.palette;
        let bounds = canvas.bounds();
        let across = |y: u32, height| Rect::new(0, (top + y) as i32, self.width, height);
        if bounds.intersects(across(0, self.line)) {
            self.status(canvas, top, look);
        }
        let table = self.editor.table();
        let cursor = self.editor.cursor();
        let inset = ((self.row - self.font.height()) / 2) as i32;
        let pad = (PAD * self.scale.display()) as i32;
        // The names of the columns.
        let names = across(self.line, self.row);
        canvas.fill_rect(names, palette.background);
        let hairline = |r: Rect| {
            let bottom = r.y + (r.height - 1 * self.scale) as i32;
            Rect::new(r.x, bottom, r.width, 1 * self.scale)
        };
        canvas.fill_rect(hairline(names), palette.border);
        let name_color = |selected| {
            if selected {
                palette.text
            } else {
                palette.muted
            }
        };
        for (column, left) in self.columns() {
            let mut label = [0; 2];
            let label = column_label(column, &mut label);
            let x = left + (self.column - self.font.measure(label)) / 2;
            let color = name_color(column == cursor.1);
            canvas.text(x as i32, names.y + inset, label, self.font, color);
        }
        for (at, place) in self.cells() {
            let place = Rect::new(place.x, place.y + top as i32, place.width, place.height);
            if !bounds.intersects(across((place.y as u32) - top, place.height)) {
                continue;
            }
            if place.x == self.gutter as i32 {
                // The name of the row.
                let name = Rect::new(0, place.y, self.gutter, place.height);
                canvas.fill_rect(name, palette.background);
                canvas.fill_rect(hairline(name), palette.border);
                let mut number = Line::<8>::new();
                let _ = write!(number, "{}", at.0 + 1);
                let x = self.gutter as i32 - pad - self.font.measure(number.as_str()) as i32;
                let color = name_color(at.0 == cursor.0);
                canvas.text(x, place.y + inset, number.as_str(), self.font, color);
            }
            if !bounds.intersects(place) {
                continue;
            }
            let selected = at == cursor;
            if selected || at.0 == 0 {
                let fill = if selected {
                    palette.accent_soft
                } else {
                    palette.background
                };
                canvas.fill_rect(place, fill);
            }
            canvas.fill_rect(hairline(place), palette.border);
            if selected {
                canvas.stroke_rounded_rect(place, 0, 2 * self.scale, palette.accent);
            } else if at.1 < u16::BITS as usize
                && self
                    .references
                    .get(at.0)
                    .is_some_and(|row| row & (1 << at.1) != 0)
            {
                // In the padding, a thin outline with a short second stroke.
                // The selected cell has a solid double-width border instead.
                let edge = self.scale.display();
                let reference = look.reference();
                if self.editor.draft().is_some() {
                    dashed(canvas, place, edge, reference);
                } else {
                    canvas.stroke_rounded_rect(place, 0, edge, reference);
                    canvas.fill_rect(
                        Rect::new(place.x + edge as i32, place.y + edge as i32, 8 * edge, edge),
                        reference,
                    );
                }
            }
            let room = place.width - 2 * pad as u32;
            let result = result(&self.results, at);
            let text = match result {
                Some(result) => (result.text.as_str(), result.cut),
                None => fit(table.cell(at.0, at.1).unwrap_or(""), self.font, room),
            };
            // Numbers below the header row are right-aligned, text is left-aligned.
            let number =
                result.map_or_else(|| self.editor.is_number(at.0, at.1), |result| result.number);
            let marks: Line<48>;
            let mut text = if number && text.1 {
                marks = too_wide(self.font, room);
                (marks.as_str(), false)
            } else {
                text
            };
            // Anchor the new result independently so its digits do not move
            // when the previous result fits next to it.
            let previous = result
                .filter(|cell| cell.number)
                .and_then(|_| text.0.rsplit_once(' '));
            if let Some((_, after)) = previous {
                text.0 = after;
            }
            let mut x = place.x + pad;
            if number {
                let mark = u32::from(text.1) * self.font.measure(MARK);
                x += (room - self.font.measure(text.0) - mark) as i32;
            }
            if let Some((before, _)) = previous {
                let left = x - (self.font.measure(" ") + self.font.measure(before)) as i32;
                canvas.text(left, place.y + inset, before, self.font, palette.muted);
            }
            let color = if result.is_some_and(|result| result.error.is_some()) {
                look.danger
            } else {
                palette.text
            };
            write(canvas, (x, place.y + inset), text, self.font, color);
        }
        // Between the names of the rows and the cells.
        let height = self.row * (1 + table.rows().min(self.rows_visible) as u32);
        let x = (self.gutter - 1 * self.scale) as i32;
        let side = Rect::new(x, names.y, 1 * self.scale, height);
        canvas.fill_rect(side, palette.border);
    }

    fn status(&self, canvas: &mut Canvas<'_>, top: u32, look: &Look) {
        let Status {
            address,
            warning,
            reason,
            text,
            reading,
            caret,
        } = &self.status;
        let (palette, scale) = (&look.palette, self.scale);
        let y = (top + (self.line - self.font.height()) / 2) as i32;
        let end = self.width.saturating_sub(field::INSET * scale);
        let mut x = field::INSET * scale;
        if *warning {
            let size = field::ICON * scale;
            let y = top + (self.line - size) / 2;
            let icon = Rect::new(x as i32, y as i32, size, size);
            canvas.symbol(icon, Symbol::Warning, look.danger);
            x += size + field::GAP * scale;
        } else if !address.as_str().is_empty() {
            let address = (address.as_str(), false);
            x += write(canvas, (x as i32, y), address, self.font, palette.muted);
            x += field::INSET * scale;
        }
        if !reason.as_str().is_empty() {
            let reason = fit(reason.as_str(), self.font, end.saturating_sub(x));
            x +=
                write(canvas, (x as i32, y), reason, self.font, look.danger) + field::INSET * scale;
        }
        let room = end.saturating_sub(x);
        let Some(caret) = *caret else {
            // Not even room for the mark after a long reason.
            if room >= self.font.measure(MARK) {
                let text = fit(text, self.font, room);
                let height = self.font.height();
                if let Some(label) = reading.as_ref().map(Line::as_str).filter(|label| {
                    !text.1 && 2 * height <= self.line && self.font.measure(label) <= room
                }) {
                    let first = (top + (self.line - 2 * height) / 2) as i32;
                    write(canvas, (x as i32, first), text, self.font, palette.text);
                    canvas.text(
                        x as i32,
                        first + height as i32,
                        label,
                        self.font,
                        palette.muted,
                    );
                } else {
                    write(canvas, (x as i32, y), text, self.font, palette.text);
                }
            }
            return;
        };
        // An open cell looks like the text fields of the other apps.
        let gap = tokens::SPACE_1 * scale;
        let outline = Rect::new(
            (x - 2 * gap) as i32,
            (top + gap) as i32,
            room + 4 * gap,
            self.line - 2 * gap,
        );
        let radius = tokens::RADIUS_KEYCAP * scale;
        canvas.stroke_rounded_rect(outline, radius, 2 * scale, palette.accent);
        let (from, to) = window(text, caret, self.font, room - (CARET * scale).min(room));
        if from > 0 {
            x += write(canvas, (x as i32, y), ("", true), self.font, palette.text);
        }
        let shown = (&text[from..to], to < text.len());
        write(canvas, (x as i32, y), shown, self.font, palette.text);
        x += self.font.measure(&text[from..caret]);
        let caret = Rect::new(x as i32, y, CARET * scale, self.font.height());
        canvas.fill_rect(caret, palette.accent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{editor::NATIVE_LIMITS, Table};

    #[test]
    fn gap_offers_fit_without_clipping_the_original_and_expire_on_edits() {
        let csv = b"N,M,Total\n1,2,=A2+B2\n3,4,8\n5,6,=A4+B4\n7,8,=A5+B5\n";
        let mut editor = Editor::document(Table::import(csv, NATIVE_LIMITS).unwrap()).unwrap();
        editor.select((2, 2), (0, 0));
        let proposal = editor.formula_gap().unwrap().unwrap();
        for scale in [1, 2] {
            let frame = Frame::new(&editor, 640 * scale, 360 * scale, scale);
            let gap = frame.gap(&proposal).unwrap();
            let [use_it, leave] = gap.buttons;
            assert_eq!(frame.status.text, "8");
            assert!(gap.result.as_str().ends_with("7  (=A3+B3)"));
            assert!(gap.x + frame.font.measure(gap.result.as_str()) < use_it.x as u32);
            assert!(use_it.x + (use_it.width as i32) < leave.x);
            assert!(leave.x as u32 + leave.width < frame.width);
            assert!(gap.labels[0].as_str().ends_with("Ctrl+Enter"));
            let grid = Frame::new(
                &editor,
                320 * scale,
                (262 - tokens::component::window::BAR_HEIGHT) * scale,
                scale,
            );
            let short = grid.gap(&proposal).unwrap();
            assert_eq!(short.labels[0].as_str(), UI.sheet_use());
            assert_eq!(short.labels[1].as_str(), UI.sheet_leave());
            assert_eq!(short.result.as_str(), gap.result.as_str());
            assert!(short.x + grid.font.measure(short.result.as_str()) < short.buttons[0].x as u32);
            assert!(Frame::new(&editor, 180 * scale, 262 * scale, scale)
                .gap(&proposal)
                .is_none());
        }
        editor.set(2, 0, "9").unwrap();
        assert!(Frame::new(&editor, 640, 360, 1).gap(&proposal).is_none());
    }

    #[test]
    fn the_results_of_the_largest_view_take_what_the_memory_plan_says() {
        // 16 columns of 40 rows, twice: the kept ones and those of a frame.
        assert_eq!(16 * 40 * 2 * size_of::<Shown>(), 80 * 1024);
        let table = Table::import(&[b'\n'; 256], NATIVE_LIMITS).unwrap();
        let editor = Editor::document(table).unwrap();
        let bar = tokens::component::window::BAR_HEIGHT;
        let frame = Frame::new(&editor, 1920, 1080 - bar, 1);
        assert_eq!(frame.rows_visible, 40);
    }

    #[test]
    fn a_text_is_cut_at_the_last_character_that_fits() {
        for large in [false, true] {
            let font = Font::new(Size::Small, Weight::Regular, large);
            for text in ["", "é", "Zoë and more words", "iiiiiiiiiiii", "WWWWWWWW"] {
                for room in font.measure(MARK)..font.measure(text) + 2 {
                    let (shown, cut) = fit(text, font, room);
                    assert_eq!(cut, font.measure(text) > room, "{text} {room}");
                    assert_eq!(cut, shown.len() < text.len());
                    let mark = u32::from(cut) * font.measure(MARK);
                    assert!(font.measure(shown) + mark <= room, "{text} {room}");
                    if let Some(next) = text[shown.len()..].chars().next() {
                        let longer = &text[..shown.len() + next.len_utf8()];
                        assert!(font.measure(longer) + mark > room, "{text} {room}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_caret_and_the_next_character_are_always_in_the_window() {
        let font = Font::new(Size::Small, Weight::Regular, false);
        let text = "a café with a naïve menu and a very long list of meals";
        for room in 60..font.measure(text) + 2 {
            for (caret, _) in text.char_indices().chain([(text.len(), ' ')]) {
                let (start, end) = window(text, caret, font, room);
                let next = text[caret..].chars().next().map_or(0, char::len_utf8);
                assert!(start <= caret && caret + next <= end, "{room} {caret}");
                let cuts = u32::from(start > 0) + u32::from(end < text.len());
                let width = font.measure(&text[start..end]) + cuts * font.measure(MARK);
                assert!(width <= room, "{room} {caret}");
                assert_eq!(cuts == 0, font.measure(text) <= room);
            }
        }
    }
}
