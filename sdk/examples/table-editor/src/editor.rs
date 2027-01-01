//! Keyboard table editing on top of [`Table`]: a cursor, a draft cell, typed
//! columns and explicit refusals. Row 0 is the literal header row and is always
//! text. Column kinds are app state only; the CSV file does not store them yet.
use crate::{
    history::{texts, History, Step, Text},
    render::Results,
    reserve, Error, Limits, Row, Table,
};
use alloc::{string::String, vec::Vec};
use core::sync::atomic::{AtomicU64, Ordering};
use core::{cell::RefCell, fmt::Write};
use nieuw_os_spreadsheet::{
    decimal::{self, Evaluation},
    formula_gap, move_references,
    target::{self, Proposal},
    typed_number, Address, Calculation, Cell, Error as FormulaError, Shift, Value as Calculated,
    MAX_INPUT,
};
use ui_core::{accented, us_accent, us_character, KeyAction, KeyboardEvent, PhysicalKey};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    /// Decimal with at most two fraction digits, stored canonically as `-?d+.dd`,
    /// or a formula, stored as typed.
    Number,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value<'a> {
    Empty,
    /// Hundredths, so `12.50` is `1250`.
    Number(i64),
    Text(&'a str),
}

enum Change {
    None,
    View,
    Content,
}

/// Why an action changed nothing. Shown to the user until the next action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    NotANumber,
    NumberTooLarge,
    HeaderInUse,
    LastColumn,
    Table(Error),
}

/// Limits for the native shell: small enough for its private arena.
pub const NATIVE_LIMITS: Limits = Limits {
    input_bytes: 64 * 1024,
    output_bytes: 128 * 1024,
    text_bytes: 64 * 1024,
    field_bytes: MAX_INPUT,
    rows: 256,
    columns: 16,
};

/// Parse `-?[0-9]+(.[0-9]{1,2})?` into hundredths.
pub fn parse_number(text: &str) -> Result<i64, Refusal> {
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let decimal = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    if !decimal(whole) || (digits.contains('.') && !decimal(fraction)) || fraction.len() > 2 {
        return Err(Refusal::NotANumber);
    }
    let mut value: i64 = 0;
    for byte in whole
        .bytes()
        .chain(fraction.bytes())
        .chain(core::iter::repeat_n(b'0', 2 - fraction.len()))
    {
        value = value
            .checked_mul(10)
            .and_then(|v| {
                let digit = i64::from(byte - b'0');
                if negative {
                    v.checked_sub(digit)
                } else {
                    v.checked_add(digit)
                }
            })
            .ok_or(Refusal::NumberTooLarge)?;
    }
    Ok(value)
}

/// Canonical text of hundredths: `-12.05`, `0.00`.
pub fn format_number(hundredths: i64, out: &mut impl Write) -> core::fmt::Result {
    let sign = if hundredths < 0 { "-" } else { "" };
    let magnitude = hundredths.unsigned_abs();
    write!(out, "{sign}{}.{:02}", magnitude / 100, magnitude % 100)
}

/// The same rule as the engine: a leading `'` is no space, so it makes text.
fn is_formula(text: &str) -> bool {
    text.trim_start().starts_with('=')
}

/// A preview tied to one editor and one selection. It grants no write rights.
#[derive(Debug, PartialEq, Eq)]
pub struct FormulaGap {
    editor: u64,
    generation: u64,
    at: Address,
    formula: String,
    current: Evaluation,
    proposed: Evaluation,
}

impl FormulaGap {
    pub fn at(&self) -> Address {
        self.at
    }
    pub fn formula(&self) -> &str {
        &self.formula
    }
    pub fn current(&self) -> Evaluation {
        self.current
    }
    pub fn proposed(&self) -> Evaluation {
        self.proposed
    }
}

/// A single input change tied to the preview the user saw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TargetChange {
    editor: u64,
    generation: u64,
    at: Address,
    want: decimal::Value,
    proposal: Proposal,
}

impl TargetChange {
    pub fn proposal(&self) -> &Proposal {
        &self.proposal
    }
}

pub struct Editor {
    instance: u64,
    // Dismissals never leave this editor, and expire on the next content edit.
    left_at: u64,
    left: Vec<u16>,
    table: Table,
    kinds: Vec<Kind>,
    /// An opened file: every cell below the header row can hold a formula.
    document: bool,
    /// Of this table only: another file comes with another `Editor`.
    pub(crate) results: RefCell<Results>,
    target_available: core::cell::Cell<Option<(u64, Address, bool)>>,
    row: usize,
    column: usize,
    draft: Option<String>,
    caret: usize,
    /// First row and column in view at the last click or page movement; see `render::first`.
    view: (usize, usize),
    viewport: Option<(u32, nieuw_os_graphics::Scale)>,
    /// Only raw US keys compose here. Window text is already composed.
    accent: Option<u8>,
    /// Repeats of a key that held or dropped an accent do nothing.
    spent: Option<PhysicalKey>,
    refusal: Option<Refusal>,
    history: History,
    unrecorded: bool,
    generation: u64,
    edits: u64,
    refusals: u64,
}

