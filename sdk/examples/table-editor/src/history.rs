//! What undo and redo need of the changes of one table, in a fixed budget. The
//! memory is asked for at the first change, so a table that is only read has none.
use crate::editor::Kind;
use alloc::vec::Vec;
use nieuw_os_spreadsheet::Shift;

const BUDGET: usize = 32 * 1024;
const STEPS: usize = 128;
const BYTES: usize = BUDGET - STEPS * size_of::<Step>();
/// Row, column, marks and length, before the text of a cell.
const HEAD: usize = 6;

#[derive(Clone, Copy)]
pub(crate) struct Step {
    /// None: the text of one cell, kept as the old and then the new one. Otherwise
    /// the old text of every cell that was deleted or rewritten; the same insert or
    /// delete rewrites them again.
    pub shift: Option<Shift>,
    /// The cursor before the change.
    pub cursor: (usize, usize),
    /// The line ending of a deleted row.
    pub crlf: bool,
    /// The kind of a deleted column.
    pub kind: Kind,
    /// The table had no column before this row.
    pub first: bool,
    length: usize,
}

impl Step {
    pub fn new(shift: Option<Shift>, cursor: (usize, usize)) -> Self {
        Self {
            shift,
            cursor,
            crlf: false,
            kind: Kind::Text,
            first: false,
            length: 0,
        }
    }
}

pub(crate) struct Text<'a> {
    /// A deleted cell has the place before the change, any other that after it.
    pub row: usize,
    pub column: usize,
    pub deleted: bool,
    /// Only of a deleted cell; any other one keeps its quotes.
    pub quoted: bool,
    pub text: &'a str,
}

/// The cells of a step.
pub(crate) fn texts(mut bytes: &[u8]) -> impl Iterator<Item = Text<'_>> {
    core::iter::from_fn(move || {
        let ([r, s, column, marks, l, m], rest) = bytes.split_first_chunk::<HEAD>()?;
        let (text, rest) = rest.split_at_checked(u16::from_le_bytes([*l, *m]).into())?;
        bytes = rest;
        Some(Text {
            row: u16::from_le_bytes([*r, *s]).into(),
            column: usize::from(*column),
            deleted: marks & 1 != 0,
            quoted: marks & 2 != 0,
            text: core::str::from_utf8(text).ok()?,
        })
    })
}

#[derive(Default)]
pub(crate) struct History {
    steps: Vec<Step>,
    /// The cells of all steps, then those of the step that is being made.
    bytes: Vec<u8>,
    /// So many steps can be undone; the others can be done again.
    done: usize,
    /// The step that is being made does not fit.
    full: bool,
    /// A step is done again: it is here already.
    pub replaying: bool,
    /// An earlier change can no longer be undone.
    pub lost: bool,
    /// Changes so far, without undo and redo.
    pub recorded: u64,
}

impl History {
    fn start(&self, step: usize) -> usize {
        self.steps[..step].iter().map(|step| step.length).sum()
    }

    /// Reserve without dropping redo, before accepting a proposed formula.
    pub fn prepare(&mut self) -> Result<(), alloc::collections::TryReserveError> {
        self.bytes.try_reserve_exact(BYTES - self.bytes.len())?;
        self.steps.try_reserve_exact(STEPS - self.steps.len())
    }

    /// A change makes what was undone impossible to do again.
    pub fn forget_undone(&mut self) {
        self.bytes.truncate(self.start(self.done));
        self.steps.truncate(self.done);
    }

    /// Begin a step, only for a change that can no longer be refused.
    pub fn open(&mut self) {
        if self.replaying {
            return;
        }
        self.bytes.truncate(self.start(self.done));
        self.steps.truncate(self.done);
        self.full = self.prepare().is_err();
    }

    pub fn add(&mut self, cell: Text<'_>) {
        if self.replaying || self.full {
            return;
        }
        let size = HEAD + cell.text.len();
        while self.bytes.len() + size > BYTES {
            if self.steps.is_empty() {
                self.full = true;
                return;
            }
            self.forget_oldest();
        }
        // A table has at most 4096 rows and 256 columns, and BYTES is below 64 KiB.
        let [r, s] = (cell.row as u16).to_le_bytes();
        let [l, m] = (cell.text.len() as u16).to_le_bytes();
        let marks = u8::from(cell.deleted) | u8::from(cell.quoted) << 1;
        self.bytes
            .extend_from_slice(&[r, s, cell.column as u8, marks, l, m]);
        self.bytes.extend_from_slice(cell.text.as_bytes());
    }

    /// End the step. False if it did not fit; then nothing can be undone.
    pub fn close(&mut self, step: Step) -> bool {
        if self.replaying {
            return true;
        }
        if self.full {
            self.steps.clear();
            self.bytes.clear();
        } else {
            if self.steps.len() == STEPS {
                self.forget_oldest();
            }
            let length = self.bytes.len() - self.start(self.steps.len());
            self.steps.push(Step { length, ..step });
        }
        self.done = self.steps.len();
        self.recorded += 1;
        self.lost |= self.full;
        !self.full
    }

    fn forget_oldest(&mut self) {
        self.lost = true;
        let length = self.steps.remove(0).length;
        self.bytes.drain(..length);
    }

    /// The step to undo or to do again, and its cells.
    pub fn next(&self, redo: bool) -> Option<(Step, &[u8])> {
        let at = if redo {
            self.done
        } else {
            self.done.checked_sub(1)?
        };
        let step = *self.steps.get(at)?;
        let start = self.start(at);
        Some((step, &self.bytes[start..start + step.length]))
    }

    /// The step of `next` was undone or done again.
    pub fn passed(&mut self, redo: bool) {
        self.done = if redo { self.done + 1 } else { self.done - 1 };
    }
}
