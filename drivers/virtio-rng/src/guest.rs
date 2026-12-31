// Only the QEMU virt fixture whose RAM and ECAM windows the runner verifies.
use super::{BarState, Discovery, Error};
fn address(offset: u16) -> usize {
    assert!(offset < 256 && offset.is_multiple_of(4));
    0x40_1000_0000 + (6 << 15) + usize::from(offset)
}
pub(super) fn cfg_read(offset: u16) -> u32 {
    // SAFETY: aligned dword in the fixture's exclusive identity-mapped ECAM page.
    unsafe { (address(offset) as *const u32).read_volatile() }
}
pub(super) fn cfg_write(offset: u16, value: u32) {
    // SAFETY: the same exclusive fixed function and lifetime as cfg_read.
    unsafe { (address(offset) as *mut u32).write_volatile(value) }
}
pub(super) fn command(value: u16) {
    // SAFETY: command halfword only; adjacent PCI status is never acknowledged.
    unsafe { (address(4) as *mut u16).write_volatile(value) }
    assert_eq!(cfg_read(4) as u16 & 0x407, value & 0x407);
}
/// Discover only the fixture's RNG at 00:06.0.
///
/// # Safety
/// Caller exclusively owns the identity-mapped ECAM page of 00:06.0 on the
/// verified QEMU virt machine until poweroff. No DMA may be in flight.
pub unsafe fn discover() -> Result<Discovery, Error> {
    super::probe()
}
/// Revalidate the unchanged discovery after acknowledged reset.
///
/// # Safety
/// The contract of [`discover`] still holds and `saved` is its unchanged result.
/// The old pool remains pinned; a failed reset never permits its reuse.
pub unsafe fn rediscover(saved: &Discovery) -> Result<BarState, Error> {
    super::revalidate(saved)
}
