//! Stands between the tables and the computer: counts, limits, and no writing.

use crate::{Limits, Machine, Space};
use alloc::collections::BTreeMap;
use aml_interpreter::{aml::Limit, AmlError, Handler, RegionSpace};
use core::cell::RefCell;

/// The most bytes of firmware memory that a table can have changed in its private copy.
const KEPT_BYTES: usize = 64 * 1024;
/// Ports that only show how far the firmware got. Nothing acts on them, so a write is forgotten
/// and the program goes on. They cannot be read.
const PROGRESS_CODES: core::ops::Range<u64> = 0x80..0x84;
/// Looking at the clock is a system call, so not at every step.
const STEPS_PER_LOOK: u32 = 1024;

struct Kept {
    /// What the firmware had there at the time. Once it has something else, that counts.
    before: u8,
    written: u8,
}

pub struct Guard<M>(RefCell<Inner<M>>);

struct Inner<M> {
    machine: M,
    steps: u32,
    until: u64,
    sleep_ms: u64,
    /// How often the lock of the firmware is held.
    locked: u32,
    /// Bytes that the tables wrote to memory of the firmware. It never sees them.
    copy: BTreeMap<u64, Kept>,
    refused: u32,
    kept: u32,
}

fn after(now: u64, limits: Limits) -> u64 {
    now.saturating_add(limits.time_ms * 1_000_000)
}

impl<M: Machine> Guard<M> {
    pub fn new(machine: M) -> Self {
        Guard(RefCell::new(Inner {
            machine,
            steps: 0,
            until: 0,
            sleep_ms: 0,
            locked: 0,
            copy: BTreeMap::new(),
            refused: 0,
            kept: 0,
        }))
    }

    pub fn begin(&self, limits: Limits) {
        let mut inner = self.0.borrow_mut();
        inner.steps = limits.steps;
        inner.sleep_ms = limits.sleep_ms;
        inner.until = after(inner.machine.now_ns(), limits);
    }

    /// The end of the time in `limits`, from now.
    pub fn deadline(&self, limits: Limits) -> u64 {
        after(self.0.borrow_mut().machine.now_ns(), limits)
    }

    /// Like `begin`, for one of several parts that must all be over at `last`.
    pub fn begin_part(&self, limits: Limits, last: u64) {
        self.begin(limits);
        let mut inner = self.0.borrow_mut();
        inner.until = inner.until.min(last);
    }

    /// A method that failed halfway must not keep the firmware waiting. If the lock cannot be given
    /// back now, the end of the next question tries again.
    pub fn end(&self) {
        let mut inner = self.0.borrow_mut();
        if inner.locked > 0 {
            inner.locked = u32::from(inner.machine.lock_firmware(false).is_err());
        }
    }

    pub fn counts(&self) -> (u32, u32) {
        let inner = self.0.borrow();
        (inner.refused, inner.kept)
    }
}

impl<M: Machine> Inner<M> {
    fn in_time(&mut self) -> Result<(), AmlError> {
        if self.machine.now_ns() > self.until {
            return Err(AmlError::TooMuch(Limit::Time));
        }
        Ok(())
    }

    fn refuse<T>(&mut self, space: RegionSpace) -> Result<T, AmlError> {
        self.refused = self.refused.saturating_add(1);
        Err(AmlError::Refused(space))
    }

    fn read(&mut self, space: RegionSpace, address: u64, width: u8) -> Result<u64, AmlError> {
        self.in_time()?;
        if address.checked_add(u64::from(width)).is_none() {
            return self.refuse(space);
        }
        if space == RegionSpace::SystemIO
            && address < PROGRESS_CODES.end
            && address + u64::from(width) > PROGRESS_CODES.start
        {
            return self.refuse(space);
        }
        let value = match space {
            RegionSpace::SystemMemory => self.machine.read(Space::Memory, address, width),
            RegionSpace::SystemIO => self.machine.read(Space::Port, address, width),
            // One register at a time, lowest first.
            RegionSpace::EmbeddedControl => (0..width).try_fold(0, |value, byte| {
                let part = self
                    .machine
                    .read(Space::Controller, address + u64::from(byte), 1)?;
                Ok(value | (part & 0xff) << (8 * byte))
            }),
            _ => return self.refuse(space),
        };
        match value {
            Ok(value) => Ok(value),
            Err(_) => self.refuse(space),
        }
    }
}

