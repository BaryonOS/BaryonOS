//! Pixel view of an [`Editor`] with the project's 5x7 diagnostic font. Pure and
//! deterministic, so the native shell and the host oracle draw the same bytes.
//! Pixels are `0x00RRGGBB`, the little-endian BGRX order of a SUR1 tile.
use crate::editor::{Editor, Kind, Refusal};
use crate::Error;
use core::fmt::Write;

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

/// Display-only text; longer content is clipped by the cell anyway.
struct Line {
    bytes: [u8; 64],
    length: usize,
}
impl Line {
    fn new() -> Self {
        Self {
            bytes: [0; 64],
            length: 0,
        }
    }
    fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.length]
    }
}
impl Write for Line {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        for (byte, ch) in self.bytes[self.length..].iter_mut().zip(text.chars()) {
            *byte = glyph(ch) as u8;
            self.length += 1;
        }
        Ok(())
    }
}

fn reason(refusal: Refusal) -> &'static str {
    match refusal {
        Refusal::HeaderInUse => "DELETE DATA ROWS FIRST",
        Refusal::NotANumber => "NOT A NUMBER",
        Refusal::NumberTooLarge => "NUMBER TOO LARGE",
        Refusal::Table(Error::RowLimit) => "ROW LIMIT REACHED",
        Refusal::Table(Error::ColumnLimit) => "COLUMN LIMIT REACHED",
        Refusal::Table(Error::FieldLimit) => "CELL TEXT TOO LONG",
        Refusal::Table(Error::TextLimit) => "TABLE TEXT LIMIT REACHED",
        Refusal::LastColumn => "LAST COLUMN STAYS",
        Refusal::Table(Error::OutOfMemory) => "OUT OF MEMORY",
        Refusal::Table(_) => "NOT ALLOWED",
    }
}

fn glyph(ch: char) -> char {
    if ch.is_ascii_graphic() || ch == ' ' {
        ch
    } else {
        '?'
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

/// Rows of the 5x7 glyphs for printable ASCII, read back from `ui_core::Canvas`
/// (its glyph table is private) so the shell uses the project font unchanged.
struct Font([[u8; 7]; 96]);
impl Font {
    fn new() -> Self {
        let mut rows = [[0u8; 7]; 96];
        for (index, glyph) in rows.iter_mut().enumerate() {
            let mut bytes = [0u8; 5 * 7 * 4];
            let geometry = ui_core::Geometry::new(5, 7, 5, bytes.len(), ui_core::PixelFormat::Rgb);
            let Ok(mut canvas) = geometry.and_then(|g| ui_core::Canvas::new(&mut bytes, g)) else {
                continue;
            };
            canvas.text(
                0,
                0,
                &[0x20 + index as u8],
                ui_core::Color::new(255, 0, 0),
                1,
            );
            for (at, pixel) in bytes.as_chunks::<4>().0.iter().enumerate() {
                if pixel[0] != 0 {
                    glyph[at / 5] |= 1 << (4 - at % 5);
                }
            }
        }
        Self(rows)
    }
    /// Whether `text` drawn at the origin covers (`x`, `y`) relative to it.
    fn ink(&self, text: &[u8], x: i64, y: i64) -> bool {
        if x < 0 || !(0..7).contains(&y) {
            return false;
        }
        let (index, column) = ((x / ADVANCE as i64) as usize, x % ADVANCE as i64);
        let Some(byte) = text.get(index) else {
            return false;
        };
        let byte = if (0x20..0x80).contains(byte) {
            *byte
        } else {
            b'?'
        };
        column < 5 && self.0[usize::from(byte - 0x20)][y as usize] >> (4 - column) & 1 == 1
    }
}

/// One rendered state: all per-frame text is formatted once, then sampled per pixel.
pub struct Frame<'a> {
    editor: &'a Editor,
    font: Font,
    scale: u32,
    gutter: u32,
    rows_visible: usize,
    columns_visible: usize,
    first_row: usize,
    first_column: usize,
    title: Line,
    status: Line,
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
        let mut title = Line::new();
        let _ = write!(
            title,
            "SAMPLE TABLE - NOT SAVED ({}X{})",
            table.rows(),
            table.columns()
        );
        let mut status = Line::new();
        let mut label = [0; 2];
        let place = column_label(column, &mut label);
        let _ = match (editor.refusal(), editor.draft()) {
            (Some(refusal), _) => write!(status, "REFUSED: {}", reason(refusal)),
            (None, Some(draft)) => {
                // Draw the caret underscore at the edit position, splitting the
                // draft there; the editor keeps the caret on a character
                // boundary, so split_at cannot panic.
                let (before, after) = draft.split_at(editor.draft_caret());
                let _ = write!(status, "{place}{} > ", row + 1);
                // Keep the address fixed and pan the draft by whole glyphs.
                // This diagnostic font has one fallback per non-ASCII scalar.
                let cells = ((width.saturating_sub(4) / ADVANCE) as usize)
                    .min(status.bytes.len())
                    .saturating_sub(status.length);
                let skip = (before.chars().count() + 1).saturating_sub(cells);
                for ch in before
                    .chars()
                    .skip(skip)
                    .chain(core::iter::once('_'))
                    .chain(after.chars())
                    .take(cells)
                {
                    status.write_char(glyph(ch)).ok();
                }
                Ok(())
            }
            (None, None) if table.rows() == 0 => write!(status, "EMPTY TABLE - INSERT ADDS A ROW"),
            (None, None) => write!(
                status,
                "{place}{}  {}",
                row + 1,
                table.cell(row, column).unwrap_or("")
            ),
        };
        Self {
            editor,
            font: Font::new(),
            scale,
            gutter,
            rows_visible,
            columns_visible,
            first_row: (row + 1).saturating_sub(rows_visible),
            first_column: (column + 1).saturating_sub(columns_visible),
            title,
            status,
        }
    }

    /// Colour of physical pixel (`x`, `y`) of the surface.
    pub fn pixel(&self, x: u32, y: u32) -> u32 {
        let (x, y) = (x / self.scale, y / self.scale);
        let text = |line: &[u8], left: u32, top: u32| {
            self.font
                .ink(line, x as i64 - left as i64, y as i64 - top as i64)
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
            let mut number = Line::new();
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
        const FITS: usize = ((CELL - 2 * PAD) / ADVANCE) as usize;
        let prefix = &content.as_bytes()[..content.len().min(FITS)];
        let mut fallback = [0; FITS];
        let shown = if prefix.is_ascii() {
            prefix
        } else {
            let mut used = 0;
            for ch in content.chars().take(FITS) {
                fallback[used] = glyph(ch) as u8;
                used += 1;
            }
            &fallback[..used]
        };
        // Numbers below the header row are right-aligned, text is left-aligned.
        let start = if row > 0 && self.editor.kind(column) == Some(Kind::Number) {
            left + CELL - PAD + 1 - shown.len() as u32 * ADVANCE
        } else {
            left + PAD
        };
        if text(shown, start, top + PAD) {
            TEXT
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
