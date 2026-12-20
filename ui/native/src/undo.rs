//! Bounded, app-local history for the one open draft. Each journal keeps
//! only the bytes removed in its direction plus offsets. Neither grants
//! storage authority or persists. Removed plaintext is zeroized on reset,
//! eviction, pop and drop.
use core::ops::Range;
use zeroize::Zeroize;

/// Removed-byte capacity. Shortcut: an edit that removes more than this
/// resets the journal instead of keeping partial history; a caller-provided
/// journal buffer in the native app would lift the limit.
pub const BYTES: usize = 1024;
pub const EDITS: usize = 32;

/// Separate budgets keep redo from evicting any earlier undo steps.
#[derive(Default)]
pub(crate) struct History {
    pub undo: Journal,
    pub redo: Journal,
}

impl History {
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
}

#[derive(Clone, Copy, Default)]
struct Edit {
    start: usize,
    inserted: usize,
    removed: usize,
    /// A typing run that the next contiguous typed character may extend.
    open: bool,
}

pub struct Journal {
    edits: [Edit; EDITS],
    count: usize,
    bytes: [u8; BYTES],
    used: usize,
}

impl Journal {
    pub const fn new() -> Self {
        Self {
            edits: [Edit {
                start: 0,
                inserted: 0,
                removed: 0,
                open: false,
            }; EDITS],
            count: 0,
            bytes: [0; BYTES],
            used: 0,
        }
    }
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
    pub fn clear(&mut self) {
        self.bytes[..self.used].zeroize();
        self.used = 0;
        self.count = 0;
    }
    /// Whether `removed` bytes fit at all; larger edits reset the journal.
    pub fn fits(removed: usize) -> bool {
        removed <= BYTES
    }
    /// Record an edit that replaced `removed` at `start` with `inserted`
    /// bytes. `typed` marks one typed character: it extends a contiguous
    /// open run, and `closes` (whitespace) ends that run after it.
    pub fn record(
        &mut self,
        start: usize,
        removed: &[u8],
        inserted: usize,
        typed: bool,
        closes: bool,
    ) {
        if !Self::fits(removed.len()) {
            self.clear();
            return;
        }
        if removed.is_empty() && inserted == 0 {
            return;
        }
        if typed && removed.is_empty() && self.count > 0 {
            let last = &mut self.edits[self.count - 1];
            if last.open && last.start + last.inserted == start {
                last.inserted += inserted;
                last.open = !closes;
                return;
            }
        }
        while self.count == EDITS || self.used + removed.len() > BYTES {
            self.evict_oldest();
        }
        self.bytes[self.used..self.used + removed.len()].copy_from_slice(removed);
        self.used += removed.len();
        self.edits[self.count] = Edit {
            start,
            inserted,
            removed: removed.len(),
            open: typed && removed.is_empty() && !closes,
        };
        self.count += 1;
    }
    /// The newest edit as (inserted range in the current text, removed bytes).
    pub fn last(&self) -> Option<(Range<usize>, &[u8])> {
        let edit = self.edits[..self.count].last()?;
        Some((
            edit.start..edit.start + edit.inserted,
            &self.bytes[self.used - edit.removed..self.used],
        ))
    }
    pub fn pop(&mut self) {
        if self.count == 0 {
            return;
        }
        self.count -= 1;
        let removed = self.edits[self.count].removed;
        self.bytes[self.used - removed..self.used].zeroize();
        self.used -= removed;
    }
    fn evict_oldest(&mut self) {
        let removed = self.edits[0].removed;
        self.bytes.copy_within(removed..self.used, 0);
        self.bytes[self.used - removed..self.used].zeroize();
        self.used -= removed;
        self.edits.copy_within(1..self.count, 0);
        self.count -= 1;
    }
}

impl Default for Journal {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Journal {
    fn drop(&mut self) {
        self.bytes.zeroize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eviction_keeps_newest_bytes_and_zeroizes_the_freed_tail() {
        let mut journal = Journal::new();
        journal.record(0, &[b'a'; 600], 0, false, false);
        journal.record(0, &[b'b'; 600], 0, false, false);
        assert_eq!(journal.count, 1);
        assert_eq!(journal.last().unwrap().1, &[b'b'; 600][..]);
        assert!(journal.bytes[600..].iter().all(|b| *b == 0));
        journal.pop();
        assert!(journal.is_empty());
        assert!(journal.bytes.iter().all(|b| *b == 0));
    }

    #[test]
    fn edit_count_is_bounded_and_oversize_removal_resets() {
        let mut journal = Journal::new();
        for i in 0..EDITS + 5 {
            journal.record(i, b"x", 1, false, false);
        }
        assert_eq!(journal.count, EDITS);
        assert_eq!(journal.last().unwrap().0, EDITS + 4..EDITS + 5);
        journal.record(0, &[0; BYTES + 1], 0, false, false);
        assert!(journal.is_empty());
        assert!(journal.bytes.iter().all(|b| *b == 0));
    }

    #[test]
    fn typing_run_coalesces_only_when_contiguous_and_open() {
        let mut journal = Journal::new();
        journal.record(0, b"", 1, true, false);
        journal.record(1, b"", 1, true, true);
        journal.record(2, b"", 1, true, false);
        journal.record(9, b"", 1, true, false);
        assert_eq!(journal.count, 3);
        assert_eq!(journal.edits[0].inserted, 2);
    }
}