impl<M: Machine> Handler for Guard<M> {
    fn step(&self) -> Result<(), AmlError> {
        let mut inner = self.0.borrow_mut();
        inner.steps = inner
            .steps
            .checked_sub(1)
            .ok_or(AmlError::TooMuch(Limit::Steps))?;
        if inner.steps.is_multiple_of(STEPS_PER_LOOK) {
            inner.in_time()?;
        }
        Ok(())
    }

    fn read(&self, space: RegionSpace, address: u64, width: u8) -> Result<u64, AmlError> {
        let mut inner = self.0.borrow_mut();
        let mut bytes = inner.read(space, address, width)?.to_le_bytes();
        if space == RegionSpace::SystemMemory {
            for (place, byte) in (address..).zip(&mut bytes).take(usize::from(width)) {
                match inner.copy.get(&place) {
                    Some(kept) if kept.before == *byte => *byte = kept.written,
                    Some(_) => drop(inner.copy.remove(&place)),
                    None => {}
                }
            }
        }
        Ok(u64::from_le_bytes(bytes))
    }

    fn write(
        &self,
        space: RegionSpace,
        address: u64,
        width: u8,
        value: u64,
    ) -> Result<(), AmlError> {
        let mut inner = self.0.borrow_mut();
        if address.checked_add(u64::from(width)).is_none() {
            return inner.refuse(space);
        }
        if space == RegionSpace::SystemIO
            && PROGRESS_CODES.contains(&address)
            && address + u64::from(width) <= PROGRESS_CODES.end
        {
            return Ok(());
        }
        if space != RegionSpace::SystemMemory {
            return inner.refuse(space);
        }
        // A device register does something when it is written; a copy of it would only mislead.
        if !inner.machine.is_plain_memory(address, width) {
            return inner.refuse(space);
        }
        let before = inner.read(space, address, width)?.to_le_bytes();
        let new = (address..).take(usize::from(width));
        let new = new.filter(|place| !inner.copy.contains_key(place)).count();
        if inner.copy.len() + new > KEPT_BYTES {
            return Err(AmlError::TooMuch(Limit::Size));
        }
        for (place, (before, written)) in (address..)
            .zip(before.into_iter().zip(value.to_le_bytes()))
            .take(usize::from(width))
        {
            inner.copy.insert(place, Kept { before, written });
        }
        inner.kept = inner.kept.saturating_add(1);
        Ok(())
    }

    fn nanos_since_boot(&self) -> u64 {
        self.0.borrow_mut().machine.now_ns()
    }

    fn stall(&self, microseconds: u64) -> Result<(), AmlError> {
        self.sleep(microseconds.div_ceil(1000))
    }

    fn sleep(&self, milliseconds: u64) -> Result<(), AmlError> {
        let mut inner = self.0.borrow_mut();
        inner.sleep_ms = inner
            .sleep_ms
            .checked_sub(milliseconds)
            .ok_or(AmlError::TooMuch(Limit::Sleep))?;
        inner.machine.sleep_ms(milliseconds);
        inner.in_time()
    }

    fn lock_firmware(&self, take: bool) -> Result<(), AmlError> {
        let mut inner = self.0.borrow_mut();
        // Only the outermost call reaches the firmware. Giving back a lock that is not held is a
        // fault of the table, without effect.
        let edge = if take {
            inner.locked == 0
        } else {
            inner.locked == 1
        };
        if edge && inner.machine.lock_firmware(take).is_err() {
            return Err(AmlError::TooMuch(Limit::FirmwareLock));
        }
        inner.locked = if take {
            inner.locked + 1
        } else {
            inner.locked.saturating_sub(1)
        };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Refused;

    struct Memory;
    impl Machine for Memory {
        fn read(&mut self, _: Space, _: u64, _: u8) -> Result<u64, Refused> {
            Ok(0)
        }
        fn is_plain_memory(&mut self, _: u64, _: u8) -> bool {
            true
        }
        fn lock_firmware(&mut self, _: bool) -> Result<(), Refused> {
            Ok(())
        }
        fn now_ns(&mut self) -> u64 {
            0
        }
        fn sleep_ms(&mut self, _: u64) {}
    }

    #[test]
    fn a_full_copy_still_takes_what_it_has() {
        let guard = Guard::new(Memory);
        let write = |address| guard.write(RegionSpace::SystemMemory, address, 8, 1);
        let end = KEPT_BYTES as u64;
        assert!((0..end).step_by(8).all(|address| write(address).is_ok()));
        assert!(write(end - 8).is_ok());
        for address in [end - 7, end] {
            let full = Err(AmlError::TooMuch(Limit::Size));
            assert_eq!(write(address), full);
        }
    }
}
