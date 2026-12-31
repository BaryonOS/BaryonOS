//! Formula engine of the Sheets app on the existing decimal calculator core.
//! No file, network, macro, native launch or resource authority.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

mod locale;
pub mod target;
use locale::localized;

use alloc::{collections::TryReserveError, string::String, vec::Vec};
use core::fmt::{self, Write};
pub use nieuw_os_calculator::decimal;
use nieuw_os_calculator::{
    decimal::{Evaluation, Kind},
    model::Notice,
};
use nieuw_os_graphics::text::labels::UI;

pub const MAX_COLUMNS: usize = 16;
pub const MAX_ROWS: usize = 256;
pub const MAX_INPUT: usize = decimal::MAX_INPUT;
/// Cells that the host storage `Sheet` holds.
pub const MAX_CELLS: usize = 64;
/// Cell reads by formulas in one `Calculation`, repeated reads included.
pub const MAX_READS: usize = 1_048_576;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Address(u16);

impl Address {
    /// Strict canonical A1..P256. Formulas also accept lower case and `$`.
    pub fn parse(input: &str) -> Result<Self, Error> {
        input
            .split_at_checked(1)
            .filter(|(column, _)| column.bytes().all(|b| b.is_ascii_uppercase()))
            .and_then(|(column, row)| Self::from_parts(column, row))
            .ok_or(Error::InvalidAddress)
    }

    fn from_parts(column: &str, row: &str) -> Option<Self> {
        let [column] = column.as_bytes() else {
            return None;
        };
        if row.starts_with('0') || !row.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let column = column.to_ascii_uppercase().checked_sub(b'A')?;
        Self::new(usize::from(column), row.parse().ok()?)
    }