// Only Shift and AltGr can contribute layout text. Leave empty shortcuts intact.
pub(crate) fn shortcut_text(event: KeyboardEvent, text: &str) -> bool {
    let m = event.modifiers;
    !text.is_empty() && (m.super_key() || m.left_alt || m.control())
}

impl Editor {
    /// Number columns must already hold canonical numbers below the header row.
    pub fn new(table: Table, kinds: Vec<Kind>) -> Result<Self, Refusal> {
        if kinds.len() != table.columns() {
            return Err(Refusal::Table(Error::CellOutOfBounds));
        }
        for row in 1..table.rows() {
            for (column, kind) in kinds.iter().enumerate() {
                let text = table.cell(row, column).unwrap_or("");
                if *kind == Kind::Number && !text.is_empty() && !is_formula(text) {
                    let value = parse_number(text)?;
                    let digits = text.strip_prefix('-').unwrap_or(text);
                    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
                    if fraction.len() != 2
                        || (whole.len() > 1 && whole.starts_with('0'))
                        || (value == 0 && text.starts_with('-'))
                    {
                        return Err(Refusal::NotANumber);
                    }
                }
            }
        }
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Ok(Self {
            instance: NEXT.fetch_add(1, Ordering::Relaxed),
            left_at: 0,
            left: Vec::new(),
            table,
            kinds,
            document: false,
            results: RefCell::default(),
            row: 0,
            column: 0,
            draft: None,
            caret: 0,
            view: (0, 0),
            viewport: None,
            accent: None,
            spent: None,
            refusal: None,
            history: History::default(),
            unrecorded: false,
            generation: 1,
            target_available: core::cell::Cell::new(None),
            edits: 0,
            refusals: 0,
        })
    }

    /// An opened file. `Kind::Text` keeps every cell as it was typed; a number
    /// would be rewritten.
    pub fn document(table: Table) -> Result<Self, Refusal> {
        let mut kinds = Vec::new();
        kinds
            .try_reserve_exact(table.columns())
            .map_err(|_| Refusal::Table(Error::OutOfMemory))?;
        kinds.resize(table.columns(), Kind::Text);
        Ok(Self {
            document: true,
            ..Self::new(table, kinds)?
        })
    }

    /// Built-in demonstration content; the shell labels it as an unsaved sample.
    pub fn sample() -> Result<Self, Refusal> {
        let csv = b"Item,Qty,Price\nPaper,2.00,4.50\nPens,10.00,1.20\nInk,1.00,23.00\n";
        let table = Table::import(csv, NATIVE_LIMITS).map_err(Refusal::Table)?;
        Self::new(table, [Kind::Text, Kind::Number, Kind::Number].to_vec())
    }

    pub fn table(&self) -> &Table {
        &self.table
    }
    pub fn kind(&self, column: usize) -> Option<Kind> {
        self.kinds.get(column).copied()
    }
    pub fn cursor(&self) -> (usize, usize) {
        (self.row, self.column)
    }
    pub fn draft(&self) -> Option<&str> {
        self.draft.as_deref()
    }
    pub fn draft_caret(&self) -> usize {
        self.caret
    }
    pub fn refusal(&self) -> Option<Refusal> {
        self.refusal
    }
    /// The last change did not fit in the history, so nothing can be undone. Shown
    /// until the next action.
    pub fn is_unrecorded(&self) -> bool {
        self.unrecorded
    }
    /// Starts at 1 and changes with every visible change.
    pub fn generation(&self) -> u64 {
        self.generation
    }
    /// Counts every stored change of the table.
    pub fn edits(&self) -> u64 {
        self.edits
    }
    pub fn refusals(&self) -> u64 {
        self.refusals
    }

