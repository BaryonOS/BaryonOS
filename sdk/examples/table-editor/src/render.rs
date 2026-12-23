//! Pixel view of an [`Editor`] with the project's 5x7 diagnostic font. Pure and
//! deterministic, so the native shell and the host oracle draw the same bytes.
//! Pixels are `0x00RRGGBB`, the little-endian BGRX order of a SUR1 tile.
use crate::editor::{Editor, Kind, Refusal};
use crate::Error;
use alloc::vec::Vec;
use core::fmt::Write;
use nieuw_os_graphics::text::labels::{Labels, UI};
use nieuw_os_spreadsheet::{
    decimal::{self, Evaluation},
    Address, Calculation, Error as CalculationError, Value,
};

pub const BACKGROUND: u32 = 0x0020_2020;
pub const TITLE_BACKGROUND: u32 = 0x0030_3848;
pub const TITLE_TEXT: u32 = 0x00c0_c8d8;
pub const TEXT: u32 = 0x00e8_e8e8;
pub const REFUSED: u32 = 0x00ff_8080;
pub const GRID: u32 = 0x0048_4848;
pub const HEADER: u32 = 0x0030_3030;
pub const HEADER_ROW: u32 = 0x0028_2828;
pub const CURSOR: u32 = 0x0028_5a8c;

const LINE: u32 = 12;
const GRID_TOP: u32 = 2 * LINE;
const CELL: u32 = 72;
const PAD: u32 = 3;
const ADVANCE: u32 = 6;
/// Glyphs in a cell.
const FITS: usize = ((CELL - 2 * PAD) / ADVANCE) as usize;

/// The place where a cell or the line above the grid cuts off its text. [`glyph`] never
/// gives this byte, so no typed character looks like it.
const CUT: u8 = 0x7f;
/// Three dots, two rows high.
const CUT_PICTURE: [u8; 7] = [0, 0, 0, 0, 0, 21, 21];

/// Display-only text; longer content is cut off.
#[derive(Clone, Copy)]
struct Line<const N: usize = 64> {
    bytes: [u8; N],
    length: usize,
}
impl<const N: usize> Line<N> {
    fn new() -> Self {
        Self {
            bytes: [0; N],
            length: 0,
        }
    }
    fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.length]
    }
}
impl<const N: usize> Line<N> {
    /// Keep `room` places: the first `fixed`, and of the rest the part with the
    /// place `caret`. A mark covers each side that is cut off, never the caret.
    fn pan(&mut self, fixed: usize, caret: usize, room: usize) {
        if self.length <= room || room <= fixed {
            self.length = self.length.min(room);
            return;
        }
        let (rest, places) = (self.length - fixed, room - fixed);
        let skip = (caret + 2).saturating_sub(places).min(rest - places);
        let from = fixed + skip;
        self.bytes.copy_within(from..from + places, fixed);
        self.length = room;
        if skip > 0 {
            self.bytes[fixed] = CUT;
        }
        if skip + places < rest {
            self.bytes[room - 1] = CUT;
        }
    }
}
impl<const N: usize> Write for Line<N> {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        for (byte, ch) in self.bytes[self.length..].iter_mut().zip(text.chars()) {
            *byte = glyph(ch);
            self.length += 1;
        }
        Ok(())
    }
}

/// `text` in a cell, with the mark if it does not fit.
fn clip(text: &str) -> Line<FITS> {
    let mut line = Line::new();
    let _ = line.write_str(text);
    if text.chars().nth(FITS).is_some() {
        line.bytes[FITS - 1] = CUT;
    }
    line
}

/// What a formula cell shows instead of the formula.
#[derive(Clone, Copy)]
struct Shown {
    /// Row and column in the table.
    at: (usize, usize),
    text: Line<FITS>,
    number: bool,
    /// Not one digit is shown: the whole part of the number is too wide.
    too_wide: bool,
    error: Option<CalculationError>,
}

impl Shown {
    fn new(at: (usize, usize), result: Result<Value<'_>, CalculationError>) -> Self {
        let mut text = Line::new();
        let mut too_wide = false;
        // Writing to a line never fails.
        let _ = match result {
            Ok(Value::Number(number)) => {
                too_wide = !write_number(&mut text, number);
                Ok(())
            }
            Ok(Value::Text(result)) => {
                text = clip(result);
                Ok(())
            }
            Ok(Value::Empty) => Ok(()),
            Err(_) => text.write_str(UI.sheets_error()),
        };
        Self {
            at,
            text,
            number: matches!(result, Ok(Value::Number(_))),
            too_wide,
            error: result.err(),
        }
    }
}