    /// The column counts from 0, the row from 1.
    pub const fn new(column: usize, row: usize) -> Option<Self> {
        if column < MAX_COLUMNS && row >= 1 && row <= MAX_ROWS {
            Some(Self(((row - 1) * MAX_COLUMNS + column) as u16))
        } else {
            None
        }
    }
    pub const fn column(self) -> usize {
        self.0 as usize % MAX_COLUMNS
    }
    pub const fn row(self) -> usize {
        self.0 as usize / MAX_COLUMNS + 1
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellError {
    Cycle,
    UnknownName,
    InvalidReference,
    /// The formula holds [`GONE`].
    Gone,
    AmbiguousComma,
    Text,
    NoNumbers,
    TooMuchWork,
    Arithmetic(Kind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidAddress,
    InputLimit,
    CellLimit,
    OutOfMemory,
    Cell {
        address: Address,
        kind: CellError,
        /// Byte offset in the input as typed; none for `Cycle` and `TooMuchWork`.
        position: Option<u16>,
    },
}

impl From<TryReserveError> for Error {
    fn from(_: TryReserveError) -> Self {
        Self::OutOfMemory
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let column = char::from(b'A' + self.column() as u8);
        write!(f, "{column}{}", self.row())
    }
}

impl fmt::Display for CellError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match *self {
            Self::Cycle => UI.sheets_cycle(),
            Self::UnknownName => UI.sheets_unknown_name(),
            Self::InvalidReference => UI.sheets_bad_reference(),
            Self::Gone => UI.sheets_gone_reference(),
            Self::AmbiguousComma => UI.sheets_unclear_comma(),
            Self::Text => UI.sheets_text_in_sum(),
            Self::NoNumbers => UI.sheets_no_numbers(),
            Self::TooMuchWork => UI.sheets_too_much_work(),
            Self::Arithmetic(kind) => {
                Notice::Arithmetic(decimal::Error { kind, position: 0 }).label()
            }
        })
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidAddress => f.write_str(localized(
                "invalid cell address (use A1 through P256)",
                "ongeldig celadres (gebruik A1 t/m P256)",
            )),
            Self::InputLimit => f.write_str(localized(
                "cell input is invalid or too long",
                "celinvoer is ongeldig of te lang",
            )),
            Self::CellLimit => f.write_str(localized(
                "at most 64 populated cells",
                "maximaal 64 gevulde cellen",
            )),
            Self::OutOfMemory => f.write_str(localized("out of memory", "onvoldoende geheugen")),
            Self::Cell {
                address,
                kind,
                position,
            } => {
                write!(f, "{} {address}: {kind}", localized("Cell", "Cel"))?;
                match position {
                    Some(at) => write!(f, " ({} {at})", localized("position", "positie")),
                    None => Ok(()),
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value<'a> {
    Empty,
    Number(Evaluation),
    Text(&'a str),
}

/// What the app says about a cell: `Text` stays text, also `2026` and `=A1`.
/// `Input` is read by the rules in the README.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell<'a> {
    Text(&'a str),
    Input(&'a str),
}

/// Stands in a formula for a reference to a cell that is no longer in the sheet.
pub const GONE: &str = "#REF!";

/// A row or column that is inserted before a place, or deleted at a place.
/// Places count from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shift {
    InsertRow(usize),
    DeleteRow(usize),
    InsertColumn(usize),
    DeleteColumn(usize),
}

impl Shift {
    /// Where the cells from place `first` to `last` are afterwards, if any is left.
    /// Only empty cells can leave the sheet at its end, so a range just ends there.
    fn ends(self, first: usize, last: usize) -> Option<(usize, usize)> {
        let (at, limit) = match self {
            Self::DeleteRow(at) | Self::DeleteColumn(at) => {
                return (first != at || last != at).then(|| {
                    (
                        first - usize::from(first > at),
                        last - usize::from(last >= at),
                    )
                });
            }
            Self::InsertRow(at) => (at, MAX_ROWS),
            Self::InsertColumn(at) => (at, MAX_COLUMNS),
        };
        let first = first + usize::from(first >= at);
        let last = last + usize::from(last >= at);
        (first < limit).then_some((first, last.min(limit - 1)))
    }
}

/// Direct local references as written, including both ends of each range.
/// This is syntax, not the set of cells read by a particular evaluation.
pub fn reference_ranges(formula: &str, mut visit: impl FnMut(Address, Address)) {
    scan_references(formula, |_, a, _, b, _| visit(a, b));
}

fn scan_references(
    formula: &str,
    mut visit: impl FnMut((usize, &str), Address, (usize, &str), Address, usize),
) {
    let mut at = formula.find('=').map_or(0, |at| at + 1);
    while let Some(next) = formula[at..].chars().next() {
        let rest = &formula[at..];
        if !at_name(rest) {
            at += match next {
                '"' => rest[1..].find('"').map_or(rest.len(), |length| length + 2),
                // The name of another sheet, from another program.
                '\'' => rest.find("'!").map_or(1, |length| length + 1),
                // `1E5` is a number of another program, and `E5` in it no cell.
                '0'..='9' | '.' => {
                    let exponent = word(&rest[1..]);
                    let number = exponent
                        .strip_prefix(['e', 'E'])
                        .is_some_and(|digits| digits.bytes().all(|b| b.is_ascii_digit()));
                    1 + if number { exponent.len() } else { 0 }
                }
                _ => next.len_utf8(),
            };
            continue;
        }
        let first = (at, word(rest));
        at += first.1.len();
        let Ok(a) = reference(first.1) else {
            continue;
        };
        let (mut last, mut b) = (first, a);
        let second = formula[at..].trim_start().strip_prefix(':');
        if let Some(rest) = second.map(str::trim_start).filter(|rest| at_name(rest)) {
            if let Ok(address) = reference(word(rest)) {
                (last, b) = ((formula.len() - rest.len(), word(rest)), address);
                at = last.0 + last.1.len();
            }
        }
        // Cells of another sheet do not move, nor does its name.
        if formula[..first.0].ends_with('!') || formula[at..].starts_with('!') {
            continue;
        }
        visit(first, a, last, b, at);
    }
}

/// Writes `formula` to `out` with its references moved along with `shift`, and
/// says whether that changed anything; if not, `out` is empty and `formula` still
/// holds. All other bytes stay as typed. This goes by
/// the words of a formula, so it also works in one with a spelling mistake.
/// `out` allocates nothing if it held the result for this formula before.
pub fn move_references(formula: &str, shift: Shift, out: &mut String) -> Result<bool, Error> {
    out.clear();
    // The two bytes of `A1` can become the five of `#REF!`; nothing grows more.
    out.try_reserve(3 * formula.len())?;
    let rows = matches!(shift, Shift::InsertRow(_) | Shift::DeleteRow(_));
    let place = |at: Address| if rows { at.row() - 1 } else { at.column() };
    let mut copied = 0;
    scan_references(formula, |first, a, last, b, at| {
        let (p, q) = (place(a), place(b));
        let Some((low, high)) = shift.ends(p.min(q), p.max(q)) else {
            out.push_str(&formula[copied..first.0]);
            out.push_str(GONE);
            copied = at;
            return;
        };
        let (new_p, new_q) = if p <= q { (low, high) } else { (high, low) };
        for ((start, name), old, new) in [(first, p, new_p), (last, q, new_q)] {
            // One reference is both ends, and is written once.
            if new == old || start < copied {
                continue;
            }
            let row = start + name.trim_end_matches(|c: char| c.is_ascii_digit()).len();
            let column = start + usize::from(name.starts_with('$'));
            // Never fails: the space is there.
            let _ = if rows {
                out.push_str(&formula[copied..row]);
                copied = start + name.len();
                write!(out, "{}", new + 1)
            } else {
                out.push_str(&formula[copied..column]);
                copied = column + 1;
                let upper = formula.as_bytes()[column].is_ascii_uppercase();
                let first = if upper { b'A' } else { b'a' };
                out.write_char(char::from(first + new as u8))
            };
        }
    });
    if copied == 0 {
        return Ok(false);
    }
    out.push_str(&formula[copied..]);
    if out.len() > MAX_INPUT {
        return Err(Error::InputLimit);
    }
    Ok(true)
}

/// Whether a name or a reference starts here.
fn at_name(rest: &str) -> bool {
    rest.starts_with(|c: char| c.is_alphabetic() || c == '$')
}

fn word(rest: &str) -> &str {
    let length = rest
        .find(|c: char| !(c.is_alphanumeric() || matches!(c, '$' | '.' | '_')))
        .unwrap_or(rest.len());
    &rest[..length]
}

fn reference(name: &str) -> Result<Address, CellError> {
    let name = name.strip_prefix('$').unwrap_or(name);
    let row = name.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    let column = &name[..name.len() - row.len()];
    let row = row.strip_prefix('$').unwrap_or(row);
    if column.is_empty() || row.is_empty() || !row.bytes().all(|b| b.is_ascii_digit()) {
        return Err(CellError::UnknownName);
    }
    Address::from_parts(column, row).ok_or(CellError::InvalidReference)
}

const ZERO: Evaluation = Evaluation {
    value: match decimal::Value::from_raw(0) {
        Some(zero) => zero,
        None => unreachable!(),
    },
    rounded: false,
};

/// An error in here is a result, which IFERROR may catch.
type Operand<'a> = Result<Value<'a>, Error>;

/// Ends an evaluation; IFERROR never sees it.
enum Stop {
    /// These cells need a result first. Not an error of the sheet.
    Wanted(Range),
    Error(Error),
}

fn failure(address: Address, kind: CellError, at: usize) -> Error {
    Error::Cell {
        address,
        kind,
        position: Some(u16::try_from(at).unwrap_or(u16::MAX)),
    }
}

/// The cells of a rectangle that are still to be visited, row by row.
#[derive(Clone, Copy)]
struct Range {
    first: Address,
    last: Address,
    next: u16,
}

impl Range {
    fn new(a: Address, b: Address) -> Self {
        let corner = |column, row| Address((row * MAX_COLUMNS + column) as u16);
        let (rows, columns) = ((a.row() - 1, b.row() - 1), (a.column(), b.column()));
        Self {
            first: corner(columns.0.min(columns.1), rows.0.min(rows.1)),
            last: corner(columns.0.max(columns.1), rows.0.max(rows.1)),
            next: 0,
        }
    }
}

impl Iterator for Range {
    type Item = Address;
    fn next(&mut self) -> Option<Address> {
        let width = self.last.column() - self.first.column() + 1;
        let next = usize::from(self.next);
        let at = usize::from(self.first.0) + next / width * MAX_COLUMNS + next % width;
        if at > usize::from(self.last.0) {
            return None;
        }
        self.next += 1;
        Some(Address(at as u16))
    }
}

/// The number that is typed in a cell, or why it is wrong. `None` is any other text.
pub fn typed_number(input: &str) -> Option<Result<Evaluation, decimal::Error>> {
    let trimmed = input.trim();
    let number = trimmed.strip_prefix(['+', '-']).unwrap_or(trimmed);
    let mark = |b| matches!(b, b'.' | b',');
    let digit = |b: u8| b.is_ascii_digit();
    let typed = number.bytes().any(digit) && number.bytes().all(|b| digit(b) || mark(b));
    typed.then(|| decimal::evaluate(trimmed))
}

/// A pair of local references to this row, with the row numbers removed.
/// Keep column anchors, but never reinterpret an absolute row as relative.
fn row_pattern(formula: &str, at: Address) -> Option<(&str, char, &str)> {
    let expression = formula.trim_start().strip_prefix('=')?;
    let (a, rest) = expression.split_at(expression.find(['+', '-', '*', '/'])?);
    fn column(operand: &str, at: Address) -> Option<&str> {
        let name = operand.trim();
        let source = reference(name).ok()?;
        let prefix = name.trim_end_matches(|c: char| c.is_ascii_digit());
        (source.row() == at.row() && source.column() != at.column() && !prefix.ends_with('$'))
            .then_some(prefix)
    }
    let b = &rest[1..];
    Some((
        column(a, at)?,
        char::from(rest.as_bytes()[0]),
        column(b, at)?,
    ))
}

/// Suggest a calculation for a typed number between two matching formulas.
/// Require another matching row on at least one side and reject conflicting
/// formulas within the five-row window. Read at most five cells, never write.
/// A suggestion is not evidence that the number is a mistake. Check its
/// inputs and result again before acting on an explicit user choice.
/// On false or error, no previous proposal remains in `out`.
pub fn formula_gap<'a>(
    at: Address,
    input: impl Fn(Address) -> Cell<'a>,
    out: &mut String,
) -> Result<bool, Error> {
    out.clear();
    let Cell::Input(number) = input(at) else {
        return Ok(false);
    };
    if number.len() > MAX_INPUT || !matches!(typed_number(number), Some(Ok(_))) {
        return Ok(false);
    }
    let row = at.row();
    let mut pattern = None;
    let mut count = 0;
    for offset in [-1, 1, -2, 2] {
        let neighbor = row
            .checked_add_signed(offset)
            .and_then(|r| Address::new(at.column(), r));
        let text = neighbor.map(&input);
        let (Some(cell), Some(Cell::Input(text))) = (neighbor, text) else {
            if offset.abs() == 1 {
                return Ok(false);
            }
            continue;
        };
        if text.len() > MAX_INPUT {
            return Ok(false);
        }
        if offset.abs() == 2 && !text.trim_start().starts_with('=') {
            continue;
        }
        let Some(pair) = row_pattern(text, cell) else {
            return Ok(false);
        };
        if *pattern.get_or_insert(pair) != pair {
            return Ok(false);
        }
        count += 1;
    }
    if let Some((a, op, b)) = pattern.filter(|_| count >= 3) {
        // At most =$A256+$B256, using only the verified ASCII references.
        out.try_reserve(12)?;
        let _ = write!(out, "={a}{row}{op}{b}{row}");
        return Ok(true);
    }
    Ok(false)
}

/// A formula cell in calculation, and the cells to calculate before it resumes.
struct Frame {
    address: Address,
    wanted: Range,
}

/// Calculates each formula cell at most once. Reads cells through `input`, which
/// must keep giving the same answer; after an edit, make a new `Calculation`.
pub struct Calculation<'a, F: Fn(Address) -> Cell<'a>> {
    input: F,
    /// Per cell its place in `results` plus one; 0 is no result.
    places: Vec<u16>,
    /// In order of first visit. `Cycle` until the cell is known to be on none.
    results: Vec<Operand<'a>>,
    frames: Vec<Frame>,
    /// Path-based search for strongly connected cells, in places of `results`:
    /// visited cells whose cycle may still grow, and the first cell of each group.
    open: Vec<u16>,
    groups: Vec<u16>,
    /// The present evaluation read an open cell, so its own cell is on a cycle.
    cyclic: bool,
    reads: usize,
}

impl<'a, F: Fn(Address) -> Cell<'a>> Calculation<'a, F> {
    pub fn new(input: F) -> Result<Self, Error> {
        let mut places = Vec::new();
        places.try_reserve_exact(MAX_COLUMNS * MAX_ROWS)?;
        places.resize(MAX_COLUMNS * MAX_ROWS, 0);
        Ok(Self {
            input,
            places,
            results: Vec::new(),
            frames: Vec::new(),
            open: Vec::new(),
            groups: Vec::new(),
            cyclic: false,
            reads: 0,
        })
    }

    pub fn value(&mut self, at: Address) -> Result<Value<'a>, Error> {
        if let Some(known) = self.known(at) {
            return known;
        }
        let (finished, reads) = (self.results.len(), self.reads);
        if let Err(error) = self.visit(at).and_then(|()| self.run()) {
            // Unfinished cells hold `Cycle`, which must not outlive this call.
            for place in &mut self.places {
                if usize::from(*place) > finished {
                    *place = 0;
                }
            }
            self.results.truncate(finished);
            self.reads = reads;
            self.frames.clear();
            self.open.clear();
            self.groups.clear();
            return Err(error);
        }
        self.results[self.place(at)]
    }

    fn place(&self, at: Address) -> usize {
        usize::from(self.places[usize::from(at.0)]) - 1
    }

    /// `None` is a formula cell without a result.
    fn known(&self, at: Address) -> Option<Operand<'a>> {
        if self.places[usize::from(at.0)] != 0 {
            return Some(self.results[self.place(at)]);
        }
        let input = match (self.input)(at) {
            Cell::Text("") | Cell::Input("") => return Some(Ok(Value::Empty)),
            Cell::Text(text) => return Some(Ok(Value::Text(text))),
            Cell::Input(input) => input,
        };
        if let Some(text) = input.strip_prefix('\'') {
            return Some(Ok(Value::Text(text)));
        }
        let trimmed = input.trim();
        if trimmed.starts_with('=') {
            return None;
        }
        let Some(number) = typed_number(input) else {
            return Some(Ok(Value::Text(input)));
        };
        let start = input.len() - input.trim_start().len();
        Some(match number {
            Ok(number) => Ok(Value::Number(number)),
            Err(error) => Err(failure(
                at,
                CellError::Arithmetic(error.kind),
                start + error.position,
            )),
        })
    }

