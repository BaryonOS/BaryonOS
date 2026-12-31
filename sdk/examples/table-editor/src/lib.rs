//! App-local UTF-8 CSV editing. A table holds literal text. Only the screen shows
//! the results of formulas; they are never stored in the table.
//! No storage, network, process or capability authority is provided here.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod document;
pub mod document_view;
pub mod editor;
mod history;
pub mod render;
pub mod review;
mod review_view;

use alloc::{string::String, vec::Vec};
use nieuw_os_spreadsheet::Shift;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub input_bytes: usize,
    pub output_bytes: usize,
    pub text_bytes: usize,
    pub field_bytes: usize,
    pub rows: usize,
    pub columns: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            input_bytes: 4 * 1024 * 1024,
            output_bytes: 8 * 1024 * 1024,
            text_bytes: 4 * 1024 * 1024,
            field_bytes: 64 * 1024,
            rows: 4096,
            columns: 256,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidLimits,
    InvalidUtf8,
    InvalidText,
    InputLimit,
    OutputLimit,
    TextLimit,
    FieldLimit,
    RowLimit,
    ColumnLimit,
    RaggedRow,
    UnexpectedQuote,
    UnterminatedQuote,
    TrailingQuotedText,
    BareCarriageReturn,
    CellOutOfBounds,
    OutOfMemory,
}

fn reserve<T>(vector: &mut Vec<T>, additional: usize) -> Result<(), Error> {
    vector
        .try_reserve(additional)
        .map_err(|_| Error::OutOfMemory)
}

fn text(value: &str, limit: usize) -> Result<String, Error> {
    if value.contains('\0') {
        return Err(Error::InvalidText);
    }
    if value.len() > limit {
        return Err(Error::FieldLimit);
    }
    let mut result = String::new();
    result
        .try_reserve_exact(value.len())
        .map_err(|_| Error::OutOfMemory)?;
    result.push_str(value);
    Ok(result)
}

/// A cell, and whether its file wrote it in quotes.
#[derive(Clone, Debug, Default)]
struct Cell {
    text: String,
    quoted: bool,
}

#[derive(Debug)]
struct Row {
    cells: Vec<Cell>,
    crlf: bool,
}

/// The cells, with just enough of the spelling of the file to write every
/// unchanged byte back: a quoted cell has only one valid spelling.
#[derive(Debug)]
pub struct Table {
    rows: Vec<Row>,
    bom: bool,
    /// The last record has no line ending.
    open_end: bool,
    columns: usize,
    text_bytes: usize,
    limits: Limits,
}

impl Table {
    /// Accept comma-separated UTF-8, optional UTF-8 BOM, CRLF or LF records,
    /// doubled quotes and quoted newlines. Every row must have the same width.
    /// An empty input is a zero-row table; a blank record is one empty cell.
    pub fn import(input: &[u8], limits: Limits) -> Result<Self, Error> {
        let maximum = Limits::default();
        if limits.input_bytes > maximum.input_bytes
            || limits.output_bytes > maximum.output_bytes
            || limits.text_bytes > maximum.text_bytes
            || limits.field_bytes > maximum.field_bytes
            || limits.rows == 0
            || limits.rows > maximum.rows
            || limits.columns == 0
            || limits.columns > maximum.columns
        {
            return Err(Error::InvalidLimits);
        }
        if input.len() > limits.input_bytes {
            return Err(Error::InputLimit);
        }
        let (bom, input) = match input.strip_prefix(BOM) {
            Some(rest) => (true, rest),
            None => (false, input),
        };
        core::str::from_utf8(input).map_err(|_| Error::InvalidUtf8)?;
        if input.contains(&0) {
            return Err(Error::InvalidText);
        }
        let mut table = Self {
            rows: Vec::new(),
            bom,
            open_end: false,
            columns: 0,
            text_bytes: 0,
            limits,
        };
        let mut cursor = 0;
        while cursor < input.len() {
            if table.rows.len() == limits.rows {
                return Err(Error::RowLimit);
            }
            let mut row = Vec::new();
            loop {
                if row.len() == limits.columns {
                    return Err(Error::ColumnLimit);
                }
                let quoted = input.get(cursor) == Some(&b'"');
                let field = parse_field(input, &mut cursor, limits.field_bytes)?;
                table.text_bytes = table
                    .text_bytes
                    .checked_add(field.len())
                    .ok_or(Error::TextLimit)?;
                if table.text_bytes > limits.text_bytes {
                    return Err(Error::TextLimit);
                }
                reserve(&mut row, 1)?;
                row.push(Cell {
                    text: field,
                    quoted,
                });
                if input.get(cursor) == Some(&b',') {
                    cursor += 1;
                } else {
                    break;
                }
            }
            if table.rows.is_empty() {
                table.columns = row.len();
            } else if row.len() != table.columns {
                return Err(Error::RaggedRow);
            }
            let crlf = match input.get(cursor) {
                None => {
                    table.open_end = true;
                    table.rows.last().is_none_or(|row| row.crlf)
                }
                Some(b'\n') => {
                    cursor += 1;
                    false
                }
                Some(b'\r') if input.get(cursor + 1) == Some(&b'\n') => {
                    cursor += 2;
                    true
                }
                Some(b'\r') => return Err(Error::BareCarriageReturn),
                _ => return Err(Error::TrailingQuotedText),
            };
            reserve(&mut table.rows, 1)?;
            table.rows.push(Row { cells: row, crlf });
        }
        Ok(table)
    }

