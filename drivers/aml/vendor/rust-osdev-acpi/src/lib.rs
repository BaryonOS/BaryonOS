//! An interpreter for AML, the programs in the ACPI tables of a computer.
//!
//! Taken from the crate `acpi` of rust-osdev and changed; see `README.md`. It contains `unsafe`
//! and may be linked only by the process that reads these tables.
#![no_std]

extern crate alloc;

// The logging of the original, compiled away: names and texts of a table never leave here.
macro_rules! trace {
    ($($part:tt)*) => { if false { let _ = core::format_args!($($part)*); } };
}

pub mod aml;

pub use aml::{AmlError, op_region::RegionSpace};

/// Names a mutex of a table.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Handle(pub u32);

/// Everything that a table can do outside its own memory, and the limits on what it may use.
pub trait Handler {
    /// Called before every operation. An error ends the question.
    fn step(&self) -> Result<(), AmlError>;
    fn read(&self, space: RegionSpace, address: u64, width: u8) -> Result<u64, AmlError>;
    fn write(&self, space: RegionSpace, address: u64, width: u8, value: u64) -> Result<(), AmlError>;
    fn nanos_since_boot(&self) -> u64;
    fn stall(&self, microseconds: u64) -> Result<(), AmlError>;
    fn sleep(&self, milliseconds: u64) -> Result<(), AmlError>;
    /// Take or give back the lock that is shared with the firmware. Calls can be nested.
    fn lock_firmware(&self, take: bool) -> Result<(), AmlError>;
}

/// One thread: a lock that is already held is a fault of ours, and ends the process.
pub struct Lock<T>(core::cell::RefCell<T>);

impl<T> Lock<T> {
    pub fn new(value: T) -> Self {
        Lock(core::cell::RefCell::new(value))
    }

    pub fn lock(&self) -> core::cell::RefMut<'_, T> {
        self.0.borrow_mut()
    }
}