    fn visit(&mut self, address: Address) -> Result<(), Error> {
        self.frames.try_reserve(1)?;
        self.results.try_reserve(1)?;
        self.open.try_reserve(1)?;
        self.groups.try_reserve(1)?;
        let place = self.results.len() as u16;
        self.places[usize::from(address.0)] = place + 1;
        self.results.push(Err(Error::Cell {
            address,
            kind: CellError::Cycle,
            position: None,
        }));
        self.open.push(place);
        self.groups.push(place);
        let mut wanted = Range::new(address, address);
        wanted.next();
        self.frames.push(Frame { address, wanted });
        Ok(())
    }

    fn run(&mut self) -> Result<(), Error> {
        while let Some(frame) = self.frames.last_mut() {
            let address = frame.address;
            let wanted = if self.reads < MAX_READS {
                frame.wanted.next()
            } else {
                None
            };
            if let Some(at) = wanted {
                self.reads += 1;
                if self.known(at).is_none() {
                    self.visit(at)?;
                }
                continue;
            }
            self.cyclic = false;
            let result = match self.evaluate(address) {
                Err(Stop::Wanted(wanted)) => {
                    self.frames.pop();
                    self.frames.push(Frame { address, wanted });
                    continue;
                }
                Err(Stop::Error(error)) => Err(error),
                Ok(Ok(Value::Empty)) => Ok(Value::Number(ZERO)),
                Ok(result) => result,
            };
            let place = self.place(address);
            if !self.cyclic {
                self.results[place] = result;
            }
            if self.groups.last() == Some(&(place as u16)) {
                self.groups.pop();
                let first = self.open.partition_point(|at| usize::from(*at) < place);
                self.open.truncate(first);
            }
            self.frames.pop();
        }
        Ok(())
    }

