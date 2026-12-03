//! FR-R02 cycle index latch for the TEST feature `diag-cycle-memory` (#749
//! issuecomment-7378882901). The index advances only at a designated step-(1)
//! launch while `Armed`; a relaunch inside the cycle (a crash-recovery restart)
//! is silent, and only the designated step-(4) exit re-arms it. The kernel
//! holds its lock around every call; this type has no other writer.

/// Two-state latch plus the cycle index of the boot (0 before the first cycle).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Latch {
    index: u64,
    begun: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The index cannot advance; the run fails, the latch is unchanged.
    Overflow,
    /// A step-(4) exit while `Armed`; the latch is unchanged.
    OrderFault,
}

impl Latch {
    pub const fn new() -> Self {
        Self {
            index: 0,
            begun: false,
        }
    }

    /// A designated step-(1) launch: `Some(n)` starts cycle `n` and must be
    /// printed; `None` is a relaunch inside the current cycle.
    pub fn begin(&mut self) -> Result<Option<u64>, Error> {
        if self.begun {
            return Ok(None);
        }
        self.index = self.index.checked_add(1).ok_or(Error::Overflow)?;
        self.begun = true;
        Ok(Some(self.index))
    }

    /// The designated step-(4) exit: the index of the cycle it ends; re-arms.
    pub fn end(&mut self) -> Result<u64, Error> {
        if !self.begun {
            return Err(Error::OrderFault);
        }
        self.begun = false;
        Ok(self.index)
    }

    /// Read-only view for other per-cycle reports.
    pub const fn index(&self) -> u64 {
        self.index
    }
}

impl Default for Latch {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycles_advance_once_and_rearm_only_at_the_step_4_exit() {
        let mut latch = Latch::new();
        assert_eq!(latch.end(), Err(Error::OrderFault));
        assert_eq!(latch.begin(), Ok(Some(1)));
        // A restart of the step-(1) process inside cycle 1 prints nothing.
        assert_eq!(latch.begin(), Ok(None));
        assert_eq!(latch.index(), 1);
        assert_eq!(latch.end(), Ok(1));
        assert_eq!(latch.end(), Err(Error::OrderFault));
        assert_eq!(latch.begin(), Ok(Some(2)));
        assert_eq!(latch.end(), Ok(2));
    }

    #[test]
    fn overflow_fails_without_changing_the_latch() {
        let mut latch = Latch {
            index: u64::MAX,
            begun: false,
        };
        assert_eq!(latch.begin(), Err(Error::Overflow));
        assert_eq!(
            latch,
            Latch {
                index: u64::MAX,
                begun: false
            }
        );
        assert_eq!(latch.end(), Err(Error::OrderFault));
    }
}