    pub fn rows(&self) -> usize {
        self.rows.len()
    }

    pub fn columns(&self) -> usize {
        self.columns
    }

    pub fn cell(&self, row: usize, column: usize) -> Option<&str> {
        let cell = self.rows.get(row)?.cells.get(column)?;
        Some(&cell.text)
    }

    /// Failed edits preserve the old cell, text budget and exported contents.
    pub fn set_cell(&mut self, row: usize, column: usize, value: &str) -> Result<(), Error> {
        self.replace_cell(row, column, value).map(drop)
    }

    /// `set_cell` that gives the old text.
    fn replace_cell(&mut self, row: usize, column: usize, value: &str) -> Result<String, Error> {
        let old = self.cell(row, column).ok_or(Error::CellOutOfBounds)?;
        let next_bytes = self
            .text_bytes
            .checked_sub(old.len())
            .and_then(|bytes| bytes.checked_add(value.len()))
            .filter(|bytes| *bytes <= self.limits.text_bytes)
            .ok_or(Error::TextLimit)?;
        let replacement = text(value, self.limits.field_bytes)?;
        self.text_bytes = next_bytes;
        let text = &mut self.rows[row].cells[column].text;
        Ok(core::mem::replace(text, replacement))
    }

    /// Insert an empty row before `at` (`at == rows()` appends). A table without
    /// columns gets one, because a zero-cell record cannot be written as CSV.
    /// Fails without change at the row limit or on allocation failure.
    pub fn insert_row(&mut self, at: usize) -> Result<(), Error> {
        self.check(Shift::InsertRow(at))?;
        let columns = self.columns.max(1);
        let mut row = Vec::new();
        reserve(&mut row, columns)?;
        row.resize(columns, Cell::default());
        reserve(&mut self.rows, 1)?;
        // The line ending of the row above, or of the first row.
        let crlf = self
            .rows
            .get(at.saturating_sub(1))
            .is_none_or(|row| row.crlf);
        self.rows.insert(at, Row { cells: row, crlf });
        self.columns = columns;
        Ok(())
    }

    /// Remove row `at` and return its text budget.
    pub fn delete_row(&mut self, at: usize) -> Result<(), Error> {
        self.check(Shift::DeleteRow(at))?;
        let row = self.rows.remove(at);
        self.text_bytes -= row.cells.iter().map(|cell| cell.text.len()).sum::<usize>();
        Ok(())
    }

    /// Insert an empty column before `at` in every row. All row capacity is
    /// reserved first, so an allocation failure leaves the table unchanged.
    pub fn insert_column(&mut self, at: usize) -> Result<(), Error> {
        self.check(Shift::InsertColumn(at))?;
        for row in &mut self.rows {
            reserve(&mut row.cells, 1)?;
        }
        for row in &mut self.rows {
            row.cells.insert(at, Cell::default());
        }
        self.columns += 1;
        Ok(())
    }

    /// Remove column `at` from every row; the last column of a non-empty table stays.
    pub fn delete_column(&mut self, at: usize) -> Result<(), Error> {
        self.check(Shift::DeleteColumn(at))?;
        for row in &mut self.rows {
            self.text_bytes -= row.cells.remove(at).text.len();
        }
        self.columns -= 1;
        Ok(())
    }

    /// Whether the table allows an insert or a delete, apart from memory.
    fn check(&self, shift: Shift) -> Result<(), Error> {
        let (rows, columns) = (self.rows.len(), self.columns);
        match shift {
            Shift::InsertRow(at) if at > rows => Err(Error::CellOutOfBounds),
            Shift::InsertRow(_) if rows == self.limits.rows => Err(Error::RowLimit),
            // Each empty field is two quotes. With separators and CRLF, a
            // new record costs 3 * columns + 1 bytes (at most 256 columns).
            Shift::InsertRow(_) => self.export_size(3 * columns.max(1) + 1).map(drop),
            Shift::InsertColumn(at) if at > columns => Err(Error::CellOutOfBounds),
            Shift::InsertColumn(_) if columns == self.limits.columns => Err(Error::ColumnLimit),
            // Every existing record gains a comma and a quoted empty field.
            Shift::InsertColumn(_) => self.export_size(3 * rows).map(drop),
            Shift::DeleteRow(at) if at >= rows => Err(Error::CellOutOfBounds),
            Shift::DeleteColumn(at) if at >= columns => Err(Error::CellOutOfBounds),
            Shift::DeleteColumn(_) if columns == 1 && rows > 0 => Err(Error::ColumnLimit),
            _ => Ok(()),
        }
    }