    /// Reads a cell for the formula in `reader`.
    fn read(&mut self, reader: Address, at: Address) -> Result<Operand<'a>, Stop> {
        // From here on every read stops, so no formula can catch this error of another.
        if self.reads == MAX_READS {
            return Err(Stop::Error(Error::Cell {
                address: reader,
                kind: CellError::TooMuchWork,
                position: None,
            }));
        }
        self.reads += 1;
        let Some(value) = self.known(at) else {
            return Err(Stop::Wanted(Range::new(at, at)));
        };
        if value.is_err() && self.places[usize::from(at.0)] != 0 {
            let place = self.place(at) as u16;
            if self.open.binary_search(&place).is_ok() {
                self.cyclic = true;
                while self.groups.last() > Some(&place) {
                    self.groups.pop();
                }
            }
        }
        Ok(value)
    }

    fn evaluate(&mut self, address: Address) -> Result<Operand<'a>, Stop> {
        let (Cell::Text(text) | Cell::Input(text)) = (self.input)(address);
        let mut formula = Formula {
            cells: self,
            address,
            text,
            at: text.find('=').map_or(0, |at| at + 1),
            depth: 0,
            functions: 0,
            semicolon: text.split('"').step_by(2).any(|part| part.contains(';')),
            skip: true,
        };
        let start = formula.at;
        if formula.byte().is_none() {
            return Err(formula.stop(CellError::Arithmetic(Kind::Empty), formula.at));
        }
        // The spelling first: a formula with a mistake reads no cell.
        let _ = formula.sum()?;
        if formula.byte().is_some() {
            return Err(formula.syntax());
        }
        (formula.at, formula.skip) = (start, false);
        formula.sum()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Function {
    Sum,
    Min,
    Max,
    Average,
    If,
    IfError,
}