/// A number that is too wide loses decimals, never digits before the comma, and
/// gets the `~` that the calculator puts before a rounded number. False if even
/// that does not fit: the cell is then full of `#`.
fn write_number(line: &mut Line<FITS>, number: Evaluation) -> bool {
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
            if mark.len() + value.as_str().len() <= FITS {
                return write!(line, "{mark}{}", value.as_str()).is_ok();
            }
        }
        unit *= 10;
    }
    let _ = line.write_str("################");
    false
}

/// The formula cells in view, kept between frames because one calculation can
/// take long. `Editor::edits` counts every change of the table and a new table
/// comes with a new editor, so results with the same key are never stale.
#[derive(Default)]
pub(crate) struct Results {
    key: Option<(u64, [usize; 4])>,
    /// In reading order; none if memory ran out.
    cells: Option<Vec<Shown>>,
}

/// `first` and `visible` are a row and a column count, as in [`shown`].
fn calculate(
    editor: &Editor,
    first: (usize, usize),
    visible: (usize, usize),
) -> Result<Vec<Shown>, CalculationError> {
    let mut cells = Vec::new();
    let mut calculation = None;
    for row in (0..visible.0).map(|slot| shown(slot, first.0, visible.0)) {
        for column in (0..visible.1).map(|slot| shown(slot, first.1, visible.1)) {
            // Cells outside A1:P256 do not calculate.
            let Some(at) = Address::new(column, row + 1).filter(|at| editor.has_formula(*at))
            else {
                continue;
            };
            if calculation.is_none() {
                calculation = Some(Calculation::new(|at| editor.input(at))?);
            }
            let Some(calculation) = calculation.as_mut() else {
                continue;
            };
            let result = calculation.value(at);
            if result == Err(CalculationError::OutOfMemory) {
                return Err(CalculationError::OutOfMemory);
            }
            cells.try_reserve(1)?;
            cells.push(Shown::new((row, column), result));
        }
    }
    Ok(cells)
}