    fn export_size(&self, additional: usize) -> Result<usize, Error> {
        let mut size = additional;
        for row in &self.rows {
            for (index, Cell { text: field, .. }) in row.cells.iter().enumerate() {
                let quoted = needs_quotes(field);
                let escapes = if quoted {
                    field.bytes().filter(|byte| *byte == b'"').count()
                } else {
                    0
                };
                size = size
                    .checked_add(usize::from(index != 0))
                    .and_then(|n| n.checked_add(field.len()))
                    .and_then(|n| n.checked_add(escapes))
                    .and_then(|n| n.checked_add(if quoted { 2 } else { 0 }))
                    .ok_or(Error::OutputLimit)?;
            }
            size = size.checked_add(2).ok_or(Error::OutputLimit)?;
        }
        if size > self.limits.output_bytes {
            return Err(Error::OutputLimit);
        }
        Ok(size)
    }

    /// Canonical comma CSV with CRLF records and no BOM. Values including
    /// formula-like prefixes remain literal and unchanged, not spreadsheet-safe.
    /// Size and allocation are checked before any caller-visible output exists.
    pub fn export(&self) -> Result<Vec<u8>, Error> {
        let size = self.export_size(0)?;
        let mut output = Vec::new();
        output
            .try_reserve_exact(size)
            .map_err(|_| Error::OutOfMemory)?;
        for row in &self.rows {
            for (index, Cell { text: field, .. }) in row.cells.iter().enumerate() {
                if index != 0 {
                    output.push(b',');
                }
                push_field(&mut output, field, needs_quotes(field));
            }
            output.extend_from_slice(b"\r\n");
        }
        Ok(output)
    }

    /// The imported file with only the edits applied: its BOM, line endings,
    /// quotes and missing last line ending stay. A new or changed cell gets
    /// quotes only where its text needs them.
    pub fn export_kept(&self) -> Result<Vec<u8>, Error> {
        let mut output = Vec::new();
        if self.bom {
            reserve(&mut output, BOM.len())?;
            output.extend_from_slice(BOM);
        }
        for (index, row) in self.rows.iter().enumerate() {
            let open = self.open_end && index + 1 == self.rows.len();
            for (column, Cell { text, quoted }) in row.cells.iter().enumerate() {
                // At most every byte doubled, two quotes, a comma and a line ending.
                reserve(&mut output, 2 * text.len() + 5)?;
                if column != 0 {
                    output.push(b',');
                }
                let quoted = *quoted
                    || text
                        .bytes()
                        .any(|byte| matches!(byte, b',' | b'"' | b'\r' | b'\n'))
                    // Read back, these would be a BOM and no record at all.
                    || output.is_empty() && text.starts_with('\u{feff}')
                    || open && self.columns == 1 && text.is_empty();
                push_field(&mut output, text, quoted);
            }
            if !open {
                output.extend_from_slice(if row.crlf { b"\r\n" } else { b"\n" });
            }
            if output.len() > self.limits.output_bytes {
                return Err(Error::OutputLimit);
            }
        }
        Ok(output)
    }
}

const BOM: &[u8] = b"\xef\xbb\xbf";

/// The caller has reserved the space.
fn push_field(output: &mut Vec<u8>, field: &str, quoted: bool) {
    if !quoted {
        output.extend_from_slice(field.as_bytes());
        return;
    }
    output.push(b'"');
    for byte in field.bytes() {
        output.push(byte);
        if byte == b'"' {
            output.push(byte);
        }
    }
    output.push(b'"');
}

fn needs_quotes(field: &str) -> bool {
    field.is_empty()
        || field.starts_with('\u{feff}')
        || field
            .bytes()
            .any(|byte| matches!(byte, b',' | b'"' | b'\r' | b'\n'))
}

fn parse_field(input: &[u8], cursor: &mut usize, limit: usize) -> Result<String, Error> {
    let mut bytes = Vec::new();
    let quoted = input.get(*cursor) == Some(&b'"');
    if quoted {
        *cursor += 1;
    }
    loop {
        match input.get(*cursor).copied() {
            None if quoted => return Err(Error::UnterminatedQuote),
            None => break,
            Some(b'"') if quoted => {
                *cursor += 1;
                if input.get(*cursor) != Some(&b'"') {
                    if input
                        .get(*cursor)
                        .is_some_and(|byte| !matches!(byte, b',' | b'\r' | b'\n'))
                    {
                        return Err(Error::TrailingQuotedText);
                    }
                    break;
                }
            }
            Some(b'"') => return Err(Error::UnexpectedQuote),
            Some(b',' | b'\r' | b'\n') if !quoted => break,
            _ => {}
        }
        if bytes.len() == limit {
            return Err(Error::FieldLimit);
        }
        reserve(&mut bytes, 1)?;
        bytes.push(input[*cursor]);
        *cursor += 1;
    }
    String::from_utf8(bytes).map_err(|_| Error::InvalidUtf8)
}