const FUNCTIONS: [(&str, Function); 10] = [
    ("SUM", Function::Sum),
    ("SOM", Function::Sum),
    ("MIN", Function::Min),
    ("MAX", Function::Max),
    ("AVERAGE", Function::Average),
    ("GEMIDDELDE", Function::Average),
    ("IF", Function::If),
    ("ALS", Function::If),
    ("IFERROR", Function::IfError),
    ("ALS.FOUT", Function::IfError),
];

/// One evaluation of one formula by recursive descent. Reading goes on after an
/// error, so that a cycle does not hide behind a value.
struct Formula<'c, 'a, F: Fn(Address) -> Cell<'a>> {
    cells: &'c mut Calculation<'a, F>,
    address: Address,
    text: &'a str,
    at: usize,
    depth: usize,
    functions: usize,
    /// The formula holds a `;` outside text, so a comma is only a decimal sign.
    semicolon: bool,
    /// Checks the spelling only: reads no cell and calculates nothing.
    skip: bool,
}

impl<'a, F: Fn(Address) -> Cell<'a>> Formula<'_, 'a, F> {
    fn error(&self, kind: CellError, at: usize) -> Error {
        failure(self.address, kind, at)
    }
    fn stop(&self, kind: CellError, at: usize) -> Stop {
        Stop::Error(self.error(kind, at))
    }
    fn syntax(&self) -> Stop {
        self.stop(CellError::Arithmetic(Kind::Syntax), self.at)
    }