    /// What the formula engine may read in a cell. Empty outside the table.
    pub fn input(&self, at: Address) -> Cell<'_> {
        let (row, column) = (at.row() - 1, at.column());
        let text = self.table.cell(row, column).unwrap_or("");
        if self.is_input(row, column) {
            Cell::Input(text)
        } else {
            Cell::Text(text)
        }
    }

    /// Whether a cell can have a number or a formula.
    fn is_input(&self, row: usize, column: usize) -> bool {
        row > 0 && (self.document || self.kind(column) == Some(Kind::Number))
    }

    /// Whether the text of a cell is a number, also where cells do not calculate.
    pub fn is_number(&self, row: usize, column: usize) -> bool {
        let text = self.table.cell(row, column).unwrap_or("");
        self.is_input(row, column) && matches!(typed_number(text), Some(Ok(_)))
    }

    /// Whether a cell shows a result instead of its own text.
    pub fn has_formula(&self, at: Address) -> bool {
        matches!(self.input(at), Cell::Input(text) if is_formula(text))
    }

    /// The formula in a cell with its references moved, in `out`. False if there
    /// is none or it stays the same.
    fn moved(
        &self,
        row: usize,
        column: usize,
        shift: Shift,
        out: &mut String,
    ) -> Result<bool, Error> {
        match Address::new(column, row + 1).map(|at| (at, self.input(at))) {
            Some((at, Cell::Input(text))) if self.has_formula(at) => {
                move_references(text, shift, out).map_err(|error| match error {
                    FormulaError::InputLimit => Error::FieldLimit,
                    _ => Error::OutOfMemory,
                })
            }
            _ => Ok(false),
        }
    }

    /// The only place that inserts or deletes a row or a column. The references in
    /// all formulas move along, but not for a new last row or column: it takes the
    /// place of empty space that formulas may already refer to. The
    /// cursor goes to the new row or column. A refusal changes no cell and no history.
    fn apply(&mut self, shift: Shift) -> Result<(), Error> {
        let mut formula = String::new();
        let mut text_bytes = 0;
        let last = [
            Shift::InsertRow(self.table.rows()),
            Shift::InsertColumn(self.table.columns()),
        ]
        .contains(&shift);
        let deleted =
            |row, column| [Shift::DeleteRow(row), Shift::DeleteColumn(column)].contains(&shift);
        for row in 0..self.table.rows() {
            for column in 0..self.table.columns() {
                if deleted(row, column) {
                    continue;
                }
                let changed = !last && self.moved(row, column, shift, &mut formula)?;
                let text = &self.table.rows[row].cells[column].text;
                let length = if changed { formula.len() } else { text.len() };
                if changed && length > self.table.limits.field_bytes {
                    return Err(Error::FieldLimit);
                }
                text_bytes += length;
            }
        }
        if text_bytes > self.table.limits.text_bytes {
            return Err(Error::TextLimit);
        }
        self.table.check(shift)?;
        // Only now the cells grow: they keep that memory, also after a refusal.
        for row in 0..self.table.rows() {
            for column in 0..self.table.columns() {
                if !last && !deleted(row, column) && self.moved(row, column, shift, &mut formula)? {
                    let text = &mut self.table.rows[row].cells[column].text;
                    text.try_reserve_exact(formula.len().saturating_sub(text.len()))
                        .map_err(|_| Error::OutOfMemory)?;
                }
            }
        }
        let mut step = Step::new(Some(shift), self.cursor());
        match shift {
            Shift::InsertRow(at) => {
                let first = self.table.columns() == 0;
                self.kinds
                    .try_reserve(usize::from(first))
                    .map_err(|_| Error::OutOfMemory)?;
                self.table.insert_row(at)?;
                if first {
                    self.kinds.push(Kind::Text);
                }
                step.first = first;
                self.row = at;
            }
            Shift::InsertColumn(at) => {
                self.kinds.try_reserve(1).map_err(|_| Error::OutOfMemory)?;
                self.table.insert_column(at)?;
                self.kinds.insert(at, Kind::Text);
                self.column = at;
            }
            _ => {}
        }
        // From here on nothing fails: every limit is checked and all memory is there.
        self.history.open();
        for (row, line) in self.table.rows.iter().enumerate() {
            for (column, cell) in line.cells.iter().enumerate() {
                if deleted(row, column) {
                    self.history.add(Text {
                        row,
                        column,
                        deleted: true,
                        quoted: cell.quoted,
                        text: &cell.text,
                    });
                }
            }
        }
        match shift {
            Shift::DeleteRow(at) => {
                step.crlf = self.table.rows[at].crlf;
                self.table.delete_row(at)?;
                self.row = self.row.min(self.table.rows().saturating_sub(1));
            }
            Shift::DeleteColumn(at) => {
                self.table.delete_column(at)?;
                step.kind = self.kinds.remove(at);
                self.column = self.column.min(self.table.columns().saturating_sub(1));
            }
            _ => {}
        }
        for row in 0..self.table.rows() {
            for column in 0..self.table.columns() {
                if !last && self.moved(row, column, shift, &mut formula) == Ok(true) {
                    let text = &mut self.table.rows[row].cells[column].text;
                    self.history.add(Text {
                        row,
                        column,
                        deleted: false,
                        quoted: false,
                        text,
                    });
                    text.clear();
                    text.push_str(&formula);
                }
            }
        }
        self.table.text_bytes = text_bytes;
        self.unrecorded = !self.history.close(step);
        Ok(())
    }

    /// Undo the last change, or do the last undone one again. A refusal changes
    /// nothing.
    fn replay(&mut self, redo: bool) -> Result<Change, Refusal> {
        let Some((step, bytes)) = self.history.next(redo) else {
            return Ok(Change::None);
        };
        let cursor = self.cursor();
        (self.row, self.column) = step.cursor;
        let result = match step.shift {
            None => texts(bytes)
                .nth(usize::from(redo))
                .ok_or(Error::CellOutOfBounds)
                .and_then(|cell| self.table.replace_cell(cell.row, cell.column, cell.text))
                .map(drop),
            Some(shift) if redo => {
                self.history.replaying = true;
                let result = self.apply(shift);
                self.history.replaying = false;
                result
            }
            Some(shift) => revert(&mut self.table, &mut self.kinds, shift, step, bytes),
        };
        if let Err(error) = result {
            (self.row, self.column) = cursor;
            return Err(Refusal::Table(error));
        }
        self.history.passed(redo);
        Ok(Change::Content)
    }

    pub fn value(&self, row: usize, column: usize) -> Option<Value<'_>> {
        let text = self.table.cell(row, column)?;
        Some(if text.is_empty() {
            Value::Empty
        } else if row > 0 && self.kinds[column] == Kind::Number {
            parse_number(text).map_or(Value::Text(text), Value::Number)
        } else {
            Value::Text(text)
        })
    }

    /// Compute once for the selection, outside tile painting. Errors in the
    /// proposed calculation (including cycles) suppress the offer.
    pub fn formula_gap(&self) -> Result<Option<FormulaGap>, Refusal> {
        if self.draft.is_some() || self.refusal.is_some() || self.unrecorded {
            return Ok(None);
        }
        let Some(at) = Address::new(self.column, self.row + 1) else {
            return Ok(None);
        };
        if self.left_at == self.edits
            && self
                .left
                .get(self.row)
                .is_some_and(|bits| bits & (1 << self.column) != 0)
        {
            return Ok(None);
        }
        let oom = Refusal::Table(Error::OutOfMemory);
        let mut formula = String::new();
        if !formula_gap(at, |cell| self.input(cell), &mut formula).map_err(|_| oom)? {
            return Ok(None);
        }
        let Some(Ok(current)) = self
            .table
            .cell(self.row, self.column)
            .and_then(typed_number)
        else {
            return Ok(None);
        };
        let mut preview = Calculation::new(|cell| {
            if cell == at {
                Cell::Input(&formula)
            } else {
                self.input(cell)
            }
        })
        .map_err(|_| oom)?;
        let proposed = match preview.value(at) {
            Ok(Calculated::Number(value)) => value,
            Err(FormulaError::OutOfMemory) => return Err(oom),
            _ => return Ok(None),
        };
        Ok(Some(FormulaGap {
            editor: self.instance,
            generation: self.generation,
            at,
            formula,
            current,
            proposed,
        }))
    }

    /// Reuse a preview only within the selection and editor that produced it.
    pub fn gap_is_current(&self, gap: &FormulaGap) -> bool {
        gap.editor == self.instance && gap.generation == self.generation
    }

    /// The caller checks document access just as for set. A changed selection
    /// or document invalidates a previous choice, even after undo.
    pub fn use_gap(&mut self, shown: &FormulaGap) -> Result<bool, Refusal> {
        if self.formula_gap()?.as_ref() != Some(shown) {
            return Ok(false);
        }
        self.history
            .prepare()
            .map_err(|_| Refusal::Table(Error::OutOfMemory))?;
        self.set(self.row, self.column, shown.formula())?;
        Ok(true)
    }

    pub fn leave_gap(&mut self, shown: &FormulaGap) -> Result<bool, Refusal> {
        if self.formula_gap()?.as_ref() != Some(shown) {
            return Ok(false);
        }
        if self.left_at != self.edits {
            self.left.clear();
            self.left_at = self.edits;
        }
        if self.left.len() <= self.row {
            let count = self.row + 1;
            self.left
                .try_reserve_exact(count - self.left.len())
                .map_err(|_| Refusal::Table(Error::OutOfMemory))?;
            self.left.resize(count, 0);
        }
        self.left[self.row] |= 1 << self.column;
        self.generation += 1;
        Ok(true)
    }

    fn target_cell(&self) -> Option<Address> {
        if self.draft.is_some() || self.refusal.is_some() || self.unrecorded {
            return None;
        }
        Address::new(self.column, self.row + 1)
    }

    pub fn can_target(&self) -> bool {
        let Some(at) = self.target_cell() else {
            return false;
        };
        if let Some((edits, selected, available)) = self.target_available.get() {
            if edits == self.edits && selected == at {
                return available;
            }
        }
        let available = target::supported(at, |cell| self.input(cell));
        self.target_available.set(Some((self.edits, at, available)));
        available
    }

    pub fn target(&self, want: decimal::Value) -> Result<[Option<TargetChange>; 2], Refusal> {
        let Some(at) = self.target_cell() else {
            return Ok([None; 2]);
        };
        let step = |cell| match self.input(cell) {
            Cell::Input(text)
                if typed_number(text)
                    .is_some_and(|v| v.is_ok_and(|n| n.value.raw() % decimal::SCALE == 0)) =>
            {
                target::Step::Whole
            }
            _ => target::Step::Cents,
        };
        let proposals = target::solve(at, want, |cell| self.input(cell), step)
            .map_err(|_| Refusal::Table(Error::OutOfMemory))?;
        Ok(proposals.map(|choice| {
            choice.map(|proposal| TargetChange {
                editor: self.instance,
                generation: self.generation,
                at,
                want,
                proposal,
            })
        }))
    }

    /// Recalculate against the current selection before recording one undoable edit.
    pub fn apply_target(&mut self, shown: &TargetChange) -> Result<bool, Refusal> {
        if !self
            .target(shown.want)?
            .iter()
            .flatten()
            .any(|change| change == shown)
        {
            return Ok(false);
        }
        let cell = shown.proposal.cell;
        let formatted = shown.proposal.to.format();
        let mut text = String::new();
        let oom = Refusal::Table(Error::OutOfMemory);
        text.try_reserve_exact(formatted.as_str().len())
            .map_err(|_| oom)?;
        for ch in formatted.as_str().chars() {
            text.push(if ch == ',' { '.' } else { ch });
        }
        self.history.prepare().map_err(|_| oom)?;
        self.set(cell.row() - 1, cell.column(), &text)?;
        Ok(true)
    }

    /// Commit `text` to a cell through its column type. A refusal changes nothing.
    pub fn set(&mut self, row: usize, column: usize, text: &str) -> Result<(), Refusal> {
        if matches!(self.commit_cell(row, column, text)?, Change::Content) {
            self.edits += 1;
            self.generation += 1;
        }
        Ok(())
    }

    fn commit_cell(&mut self, row: usize, column: usize, text: &str) -> Result<Change, Refusal> {
        let kind = self
            .kind(column)
            .ok_or(Refusal::Table(Error::CellOutOfBounds))?;
        let mut canonical = String::new();
        let text = if row > 0 && kind == Kind::Number && !text.is_empty() && !is_formula(text) {
            let _ = format_number(parse_number(text)?, &mut canonical);
            canonical.as_str()
        } else {
            text
        };
        // Compare after normalisation, so e.g. 2 and 2.00 are the same edit.
        if self.table.cell(row, column) == Some(text) {
            return Ok(Change::View);
        }
        let old = self
            .table
            .replace_cell(row, column, text)
            .map_err(Refusal::Table)?;
        self.history.open();
        for text in [&old, text] {
            self.history.add(Text {
                row,
                column,
                deleted: false,
                quoted: false,
                text,
            });
        }
        self.unrecorded = !self.history.close(Step::new(None, self.cursor()));
        Ok(Change::Content)
    }

    /// Current grid height in physical pixels and fitted text scale.
    pub fn set_viewport(&mut self, height: u32, scale: impl Into<nieuw_os_graphics::Scale>) {
        self.viewport = Some((height, scale.into()));
    }

    /// One key from the focused-app input stream. Releases are ignored.
    /// Ctrl/Alt/Super combinations other than the documented ones are left alone.
    pub fn key(&mut self, event: KeyboardEvent) {
        self.handle_key(event, None);
    }

    /// The window supplies composed text, including an explicit empty string for a dead key.
    pub fn window_key(&mut self, event: KeyboardEvent, typed: &str) {
        if !shortcut_text(event, typed) {
            self.handle_key(event, Some(typed));
        }
    }

    fn handle_key(&mut self, event: KeyboardEvent, text: Option<&str>) {
        if !matches!(event.action, KeyAction::Press | KeyAction::Repeat)
            || (event.action == KeyAction::Repeat
                && matches!(event.key, PhysicalKey::Enter | PhysicalKey::KeypadEnter))
        {
            return;
        }
        let (key, m) = (event.key, event.modifiers);
        let (shift, control) = (m.shift(), m.control());
        let mut sign = [0; 2];
        let (typed, alt) = if let Some(text) = text {
            self.drop_accent();
            self.spent = None;
            (text, text.is_empty() && (m.alt() || m.super_key()))
        } else {
            if event.action == KeyAction::Press {
                self.spent = None;
            } else if self.spent == Some(key) {
                return;
            }
            let accent = match key {
                PhysicalKey::LeftShift | PhysicalKey::RightShift => None,
                _ => self.accent.take(),
            };
            let held = us_accent(key, m).filter(|_| self.table.rows() > 0);
            if held.is_some()
                || accent.is_some() && matches!(key, PhysicalKey::Escape | PhysicalKey::Backspace)
            {
                self.accent = held;
                self.spent = Some(key);
                return;
            }
            let raw = us_character(key, shift, m.caps_lock)
                .map_or("", |byte| accented(accent, byte, &mut sign));
            (raw, m.alt() || m.super_key())
        };
        let result = if self.draft.is_some() {
            if control || alt {
                return;
            }
            self.editing_key(key, shift, typed)
        } else {
            self.navigation_key(key, shift, control, alt, typed)
        };
        match result {
            Ok(Change::None) if self.refusal.is_none() => return,
            Ok(Change::None | Change::View) => {
                self.refusal = None;
                self.unrecorded = false;
            }
            Ok(Change::Content) => {
                self.refusal = None;
                self.edits += 1;
            }
            Err(refusal) => return self.report_refusal(refusal),
        }
        self.generation += 1;
    }

    pub(crate) fn report_refusal(&mut self, refusal: Refusal) {
        self.refusal = Some(refusal);
        self.refusals += 1;
        self.generation += 1;
    }

    /// Whether the open cell has another text than the table.
    pub fn is_typed(&self) -> bool {
        self.draft.is_some() && self.draft() != self.table.cell(self.row, self.column)
    }

    pub fn view(&self) -> (usize, usize) {
        self.view
    }

    /// A click on a cell, with the first row and column that the person saw. An open
    /// cell is kept first, as with Enter; if that is refused, the cursor stays.
    pub fn select(&mut self, at: (usize, usize), view: (usize, usize)) {
        self.accent = None;
        let notice = self.draft.is_none();
        if at == self.cursor() && !notice || self.table.cell(at.0, at.1).is_none() {
            return;
        }
        if !notice {
            self.key(KeyboardEvent {
                key: PhysicalKey::Enter,
                action: KeyAction::Press,
                modifiers: Default::default(),
            });
            if self.draft.is_some() {
                return;
            }
        } else if at == self.cursor() && self.refusal.is_none() && !self.unrecorded {
            return;
        }
        (self.row, self.column) = at;
        self.view = view;
        self.refusal = None;
        // What this click itself could not record is still news.
        self.unrecorded &= !notice;
        self.generation += 1;
    }

    /// Whether an undo, or a redo, has something to do.
    pub fn can_replay(&self, redo: bool) -> bool {
        self.history.next(redo).is_some()
    }

    /// Whether every change since this table came can be undone.
    pub(crate) fn is_whole(&self) -> bool {
        !self.history.lost
    }

    /// The number of changes that were recorded, without undo and redo.
    pub(crate) fn recorded(&self) -> u64 {
        self.history.recorded
    }

    /// They are worked out again when the table is drawn.
    pub(crate) fn forget_results(&mut self) {
        self.results = RefCell::default();
    }

    pub(crate) fn forget_undone(&mut self) {
        self.history.forget_undone();
    }

    /// Only for a table that nobody edits yet: this is no step to undo.
    pub(crate) fn keep_value(
        &mut self,
        row: usize,
        column: usize,
        value: &str,
    ) -> Result<(), Error> {
        self.table.set_cell(row, column, value)
    }

    /// The person did something else than type the next character.
    pub fn drop_accent(&mut self) {
        self.accent = None;
    }

    fn editing_key(
        &mut self,
        key: PhysicalKey,
        shift: bool,
        typed: &str,
    ) -> Result<Change, Refusal> {
        match key {
            PhysicalKey::Enter | PhysicalKey::KeypadEnter => {
                let text = self.draft.take().unwrap_or_default();
                match self.commit_cell(self.row, self.column, &text) {
                    Ok(change) => Ok(change),
                    Err(refusal) => {
                        // Keep the draft so the user can correct it.
                        self.draft = Some(text);
                        Err(refusal)
                    }
                }
            }
            PhysicalKey::Escape => {
                self.draft = None;
                Ok(Change::View)
            }
            PhysicalKey::Home | PhysicalKey::End | PhysicalKey::Left | PhysicalKey::Right
                if !shift =>
            {
                let Some(draft) = self.draft.as_deref() else {
                    return Ok(Change::None);
                };
                let next = match key {
                    PhysicalKey::Home => 0,
                    PhysicalKey::End => draft.len(),
                    PhysicalKey::Left => draft[..self.caret]
                        .char_indices()
                        .next_back()
                        .map_or(0, |(at, _)| at),
                    _ => self.caret + draft[self.caret..].chars().next().map_or(0, char::len_utf8),
                };
                if self.caret == next {
                    return Ok(Change::None);
                }
                self.caret = next;
                Ok(Change::View)
            }
            PhysicalKey::Delete | PhysicalKey::Backspace
                if !shift || key == PhysicalKey::Backspace =>
            {
                let Some(draft) = self.draft.as_mut() else {
                    return Ok(Change::None);
                };
                if key == PhysicalKey::Backspace {
                    if self.caret == 0 {
                        return Ok(Change::None);
                    }
                    self.caret = draft[..self.caret]
                        .char_indices()
                        .next_back()
                        .map_or(0, |(at, _)| at);
                } else if self.caret == draft.len() {
                    return Ok(Change::None);
                }
                draft.remove(self.caret);
                Ok(Change::View)
            }
            _ if typed.is_empty() => Ok(Change::None),
            _ => {
                let limit = self.table.limits.field_bytes;
                let Some(draft) = self.draft.as_mut() else {
                    return Ok(Change::None);
                };
                if draft.len() + typed.len() > limit {
                    return Err(Refusal::Table(Error::FieldLimit));
                }
                draft.insert_str(self.caret, typed);
                self.caret += typed.len();
                Ok(Change::View)
            }
        }
    }

    fn navigation_key(
        &mut self,
        key: PhysicalKey,
        shift: bool,
        control: bool,
        alt: bool,
        typed: &str,
    ) -> Result<Change, Refusal> {
        use PhysicalKey::*;
        let (rows, columns) = (self.table.rows(), self.table.columns());
        let (row, column, view) = (self.row, self.column, self.view);
        match (key, shift, control, alt) {
            (PageUp | PageDown, false, false, false) => {
                // Scroll the grid with the cursor, retaining its slot away from the edges.
                let Some((height, scale)) = self.viewport else {
                    return Ok(Change::None);
                };
                let (_, _, _, visible) = crate::render::row_layout(height, scale);
                let page_rows = visible.saturating_sub(1).max(1);
                let first = crate::render::first(self.view.0, row, rows, visible);
                let shift = |at: usize| {
                    if key == PageUp {
                        at.saturating_sub(page_rows)
                    } else {
                        at.saturating_add(page_rows)
                    }
                };
                self.row = shift(row).min(rows.saturating_sub(1));
                self.view.0 = crate::render::first(shift(first), self.row, rows, visible);
            }
            (Up, false, false, false) => self.row = row.saturating_sub(1),
            (Down, false, false, false) => self.row = (row + 1).min(rows.saturating_sub(1)),
            (Left, false, false, false) => self.column = column.saturating_sub(1),
            (Right, false, false, false) => {
                self.column = (column + 1).min(columns.saturating_sub(1))
            }
            (Home, false, false, false) => self.column = 0,
            (End, false, false, false) => self.column = columns.saturating_sub(1),
            // Ctrl+Home/End select opposite corners. Ctrl+arrows
            // change a single coordinate, including on an empty sheet.
            (Home, false, true, false) => {
                // Both headers remain visible even after scrolling to the last page.
                self.view = (0, 0);
                self.row = 0;
                self.column = 0;
            }
            (End, false, true, false) => {
                self.row = rows.saturating_sub(1);
                self.column = columns.saturating_sub(1);
            }
            (Up, false, true, false) => {
                self.view.0 = 0;
                self.row = 0;
            }
            (Down, false, true, false) => self.row = rows.saturating_sub(1),
            (Left, false, true, false) => {
                self.view.1 = 0;
                self.column = 0;
            }
            (Right, false, true, false) => self.column = columns.saturating_sub(1),
            (Enter | KeypadEnter | F2, false, false, false) if rows > 0 => {
                let current = self.table.cell(row, column).unwrap_or("");
                // Cells beyond the draft budget are never truncated silently.
                if current.len() > self.table.limits.field_bytes {
                    return Err(Refusal::Table(Error::FieldLimit));
                }
                self.draft = Some(draft(self.table.limits.field_bytes, current)?);
                self.caret = current.len();
                return Ok(Change::View);
            }
            (Delete, false, false, false) if rows > 0 => {
                return self.commit_cell(row, column, "");
            }
            (Insert, false, false, false) => {
                let at = if rows == 0 { 0 } else { row + 1 };
                self.apply(Shift::InsertRow(at)).map_err(Refusal::Table)?;
                return Ok(Change::Content);
            }
            (Insert, true, false, false) => {
                let at = if columns == 0 { 0 } else { column + 1 };
                self.apply(Shift::InsertColumn(at))
                    .map_err(Refusal::Table)?;
                return Ok(Change::Content);
            }
            (Delete, false, true, false) => {
                // A lone header can be removed to return to an empty CSV.
                // A data row must never silently become the header.
                if row == 0 && rows > 1 {
                    return Err(Refusal::HeaderInUse);
                }
                self.apply(Shift::DeleteRow(row)).map_err(Refusal::Table)?;
                return Ok(Change::Content);
            }
            (Delete, true, false, false) => {
                self.apply(Shift::DeleteColumn(column))
                    .map_err(|error| match error {
                        Error::ColumnLimit => Refusal::LastColumn,
                        other => Refusal::Table(other),
                    })?;
                return Ok(Change::Content);
            }
            (Z, redo, true, false) => return self.replay(redo),
            (Y, false, true, false) => return self.replay(true),
            (_, _, false, false) if rows > 0 && !typed.is_empty() => {
                self.draft = Some(draft(self.table.limits.field_bytes, typed)?);
                self.caret = typed.len();
                return Ok(Change::View);
            }
            _ => return Ok(Change::None),
        }
        Ok(
            if (self.row, self.column, self.view) == (row, column, view) {
                Change::None
            } else {
                Change::View
            },
        )
    }
}