/// A copy, so that a frame does not keep the results of the editor borrowed.
fn results(editor: &Editor, first: (usize, usize), visible: (usize, usize)) -> Option<Vec<Shown>> {
    let mut results = editor.results.borrow_mut();
    let key = Some((editor.edits(), [first.0, first.1, visible.0, visible.1]));
    if results.key != key {
        // The old results free their memory first.
        *results = Results::default();
        results.cells = calculate(editor, first, visible).ok();
        results.key = key;
    }
    let cells = results.cells.as_ref()?;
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

/// Latin-1, of which `?` replaces every character that the font does not have.
fn glyph(ch: char) -> u8 {
    match u8::try_from(ch) {
        Ok(byte) if ui_core::picture(ch).is_some() => byte,
        _ => b'?',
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

/// Whether `text` drawn at the origin covers (`x`, `y`) relative to it.
fn ink(text: &[u8], x: i64, y: i64) -> bool {
    if x < 0 || !(0..7).contains(&y) || x % ADVANCE as i64 > 4 {
        return false;
    }
    let Some(byte) = text.get((x / ADVANCE as i64) as usize) else {
        return false;
    };
    let rows = match *byte {
        CUT => CUT_PICTURE,
        byte => ui_core::picture(byte.into())
            .unwrap_or_else(|| ui_core::picture('?').unwrap_or_default()),
    };
    rows[y as usize] >> (4 - x % ADVANCE as i64) & 1 == 1
}

/// One rendered state: all per-frame text is formatted once, then sampled per pixel.
pub struct Frame<'a> {
    editor: &'a Editor,
    /// None if memory ran out: every cell then shows its own text.
    results: Option<Vec<Shown>>,
    scale: u32,
    gutter: u32,
    rows_visible: usize,
    columns_visible: usize,
    first_row: usize,
    first_column: usize,
    title: Line,
    /// Room for the 256 bytes of a cell, its address and a reason.
    status: Line<384>,
}

/// The result in a cell, if it is a formula cell in view.
fn result(results: &Option<Vec<Shown>>, at: (usize, usize)) -> Option<&Shown> {
    let cells = results.as_ref()?;
    let index = cells.binary_search_by_key(&at, |cell| cell.at).ok()?;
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
fn first(clicked: usize, cursor: usize, count: usize, visible: usize) -> usize {
    let last = count.saturating_sub(visible);
    let high = if cursor == 0 && visible > 1 {
        last
    } else {
        // The first slot of more is taken, see `shown`.
        last.min((cursor + 1).saturating_sub(visible.min(2)))
    };
    clicked.min(high).max((cursor + 1).saturating_sub(visible))
}

impl<'a> Frame<'a> {
    /// `width`/`height`/`scale` are the physical surface size and UI scale (1 or 2).
    pub fn new(editor: &'a Editor, width: u32, height: u32, scale: u32) -> Self {
        let scale = scale.max(1);
        let (width, height) = (width / scale, height / scale);
        let rows_visible = (height.saturating_sub(GRID_TOP) / LINE)
            .saturating_sub(1)
            .max(1) as usize;
        let digits = editor.table().rows().max(1).ilog10() + 1;
        let gutter = 2 * PAD + digits.max(3) * ADVANCE;
        let columns_visible = (width.saturating_sub(gutter) / CELL).max(1) as usize;
        let (row, column) = editor.cursor();
        let table = editor.table();
        let first_row = first(editor.view().0, row, table.rows(), rows_visible);
        let first_column = first(editor.view().1, column, table.columns(), columns_visible);
        let results = results(
            editor,
            (first_row, first_column),
            (rows_visible, columns_visible),
        );
        let mut title = Line::new();
        let _ = write!(
            title,
            "SAMPLE TABLE - NOT SAVED ({}X{})",
            table.rows(),
            table.columns()
        );
        let mut status = Line::new();
        let (mut fixed, mut caret) = (0, 0);
        let mut label = [0; 2];
        let place = column_label(column, &mut label);
        let _ = match (editor.refusal(), editor.draft()) {
            (Some(refusal), _) => {
                write!(status, "{}: {}", UI.sheets_refused(), reason(refusal, &UI))
            }
            (None, Some(draft)) => {
                // The editor keeps the caret on a character boundary, so split_at
                // cannot panic.
                let (before, after) = draft.split_at(editor.draft_caret());
                let _ = write!(status, "{place}{} > ", row + 1);
                fixed = status.length;
                caret = before.chars().count();
                write!(status, "{before}_{after}")
            }
            (None, None) if editor.is_unrecorded() => status.write_str(UI.sheets_no_undo()),
            (None, None) if table.rows() == 0 => write!(status, "EMPTY TABLE - INSERT ADDS A ROW"),
            (None, None) => {
                let _ = write!(status, "{place}{}  ", row + 1);
                // The reason comes first: the formula can be longer than the line.
                let cell = result(&results, (row, column));
                let _ = match cell.and_then(|cell| cell.error) {
                    _ if results.is_none() => {
                        write!(status, "{}  ", UI.sheets_out_of_memory())
                    }
                    Some(CalculationError::Cell { address, kind, .. })
                        if (address.row(), address.column()) == (row + 1, column) =>
                    {
                        write!(status, "{kind}  ")
                    }
                    Some(CalculationError::Cell { address, kind, .. }) => {
                        write!(status, "{address}: {kind}  ")
                    }
                    Some(error) => write!(status, "{error}  "),
                    None if cell.is_some_and(|cell| cell.too_wide) => {
                        write!(status, "{}  ", UI.sheets_too_wide())
                    }
                    None => Ok(()),
                };
                status.write_str(table.cell(row, column).unwrap_or(""))
            }
        };
        status.pan(fixed, caret, (width.saturating_sub(4) / ADVANCE) as usize);
        Self {
            editor,
            results,
            scale,
            gutter,
            rows_visible,
            columns_visible,
            first_row,
            first_column,
            title,
            status,
        }
    }

    /// The cell at physical pixel (`x`, `y`) of the surface.
    pub fn cell(&self, x: u32, y: u32) -> Option<(usize, usize)> {
        let (x, y) = (x / self.scale, y / self.scale);
        let band = (y.checked_sub(GRID_TOP + LINE)? / LINE) as usize;
        let slot = (x.checked_sub(self.gutter)? / CELL) as usize;
        if band >= self.rows_visible || slot >= self.columns_visible {
            return None;
        }
        let row = shown(band, self.first_row, self.rows_visible);
        let column = shown(slot, self.first_column, self.columns_visible);
        self.editor.table().cell(row, column)?;
        Some((row, column))
    }

    /// First row and column of the scrolled part, for [`Editor::select`].
    pub fn view(&self) -> (usize, usize) {
        (self.first_row, self.first_column)
    }

    /// Colour of physical pixel (`x`, `y`) of the surface.
    pub fn pixel(&self, x: u32, y: u32) -> u32 {
        let (x, y) = (x / self.scale, y / self.scale);
        let text = |line: &[u8], left: u32, top: u32| {
            ink(line, x as i64 - left as i64, y as i64 - top as i64)
        };
        if y < LINE {
            return if text(self.title.as_bytes(), 4, 3) {
                TITLE_TEXT
            } else {
                TITLE_BACKGROUND
            };
        }
        if y < GRID_TOP {
            let colour = if self.editor.refusal().is_some() {
                REFUSED
            } else {
                TEXT
            };
            return if text(self.status.as_bytes(), 4, LINE + 3) {
                colour
            } else {
                BACKGROUND
            };
        }
        let table = self.editor.table();
        let band = ((y - GRID_TOP) / LINE) as usize;
        let (top, inner_y) = (GRID_TOP + band as u32 * LINE, (y - GRID_TOP) % LINE);
        if band > self.rows_visible {
            return BACKGROUND;
        }
        let row = (band > 0).then(|| shown(band - 1, self.first_row, self.rows_visible));
        if x < self.gutter {
            let Some(row) = row.filter(|row| *row < table.rows()) else {
                return HEADER;
            };
            let mut number: Line = Line::new();
            let _ = write!(number, "{}", row + 1);
            return if inner_y == 0 || x == self.gutter - 1 {
                GRID
            } else if text(number.as_bytes(), PAD, top + PAD) {
                TEXT
            } else {
                HEADER
            };
        }
        let slot = ((x - self.gutter) / CELL) as usize;
        let column = shown(slot, self.first_column, self.columns_visible);
        let (left, inner_x) = (self.gutter + slot as u32 * CELL, (x - self.gutter) % CELL);
        if slot >= self.columns_visible || column >= table.columns() {
            return if row.is_none() { HEADER } else { BACKGROUND };
        }
        let Some(row) = row else {
            let mut label = [0; 2];
            return if inner_x == 0 {
                GRID
            } else if text(
                column_label(column, &mut label).as_bytes(),
                left + PAD,
                top + PAD,
            ) {
                TEXT
            } else {
                HEADER
            };
        };
        if row >= table.rows() {
            return BACKGROUND;
        }
        if inner_x == 0 || inner_y == 0 {
            return GRID;
        }
        let background = if (row, column) == self.editor.cursor() {
            CURSOR
        } else if row == 0 {
            HEADER_ROW
        } else {
            BACKGROUND
        };
        let content = table.cell(row, column).unwrap_or("");
        let clipped;
        let result = result(&self.results, (row, column));
        let shown = if let Some(result) = result {
            result.text.as_bytes()
        } else if content.len() <= FITS && content.bytes().all(|b| b < 0x7f) {
            content.as_bytes()
        } else {
            clipped = clip(content);
            clipped.as_bytes()
        };
        // Numbers below the header row are right-aligned, text is left-aligned.
        let number = result.map_or(
            row > 0 && self.editor.kind(column) == Some(Kind::Number),
            |result| result.number,
        );
        let start = if number {
            left + CELL - PAD + 1 - shown.len() as u32 * ADVANCE
        } else {
            left + PAD
        };
        if text(shown, start, top + PAD) {
            if result.is_some_and(|result| result.error.is_some()) {
                REFUSED
            } else {
                TEXT
            }
        } else {
            background
        }
    }

    /// Fill a row-major `width` x `height` tile whose top-left is (`x`, `y`).
    pub fn tile(&self, x: u32, y: u32, width: u32, height: u32, out: &mut [u32]) {
        let stride = width as usize;
        let count = stride.saturating_mul(height as usize);
        for (index, pixel) in out.iter_mut().take(count).enumerate() {
            *pixel = self.pixel(
                x.saturating_add((index % stride) as u32),
                y.saturating_add((index / stride) as u32),
            );
        }
    }
}