    /// The next byte after spaces.
    fn byte(&mut self) -> Option<u8> {
        self.at = self.text.len() - self.text[self.at..].trim_start().len();
        self.text.as_bytes().get(self.at).copied()
    }
    fn take(&mut self, byte: u8) -> bool {
        let found = self.byte() == Some(byte);
        self.at += usize::from(found);
        found
    }
    fn expect(&mut self, byte: u8) -> Result<(), Stop> {
        if self.take(byte) {
            Ok(())
        } else {
            Err(self.syntax())
        }
    }
    fn separator(&self) -> u8 {
        if self.semicolon {
            b';'
        } else {
            b','
        }
    }
    fn enter(&mut self) -> Result<(), Stop> {
        if self.depth == decimal::MAX_DEPTH {
            return Err(self.stop(CellError::Arithmetic(Kind::Nesting), self.at));
        }
        self.depth += 1;
        Ok(())
    }

    fn sum(&mut self) -> Result<Operand<'a>, Stop> {
        let mut left = self.product()?;
        while let Some(operator @ (b'+' | b'-')) = self.byte() {
            let at = self.at;
            self.at += 1;
            let right = self.product()?;
            left = self.combine(left, operator, at, right);
        }
        Ok(left)
    }

    fn product(&mut self) -> Result<Operand<'a>, Stop> {
        let mut left = self.unary()?;
        while let Some(operator @ (b'*' | b'/')) = self.byte() {
            let at = self.at;
            self.at += 1;
            let right = self.unary()?;
            left = self.combine(left, operator, at, right);
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Operand<'a>, Stop> {
        match self.byte() {
            Some(sign @ (b'+' | b'-')) => {
                self.enter()?;
                let at = self.at;
                self.at += 1;
                let right = self.unary()?;
                self.depth -= 1;
                Ok(self.combine(Ok(Value::Empty), sign, at, right))
            }
            Some(b'(') => {
                self.enter()?;
                self.at += 1;
                let result = self.sum()?;
                self.expect(b')')?;
                self.depth -= 1;
                Ok(result)
            }
            Some(b'"') => {
                let rest = &self.text[self.at + 1..];
                let Some(length) = rest.find('"') else {
                    return Err(self.syntax());
                };
                self.at += length + 2;
                Ok(Ok(Value::Text(&rest[..length])))
            }
            Some(b'0'..=b'9' | b'.' | b',') => self.literal(),
            Some(b'#') if self.text[self.at..].starts_with(GONE) => {
                Err(self.stop(CellError::Gone, self.at))
            }
            _ if self.at_name() => self.name(),
            _ => Err(self.syntax()),
        }
    }

    fn number(&self, value: Value<'a>, at: usize) -> Result<Evaluation, Error> {
        match value {
            Value::Empty => Ok(ZERO),
            Value::Number(number) => Ok(number),
            Value::Text(_) => Err(self.error(CellError::Text, at)),
        }
    }

    fn bounded(&self, raw: i128, rounded: bool, at: usize) -> Operand<'a> {
        match decimal::Value::from_raw(raw) {
            Some(value) => Ok(Value::Number(Evaluation { value, rounded })),
            None => Err(self.error(CellError::Arithmetic(Kind::Range), at)),
        }
    }

    fn combine(
        &self,
        left: Operand<'a>,
        operator: u8,
        at: usize,
        right: Operand<'a>,
    ) -> Operand<'a> {
        if self.skip {
            return Ok(Value::Empty);
        }
        let left = self.number(left?, at)?;
        let right = self.number(right?, at)?;
        let rounded = left.rounded || right.rounded;
        let (a, b) = (left.value, right.value);
        match operator {
            b'+' => self.bounded(a.raw() + b.raw(), rounded, at),
            b'-' => self.bounded(a.raw() - b.raw(), rounded, at),
            _ => {
                // A formatted value has at most 21 bytes; the core skips the spaces.
                let mut text = [b' '; 48];
                for (start, part) in [
                    (0, a.format().as_str().as_bytes()),
                    (23, &[operator]),
                    (25, b.format().as_str().as_bytes()),
                ] {
                    text[start..start + part.len()].copy_from_slice(part);
                }
                let text = core::str::from_utf8(&text).expect("decimal formatter emits ASCII");
                match decimal::evaluate(text) {
                    Ok(mut result) => {
                        result.rounded |= rounded;
                        Ok(Value::Number(result))
                    }
                    Err(error) => Err(self.error(CellError::Arithmetic(error.kind), at)),
                }
            }
        }
    }

    fn digits(&mut self) {
        while let Some(b'0'..=b'9') = self.text.as_bytes().get(self.at) {
            self.at += 1;
        }
    }

    fn literal(&mut self) -> Result<Operand<'a>, Stop> {
        let bytes = self.text.as_bytes();
        let start = self.at;
        self.digits();
        match bytes.get(self.at) {
            Some(b',') if self.functions > 0 && !self.semicolon => {
                if self.at > start && bytes.get(self.at + 1).is_some_and(u8::is_ascii_digit) {
                    return Err(self.stop(CellError::AmbiguousComma, self.at));
                }
            }
            Some(b'.' | b',') => {
                self.at += 1;
                self.digits();
            }
            _ => {}
        }
        let literal = &self.text[start..self.at];
        if !literal.bytes().any(|b| b.is_ascii_digit()) {
            return Err(self.stop(CellError::Arithmetic(Kind::Syntax), start));
        }
        if self.skip {
            return Ok(Ok(Value::Empty));
        }
        Ok(match decimal::evaluate(literal) {
            Ok(number) => Ok(Value::Number(number)),
            Err(error) => Err(self.error(CellError::Arithmetic(error.kind), start)),
        })
    }

    fn at_name(&self) -> bool {
        at_name(&self.text[self.at..])
    }

    fn word(&mut self) -> &'a str {
        let word = word(&self.text[self.at..]);
        self.at += word.len();
        word
    }

    fn name(&mut self) -> Result<Operand<'a>, Stop> {
        let start = self.at;
        let name = self.word();
        if self.byte() == Some(b'(') {
            return self.function(start, name);
        }
        let at = self.reference(start, name)?;
        if self.skip {
            return Ok(Ok(Value::Empty));
        }
        self.cells.read(self.address, at)
    }

    fn reference(&self, start: usize, name: &str) -> Result<Address, Stop> {
        reference(name).map_err(|kind| self.stop(kind, start))
    }

    /// An argument that is exactly one reference or range; otherwise takes nothing.
    fn range(&mut self) -> Result<Option<Range>, Stop> {
        self.byte();
        let start = self.at;
        if self.at_name() {
            let name = self.word();
            if self.byte() != Some(b'(') {
                let first = self.reference(start, name)?;
                if self.take(b':') {
                    self.byte();
                    if !self.at_name() {
                        return Err(self.syntax());
                    }
                    let start = self.at;
                    let name = self.word();
                    return Ok(Some(Range::new(first, self.reference(start, name)?)));
                }
                if let Some(b')' | b';' | b',') = self.byte() {
                    return Ok(Some(Range::new(first, first)));
                }
            }
        }
        self.at = start;
        Ok(None)
    }

    fn function(&mut self, start: usize, name: &str) -> Result<Operand<'a>, Stop> {
        let Some((_, function)) = FUNCTIONS
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(name))
        else {
            return Err(self.stop(CellError::UnknownName, start));
        };
        self.enter()?;
        self.functions += 1;
        self.expect(b'(')?;
        let result = match function {
            Function::If => self.choose()?,
            Function::IfError => {
                let value = self.sum()?;
                self.expect(self.separator())?;
                let replacement = self.branch(value.is_err())?;
                value.or(replacement)
            }
            _ => self.aggregate(*function, start)?,
        };
        self.expect(b')')?;
        self.functions -= 1;
        self.depth -= 1;
        Ok(result)
    }

    fn branch(&mut self, chosen: bool) -> Result<Operand<'a>, Stop> {
        let skip = self.skip;
        self.skip |= !chosen;
        let result = self.sum()?;
        self.skip = skip;
        Ok(result)
    }

    fn choose(&mut self) -> Result<Operand<'a>, Stop> {
        self.byte();
        let start = self.at;
        let left = self.sum()?;
        self.byte();
        let at = self.at;
        let operator = ["<>", "<=", ">=", "=", "<", ">"]
            .into_iter()
            .find(|operator| self.text[at..].starts_with(operator));
        let condition = if let Some(operator) = operator {
            self.at += operator.len();
            let right = self.sum()?;
            left.and_then(|left| self.compare(left, operator, at, right?))
        } else {
            left.and_then(|value| self.number(value, start))
                .map(|number| number.value.raw() != 0)
        };
        self.expect(self.separator())?;
        let first = self.branch(condition == Ok(true))?;
        self.expect(self.separator())?;
        let second = self.branch(condition == Ok(false))?;
        Ok(condition.and_then(|chosen| if chosen { first } else { second }))
    }

    fn compare(
        &self,
        left: Value<'a>,
        operator: &str,
        at: usize,
        right: Value<'a>,
    ) -> Result<bool, Error> {
        let equal = match (left, right) {
            (Value::Text(left), Value::Text(right)) => left == right,
            (Value::Text(text), Value::Empty) | (Value::Empty, Value::Text(text)) => {
                text.is_empty()
            }
            (Value::Text(_), _) | (_, Value::Text(_)) => false,
            _ => {
                let left = self.number(left, at)?.value.raw();
                let right = self.number(right, at)?.value.raw();
                return Ok(match operator {
                    "=" => left == right,
                    "<>" => left != right,
                    "<" => left < right,
                    "<=" => left <= right,
                    ">" => left > right,
                    _ => left >= right,
                });
            }
        };
        match operator {
            "=" => Ok(equal),
            "<>" => Ok(!equal),
            _ => Err(self.error(CellError::Text, at)),
        }
    }

    fn aggregate(&mut self, function: Function, start: usize) -> Result<Operand<'a>, Stop> {
        let (mut total, mut least, mut most, mut count) = (0, i128::MAX, i128::MIN, 0);
        let mut rounded = false;
        let mut failed = None;
        let mut add = |operand: Operand<'a>| match operand {
            Ok(Value::Number(number)) => {
                let raw = number.value.raw();
                total += raw;
                least = least.min(raw);
                most = most.max(raw);
                count += 1;
                rounded |= number.rounded;
            }
            Ok(_) => {}
            Err(error) => {
                failed.get_or_insert(error);
            }
        };
        loop {
            if let Some(mut range) = self.range()? {
                while !self.skip {
                    let rest = range;
                    let Some(at) = range.next() else {
                        break;
                    };
                    match self.cells.read(self.address, at) {
                        Ok(operand) => add(operand),
                        Err(Stop::Wanted(_)) => return Err(Stop::Wanted(rest)),
                        Err(stop) => return Err(stop),
                    }
                }
            } else {
                let at = self.at;
                let operand = self.sum()?;
                add(operand.and_then(|value| Ok(Value::Number(self.number(value, at)?))));
            }
            if !self.take(self.separator()) {
                break;
            }
        }
        Ok(if self.skip {
            Ok(Value::Empty)
        } else if let Some(error) = failed {
            Err(error)
        } else if count == 0 && function != Function::Sum {
            Err(self.error(CellError::NoNumbers, start))
        } else {
            match function {
                Function::Min => self.bounded(least, rounded, start),
                Function::Max => self.bounded(most, rounded, start),
                Function::Average => {
                    let total = self.bounded(total, rounded, start);
                    let count = self.bounded(count * decimal::SCALE, false, start);
                    self.combine(total, b'/', start, count)
                }
                _ => self.bounded(total, rounded, start),
            }
        })
    }
}