/// Undo an insert or a delete. All memory comes first, so a refusal changes
/// nothing. The limits need no check: the table was like this before.
fn revert(
    table: &mut Table,
    kinds: &mut Vec<Kind>,
    shift: Shift,
    step: Step,
    bytes: &[u8],
) -> Result<(), Error> {
    let mut line = Vec::new();
    for old in texts(bytes) {
        if old.deleted {
            reserve(&mut line, 1)?;
            line.push(crate::Cell {
                text: crate::text(old.text, old.text.len())?,
                quoted: old.quoted,
            });
        } else {
            let text = &mut table.rows[old.row].cells[old.column].text;
            text.try_reserve_exact(old.text.len().saturating_sub(text.len()))
                .map_err(|_| Error::OutOfMemory)?;
        }
    }
    match shift {
        Shift::DeleteRow(_) => reserve(&mut table.rows, 1)?,
        Shift::DeleteColumn(_) => {
            reserve(kinds, 1)?;
            for row in &mut table.rows {
                reserve(&mut row.cells, 1)?;
            }
        }
        _ => {}
    }
    for old in texts(bytes).filter(|old| !old.deleted) {
        let text = &mut table.rows[old.row].cells[old.column].text;
        text.clear();
        text.push_str(old.text);
    }
    match shift {
        Shift::InsertRow(at) => {
            table.rows.remove(at);
            if step.first {
                table.columns = 0;
                kinds.clear();
            }
        }
        Shift::InsertColumn(at) => {
            for row in &mut table.rows {
                row.cells.remove(at);
            }
            table.columns -= 1;
            kinds.remove(at);
        }
        Shift::DeleteRow(at) => {
            let crlf = step.crlf;
            table.rows.insert(at, Row { cells: line, crlf });
        }
        Shift::DeleteColumn(at) => {
            for (row, cell) in table.rows.iter_mut().zip(line) {
                row.cells.insert(at, cell);
            }
            table.columns += 1;
            kinds.insert(at, step.kind);
        }
    }
    let cells = table.rows.iter().flat_map(|row| &row.cells);
    table.text_bytes = cells.map(|cell| cell.text.len()).sum();
    Ok(())
}

/// The draft owns its full budget up front, so typing never reallocates.
fn draft(limit: usize, initial: &str) -> Result<String, Refusal> {
    let mut draft = String::new();
    draft
        .try_reserve_exact(limit)
        .map_err(|_| Refusal::Table(Error::OutOfMemory))?;
    draft.push_str(initial);
    Ok(draft)
}
