// QEMU virt-10.2 only. The runner verifies the ECAM window and RAM before boot.
use super::{BarState, Discovery, Error, Function};

fn address(function: Function, offset: u16) -> usize {
    assert!(function == Function::Primary && offset < 256 && offset.is_multiple_of(4));
    0x40_1000_0000 + (usize::from(function.slot()) << 12) + usize::from(offset)
}

pub(super) fn cfg_read(function: Function, offset: u16) -> u32 {
    // SAFETY: single CPU, aligned dword within the exclusive guest function.
    unsafe { (address(function, offset) as *const u32).read_volatile() }
}

pub(super) fn cfg_write(function: Function, offset: u16, value: u32) {
    // SAFETY: same exclusive function and lifetime as cfg_read.
    unsafe { (address(function, offset) as *mut u32).write_volatile(value) }
}

pub(super) fn command(function: Function, value: u16) {
    // SAFETY: command halfword only, never acknowledge adjacent PCI status bits.
    unsafe { (address(function, 4) as *mut u16).write_volatile(value) }
    assert_eq!(cfg_read(function, 4) as u16 & 0x407, value & 0x407);
}

/// Discover the fixed virtio block endpoint in the isolated ARM guest.
///
/// # Safety
/// Caller exclusively owns the identity-mapped ECAM page of 00:05.0 on the
/// verified QEMU virt machine until poweroff. No DMA may be in flight.
pub unsafe fn discover() -> Result<Discovery, Error> {
    super::probe_function(Function::Primary)
}

/// Revalidate the fixed guest endpoint after reset.
///
/// # Safety
/// The contract of [`discover`] still holds and `saved` is its unchanged result.
pub unsafe fn rediscover(saved: &Discovery) -> Result<BarState, Error> {
    super::revalidate(saved)
}
