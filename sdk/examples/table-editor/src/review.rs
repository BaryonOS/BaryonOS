//! What a newer version of the open file would change, before anything changes.
use crate::editor::Editor;
use alloc::vec::Vec;
use core::cell::Cell;
use nieuw_os_graphics::scale::Scale;

/// A cell that is not the same in the newer version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    // A table can have thousands of these; its limits fit in these numbers.
    row: u16,
    column: u8,
    /// Whether the newer value replaces the own one.
    pub take: bool,
}

impl Change {
    /// Row and column.
    pub fn cell(&self) -> (usize, usize) {
        (self.row.into(), self.column.into())
    }
}

/// What a press found out: the stored file is not the one on the screen any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Again {
    NothingReplaced,
    NothingSaved,
}

pub struct Review {
    /// The stored file as it was read for this list.
    pub(crate) bytes: Vec<u8>,
    pub(crate) stored: Editor,
    /// None when the tables have another shape, so that no cell has a counterpart.
    changes: Option<Vec<Change>>,
    /// The change with the keyboard focus.
    at: usize,
    /// The first change in view. It stays while the focus is in view, so that no line
    /// moves under the pointer.
    pub(crate) top: Cell<usize>,
    /// The size of the window and of the text that `top` was found for.
    pub(crate) seen: Cell<Option<((u32, u32), Scale)>>,
    pub again: Option<Again>,
}

impl Review {
    /// None without memory for it.
    pub(crate) fn new(bytes: &[u8], stored: Editor, own: &Editor) -> Option<Self> {
        let mut kept = Vec::new();
        kept.try_reserve_exact(bytes.len()).ok()?;
        kept.extend_from_slice(bytes);
        let (new, old) = (stored.table(), own.table());
        let changes = if (new.rows(), new.columns()) == (old.rows(), old.columns()) {
            let cells = (0..new.rows())
                .flat_map(|row| (0..new.columns()).map(move |column| (row, column)))
                .filter(|&(row, column)| new.cell(row, column) != old.cell(row, column));
            let mut changes = Vec::new();
            changes.try_reserve_exact(cells.clone().count()).ok()?;
            changes.extend(cells.map(|(row, column)| Change {
                row: row as u16,
                column: column as u8,
                take: true,
            }));
            Some(changes)
        } else {
            None
        };
        Some(Self {
            bytes: kept,
            stored,
            changes,
            at: 0,
            top: Cell::new(0),
            seen: Cell::new(None),
            again: None,
        })
    }

    pub fn stored(&self) -> &Editor {
        &self.stored
    }

    pub fn changes(&self) -> Option<&[Change]> {
        self.changes.as_deref()
    }

    pub fn at(&self) -> usize {
        self.at
    }

    /// How many changes are chosen, and how many there are.
    pub fn count(&self) -> (usize, usize) {
        let changes = self.changes().unwrap_or(&[]);
        (changes.iter().filter(|c| c.take).count(), changes.len())
    }

    /// Whether the newer version can be used as it is chosen now.
    pub fn takes_any(&self) -> bool {
        self.changes.is_none() || self.count().0 != 0
    }

    pub(crate) fn is_same(&self) -> bool {
        self.changes.as_ref().is_some_and(Vec::is_empty)
    }

    pub(crate) fn toggle(&mut self, index: usize) {
        if let Some(change) = self.changes.as_mut().and_then(|c| c.get_mut(index)) {
            change.take = !change.take;
            self.at = index;
        }
    }

    /// Move the focus by so many changes, not past the ends.
    pub(crate) fn go(&mut self, by: isize) {
        let last = self.count().1.saturating_sub(1);
        self.at = self.at.saturating_add_signed(by).min(last);
    }

    /// The newer table with the own values that stay. An error leaves nothing usable.
    pub(crate) fn merged(mut self, own: &Editor) -> Result<Editor, crate::Error> {
        // First the shorter values, so that a table that fits never passes the limit.
        for longer in [false, true] {
            for c in self.changes.iter().flatten().filter(|c| !c.take) {
                let (row, column) = c.cell();
                let value = own.table().cell(row, column).unwrap_or("");
                let new = self.stored.table().cell(row, column).unwrap_or("");
                if (value.len() > new.len()) == longer {
                    self.stored.keep_value(row, column, value)?;
                }
            }
        }
        self.stored.table().export_size(0)?;
        Ok(self.stored)
    }
}