/// Simple cell storage for the host CLI and the tests.
pub struct Sheet {
    cells: [Option<(Address, String)>; MAX_CELLS],
}

impl Default for Sheet {
    fn default() -> Self {
        Self {
            cells: [const { None }; MAX_CELLS],
        }
    }
}

impl Sheet {
    fn index(&self, address: Address) -> Option<usize> {
        self.cells
            .iter()
            .position(|cell| cell.as_ref().is_some_and(|cell| cell.0 == address))
    }

    pub fn input(&self, address: Address) -> Option<&str> {
        self.index(address)
            .and_then(|index| self.cells[index].as_ref().map(|cell| cell.1.as_str()))
    }

    /// A failed admission/allocation leaves the previous cell intact.
    /// Empty input clears. Malformed bounded source is retained for correction.
    pub fn set(&mut self, address: Address, input: &str) -> Result<(), Error> {
        if input.len() > MAX_INPUT || input.chars().any(char::is_control) {
            return Err(Error::InputLimit);
        }
        let existing = self.index(address);
        if input.is_empty() {
            if let Some(index) = existing {
                self.cells[index] = None;
            }
            return Ok(());
        }
        let index = existing
            .or_else(|| self.cells.iter().position(Option::is_none))
            .ok_or(Error::CellLimit)?;
        let mut source = String::new();
        source.try_reserve_exact(input.len())?;
        source.push_str(input);
        self.cells[index] = Some((address, source));
        Ok(())
    }

    /// Calculates against the current sheet, so no result can become stale.
    pub fn value(&self, address: Address) -> Result<Value<'_>, Error> {
        Calculation::new(|at| Cell::Input(self.input(at).unwrap_or("")))?.value(address)
    }
}
